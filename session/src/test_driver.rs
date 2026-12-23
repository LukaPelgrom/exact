//! Run an authored hostless test against an isolated session.
use crate::api::{Answer, Commit, Op, Range, Recorded, TestOrientation, Until};
use crate::client::Client;
use crate::startup::AppPlan;
use crate::test_faults::Faults;
use crate::{Carrying, Hosts, Started};
use contract_syntax::{LayoutOperand, StateComparison, Step, TapForm, TestDecl};
use exact_core_engine::{Compiled, CoreEngine};
use exact_engine_api::{Answered, Event, Question, TestClock, Verdict, Viewport, DEFAULT_VIEWPORT};
use exact_origin_state::time::WallTime;
use exact_plan::{Plan, SlotsId, Value};
use exact_plan_observe::{decode, encode, PERSIST_LIMIT};
use std::path::Path;
use std::sync::{Arc, Mutex};

pub use crate::origin::observed::start_observed_module_collection;
pub use crate::origin::verification_collection;
pub use crate::startup::SuitePlan;
pub use crate::test_faults::offline_account;
pub use crate::test_faults::{Failure, Hit};

mod drag;
mod request;
mod unarranged;

/// The source records kept by the hostless test session.
#[derive(Clone, Copy)]
pub enum CompileMode {
    Development,
    Authored,
    Verification,
}

impl CompileMode {
    pub(crate) fn compiled(self, app: &Path) -> Result<Compiled, String> {
        self.compiled_with_refusal(app, |error| error.to_string())
    }

    pub(crate) fn compiled_with_refusal(
        self,
        app: &Path,
        refuse: impl FnOnce(contract::CompileError) -> String,
    ) -> Result<Compiled, String> {
        let entry = entry(app);
        match self {
            Self::Development => Compiled::with_refusal(&entry, refuse),
            Self::Authored => {
                let (plan, map) =
                    contract::compile_path_for_authored_test(&entry).map_err(refuse)?;
                Compiled::mapped(plan, &map, app.to_owned())
            }
            Self::Verification => Compiled::verification_with_refusal(&entry, refuse),
        }
    }

    /// Start a source-backed engine with this mode's development records.
    pub fn engine(self, app: &Path) -> Result<CoreEngine, String> {
        self.start(&self.compiled(app)?, crate::identity(app))
    }

    pub(crate) fn start(self, app: &Compiled, session: u64) -> Result<CoreEngine, String> {
        match self {
            Self::Development => CoreEngine::compiled(app, session),
            Self::Verification => CoreEngine::compiled_for_verification(app, session),
            Self::Authored => CoreEngine::compiled_for_test(app, session, false),
        }
    }
}

/// The Contract file a session for `app` compiles: the app directory's
/// `app.contract`, or the component file `exact test` runs standalone (LLP
/// 1191 S4b), which the session is given in place of a directory.
pub(crate) fn entry(app: &Path) -> std::path::PathBuf {
    match app.is_file() {
        true => app.to_path_buf(),
        false => app.join("app.contract"),
    }
}

/// A component `root` tested standalone has no app directory, so no data
/// module to answer the app's own sources: one that asks any is refused.
pub(crate) fn standalone(root: &str, plan: &Plan) -> Result<(), String> {
    let asked = exact_core_plan::app_sources(plan);
    if asked.is_empty() {
        return Ok(());
    }
    let asked = asked.iter().map(|s| format!("`{s}`")).collect::<Vec<_>>();
    Err(format!(
        "`{root}` asks {}, which only an app's data module answers, and a component tested standalone has no app: give each source a `url`, or test `{root}` through the app's tests",
        asked.join(", ")
    ))
}

/// An app and the build shared by its isolated sessions.
#[derive(Clone, Copy)]
pub struct TestApp<'a> {
    pub path: &'a Path,
    pub fixtures: &'a Path,
    pub carrying: &'a Carrying,
    pub suite: Option<&'a SuitePlan<'a>>,
}

impl<'a> TestApp<'a> {
    pub fn new(path: &'a Path, carrying: &'a Carrying) -> Self {
        Self {
            path,
            fixtures: if path.is_file() {
                path.parent().unwrap_or(path)
            } else {
                path
            },
            carrying,
            suite: None,
        }
    }

    pub fn start_replay(self, dir: &Path, mode: CompileMode) -> Result<Started, String> {
        let options = (
            Hosts::default(),
            self.suite,
            None,
            Some(dir.join("data")),
            mode,
        );
        crate::start_chosen(
            dir,
            self.path,
            options,
            self.carrying.clone(),
            crate::app_calls,
        )
    }

    pub fn run<T>(
        self,
        test: &TestDecl,
        mode: CompileMode,
        read: impl FnOnce(&mut Client, TestResult) -> Result<T, String>,
    ) -> Result<(T, Vec<String>), String> {
        if let Some(reason) = host_requirement(test) {
            return Err(reason);
        }
        run_case(
            (self.path, self.fixtures),
            self.carrying.clone(),
            test,
            mode,
            self.suite,
            read,
        )
    }

    /// Keep the input record across reloads, including replies served by fixtures.
    pub fn authored(self, test: &TestDecl) -> Result<(TestResult, Vec<String>), String> {
        self.run(test, CompileMode::Authored, |client, mut result| {
            result.turns.extend(recorded(client, Range::Since(None))?);
            result.checkpoint = Some(client.checkpoint());
            Ok(result)
        })
    }
}

pub fn start_replay(
    dir: &Path,
    app: &Path,
    carrying: Carrying,
    mode: CompileMode,
) -> Result<Started, String> {
    TestApp::new(app, &carrying).start_replay(dir, mode)
}

pub fn parse(app: &Path, source: &str, mode: CompileMode) -> Result<Vec<TestDecl>, String> {
    let tests = contract::tests(source).map_err(|error| error.to_string())?;
    check_calls(&tests, app, mode, None)?;
    Ok(tests)
}

