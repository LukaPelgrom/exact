//! Select the app's carrier when a session needs a new engine.
use super::*;
use contract::PortCompiled;
use exact_core_engine::Compiled;
use origin::PreparedCollection;
use std::borrow::Cow;
use std::cell::Cell;

/// The session for the app directory `app`, keeping its state under `dir`, as
/// `exact-session` starts it, or the one already there. Its engine issues app calls only
/// when the app's plan has an app source, and only then is `carrying` asked for the carrier
/// that answers them (LLP 1172.005 E20), before the session answers: building it is long.
pub fn start_app(
    dir: &Path,
    app: &Path,
    hosts: Hosts,
    carrying: Carrying,
) -> Result<Started, String> {
    start_app_verifying(dir, app, hosts, carrying, None)
}

/// [`start_app`] with a data directory, absolute, for an app whose plan has an origin
/// collection: the partition's writer keeps its rows there while the session runs. With
/// none, they are kept in `<app>/.exact/data`, as [`start_app`] keeps them; an app with no
/// origin collection reads neither and creates nothing there.
pub fn start_app_with_data(
    dir: &Path,
    app: &Path,
    hosts: Hosts,
    carrying: Carrying,
    data: Option<PathBuf>,
) -> Result<Started, String> {
    let options = (hosts, None, None, data, CompileMode::Development);
    start_chosen(dir, app, options, carrying, app_calls)
}

/// [`start_app`], serving `verify` with `verifier`.
pub fn start_app_verifying(
    dir: &Path,
    app: &Path,
    hosts: Hosts,
    carrying: impl Into<AppCarriers>,
    verifier: Option<Verifier>,
) -> Result<Started, String> {
    begin_prepared(Some(app), dir, hosts, move |app| {
        let app = app.expect("app session");
        let mut carriers = carrying.into();
        carriers.select(app)?;
        let plan = prepare(app, None, CompileMode::Development, &carriers, None)?;
        Ok(move |mut begun: Begun, ready| {
            begun.verifier = verifier;
            let local = development(&begun, carriers, plan);
            begun.started(ready, local);
        })
    })
}

/// Web and verification supply their own engines. Start the portable preview
/// only when an operation needs it, using the sources at that point.
pub fn start_deferred(
    dir: &Path,
    app: &Path,
    hosts: Hosts,
    builder: cli::AppBuilder,
    verifier: Verifier,
) -> Result<Started, String> {
    begin(Some(app), dir, hosts, move |mut begun, ready| {
        if let Err(why) = begun.prepare_dir() {
            return drop(ready.send(Err(why)));
        }
        begun.verifier = Some(verifier);
        let _ = ready.send(Ok(()));
        serve(begun, None, Some(&move |s| demand(s, builder)));
    })
}

fn demand(begun: &Begun, builder: cli::AppBuilder) -> Result<Live, String> {
    let carriers = AppCarriers::with_builder(built_carrier(), builder);
    let app = begun.app.as_deref().expect("app session");
    let plan = prepare(app, None, begun.compile_mode, &carriers, None)?;
    development(begun, carriers, plan)
}

fn development(begun: &Begun, carriers: AppCarriers, plan: AppPlan) -> Result<Live, String> {
    let build = SuiteBuild {
        bundle: carriers.build,
        ..Default::default()
    };
    process(begun, None, carriers, plan, build, app_calls)
}

pub(super) enum AppPlan {
    Ordinary(exact_plan::Plan, contract::SourceMap),
    Collection(PreparedCollection),
}

type Mapped = (exact_plan::Plan, contract::SourceMap);

/// Only a missing collection port selects the collection compiler.
fn ordinary(app: &Path, mode: CompileMode) -> Result<Option<Mapped>, contract::CompileError> {
    let entry = crate::test_driver::entry(app);
    let compiled = match mode {
        CompileMode::Development => contract::compile_path_mapped(&entry),
        CompileMode::Authored => contract::compile_path_for_authored_test(&entry),
        CompileMode::Verification => contract::compile_path_for_verification(&entry),
    };
    match compiled {
        Err(error) if error.id == "lower-collection-port" => Ok(None),
        other => other.map(Some),
    }
}