pub(super) fn check_calls(
    tests: &[TestDecl],
    app: &Path,
    mode: CompileMode,
    plan: Option<&Plan>,
) -> Result<(), String> {
    let sources = std::cell::LazyCell::new(|| {
        let names = |plan| {
            let mut names = exact_core_plan::app_sources(plan);
            names.extend(crate::test_faults::module_calls(plan));
            Ok::<_, String>(names)
        };
        if let Some(plan) = plan {
            return names(plan);
        }
        let capture = match mode {
            CompileMode::Verification => contract_lower::CaptureSites::Verification,
            _ => contract_lower::CaptureSites::Mapped,
        };
        let compiled =
            contract::PortCompiled::captured(&entry(app), capture).map_err(|e| e.to_string())?;
        let plan = match &compiled {
            contract::PortCompiled::Ordinary(plan, _) => plan,
            contract::PortCompiled::Collection(app) => app.plan.plan(),
        };
        names(plan)
    });
    for step in tests.iter().flat_map(|test| &test.steps) {
        let (Step::FailCall { source, span, .. } | Step::AnswerCall { source, span, .. }) = step
        else {
            continue;
        };
        let declared = sources.as_ref().map_err(Clone::clone)?;
        if !declared.contains(source) {
            let allowed = match declared.as_slice() {
                [] => "none".into(),
                names => names.join(", "),
            };
            return Err(format!(
                "{span}: {} names undeclared app source {source:?}; declared app sources: {allowed}",
                if matches!(step, Step::FailCall { .. }) { "fail call" } else { "answer call" }
            ));
        }
    }
    Ok(())
}

type Request = (String, String, Vec<u8>);

#[derive(Debug, Default)]
pub struct TestResult {
    pub unknown: Option<(contract_syntax::Span, String)>,
    pub assertions: Vec<String>,
    pub failures: Vec<String>,
    pub hits: Vec<Hit>,
    pub carrier_asks: usize,
    /// Preserve exact request bytes for replay, including non-UTF-8 bodies.
    pub request_mismatches: Vec<(u32, Vec<Request>)>,
    pub turns: Vec<Recorded>,
    pub checkpoint: Option<String>,
}

/// A hostless replay cannot substitute a press for a hit test or a transfer.
pub fn host_requirement(test: &TestDecl) -> Option<String> {
    host_requirement_at(test).map(|(_, reason)| reason)
}

pub(crate) fn host_requirement_at(test: &TestDecl) -> Option<(contract_syntax::Span, String)> {
    if !test.hosts.is_empty() {
        return Some((
            test.span,
            format!("requires a host from {}", test.hosts.join(", ")),
        ));
    }
    test.steps.iter().find_map(|step| {
        let input = match step {
            Step::Tap {
                form, modifiers, ..
            }
            | Step::TapRefusal {
                form, modifiers, ..
            } => tap_requirement(form, modifiers)?,
            Step::Key { .. } if !is_enter(step) => "keyboard input beyond a single Enter",
            Step::Drag {
                to: None,
                into: None,
                mouse: false,
                path,
                during,
                ..
            } if path.is_empty() && during.is_empty() => return None,
            Step::Drag { .. } => "a drag",
            _ => return None,
        };
        let span = step.span();
        Some((
            span,
            format!("line {} requires a host for {input}", span.line),
        ))
    })
}

fn tap_requirement(form: &TapForm, modifiers: &str) -> Option<&'static str> {
    if !modifiers.is_empty() {
        return Some("a modified press");
    }
    Some(match form {
        TapForm::Press | TapForm::Contextmenu => return None,
        TapForm::PressAt(..) => "a press at a point",
        TapForm::Hover => "pointer hover",
        TapForm::Dblclick => "a double click",
        TapForm::DragEnter(_) => "drag entry",
        TapForm::Drop { .. } => "a drop",
        TapForm::Into(_) => "a keyed row reveal",
        TapForm::Pinch { .. } => "a pinch",
        TapForm::Wheel { .. } => "wheel input",
        TapForm::History(_) => "browser history navigation",
        TapForm::MediaSession { .. } => "a media session action",
    })
}

pub fn run<T>(
    app: &Path,
    carrying: Carrying,
    test: &TestDecl,
    mode: CompileMode,
    read: impl FnOnce(&mut Client, TestResult) -> Result<T, String>,
) -> Result<(T, Vec<String>), String> {
    TestApp::new(app, &carrying).run(test, mode, read)
}

// One store per authored test. A fresh engine reads it before dependent initializers run.
#[derive(Default)]
pub(super) struct Settings(Mutex<std::collections::HashMap<String, String>>);

impl exact_core_plan::RootSettings for Settings {
    fn load(&self, plan: &Plan, id: SlotsId) -> Option<Value> {
        let row = plan.slot(id);
        let values = self.0.lock().unwrap();
        decode(plan, row.ty, values.get(plan.str(row.name))?.as_bytes())
    }

    fn save(&self, plan: &Plan, id: SlotsId, value: &Value) {
        let mut text = String::new();
        encode(value, &mut text);
        if text.len() <= PERSIST_LIMIT {
            let name = plan.str(plan.slot(id).name).to_owned();
            self.0.lock().unwrap().insert(name, text);
        }
    }
}

#[derive(Clone)]
pub(super) struct Case {
    pub(super) faults: Faults,
    pub(super) settings: Option<Arc<Settings>>,
    pub(super) clock: Option<(WallTime, String)>,
}

impl Case {
    pub(super) fn prepare(mut self, app: &AppPlan, launch: &[Step]) -> Result<Self, String> {
        self.faults.lock().prepare_calls(match app {
            AppPlan::Ordinary(plan, _) => plan,
            AppPlan::Collection(app) => app.plan(),
        })?;
        self.faults.lock().before_data =
            launch.iter().any(|s| matches!(s, Step::BeforeData { .. }));
        for step in launch {
            let Step::Stored { name, value, span } = step else {
                continue;
            };
            let at = format!("{span}: stored {name}");
            let AppPlan::Ordinary(plan, _) = app else {
                return Err(format!("{at} is unsupported for collection apps"));
            };
            let row = plan
                .slots
                .iter()
                .find(|s| s.persist && s.owner.is_none() && plan.str(s.name) == name)
                .ok_or_else(|| format!("{at} needs a root state declared with `persist`"))?;
            if value.len() > PERSIST_LIMIT {
                return Err(format!("{at} exceeds {PERSIST_LIMIT} bytes"));
            }
            let Some(decoded) = decode(plan, row.ty, value.as_bytes()) else {
                let ty = plan.str(plan.type_(row.ty).name);
                return Err(format!("{at} needs a value of type {ty}"));
            };
            if !decoded.conforms(plan, row.ty) {
                let why = exact_plan::mismatch(plan, &decoded, row.ty);
                return Err(format!("{at}: {why}"));
            }
            let store = self.settings.get_or_insert_default();
            store.0.lock().unwrap().insert(name.clone(), value.clone());
        }
        Ok(self)
    }
}

fn launch_time(launch: &[Step]) -> Result<Option<(WallTime, String)>, String> {
    use chrono::{DateTime, NaiveDate, NaiveTime, Utc};
    let (mut epoch, mut zone) = (None, None);
    for step in launch {
        match step {
            Step::Epoch { value, .. } => epoch = Some(value.as_str()),
            Step::TimeZone { zone: name, .. } => zone = Some(name.as_str()),
            _ => {}
        }
    }
    if epoch.is_none() && zone.is_none() {
        return Ok(None);
    }
    let value = epoch.unwrap_or("0");
    let instant = match value {
        "now" => Some(DateTime::<Utc>::from(std::time::SystemTime::now())),
        _ if value.contains('T') => value.parse().ok(),
        _ if value.contains('-') => value
            .parse::<NaiveDate>()
            .ok()
            .map(|d| d.and_time(NaiveTime::MIN).and_utc()),
        _ => value.parse().ok().and_then(DateTime::from_timestamp_millis),
    }
    .filter(|t| t.timestamp_millis() >= 0)
    .ok_or_else(|| format!("invalid test epoch {value:?}"))?;
    wall_time(instant.timestamp_millis() as f64, zone.unwrap_or("UTC")).map(Some)
}

fn wall_time(epoch_at_zero: f64, name: &str) -> Result<(WallTime, String), String> {
    use chrono::{DateTime, Offset};
    let instant = DateTime::from_timestamp_millis(epoch_at_zero as i64)
        .ok_or("the test clock is outside the supported date range")?;
    let tz = name
        .parse::<chrono_tz::Tz>()
        .map_err(|_| format!("unknown time zone {name:?}"))?;
    let offset = instant.with_timezone(&tz).offset().fix().local_minus_utc();
    let time = WallTime {
        epoch_at_zero,
        utc_offset: f64::from(offset) / 60.0,
    };
    Ok((time, name.into()))
}

pub(super) fn reloads(test: &TestDecl) -> bool {
    test.steps.iter().any(|s| matches!(s, Step::Reload { .. }))
}

fn recorded(client: &Client, range: Range) -> Result<Vec<Recorded>, String> {
    match call(client, Op::Record(range))? {
        Answer::Record(record) => Ok(record),
        _ => Err("the session did not return the test record".into()),
    }
}

pub(crate) fn run_case<T>(
    roots: (&Path, &Path),
    carrying: Carrying,
    test: &TestDecl,
    mode: CompileMode,
    suite: Option<&crate::startup::SuitePlan>,
    read: impl FnOnce(&mut Client, TestResult) -> Result<T, String>,
) -> Result<(T, Vec<String>), String> {
    let lines @ (initial, _) = Step::split_launch(&test.steps);
    let (app, _) = roots;
    let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
    let mut case = Case {
        faults: Faults::watching(&test.steps),
        settings: reloads(test).then(Arc::default),
        clock: launch_time(initial)?,
    };
    let mut warnings = Vec::new();
    let mut close = |handle: crate::Handle| -> Result<(), String> {
        let ended = crate::close(dir.path()).map_err(|refusal| refusal.message)?;
        handle.join();
        warnings.extend(crate::after_close(Ok(()), Ok(ended))?.1);
        Ok(())
    };
    let mut handle = None;
    let faults = case.faults.clone();
    let mut launch = |setup: &[Step], elapsed: f64| {
        if elapsed > 0. {
            let (epoch, zone) = case.clock.as_ref().map_or((0., "UTC"), |(time, zone)| {
                (time.epoch_at_zero, zone.as_str())
            });
            case.clock = Some(wall_time(epoch + elapsed, zone)?);
        }
        if let Some(previous) = handle.take() {
            close(previous)?;
        }
        let opening = Some((case.clone(), setup));
        let options = (
            Hosts::default(),
            suite,
            opening,
            Some(dir.path().join("data")),
            mode,
        );
        let started =
            crate::start_chosen(dir.path(), app, options, carrying.clone(), crate::app_calls)?;
        let Started::New(session) = started else {
            return Err("a session already answered at a fresh test directory".into());
        };
        match Client::connect(dir.path()) {
            Ok(client) => {
                handle = Some(session);
                Ok(client)
            }
            Err(error) => {
                close(session)?;
                Err(error.to_string())
            }
        }
    };
    let mut client = launch(initial, 0.)?;
    let mut result = TestResult::default();
    let restart = |elapsed| launch(&[], elapsed);
    let steps = run_lines(&mut client, lines, &faults, roots, &mut result, restart);
    let Some(handle) = handle else {
        return Err(steps.expect_err("only a failed reload leaves no live session"));
    };
    {
        let mut table = faults.lock();
        let step_error = if let Some(command) = &table.unpresented_command {
            let span = table.active_step.unwrap_or(test.span);
            let reason = format!(
                "line {} requested `{command}`. Run this interaction with a native presenter.",
                span.line
            );
            result.unknown = Some((span, reason));
            None
        } else {
            result.failures = table.unmet();
            steps.err()
        };
        result.failures.append(&mut table.errors);
        result.failures.extend(step_error);
        result.hits = std::mem::take(&mut table.hits);
        result.carrier_asks = table.carrier_asks;
    }
    let result = read(&mut client, result);
    let closed = close(handle);
    let value = result?;
    closed?;
    Ok((value, warnings))
}

fn authored_test_ids(app: &Path) -> Vec<String> {
    let Ok(sources) = crate::authored::Sources::read(app) else {
        return Vec::new();
    };
    let mut ids = std::collections::BTreeSet::new();
    for (_, _, text) in sources.contracts() {
        let Some(parsed) = text.and_then(|text| contract_syntax::parse(text).ok()) else {
            continue;
        };
        for (_, attr) in crate::authored::test_ids(&parsed) {
            if let contract_syntax::Expr::Str(s, _) = &attr.value {
                ids.insert(s.clone());
            }
        }
    }
    ids.into_iter().collect()
}

fn did_you_mean(target: &str, known: &[String]) -> String {
    if let Some(id) = known
        .iter()
        .find(|id| *id != target && id.eq_ignore_ascii_case(target))
    {
        return format!(" (did you mean {id:?}?)");
    }
    let lower = target.to_ascii_lowercase();
    let limit = (target.chars().count() / 3).max(2);
    known
        .iter()
        .filter_map(|id| {
            let d = contract_syntax::edit_distance(&lower, &id.to_ascii_lowercase());
            (d <= limit).then_some((d, id))
        })
        .min_by_key(|(d, _)| *d)
        .map(|(_, id)| format!(" (did you mean {id:?}?)"))
        .unwrap_or_default()
}

fn take_requests(client: &Client) -> Result<Vec<Request>, String> {
    let Answer::Work(work) = call(client, Op::TakeWork)? else {
        return Err("the session did not return its released work".into());
    };
    let issued = work.into_iter().map(|w| (w.method, w.url, w.body));
    Ok(issued.collect())
}