pub(super) fn suite_source(
    app: &Path,
    mode: CompileMode,
) -> Result<PortCompiled, contract::CompileError> {
    match ordinary(app, mode)? {
        Some((plan, map)) => Ok(PortCompiled::Ordinary(plan, map)),
        None => contract::compile_path_collection_mapped(&test_driver::entry(app))
            .map(PortCompiled::Collection),
    }
}

fn prepare(
    app: &Path,
    data: Option<PathBuf>,
    mode: CompileMode,
    carriers: &AppCarriers,
    suite: Option<&SuitePlan>,
) -> Result<AppPlan, String> {
    let collection = |compiled| {
        let prepare = carriers
            .prepare_collection
            .ok_or(carried::COLLECTION_LINK)?;
        prepare(app, data, mode, compiled).map(AppPlan::Collection)
    };
    let compiled = match suite.map(|s| &s.source) {
        Some(Source::Shared(plan, map)) => Some((plan.as_ref().clone(), map.clone())),
        Some(Source::Single(plan)) => Some(plan.take().ok_or("the test plan was already used")?),
        Some(Source::Collection(app)) => return collection(Some(Arc::clone(app))),
        None => ordinary(app, mode).map_err(|error| error.to_string())?,
    };
    match compiled {
        Some((plan, map)) => Ok(AppPlan::Ordinary(plan, map)),
        None => collection(None),
    }
}

pub(super) fn app_calls(plain: &CoreEngine, _: &Path) -> bool {
    !plain.own_app_sources().is_empty()
}

/// [`start_app`], building the calling engine where [`calls`] says.
pub(super) fn start_chosen(
    dir: &Path,
    app: &Path,
    (hosts, suite, case, data, mode): Chosen<'_>,
    carrying: Carrying,
    calls: fn(&CoreEngine, &Path) -> bool,
) -> Result<Started, String> {
    begin_prepared(Some(app), dir, hosts, move |app| {
        let carriers = carrying.into();
        let plan = prepare(app.expect("app session"), data, mode, &carriers, suite)?;
        let case = case
            .map(|(case, lines)| case.prepare(&plan, lines))
            .transpose()?;
        let build = suite.map(|s| s.build.clone()).unwrap_or_default();
        Ok(move |mut begun: Begun, ready| {
            begun.test_faults = case.as_ref().map(|test| test.faults.clone());
            begun.compile_mode = mode;
            let clock = case
                .as_ref()
                .and_then(|test| test.clock.clone())
                .filter(|_| matches!(plan, AppPlan::Collection(_)));
            let run = || {
                let live = process(&begun, case, carriers, plan, build, calls);
                begun.started(ready, live);
            };
            if let Some((time, time_zone)) = clock {
                use exact_origin_state::time::{launching_with, Launch, Place};
                let launch = Launch {
                    time: Some(time),
                    place: Some(Place {
                        time_zone,
                        ..Place::default()
                    }),
                    ..Launch::NONE
                };
                launching_with(launch, run)
            } else {
                run()
            }
        })
    })
}