fn format_requests(issued: &[Request]) -> String {
    if issued.is_empty() {
        return "no HTTP requests".into();
    }
    issued
        .iter()
        .map(|(method, url, body)| {
            format!("{method} {url} {}", String::from_utf8_lossy(body))
                .trim_end()
                .to_string()
        })
        .collect::<Vec<_>>()
        .join(", ")
}

pub fn checks_requests(steps: &[Step]) -> bool {
    steps.iter().any(|step| {
        matches!(
            step,
            Step::ExpectRequest { .. } | Step::ExpectNoRequests { .. } | Step::ExpectFetch { .. }
        )
    })
}

fn run_lines(
    client: &mut Client,
    (launch, steps): (&[Step], &[Step]),
    faults: &Faults,
    (app, fixtures): (&Path, &Path),
    result: &mut TestResult,
    mut restart: impl FnMut(f64) -> Result<Client, String>,
) -> Result<(), String> {
    let assertions = &mut result.assertions;
    let mut location = "/";
    let mut environment = std::collections::BTreeMap::new();
    let mut viewport = DEFAULT_VIEWPORT;
    let mut edges = None;
    let mut fold = Fold::default();
    for step in launch {
        match step {
            Step::At { location: at, span } => {
                location = at;
                faults.lock().active_step = Some(*span);
            }
            Step::BeforeData { .. }
            | Step::Stored { .. }
            | Step::Epoch { .. }
            | Step::TimeZone { .. } => {}
            Step::Size { width, height, .. } => viewport = size(*width, *height),
            Step::Prefer { name, value, .. } if name == "safe-area" => edges = Some(insets(value)?),
            Step::Prefer { name, value, .. } if name == "hinge" => fold.hinge = Some(hinge(value)?),
            _ if faults.lock().arm(step) => {}
            Step::Prefer { name, .. } => {
                environment.insert(name, step);
            }
            _ => {
                return Err(format!(
                    "the hostless test cannot launch with {}",
                    step.kind()
                ))
            }
        }
    }
    let launch = |client: &Client,
                  viewport,
                  edges: Option<[f32; 4]>,
                  fold: Fold,
                  settings: &std::collections::BTreeMap<&String, &Step>| {
        if viewport != DEFAULT_VIEWPORT || edges.is_some() || fold.active {
            resize(client, viewport, edges, fold)?;
        }
        for step in settings.values() {
            configure(client, step)?;
        }
        let before_data = faults.lock().before_data;
        open(client, location, before_data)
    };
    if viewport.width <= viewport.height {
        fold.orientation = TestOrientation::Portrait;
    }
    launch(client, viewport, edges, fold, &environment)?;
    let has_request_assertions = checks_requests(steps);
    let known_ids = std::cell::LazyCell::new(|| authored_test_ids(app));
    let mut watch = unarranged::Unarranged::default();
    for step in steps {
        {
            let mut table = faults.lock();
            if table.unpresented_command.is_some() {
                break;
            }
            if table.arm(step) {
                continue;
            }
            table.active_step = Some(step.span());
        }
        match step {
            Step::Request {
                method,
                path,
                body,
                persona,
                status,
                span,
            } => {
                request::send(method, path, body.as_deref(), persona.as_deref(), *status)
                    .map_err(|why| format!("{span}: request {method}: {why}"))?;
            }
            Step::Reload { .. } => {
                if faults.lock().watch_failures {
                    watch.observe(client, faults)?;
                }
                result.turns.extend(recorded(client, Range::Since(None))?);
                let Answer::Progress(progress) = call(client, Op::Progress)? else {
                    return Err("the session did not return the clock reading".into());
                };
                *client = restart(progress.now_ms)?;
                watch.reload(faults.lock().hits.len());
                launch(client, viewport, edges, fold, &environment)?;
            }
            Step::Prefer { name, value, .. } if name == "safe-area" => {
                let next = insets(value)?;
                if next != edges.unwrap_or_default() {
                    edges = Some(next);
                    resize(client, viewport, edges, fold)?;
                    settle(client)?;
                }
            }
            Step::Prefer { name, value, .. } if name == "hinge" => {
                fold.hinge = Some(hinge(value)?);
                if fold.active {
                    resize(client, viewport, edges, fold)?;
                    settle(client)?;
                }
            }
            Step::Fold { degrees, .. } => {
                let next = *degrees > 0. && *degrees < 180.;
                if fold.active != next {
                    fold.active = next;
                    resize(client, viewport, edges, fold)?;
                    settle(client)?;
                }
            }
            Step::Rotate { orientation, .. } => {
                let next = match orientation.as_str() {
                    "portrait" => TestOrientation::Portrait,
                    "landscapeLeft" => TestOrientation::LandscapeLeft,
                    "portraitUpsideDown" => TestOrientation::PortraitUpsideDown,
                    "landscapeRight" => TestOrientation::LandscapeRight,
                    _ => return Err(format!("unsupported orientation {orientation}")),
                };
                let split =
                    |f: Fold, size| f.active.then(|| (f.orientation.columns(size), f.hinge));
                let before = (viewport, edges, split(fold, viewport));
                let turns = (next as usize + 4 - fold.orientation as usize) % 4;
                // From portrait the top edge becomes the left, bottom, then right.
                let leading = if fold.orientation.columns(viewport) {
                    3
                } else {
                    0
                };
                if matches!((leading + 4 - turns) % 4, 1 | 2) {
                    if let Some([start, gap]) = &mut fold.hinge {
                        *start = viewport.width.max(viewport.height) - *start - *gap;
                    }
                }
                if let Some(edges) = &mut edges {
                    edges.rotate_left(turns);
                }
                fold.orientation = next;
                // A window resize can change the aspect ratio without turning the edges.
                if (viewport.width > viewport.height) != next.landscape() {
                    std::mem::swap(&mut viewport.width, &mut viewport.height);
                }
                if before != (viewport, edges, split(fold, viewport)) {
                    resize(client, viewport, edges, fold)?;
                    settle(client)?;
                }
            }
            Step::Resize { width, height, .. } => {
                viewport = size(*width, *height);
                resize(client, viewport, edges, fold)?;
            }
            Step::Prefer { name, .. } => {
                run_step(client, step)?;
                environment.insert(name, step);
            }
            Step::ExpectTree {
                target, present, ..
            } => {
                let node = find(client, target)?;
                if *present != node.is_some() {
                    let verb = if *present { "have" } else { "omit" };
                    assertions.push(format!("expected tree to {verb} {target:?}"));
                }
            }
            Step::ExpectName { target, value, .. } => {
                match call(client, Op::TestName(target.clone()))? {
                    Answer::TestName(Ok(name)) if name == *value => {}
                    Answer::TestName(Ok(name)) => assertions.push(format!(
                        "expected name {target:?} to be {value:?}, got {name:?}"
                    )),
                    Answer::TestName(Err(why)) => assertions.push(why),
                    _ => return Err(format!("could not read the name of {target:?}")),
                }
            }
            Step::ExpectFocused { target, .. } => {
                match call(client, Op::TestFocus(target.clone()))? {
                    Answer::TestFocus(Ok(true)) => {}
                    Answer::TestFocus(Ok(false)) => {
                        assertions.push(format!("expected {target:?} to be focused"))
                    }
                    Answer::TestFocus(Err(why)) => assertions.push(why),
                    _ => return Err(format!("could not read focus for {target:?}")),
                }
            }
            Step::Drag { target, span, .. } | Step::Scroll { target, span } => {
                let kind = step.kind().to_ascii_lowercase();
                let Some(node) = find(client, target)? else {
                    let hint = did_you_mean(target, &known_ids);
                    assertions.push(format!(
                        "the Contract test found no {kind} target {target:?}{hint}"
                    ));
                    break;
                };
                if has_request_assertions {
                    take_requests(client)?;
                }
                let op = match step {
                    Step::Scroll { .. } => Op::Input(Event::Reveal { node }),
                    _ => Op::TestPointerMount(node),
                };
                let refusal = match call(client, op)? {
                    Answer::Verdict(Verdict::Accepted) => {
                        settle(client)?;
                        continue;
                    }
                    Answer::TestPointerMount(Some(mount)) => drag::run(client, step, node, mount)?,
                    Answer::TestPointerMount(None) => {
                        let reason =
                            format!("drag on {target:?} needs a host or explicit pointer handlers");
                        result.unknown = Some((*span, format!("line {}: {reason}", span.line)));
                        break;
                    }
                    Answer::Verdict(Verdict::Dropped) => {
                        Some(format!("{kind} target {target:?} is unavailable"))
                    }
                    _ => return Err(format!("the Contract test's {kind} was refused")),
                };
                if let Some(why) = refusal {
                    assertions.push(why);
                    break;
                }
            }
            Step::DismissBrowser { .. } => {
                if has_request_assertions {
                    take_requests(client)?;
                }
                match call(client, Op::TestDismissBrowser)? {
                    Answer::Verdict(Verdict::Accepted) => settle(client)?,
                    Answer::Verdict(Verdict::Dropped) => {
                        assertions.push("no open browser to dismiss".into())
                    }
                    Answer::Verdict(Verdict::AppRefused) => {
                        assertions.push("dismissal needs exactly one open browser".into())
                    }
                    _ => return Err("the session refused the browser dismissal".into()),
                }
            }
            Step::ExpectDrag {
                target,
                kind,
                present,
                value,
                name,
                ..
            } => {
                let Answer::DragOffer(read) = call(client, Op::DragOffer(target.clone()))? else {
                    return Err(format!("could not read the drag offer for {target:?}"));
                };
                let offer = read?;
                let matches = offer.iter().any(|entry| {
                    let (format, data, file) = match entry {
                        crate::api::DragFormat::Value(k, v) => (k, Some(v), None),
                        crate::api::DragFormat::File(k, n) => (k, None, Some(n)),
                    };
                    kind.as_ref().is_none_or(|k| k == format)
                        && value.as_ref().is_none_or(|v| Some(v) == data)
                        && name.as_ref().is_none_or(|n| Some(n) == file)
                });
                if matches != *present {
                    let want = if *present { "offer" } else { "omit" };
                    let format = kind.as_deref().unwrap_or("all formats");
                    let detail = match (value, name) {
                        (Some(v), _) => format!(" with value {v:?}"),
                        (_, Some(n)) => format!(" named {n:?}"),
                        _ => String::new(),
                    };
                    assertions.push(format!(
                        "expected drag source {target:?} to {want} {format}{detail}"
                    ));
                }
            }
            Step::ExpectDisabled {
                target, disabled, ..
            } => {
                let question = Question::Disabled {
                    test_id: target.clone(),
                };
                let Answer::Answered(Answered::Disabled(actual)) =
                    call(client, Op::Sync(question))?
                else {
                    return Err(format!("could not read the disabled state of {target:?}"));
                };
                let actual = actual.ok_or_else(|| format!("no node has test ID {target:?}"))?;
                if actual != *disabled {
                    let expected = if *disabled { "disabled" } else { "enabled" };
                    assertions.push(format!("expected {expected} {target:?}"));
                }
            }
            Step::ExpectState { .. } | Step::ExpectSent { .. } => {
                let (label, request) = crate::test_value::request(step)?;
                let Answer::TestMatches(result) = call(client, request)? else {
                    return Err("the session did not return a state assertion".into());
                };
                if let Err(why) = result {
                    assertions.push(format!("{label}: {why}"));
                }
            }
            Step::ExpectLayout {
                target,
                dimension,
                comparison,
                value,
                tolerance,
                ..
            } => {
                let mut measures = vec![(target.clone(), dimension.clone())];
                if let LayoutOperand::BoxMeasure {
                    target, dimension, ..
                } = value
                {
                    measures.push((target.clone(), dimension.clone()));
                }
                let Answer::Layout(read) = call(client, Op::Layout(measures))? else {
                    return Err("the session did not return layout measurements".into());
                };
                let observed = match read {
                    Ok(values) => values,
                    Err(reason) => {
                        assertions.push(reason);
                        continue;
                    }
                };
                let (actual, expected) = match (observed.as_slice(), value) {
                    ([actual], LayoutOperand::Points(wanted)) => (*actual, *wanted),
                    ([actual, other], LayoutOperand::BoxMeasure { offset, .. }) => {
                        // Compare the measured gap to the offset so a small offset is not
                        // lost when added to a large viewport coordinate.
                        (*actual - *other, offset.unwrap_or(0.))
                    }
                    _ => return Err("the session returned an incomplete layout measurement".into()),
                };
                let within = tolerance.unwrap_or(0.);
                let (holds, sign) = match comparison {
                    StateComparison::Equal => (
                        expected >= actual - within && expected <= actual + within,
                        "==",
                    ),
                    StateComparison::AtLeast => (actual + within >= expected, ">="),
                    StateComparison::AtMost => (actual - within <= expected, "<="),
                    StateComparison::In => {
                        return Err("layout requires a numeric comparison".into())
                    }
                };
                if !holds {
                    let left = match value {
                        LayoutOperand::Points(_) => format!("{target:?} {dimension}"),
                        LayoutOperand::BoxMeasure {
                            target: other,
                            dimension: measure,
                            ..
                        } => format!("the gap from {other:?} {measure} to {target:?} {dimension}"),
                    };
                    assertions.push(format!("expected {left} {sign} {expected} within {within} points, measured {actual}"));
                }
            }
            Step::ExpectText { target, value, .. } => {
                let kind = step.kind().to_ascii_lowercase();
                let Some(node) = find(client, target)? else {
                    let hint = did_you_mean(target, &known_ids);
                    assertions.push(format!(
                        "expected text {target:?} to be {value:?}, but no node has testId {target:?}{hint}"
                    ));
                    continue;
                };
                let actual = read_text(client, node, target)?;
                if actual != *value {
                    assertions.push(format!(
                        "expected text {target:?} to be {value:?}, got Some({actual:?})"
                    ));
                }
            }
            Step::ExpectWakelock { held, .. } => {
                // The session's committed wake result, the one a UIKit host applies
                // (LLP 1172.008.001 D2), not whether a platform granted it.
                let state = match call(client, Op::Sync(Question::Wakelock))? {
                    Answer::Answered(Answered::Wakelock(state)) => state,
                    _ => return Err("the session did not answer its wake result".into()),
                };
                if state.held != *held {
                    let (want, got) = match held {
                        true => ("held", "released"),
                        false => ("released", "held"),
                    };
                    assertions.push(format!(
                        "expected wakelock {want}, the session has it {got}"
                    ));
                }
            }
            Step::ExpectRefusal { target, .. } => {
                watch.observe(client, faults)?;
                if !watch.refused.remove(target) {
                    assertions.push(format!("expected a new refused send for {target:?}"));
                }
            }
            Step::ExpectNoFailures { .. } => {
                watch.observe(client, faults)?;
                watch.report(assertions);
            }
            Step::ExpectFetch { assertion, .. } => {
                assertions.extend(faults.lock().check_fetch(assertion));
            }
            Step::ExpectNoRequests { .. } => {
                let issued = take_requests(client)?;
                if !issued.is_empty() {
                    assertions.push(format!(
                        "expected no HTTP requests, released {}",
                        format_requests(&issued)
                    ));
                    result.request_mismatches.push((step.span().line, issued));
                }
            }
            Step::ExpectRequest {
                method, url, body, ..
            } => {
                let expected = crate::request_json::parse_expected(body.as_deref())?;
                let issued = take_requests(client)?;
                if !crate::request_json::matches_request(method, url, expected.as_ref(), &issued)? {
                    let wanted = match body {
                        Some(b) => format!("exactly one {method} {url} {b}"),
                        None => format!("exactly one {method} {url}"),
                    };
                    let body_hint = match (body, issued.as_slice()) {
                        (None, [(m, u, b)]) if m == method && u == url && !b.is_empty() => {
                            " (request carried a JSON body; include the expected body after the URL)"
                        }
                        _ => "",
                    };
                    assertions.push(format!(
                        "expected {wanted}, released {}{body_hint}",
                        format_requests(&issued)
                    ));
                    result.request_mismatches.push((step.span().line, issued));
                }
            }
            _ => {
                let target = match step {
                    Step::Pick { target, .. }
                    | Step::Tap { target, .. }
                    | Step::TapRefusal { target, .. }
                    | Step::Clipboard { target, .. }
                    | Step::Key { target, .. }
                    | Step::Type { target, .. }
                    | Step::TypeRefusal { target, .. } => Some(target.as_str()),
                    _ => None,
                };
                if has_request_assertions && (target.is_some() || matches!(step, Step::Back { .. }))
                {
                    let _ = take_requests(client)?;
                }
                if let Err(err) = drive(client, step, Some(fixtures)) {
                    if let Some(t) = target.filter(|_| err.contains("found no ")) {
                        return Err(format!("{err}{}", did_you_mean(t, &known_ids)));
                    }
                    return Err(err);
                }
            }
        }
    }
    Ok(())
}

fn call(client: &Client, op: Op) -> Result<Answer, String> {
    client.call(op).map_err(|refusal| refusal.message)
}

fn read_text(client: &Client, node: u32, target: &str) -> Result<String, String> {
    match call(client, Op::Sync(Question::Text { node }))? {
        Answer::Answered(Answered::Texts(parts)) => Ok(parts.concat()),
        _ => Err(format!("could not read text for {target:?}")),
    }
}

fn find(client: &Client, target: &str) -> Result<Option<u32>, String> {
    let question = Question::Find {
        test_id: target.into(),
    };
    match call(client, Op::Sync(question))? {
        Answer::Answered(Answered::Node(node)) => Ok(node),
        _ => Err(format!("could not read the test witness {target:?}")),
    }
}

/// The control a press names by its accessible name, where no node has that test ID: the
/// one pressable control so named. With several, the press would have to choose among them.
fn named(client: &Client, target: &str) -> Result<u32, String> {
    let Answer::Named(read) = call(client, Op::Named(target.into()))? else {
        return Err(format!("could not read the controls named {target:?}"));
    };
    match read?.as_slice() {
        [] => Err(format!("the Contract test found no control {target:?}")),
        [node] => Ok(*node),
        several => Err(format!(
            "the Contract test found {} controls named {target:?}; give the one to press a testId",
            several.len()
        )),
    }
}