fn process(
    begun: &Begun,
    case: Option<test_driver::Case>,
    carriers: AppCarriers,
    plan: AppPlan,
    build: SuiteBuild,
    calls: fn(&CoreEngine, &Path) -> bool,
) -> Result<Live, String> {
    let app = begun.app.clone().expect("app session");
    let mode = begun.compile_mode;
    let (plan, map) = match plan {
        AppPlan::Ordinary(plan, map) => (plan, map),
        AppPlan::Collection(mut prepared) => {
            prepared.offline_images = build.offline_images;
            let start = carriers.origin.ok_or(carried::COLLECTION_LINK)?;
            return start(begun, &app, prepared, carriers);
        }
    };
    map.admit_hostless_calls()?;
    let compiled = Compiled::mapped(plan, &map, app.clone())?;
    let session = identity(&app);
    let mut engine = match build.host {
        Some(build) => build(&compiled.plan().encode(), session),
        None => mode.start(&compiled, session),
    }?;
    if build.offline_images {
        engine.test_offline_images();
    }
    if let Some((time, zone)) = case.as_ref().and_then(|test| test.clock.as_ref()) {
        engine.update_host_facts(|facts| {
            facts.epoch_at_zero = time.epoch_at_zero;
            facts.utc_offset = time.utc_offset;
            facts.time_zone.clone_from(zone);
        });
    }
    if let Some(store) = case.and_then(|test| test.settings) {
        engine.set_root_settings(store);
    }
    begun.prepare_dir()?;
    let carried = if !calls(&engine, &app) {
        None
    } else if let Some(module) = carriers.module {
        let carrier = module(&app, compiled.plan())?;
        carried::arm_session(&carrier, begun.tell.clone());
        Some(carrier)
    } else {
        let tell = begun.tell.clone();
        let worker = build.worker(&app, compiled.plan(), &map, begun.test_faults.as_ref())?;
        Some(match worker {
            Some(worker) => carried::inline_carrier(worker, tell),
            None => carry((carriers.process)(&app), tell),
        })
    };
    Ok(begun.live(engine, Box::new(move || mode.engine(&app)), carried))
}

pub type HostEngine = fn(&[u8], u64) -> Result<CoreEngine, String>;

/// Tests share their compilation. Each launch validates and opens its own store.
pub struct SuitePlan<'a> {
    source: Source<'a>,
    pub(super) build: SuiteBuild,
}

enum Source<'a> {
    Single(Cell<Option<Mapped>>),
    Shared(Cow<'a, exact_plan::Plan>, contract::SourceMap),
    Collection(Arc<contract::CompiledCollection>),
}

impl<'a> SuitePlan<'a> {
    pub fn with_offline_images(mut self, offline: bool) -> Self {
        self.build.offline_images = offline;
        self
    }

    /// Bind authored sessions and the walk to the same compilation.
    pub fn verification(
        plan: &'a exact_plan::Plan,
        map: contract::SourceMap,
        build: Option<crate::cli::AppBuilder>,
        host: Option<HostEngine>,
    ) -> Self {
        Self {
            source: Source::Shared(Cow::Borrowed(plan), map),
            build: SuiteBuild {
                host,
                offline_images: false,
                bundle: build,
                cache: Some(Default::default()),
            },
        }
    }

    pub fn module_worker(&self, app: &Path) -> Result<Option<carried::ModuleWorker>, String> {
        let Source::Shared(plan, map) = &self.source else {
            return Err("missing suite plan".into());
        };
        map.admit_hostless_calls()?;
        self.build.worker(app, plan, map, None)
    }

    pub(super) fn new(
        compiled: PortCompiled,
        shared: bool,
        build: Option<crate::cli::AppBuilder>,
    ) -> Self {
        Self {
            source: match compiled {
                PortCompiled::Ordinary(plan, map) if shared => {
                    Source::Shared(Cow::Owned(plan), map)
                }
                PortCompiled::Ordinary(plan, map) => Source::Single(Cell::new(Some((plan, map)))),
                PortCompiled::Collection(app) => Source::Collection(Arc::new(app)),
            },
            build: SuiteBuild {
                bundle: build,
                cache: shared.then(Default::default),
                ..Default::default()
            },
        }
    }
}

#[derive(Clone, Default)]
pub(super) struct SuiteBuild {
    host: Option<HostEngine>,
    offline_images: bool,
    pub bundle: Option<crate::cli::AppBuilder>,
    pub cache: Option<Arc<std::sync::OnceLock<Result<carried::Module, String>>>>,
}

type Chosen<'a> = (
    Hosts,
    Option<&'a SuitePlan<'a>>,
    Option<(test_driver::Case, &'a [contract_syntax::Step])>,
    Option<PathBuf>,
    CompileMode,
);