fn open(client: &Client, location: &str, before_data: bool) -> Result<(), String> {
    match call(client, Op::Open(location.into()))? {
        Answer::Opened(Ok(_)) if before_data => Ok(()),
        Answer::Opened(Ok(_)) => settle(client),
        Answer::Opened(Err(why)) => Err(format!(
            "the Contract test could not open {location}: {}",
            why.refusal().detail
        )),
        _ => Err(format!("the Contract test could not open {location}")),
    }
}

fn size(width: f64, height: f64) -> Viewport {
    Viewport {
        width: width as f32,
        height: height as f32,
        ..DEFAULT_VIEWPORT
    }
}

fn insets(value: &str) -> Result<[f32; 4], String> {
    distances(
        value,
        "prefer safe-area needs four finite nonnegative insets in top, right, bottom, left order",
    )
}

#[derive(Default, Clone, Copy)]
struct Fold {
    active: bool,
    hinge: Option<[f32; 2]>,
    orientation: TestOrientation,
}

fn hinge(value: &str) -> Result<[f32; 2], String> {
    distances(value, "prefer hinge needs a nonnegative start and gap")
}

fn distances<const N: usize>(value: &str, why: &str) -> Result<[f32; N], String> {
    let mut parts = value.split_whitespace();
    let mut edges = [0.; N];
    for edge in &mut edges {
        *edge = parts
            .next()
            .and_then(|n| n.parse::<f32>().ok())
            .filter(|n| n.is_finite() && *n >= 0.)
            .ok_or(why)?;
    }
    if parts.next().is_some() {
        return Err(why.into());
    }
    Ok(edges)
}

fn resize(
    client: &Client,
    viewport: Viewport,
    edges: Option<[f32; 4]>,
    fold: Fold,
) -> Result<(), String> {
    if fold.active
        && fold.hinge.is_some_and(|[start, gap]| {
            start <= 0. || start + gap >= viewport.width.max(viewport.height)
        })
    {
        return Err("prefer hinge must leave room for both panes".into());
    }
    match call(
        client,
        Op::TestViewport(viewport, edges, fold.active, fold.hinge, fold.orientation),
    )? {
        Answer::Verdict(Verdict::Accepted) => Ok(()),
        _ => Err(format!(
            "the session refused the {} by {} viewport",
            viewport.width, viewport.height
        )),
    }
}

fn configure(client: &Client, step: &Step) -> Result<(), String> {
    let Step::Prefer { name, value, span } = step else {
        unreachable!()
    };
    let op = Op::TestPreference {
        name: name.clone(),
        value: value.clone(),
    };
    let line = span.line;
    match call(client, op)? {
        Answer::Verdict(Verdict::Accepted | Verdict::Idle) => Ok(()),
        Answer::Verdict(Verdict::AppRefused) => Err(format!(
            "line {line}: unsupported test preference `prefer {name} {value}`"
        )),
        other => Err(format!(
            "line {line}: `prefer {name} {value}` returned {other:?}"
        )),
    }
}

/// Only a complete Enter can stand for a field submission without a keyboard host.
fn is_enter(step: &Step) -> bool {
    matches!(step, Step::Key { key, phase: None, duration: None, .. } if key == "Enter")
}

pub(crate) fn photo<'a>(root: &Path, path: &'a str) -> Option<(&'a str, &'static str, u64)> {
    if path.contains([':', '\\', '\0']) || path.split('/').any(|s| matches!(s, "" | "." | "..")) {
        return None;
    }
    let file = root.join(path).canonicalize().ok()?;
    if !file.starts_with(root) {
        return None;
    }
    let meta = file.metadata().ok()?;
    let name = Path::new(path).file_name()?.to_str()?;
    let ext = Path::new(name).extension()?.to_str()?;
    let mime = match ext.to_ascii_lowercase().as_str() {
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        _ => return None,
    };
    (meta.is_file() && meta.len() > 0).then_some((name, mime, meta.len()))
}

/// The steps shared by the authored test runner and the verifier's replays.
pub fn run_step(client: &Client, step: &Step) -> Result<(), String> {
    drive(client, step, None)
}

fn drive(client: &Client, step: &Step, fixtures: Option<&Path>) -> Result<(), String> {
    let require = |target: &str, kind: &str| {
        find(client, target)?.ok_or_else(|| format!("the Contract test found no {kind} {target:?}"))
    };
    let event = match step {
        Step::Pick { target, paths, .. } => {
            let node = require(target, "file input")?;
            let root = fixtures.ok_or("pick needs a test file")?;
            let root = root.canonicalize().map_err(|err| err.to_string())?;
            let batch = step.span().line;
            let mut rows = Vec::new();
            for (i, path) in paths.iter().enumerate() {
                let (name, mime, size) = photo(&root, path).ok_or_else(|| {
                    format!("invalid fixture {path:?}, choose a nonempty JPEG or PNG under the test directory")
                })?;
                rows.push(format!(
                    "app:/tmp/picked/{batch}/{i}\0{name}\0{mime}\0{size}"
                ));
            }
            let wire = (!rows.is_empty()).then(|| rows.join("\0"));
            Event::Pick { node, wire }
        }
        Step::At { location, .. } => return open(client, location, false),
        Step::KeyboardHeight { points, .. } => Event::KeyboardHeight {
            points: points.map(|n| n as f32),
        },
        Step::Resize { width, height, .. } => {
            return resize(client, size(*width, *height), None, Fold::default())
        }
        Step::Prefer { .. } => {
            configure(client, step)?;
            return settle(client);
        }
        Step::Tap {
            form,
            target,
            modifiers,
            ..
        }
        | Step::TapRefusal {
            form,
            target,
            modifiers,
            ..
        } if tap_requirement(form, modifiers).is_none() => {
            if *form == TapForm::Contextmenu {
                let node = require(target, "context target")?;
                Event::ContextMenu { node }
            } else {
                let node = match find(client, target)? {
                    Some(node) => node,
                    None => named(client, target)?,
                };
                Event::Press { node }
            }
        }
        Step::Clipboard {
            target, edit, text, ..
        } if edit == "paste" => Event::Paste {
            node: require(target, "field")?,
            text: text.clone(),
        },
        Step::Key { target, .. } if is_enter(step) => Event::Enter {
            node: require(target, "field")?,
        },
        Step::Type {
            target,
            text,
            append,
            ..
        }
        | Step::TypeRefusal {
            target,
            text,
            append,
            ..
        } => {
            let node = require(target, "field")?;
            let text = if *append {
                let current = read_text(client, node, target)?;
                format!("{current}{text}")
            } else {
                text.clone()
            };
            Event::Text { node, text }
        }
        Step::Back { .. } => Event::Back,
        Step::Clock { arg, .. } if arg == "data" => return settle(client),
        Step::Clock { arg, .. } if arg == "settle" => return clock_settle(client),
        Step::Clock { arg, .. } if arg.starts_with("until ") => {
            return clock_until(client, arg);
        }
        Step::Clock { arg, .. } if arg == "held" || arg.starts_with("held ") => {
            return Err("the hostless test cannot wait for held requests with `clock held`".into());
        }
        Step::Clock { arg, .. } if !arg.starts_with('+') => {
            return Err(format!("the hostless test cannot seek to `clock {arg}`. Advance by an interval with `clock +N`."));
        }
        Step::Clock { arg, .. } => {
            let (ms, real) =
                interval(arg).ok_or("the test needs a finite nonnegative clock advance")?;
            if real {
                pass_real(client, ms)?;
            } else {
                advance(client, TestClock::Advance(ms))?;
            }
            return settle(client);
        }
        Step::BeforeData { .. } => return Ok(()),
        _ => return Err(format!("the hostless test cannot run {}", step.kind())),
    };
    let refused = || format!("the Contract test's {} was refused", step.kind());
    match (step, call(client, Op::Input(event))?) {
        (Step::TapRefusal { .. } | Step::TypeRefusal { .. }, verdict) => {
            let kind = if matches!(step, Step::TapRefusal { .. }) { "Tap" } else { "Type" };
            match verdict {
                Answer::Verdict(Verdict::CommitRefused | Verdict::Dropped) => settle(client),
                Answer::Verdict(Verdict::Accepted) => Err(format!(
                    "the Contract test expected {kind} to be refused, but it was accepted"
                )),
                other => Err(format!("the Contract test expected {kind} to be refused, got {other:?}")),
            }
        }
        (_, Answer::Verdict(Verdict::Accepted)) => settle(client),
        (Step::Key { target, .. }, Answer::Verdict(Verdict::Dropped)) => Err(format!(
            "Enter was refused for {target:?}. Use a visible, enabled input with a submit handler and no keydown handler."
        )),
        (Step::Pick { target, .. }, Answer::Verdict(Verdict::Dropped)) => Err(format!(
            "pick {target:?} needs a visible, enabled file input"
        )),
        (Step::Pick { target, paths, .. }, Answer::Verdict(Verdict::AppRefused)) if paths.len() > 1 =>
            Err(format!("picking several files on {target:?} requires multiple=true")),
        // Only a refused commit ties a recorded cause to this input.
        (_, Answer::Verdict(Verdict::CommitRefused)) => match recorded(client, Range::Last)?.as_slice() {
            [Recorded { commit: Commit::Refused { cause }, .. }] => Err(format!("{} ({cause})", refused())),
            _ => Err(refused()),
        },
        _ => Err(refused()),
    }
}

fn advance(client: &Client, mut step: TestClock) -> Result<(), String> {
    loop {
        let Answer::TestClock(result) = call(client, Op::TestClock(step))? else {
            return Err("the session did not answer the clock advance".into());
        };
        let Some(next) = result? else { return Ok(()) };
        settle(client)?;
        step = next;
    }
}

fn clock_settle(client: &Client) -> Result<(), String> {
    let mut rounds = 0;
    loop {
        settle(client)?;
        let Answer::TestDeadline(next) = call(client, Op::TestDeadline)? else {
            return Err("the session did not return its next deadline".into());
        };
        let Some(next) = next?.filter(|d| d.at_ms <= d.now_ms + 1.) else {
            return Ok(());
        };
        if rounds == 16 {
            return Err(format!(
                "After {rounds} rounds of `clock settle`, work is still due within 1 ms. Use `clock +N` to advance explicitly."
            ));
        }
        let by_ms = (next.at_ms - next.now_ms).max(0.);
        advance(client, TestClock::Advance(by_ms))?;
        rounds += 1;
    }
}

/// The parser writes the scalar as JSON. It can itself contain ` == ` or ` within `.
fn clock_until(client: &Client, arg: &str) -> Result<(), String> {
    use crate::api::TestValue;

    let (path, rest) = arg
        .strip_prefix("until state ")
        .and_then(|s| s.split_once(" == "))
        .ok_or("`clock until` takes `state <path> == <literal> within <ms>`")?;
    let (literal, bound) = rest
        .rsplit_once(" within ")
        .ok_or("missing `within <ms>`")?;
    let within_ms = bound
        .parse::<u64>()
        .ok()
        .filter(|ms| (1..=3_600_000).contains(ms))
        .ok_or("`within` takes positive whole milliseconds up to an hour")?;
    let expected = match serde_json::from_str(literal) {
        Ok(serde_json::Value::Null) => TestValue::None,
        Ok(serde_json::Value::Bool(b)) => TestValue::Bool(b),
        Ok(serde_json::Value::String(s)) => TestValue::Text(s),
        Ok(serde_json::Value::Number(n)) => {
            TestValue::Number(n.as_f64().ok_or("expected a finite number")?)
        }
        _ => return Err("`clock until state` needs a scalar literal".into()),
    };

    // The session checks on admission, on committed turns and at the wall-clock bound.
    // Posting a clock event here would fire app timers while the test waits.
    let until = Until::TestState {
        path: path.into(),
        expected,
    };
    wait(client, until, within_ms).map_err(|why| format!("clock {arg}: {why}"))
}

/// The interval of a `clock +N` or `clock +N real` argument, spelled as the parser writes
/// it, and whether real time passes with it.
fn interval(arg: &str) -> Option<(f64, bool)> {
    let number = arg.strip_prefix('+')?;
    let (number, real) = (number.strip_suffix(" real")).map_or((number, false), |n| (n, true));
    let ms = number.parse::<f64>().ok()?;
    // The leading `+` is the only sign: `parse` alone would take a second.
    (!number.starts_with(['+', '-']) && ms.is_finite() && ms >= 0.).then_some((ms, real))
}

/// How far the clock moves at a time while real time passes with it.
const REAL_SLICE_MS: f64 = 50.;

/// `clock +N real`: `ms` of real time pass with the clock moving beside it, so a timer fires
/// about when a wall clock would fire it and work on real time, such as an app module's
/// reply, lands during the rest of the wait. The clock moves by the same slices on every
/// machine, which sum to `ms`, so the journal replays as `clock +N` steps; only the wait
/// before each slice depends on the machine.
fn pass_real(client: &Client, ms: f64) -> Result<(), String> {
    let longest = crate::api::LONGEST_WAIT_MS;
    if ms > longest as f64 {
        return Err(format!(
            "the test's real wait of {ms} ms is over {longest} ms"
        ));
    }
    let started = std::time::Instant::now();
    let mut passed = 0.;
    loop {
        let slice = REAL_SLICE_MS.min(ms - passed);
        let due = (passed + slice) / 1000. - started.elapsed().as_secs_f64();
        // A slice already due has no wait, and a negative interval is no duration.
        if let Ok(wait) = std::time::Duration::try_from_secs_f64(due) {
            std::thread::sleep(wait);
        }
        advance(client, TestClock::RealSlice(slice))?;
        passed += slice;
        if passed >= ms {
            return Ok(());
        }
    }
}

pub fn settle(client: &Client) -> Result<(), String> {
    wait(client, Until::TestData, 30_000)
}

fn wait(client: &Client, until: Until, within_ms: u64) -> Result<(), String> {
    let wait = Op::Wait {
        until,
        within_ms,
        host: None,
    };
    match call(client, wait)? {
        Answer::Held(_) => Ok(()),
        _ => Err("the session did not answer the wait".into()),
    }
}

#[cfg(test)]
#[path = "test_driver_tests.rs"]
mod tests;
