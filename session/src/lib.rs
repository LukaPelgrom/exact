//! The resident session (LLP 1172.025 A2, A7): at most one engine per app and worktree, the journal
//! of the external events it was given, and the work it released that is not yet answered.
//! Clients attach over a socket, act and detach; nothing is rebuilt between them.
//!
//! Everything mutable a session creates lives under its directory, except its socket, and
//! nothing is process-wide: two sessions run in one process.
#![forbid(unsafe_code)]

/// Reclaim excess heap capacity from truncated vectors at or below a quarter full.
macro_rules! shrink {
    ($($v:expr),+ $(,)?) => {
        $({
            let v = &mut $v;
            if v.capacity() > 32 && v.len() * 4 <= v.capacity() {
                v.shrink_to(v.len().max(16));
            }
        })+
    };
}

/// A closure that takes one kind of answer out of a reply and hands back any other.
macro_rules! pick {
    ($kind:path, $v:ident => $e:expr) => {{
        // Keep a mismatched protocol answer intact for its diagnostic.
        #[allow(clippy::result_large_err)]
        let pick = |a| match a {
            $kind($v) => Ok($e),
            other => Err(other),
        };
        pick
    }};
}

mod abandoned;
#[doc(hidden)]
pub mod authored;
mod provenance;
pub use provenance::{DevelopmentLocations, Provenance};
mod board;
#[cfg(test)]
mod calls_tests;
#[cfg(test)]
mod captured_calls_tests;
mod carried;
pub mod cli;
pub mod client;
#[cfg(test)]
mod close_tests;
mod condition;
mod directories;
pub mod edit;
mod handles;
mod hosts;
mod observed;
mod origin;
#[cfg(test)]
mod origin_tests;
mod paint_requests;
pub mod request_json;
mod startup;
mod state;
pub mod test_driver;
mod test_faults;
mod test_value;

pub use carried::{
    built as built_carrier, AppCarriers, CarrierChannel, CarrierStarts, Carrying, Starts,
};
use directories::{canonical_destination, ignore_session_root, socket_at, under_session_root};
pub use directories::{default_dir, id, socket};
pub use hosts::Hosts;
pub use start_deferred as start_web;
use startup::{app_calls, start_chosen};
pub use startup::{start_app, start_app_verifying, start_app_with_data, start_deferred};
use test_driver::CompileMode;
/// The verifier receives only the app directory and request so the walk cannot
/// move the session's checkpoint (LLP 1172.025 A8).
pub type Verifier = Arc<dyn Fn(&Path, api::VerifyRequest) -> api::OpenVerdict + Send + Sync>;

/// A carrier bound to one app; `Hosts::carrier` uses the shared host launch type.
pub type Launch = Box<dyn Fn(&Path) -> Result<Box<dyn exact_session_host::Host>, String> + Send>;

pub use exact_session_api as api;

use api::{send, Code, Op, Refused, Reply, Request};
use exact_core_engine::{Compiled, CoreEngine};
use exact_engine_api::{Arrival, Call, Calls, Engine, Event, TestClock, Verdict, ViewportSample};
use exact_scene::{Side, Tables, TextColour};
use exact_style::StyleRead;
use std::collections::BTreeMap;
use std::io::{self, BufRead, BufReader};
use std::os::unix::fs::MetadataExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError as Woke};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime};

/// A copy of the app directory `from` at `to`, without any session's state under `.exact`,
/// for a host whose edits must change its own copy and not the session's files.
pub fn copy_app(from: &Path, to: &Path) -> io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let path = entry?.path();
        let to = to.join(path.file_name().unwrap_or_default());
        match path.is_dir() {
            true if path.ends_with(".exact") => {}
            true => copy_app(&path, &to)?,
            false => drop(std::fs::copy(&path, &to)?),
        }
    }
    Ok(())
}

/// An engine's resolved scene, walked without presenting it, so that reading it moves no
/// revision and no checkpoint. The session reads a style on its own engine from it, as a
/// host reads one from the scene it presents (LLP 1172.025 A2a).
pub trait Resolved {
    /// Ordinary and collection-backed sessions read the same committed engine state.
    fn read_engine(&self) -> &CoreEngine;
    fn state(&self, paths: &[String]) -> Result<Vec<String>, String> {
        self.read_engine().state(paths)
    }
    fn state_schema(&self) -> Result<String, String> {
        self.read_engine().state_schema()
    }
    fn test_value(&self, path: &str) -> Result<api::TestValue, String> {
        test_value::read(self.read_engine(), path)
    }
    fn test_matches(&self, path: &str, comparison: &api::TestComparison) -> Result<(), String> {
        test_value::compare(self.read_engine(), path, comparison)
    }
    fn test_failure(&self, work: &state::Seen) -> Result<Option<api::TestFailure>, String> {
        Ok(test_value::failure(self.read_engine(), work))
    }
    fn screen(&self) -> Result<Vec<String>, String> {
        self.read_engine().screen()
    }
    fn test_focus(&self) -> Result<Option<u32>, String> {
        Ok(self.read_engine().authored_focus())
    }
    /// Read a mounted drag source without initiating a gesture.
    fn drag_offer(&self, node: u32) -> Result<Vec<exact_core_engine::Offered>, String> {
        self.read_engine().offered(node)
    }
    /// The controls with this accessible name that a person could press now.
    fn named(&self, name: &str) -> Result<Vec<u32>, String> {
        self.read_engine().named_controls(name)
    }
    /// The scene as a whole snapshot would carry it; none before the app has a root.
    fn resolved(&self) -> Result<Option<Tables>, String> {
        self.read_engine().walk()
    }
    /// How far each scrolled container's content has travelled across and down, by node.
    /// The scene holds no offset, and a hostless session has no platform to ask.
    fn scroll_offsets(&self) -> Vec<(u32, [f64; 2])> {
        self.read_engine().scroll_offsets()
    }
    fn style_trace(
        &mut self,
        node: u32,
        property: &str,
    ) -> Result<exact_style_api::StyleTrace, String>;
}

/// An engine's app calls (LLP 1172.005 E20), which the session asks its carrier.
pub trait Carries: Engine {
    /// Change one host fact for an authored test.
    fn test_preference(&mut self, name: &str, value: &str) -> Verdict;
    /// Drain the calls released since the last drain.
    fn take_calls(&mut self) -> Vec<Call<Self::Capability>>;
    /// Dispatch a development carrier's typing and report the accepting field's policy.
    fn dispatch_type(&mut self, test_id: &str, text: String) -> Result<Option<bool>, Verdict>;
    fn test_clock(&mut self, step: TestClock) -> Result<Option<TestClock>, String>;
    /// Commit an authored size, fold and safe area in one layout transaction.
    fn test_viewport(&mut self, sample: ViewportSample) -> Verdict;
    /// Execute an ordinary journaled event and restore its original recording.
    fn replay_event(
        &mut self,
        event: Event,
        arrival: Option<Arrival>,
        admitted_observation: bool,
    ) -> Verdict;
    /// Replay a captured wake already admitted by the journal's original engine.
    fn replay_clock_step(&mut self, firing: &exact_engine_api::ClockFiring) -> Verdict;
    /// Retire presentation effects from the journal before admitting live input.
    fn finish_journal_replay(&mut self) -> bool;
    /// Current scene document generation for non-dialog journal replay continuity.
    fn scene_generation(&self) -> Option<u32> {
        None
    }
    /// Restore a session's scene document generation on a fresh replay engine before opening.
    fn restore_scene_generation(&mut self, _generation: u32) {}
    /// Save an admitted reply before its body moves to the runner.
    fn deliver_recorded(
        &mut self,
        capability: &Self::Capability,
        reply: exact_engine_api::Reply,
        admitted: impl FnOnce(&exact_engine_api::Reply),
    ) -> Result<Verdict, Verdict>;
    /// Deliver what the partition's writer answered since the last wake; nothing for an
    /// engine with no origin collection.
    fn collected(&mut self) {}
    /// A verification fork has no session loop to pump its private writer.
    fn settle_collection(&mut self) -> Result<(), String> {
        Ok(())
    }
    /// Why this engine can be neither rebuilt nor have its app's sources edited, if it
    /// cannot: every such operation is answered with it before anything moves.
    fn fixed(&self) -> Option<&'static str> {
        None
    }
    /// Construct a fresh replay engine from `app` with explicit session overlays, preserving the
    /// engine's session id, when supported.
    fn from_session(
        &self,
        _session: &mut contract::CompileSession,
        _app: &Path,
    ) -> Option<Result<Self, String>>
    where
        Self: Sized,
    {
        None
    }
    /// Replay a `SetToken` design edit inside an explicit [`contract::CompileSession`].
    fn replay_design_token(
        &mut self,
        _session: &mut contract::CompileSession,
        _name: &str,
        _value: &str,
    ) -> Option<Result<Vec<String>, Verdict>> {
        None
    }
    /// End the engine's outside work before the session answers its close: what it left
    /// of the edits the app took; nothing, at once, for an engine with no origin
    /// collection.
    fn end(&mut self) -> api::Ended {
        api::Ended::default()
    }
}

impl Carries for CoreEngine {
    fn test_clock(&mut self, step: TestClock) -> Result<Option<TestClock>, String> {
        CoreEngine::test_clock(self, step)
    }

    fn test_preference(&mut self, name: &str, value: &str) -> Verdict {
        CoreEngine::test_preference(self, name, value)
    }

    fn test_viewport(&mut self, sample: ViewportSample) -> Verdict {
        self.resize_with_sample(sample)
    }

    fn dispatch_type(&mut self, test_id: &str, text: String) -> Result<Option<bool>, Verdict> {
        self.type_from_host(test_id, text)
    }

    fn replay_event(
        &mut self,
        event: Event,
        arrival: Option<Arrival>,
        admitted_observation: bool,
    ) -> Verdict {
        CoreEngine::replay_journal_event(self, event, arrival, admitted_observation)
    }

    fn replay_clock_step(&mut self, firing: &exact_engine_api::ClockFiring) -> Verdict {
        CoreEngine::replay_clock_step(self, firing)
    }

    fn finish_journal_replay(&mut self) -> bool {
        CoreEngine::finish_journal_replay(self)
    }

    fn from_session(
        &self,
        session: &mut contract::CompileSession,
        app: &Path,
    ) -> Option<Result<Self, String>> {
        let entry = crate::test_driver::entry(app);
        let id = self.session();
        Some(
            exact_core_engine::Compiled::with_session(session, &entry)
                .and_then(|compiled| exact_core_engine::CoreEngine::compiled(&compiled, id)),
        )
    }

    fn replay_design_token(
        &mut self,
        session: &mut contract::CompileSession,
        name: &str,
        value: &str,
    ) -> Option<Result<Vec<String>, Verdict>> {
        Some(CoreEngine::replay_design_token(self, session, name, value))
    }

    fn scene_generation(&self) -> Option<u32> {
        Some(CoreEngine::scene_generation(self))
    }

    fn restore_scene_generation(&mut self, generation: u32) {
        CoreEngine::restore_scene_generation(self, generation)
    }

    fn take_calls(&mut self) -> Vec<Call<Self::Capability>> {
        Calls::take_calls(self)
    }

    fn deliver_recorded(
        &mut self,
        capability: &Self::Capability,
        reply: exact_engine_api::Reply,
        admitted: impl FnOnce(&exact_engine_api::Reply),
    ) -> Result<Verdict, Verdict> {
        CoreEngine::deliver_recorded(self, capability, reply, admitted)
    }
}

impl Resolved for CoreEngine {
    fn style_trace(
        &mut self,
        node: u32,
        property: &str,
    ) -> Result<exact_style_api::StyleTrace, String> {
        StyleRead::style_trace(self, node, property)
    }
    fn read_engine(&self) -> &CoreEngine {
        self
    }
}

/// The value `property` resolves to on `node` in a scene's tables: `#rrggbbaa` for
/// `text_color`, in the light scheme; `<n>px` for `row_gap`, the space the scene leaves
/// between the node's first two children; none where the node sets or has none.
pub fn resolved(scene: &Tables, node: u32, property: &str) -> Result<Option<String>, String> {
    let item = |n: u32| scene.items.iter().find(|i| i.node.node == n);
    match property {
        "text_color" => {
            let row = TextColour::of(&scene.sides).get(&u64::from(node));
            Ok(row.map(|(c, _)| format!("#{:08x}", c.light)))
        }
        "row_gap" => {
            let children = item(node).map_or(&[][..], |i| &i.children[..]);
            let mut frames = children.iter().filter_map(|&c| item(c)).map(|i| i.node);
            Ok(match (frames.next(), frames.next()) {
                (Some(a), Some(b)) => Some(format!("{}px", b.y - (a.y + a.height))),
                _ => None,
            })
        }
        _ => Err(format!(
            "no property `{property}` is read; read `text_color` or `row_gap`"
        )),
    }
}

fn fnv1a(start: u64, bytes: &[u8]) -> u64 {
    bytes
        .iter()
        .fold(start, |h, b| (h ^ *b as u64).wrapping_mul(0x0100_0000_01b3))
}

/// FNV-1a, continued from `from` (zero starts it).
pub(crate) fn digest(from: u64, bytes: &[u8]) -> u64 {
    const BASIS: u64 = 0xcbf2_9ce4_8422_2325;
    fnv1a(if from == 0 { BASIS } else { from }, bytes)
}

/// FNV-1a over formatted text without allocating an intermediate `String`.
pub(crate) fn digest_fmt(from: u64, args: std::fmt::Arguments<'_>) -> u64 {
    struct Hasher(u64);
    impl std::fmt::Write for Hasher {
        fn write_str(&mut self, s: &str) -> std::fmt::Result {
            self.0 = fnv1a(self.0, s.as_bytes());
            Ok(())
        }
    }
    let mut hasher = Hasher(digest(from, b""));
    std::fmt::Write::write_fmt(&mut hasher, args).expect("writing to the digest cannot fail");
    hasher.0
}

pub enum Started {
    /// This call started the session; it runs until a client closes it.
    New(Handle),
    /// A session already answers at that directory.
    Attached,
}

pub struct Handle {
    threads: Vec<JoinHandle<()>>,
    inbox: mpsc::Sender<Msg>,
}

impl Handle {
    /// Block until the session has closed.
    pub fn join(self) {
        for thread in self.threads {
            thread.join().expect("a session thread panicked");
        }
    }

    /// Answer yes or no about the host journal's retained entries. Never return their contents.
    #[doc(hidden)]
    pub fn check_host_journal(&self, host: &str, index: usize, sample: &str) -> Result<(), String> {
        let (tell, answer) = mpsc::channel();
        self.inbox
            .send(Msg::CheckHostJournal(
                host.into(),
                index,
                sample.into(),
                tell,
            ))
            .map_err(|_| "the session ended before checking its host journal")?;
        answer
            .recv()
            .map_err(|_| "the session did not check its host journal")?
            .map_err(str::to_owned)
    }
}

/// Start or attach to a session with its own restore authority.
pub fn start<E, F>(dir: &Path, make: F) -> Result<Started, String>
where
    E: Carries + Resolved + Provenance + 'static,
    F: Fn() -> Result<E, String> + Send + 'static,
{
    start_with(dir, make, Hosts::default())
}

/// Start a private engine session for the interim host.
#[doc(hidden)]
pub use start as embed;

/// Start a session holding the hosts `hosts` launches. Under `<app>/.exact`, it acts for
/// `<app>` and keeps the design file its edits write so it can restore earlier checkpoints.
pub fn start_with<E, F>(dir: &Path, make: F, hosts: Hosts) -> Result<Started, String>
where
    E: Carries + Resolved + Provenance + 'static,
    F: Fn() -> Result<E, String> + Send + 'static,
{
    let app = dir
        .parent()
        .filter(|p| p.ends_with(".exact"))
        .and_then(Path::parent);
    start_for(app, dir, make, hosts)
}

/// Start with an explicit app, independently of where the session keeps its state.
pub fn start_for<E, F>(
    app: Option<&Path>,
    dir: &Path,
    make: F,
    hosts: Hosts,
) -> Result<Started, String>
where
    E: Carries + Resolved + Provenance + 'static,
    F: Fn() -> Result<E, String> + Send + 'static,
{
    begin(app, dir, hosts, move |begun, ready| {
        let live = begun
            .prepare_dir()
            .and_then(|()| make())
            .map(|engine| begun.live(engine, Box::new(make), None));
        begun.started(ready, live);
    })
}

/// What a session's thread starts with, before it has an engine.
struct Begun {
    app: Option<PathBuf>,
    verifier: Option<Verifier>,
    test_faults: Option<test_faults::Faults>,
    compile_mode: CompileMode,
    dir: PathBuf,
    hosts: Hosts,
    inbox: mpsc::Receiver<Msg>,
    tell: mpsc::Sender<Msg>,
    ending: Ending,
}

impl Begun {
    fn prepare_dir(&self) -> Result<(), String> {
        (|| {
            std::fs::create_dir_all(&self.dir)?;
            if let Some(app) = self
                .app
                .as_deref()
                .filter(|app| under_session_root(app, &self.dir))
            {
                ignore_session_root(&app.join(".exact"))?;
            }
            Ok::<_, io::Error>(())
        })()
        .map_err(|error| format!("{}: {error}", self.dir.display()))
    }

    fn live<E: Carries + Resolved + Provenance + 'static>(
        &self,
        engine: E,
        make: Box<dyn Fn() -> Result<E, String>>,
        carried: Option<carried::Hostless>,
    ) -> Live {
        let name = self.dir.file_name().unwrap_or_default().to_string_lossy();
        let mut state = state::State::new(engine, make, self.app.as_deref(), name.into_owned());
        if let Some(faults) = &self.test_faults {
            state.enable_test_work(&faults.lock());
        }
        state.board_config = Some((self.dir.join("board"), self.hosts.clone()));
        Box::new(Local {
            state,
            carried,
            key: 0,
        })
    }

    fn started(self, ready: Ready, local: Result<Live, String>) {
        let _ = ready.send(local.as_ref().map(|_| ()).map_err(Clone::clone));
        if let Ok(live) = local {
            serve(self, Some(live), None);
        }
    }
}

// Only engine work crosses this boundary. The first such request selects
// ordinary or collection storage without replacing the resident or its hosts.
type Live = Box<dyn SessionEngine>;
type Deferred = dyn Fn(&Begun) -> Result<Live, String>;

trait SessionEngine {
    fn turns(&self) -> u64;
    fn checkpoint(&self) -> String;
    fn fixed(&self) -> Option<&'static str>;
    fn handle(&mut self, op: Op) -> Result<api::Answer, Refused>;
    fn admit_wait(&mut self, until: &api::Until) -> Result<(), Refused>;
    fn release_data(&mut self, until: &api::Until, faults: &test_faults::Faults);
    fn holds(&mut self, until: &api::Until) -> Result<String, String>;
    fn wake(&mut self, msg: Msg);
    fn settle(&mut self, faults: Option<&test_faults::Faults>) -> bool;
    fn close_board(&mut self);
    fn end(&mut self) -> api::Ended;
}

struct Local<E: Engine> {
    state: state::State<E>,
    carried: Option<carried::Hostless>,
    key: u64,
}

impl<E: Carries + Resolved + Provenance> SessionEngine for Local<E> {
    fn turns(&self) -> u64 {
        self.state.turns()
    }
    fn checkpoint(&self) -> String {
        self.state.checkpoint()
    }
    fn fixed(&self) -> Option<&'static str> {
        self.state.engine.fixed()
    }
    fn handle(&mut self, op: Op) -> Result<api::Answer, Refused> {
        self.state.handle(op)
    }
    fn admit_wait(&mut self, until: &api::Until) -> Result<(), Refused> {
        match until {
            api::Until::TestState { path, .. } => self
                .state
                .observe_test_value(path)
                .map(drop)
                .map_err(|e| Refused::new(Code::Malformed, e)),
            api::Until::State { read, .. } => self
                .state
                .check_state_schema(read)
                .map_err(|e| Refused::new(Code::Busy, e)),
            _ => Ok(()),
        }
    }
    fn release_data(&mut self, until: &api::Until, faults: &test_faults::Faults) {
        self.state.release_data(until, faults);
    }
    fn holds(&mut self, until: &api::Until) -> Result<String, String> {
        self.state.holds(until)
    }
    fn wake(&mut self, msg: Msg) {
        if matches!(msg, Msg::Collected) {
            self.state.collected();
        } else if let Some(carried) = self.carried.as_mut() {
            carried.begin_pump(true);
            for ((epoch, ticket), reply) in carried.receive(Duration::ZERO) {
                self.state.called(epoch, ticket, reply);
            }
            carried.arm(false);
        }
    }
    fn settle(&mut self, faults: Option<&test_faults::Faults>) -> bool {
        ask(&mut self.state, &mut self.carried, &mut self.key, faults);
        if let Some(faults) = faults {
            if let Some(command) = self.state.engine.read_engine().unpresented_command() {
                faults
                    .lock()
                    .unpresented_command
                    .get_or_insert_with(|| command.to_owned());
            }
        }
        !self.state.waiting_for_calls()
    }
    fn close_board(&mut self) {
        drop(self.state.board.take());
        if let Some((dir, _)) = &self.state.board_config {
            let _ = std::fs::remove_dir(dir);
        }
    }
    fn end(&mut self) -> api::Ended {
        drop(self.carried.take());
        self.state.engine.end()
    }
}

type Ready = mpsc::Sender<Result<(), String>>;

/// Claim the socket under `dir` and run `body` on the session's thread; it says when the
/// session can answer. Attaches instead when a session already answers there.
fn begin(
    app: Option<&Path>,
    dir: &Path,
    hosts: Hosts,
    body: impl FnOnce(Begun, Ready) + Send + 'static,
) -> Result<Started, String> {
    begin_prepared(app, dir, hosts, |_| Ok(body))
}

/// [`begin`], with `prepare` checking the app before anything is created or claimed.
fn begin_prepared<F>(
    app: Option<&Path>,
    dir: &Path,
    hosts: Hosts,
    prepare: impl FnOnce(Option<&Path>) -> Result<F, String>,
) -> Result<Started, String>
where
    F: FnOnce(Begun, Ready) + Send + 'static,
{
    let at = |e| format!("{}: {e}", dir.display());
    let dir = canonical_destination(dir).map_err(at)?;
    match dir.metadata() {
        Ok(metadata) if !metadata.is_dir() => {
            return Err(at(io::Error::other("pass a directory for the session")))
        }
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(at(e)),
        _ => {}
    }
    let path = socket_at(&dir);
    if UnixStream::connect(&path).is_ok() {
        return Ok(Started::Attached);
    }
    let app = app
        .map(|path| {
            path.canonicalize().map_err(|e| {
                format!(
                    "Open app directory {}: {e}; pass an existing app directory",
                    path.display()
                )
            })
        })
        .transpose()?;
    let body = prepare(app.as_deref())?;
    let Some(listener) = claim(&path).map_err(|e| format!("{}: {e}", path.display()))? else {
        return Ok(Started::Attached);
    };
    let (calls, inbox) = mpsc::channel::<Msg>();
    let (ready, built) = mpsc::channel();
    let closed = Arc::new(AtomicBool::new(false));
    let paint = hosts
        .carries_in_place_style("web")
        .then(|| Arc::new(paint_requests::Ingress::new(app.as_deref())));
    let begun = Begun {
        app,
        verifier: None,
        test_faults: None,
        compile_mode: CompileMode::Development,
        dir,
        hosts,
        inbox,
        tell: calls.clone(),
        ending: Ending(closed.clone(), path.clone()),
    };
    let actor = std::thread::spawn(move || body(begun, ready));
    built
        .recv()
        .map_err(|_| "the engine panicked".to_string())??;
    let handle_inbox = calls.clone();
    let accept = std::thread::spawn(move || accept(listener, calls, closed, paint));
    Ok(Started::New(Handle {
        threads: vec![actor, accept],
        inbox: handle_inbox,
    }))
}

/// Bind under a name of this call's own, then link the socket's name to it. A link fails
/// when the name exists, so of two starts one serves and the other attaches. A name no
/// session answers is removed, if it is still the file that did not answer, and tried again.
fn claim(path: &Path) -> io::Result<Option<UnixListener>> {
    let nanos = (SystemTime::UNIX_EPOCH.elapsed()).map_or(0, |d| d.subsec_nanos());
    let own = path.with_extension(format!("{}.{nanos}", std::process::id()));
    let listener = UnixListener::bind(&own)?;
    let inode = || std::fs::symlink_metadata(path).map(|m| m.ino()).ok();
    let claimed = loop {
        match std::fs::hard_link(&own, path) {
            Ok(()) => break Ok(Some(listener)),
            Err(e) if e.kind() != io::ErrorKind::AlreadyExists => break Err(e),
            Err(_) if UnixStream::connect(path).is_ok() => break Ok(None),
            Err(_) => {
                let dead = inode();
                if UnixStream::connect(path).is_err() && dead.is_some() && inode() == dead {
                    let _ = std::fs::remove_file(path);
                }
            }
        }
    };
    let _ = std::fs::remove_file(&own);
    claimed
}

/// The actor's end, however it ends: the socket goes, so the next start begins a session
/// instead of attaching to a dead one, and the accept loop is woken to see it closed.
struct Ending(Arc<AtomicBool>, PathBuf);

impl Drop for Ending {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
        let _ = UnixStream::connect(&self.1);
        let _ = std::fs::remove_file(&self.1);
    }
}

enum Msg {
    Opened(String, Box<hosts::Running>, api::OpenVerdict, Instant),
    /// A verify's handle, and its receipt as the handle's verdict.
    Verified(String, api::OpenVerdict, Instant),
    Call(u64, Result<Op, Refused>, mpsc::Sender<Reply>),
    Edit(
        u64,
        String,
        paint_requests::Edit,
        mpsc::Sender<Reply>,
        Arc<paint_requests::Permit>,
    ),
    Close(Closing),
    Attach(usize, UnixStream),
    Detach(usize),
    /// What the carrier of this generation said.
    Carried,
    /// The partition's writer queued an answer.
    Collected,
    /// A hosted carrier's mailbox is ready. The tag identifies this attachment.
    Hosted(Arc<str>, Arc<()>),
    CheckHostJournal(
        String,
        usize,
        String,
        mpsc::Sender<Result<(), &'static str>>,
    ),
}

fn accept(
    listener: UnixListener,
    calls: mpsc::Sender<Msg>,
    closed: Arc<AtomicBool>,
    paint: Option<Arc<paint_requests::Ingress>>,
) {
    for (id, stream) in listener.incoming().enumerate() {
        if closed.load(Ordering::SeqCst) {
            return;
        }
        let Ok(stream) = stream else { continue };
        let calls = calls.clone();
        let paint = paint.clone();
        std::thread::spawn(move || {
            connection(id, stream, &calls, paint.as_deref());
            let _ = calls.send(Msg::Detach(id));
        });
    }
}

const CLOSED: &str = "the session has closed";

fn refused(seq: u64, code: Code, message: &str) -> Reply {
    let (checkpoint, result) = (String::new(), Err(Refused::new(code, message)));
    Reply {
        seq,
        checkpoint,
        result,
    }
}

/// One client: each request in turn, refused unread when out of sequence.
fn connection(
    id: usize,
    stream: UnixStream,
    calls: &mpsc::Sender<Msg>,
    paint: Option<&paint_requests::Ingress>,
) {
    let (Ok(mut out), Ok(closer)) = (stream.try_clone(), stream.try_clone()) else {
        return;
    };
    if calls.send(Msg::Attach(id, closer)).is_err() {
        let _ = send(&mut out, &refused(0, Code::Closed, CLOSED));
        return;
    }
    let (mut lines, mut next, mut line) = (BufReader::new(stream), 1, String::new());
    loop {
        line.clear();
        if !matches!(lines.read_line(&mut line), Ok(1..)) {
            return;
        }
        let (seq, op) = match serde_json::from_str::<Request>(&line) {
            Err(e) => (0, Err((Code::Malformed, format!("not a request: {e}")))),
            Ok(r) if r.seq != next => {
                let message = format!("request {} arrived where {next} was due", r.seq);
                (r.seq, Err((Code::OutOfOrder, message)))
            }
            Ok(Request { seq, op: Op::Close }) => {
                if let Some(paint) = paint {
                    paint.barrier();
                }
                return close_connection(seq, out, lines.into_inner(), calls);
            }
            Ok(r) => {
                next += 1;
                (r.seq, Ok(r.op))
            }
        };
        if line.capacity() > 64 * 1024 {
            line = String::new();
        }
        let op = op.map_err(|(code, message)| Refused { code, message });
        let (tell, told) = mpsc::channel();
        let call = Msg::Call(seq, op, tell);
        let sent = match paint {
            Some(p) => p.send(calls, call),
            None => calls.send(call),
        };
        let reply = sent
            .ok()
            .and_then(|()| told.recv().ok())
            .unwrap_or_else(|| refused(seq, Code::Closed, CLOSED));
        if send(&mut out, &reply).is_err() {
            return;
        }
    }
}

const CLOSE_WRITE_BOUND: Duration = Duration::from_millis(250);

struct Closing {
    seq: u64,
    tell: mpsc::Sender<Reply>,
    written: mpsc::Receiver<()>,
    stream: UnixStream,
}

impl Closing {
    fn answer(self, reply: Reply) {
        if self.tell.send(reply).is_err() {
            return;
        }
        // Keep the resident alive until its final reply is flushed. A peer that stops
        // reading can block the writer, so end that write when the wait expires.
        let wait = |bound| self.written.recv_timeout(bound);
        #[cfg(test)]
        let result = close_tests::wait_for_write(CLOSE_WRITE_BOUND, wait);
        #[cfg(not(test))]
        let result = wait(CLOSE_WRITE_BOUND);
        if result == Err(Woke::Timeout) {
            let _ = self.stream.shutdown(std::net::Shutdown::Write);
        }
    }
}

fn close_connection(seq: u64, mut out: UnixStream, stream: UnixStream, calls: &mpsc::Sender<Msg>) {
    let (tell, told) = mpsc::channel();
    let (done, written) = mpsc::channel();
    let close = Closing {
        seq,
        tell,
        written,
        stream,
    };
    let reply = calls
        .send(Msg::Close(close))
        .ok()
        .and_then(|()| told.recv().ok())
        .unwrap_or_else(|| refused(seq, Code::Closed, CLOSED));
    #[cfg(test)]
    if matches!(
        reply.result,
        Ok(api::Answer::Closed(_) | api::Answer::Unsaved { .. })
    ) {
        close_tests::before_write(&mut out);
    }
    if send(&mut out, &reply).is_ok() {
        #[cfg(test)]
        close_tests::flushed();
        let _ = done.send(());
    }
}

/// A wait not yet satisfied: woken by each turn, or each record to a host, and refused
/// when its bound passes.
struct Waiting {
    seq: u64,
    /// The host it reads; `None` for the engine.
    host: Option<String>,
    /// Next observation if no driver or carrier record arrives first.
    next: Instant,
    until: api::Until,
    by: Instant,
    tell: mpsc::Sender<Reply>,
}

/// How long a reply waits for the carrier to answer the calls its request released.
const HOLD: Duration = Duration::from_secs(30);

/// A reply on the engine held while the carrier answers calls, so that a client reads the
/// app with its calls settled; given when none is outstanding, or at its bound.
struct Held {
    seq: u64,
    result: Result<api::Answer, Refused>,
    by: Instant,
    tell: mpsc::Sender<Reply>,
}

fn engine_checkpoint(local: &Option<Live>) -> String {
    local
        .as_ref()
        .map_or_else(|| api::checkpoint(0, digest(0, b"")), |s| s.checkpoint())
}

fn is_web(name: &str) -> bool {
    name.split('#').next() == Some("web")
}

fn is_ios(name: &str) -> bool {
    name.split('#').next() == Some("ios")
}

fn work_checkpoint(local: &Option<Live>, hosts: &hosts::Running, host: &str) -> String {
    if is_web(host) || is_ios(host) {
        hosts.checkpoint(host)
    } else {
        engine_checkpoint(local)
    }
}

/// The session's one thread that touches the engine.
fn serve(begun: Begun, mut local: Option<Live>, demand: Option<&Deferred>) {
    let inbox = &begun.inbox;
    let mut hosts = hosts::Running::new(
        begun.hosts.clone(),
        &begun.dir,
        begun.app.as_deref(),
        Some(begun.tell.clone()),
    );
    let turns = |local: &Option<Live>| local.as_ref().map_or(0, |s| s.turns());
    let (mut waiting, mut streams, mut closing) = (Vec::<Waiting>::new(), BTreeMap::new(), None);
    let mut handles = handles::Handles::default();
    let mut held = Vec::<Held>::new();
    let reply = |checkpoint: String, seq, result| Reply {
        seq,
        checkpoint,
        result,
    };
    loop {
        let soonest = (waiting.iter().map(|w| w.next))
            .chain(held.iter().map(|h| h.by))
            .chain(handles.deadline())
            .min();
        let before = (turns(&local), hosts.sent);
        let mut response = None;
        let msg = match soonest {
            Some(by) => inbox.recv_timeout(by.saturating_duration_since(Instant::now())),
            None => inbox.recv().map_err(|_| Woke::Disconnected),
        };
        if let Ok(Msg::Call(seq, Ok(op), tell)) = &msg {
            if local.is_none()
                && handles::Handles::target(op).is_none()
                && !matches!(op, Op::StartVerify(_) | Op::Handles | Op::WaitHandle { .. })
            {
                match demand.expect("deferred engine")(&begun) {
                    Ok(engine) => local = Some(engine),
                    Err(why) => {
                        let error = Refused::new(
                            Code::Engine,
                            format!("the hostless engine refused the app: {why}"),
                        );
                        let _ = tell.send(reply(String::new(), *seq, Err(error)));
                        continue;
                    }
                }
            }
        }

        let checkpoint = |host: &str| work_checkpoint(&local, &hosts, host);
        let fixed = || {
            local
                .as_ref()
                .and_then(|s| s.fixed())
                .map(|why| Refused::new(Code::EditRefused, why))
        };
        match msg {
            Ok(Msg::Opened(handle, task, verdict, finished)) => {
                hosts.adopt(*task);
                handles.finish(&handle, verdict, finished)
            }
            Ok(Msg::Verified(handle, verdict, finished)) => {
                handles.finish(&handle, verdict, finished)
            }
            Ok(Msg::Call(seq, Ok(Op::StartVerify(request)), tell)) => {
                let result = handles
                    .verify(
                        begun.verifier.as_ref(),
                        begun.app.as_deref(),
                        hosts.dir(),
                        request,
                        hosts.owner(),
                    )
                    .map(api::Answer::Handle);
                let _ = tell.send(reply(engine_checkpoint(&local), seq, result));
            }
            Ok(Msg::Call(seq, Ok(op), tell)) if handles.blocked(&op).is_some() => {
                let err = Err(handles.blocked(&op).expect("blocked"));
                let host = handles::Handles::target(&op).expect("blocked host");
                let _ = tell.send(reply(checkpoint(host), seq, err));
            }
            Ok(Msg::Call(
                seq,
                Ok(op @ (Op::StartOpen { .. } | Op::StartLiveOpen { .. })),
                tell,
            )) => {
                let (host, url, live) = match op {
                    Op::StartOpen { host, url } => (host, url, false),
                    Op::StartLiveOpen { host, url } => (host, url, true),
                    _ => unreachable!(),
                };
                let checkpoint = checkpoint(&host);
                let owner = hosts.owner();
                let result = handles
                    .start(&mut hosts, host, url, live, owner)
                    .map(api::Answer::Handle);
                let _ = tell.send(reply(checkpoint, seq, result));
            }
            Ok(Msg::Call(seq, Ok(Op::Handles), tell)) => {
                let result = handles.list().map(api::Answer::Handles);
                let _ = tell.send(reply(engine_checkpoint(&local), seq, result));
            }
            Ok(Msg::Call(seq, Ok(Op::WaitHandle { handle, within_ms }), tell)) => {
                handles.wait(seq, handle, within_ms, tell, checkpoint)
            }
            Ok(Msg::Attach(id, stream)) => drop(streams.insert(id, stream)),
            Ok(wake @ (Msg::Carried | Msg::Collected)) => {
                if let Some(state) = local.as_mut() {
                    state.wake(wake);
                }
            }
            Ok(Msg::Hosted(name, key)) => hosts.hear(&name, &key),
            Ok(Msg::CheckHostJournal(name, index, sample, tell)) => {
                let _ = tell.send(hosts.check_host_journal(&name, index, &sample));
            }
            Ok(Msg::Detach(id)) => drop(streams.remove(&id)),
            Ok(Msg::Close(close)) => {
                closing = Some(close);
                break;
            }
            Ok(Msg::Call(
                seq,
                Ok(Op::Wait {
                    mut until,
                    within_ms,
                    host,
                }),
                tell,
            )) => {
                let bound = Duration::from_millis(within_ms);
                let by =
                    (within_ms <= api::LONGEST_WAIT_MS).then(|| Instant::now().checked_add(bound));
                let admitted = match host.as_deref() {
                    Some(name) => hosts.admit_wait(name, &mut until),
                    None => local.as_mut().expect("engine wait").admit_wait(&until),
                };
                let checkpoint = || {
                    host.as_deref()
                        .map_or_else(|| engine_checkpoint(&local), |h| hosts.checkpoint(h))
                };
                match (admitted, by.flatten()) {
                    (Err(why), _) => {
                        let _ = tell.send(reply(checkpoint(), seq, Err(why)));
                    }
                    (Ok(()), Some(by)) => {
                        if let Some(faults) = &begun.test_faults {
                            local
                                .as_mut()
                                .expect("test engine")
                                .release_data(&until, faults);
                        }
                        waiting.push(Waiting {
                            seq,
                            host,
                            next: Instant::now(),
                            until,
                            by,
                            tell,
                        });
                    }
                    (_, None) => {
                        let msg = format!(
                            "a bound of {within_ms} ms is over {} ms",
                            api::LONGEST_WAIT_MS
                        );
                        let _ = tell.send(reply(
                            checkpoint(),
                            seq,
                            Err(Refused::new(Code::Malformed, msg)),
                        ));
                    }
                }
            }
            Ok(Msg::Edit(seq, host, record, tell, permit)) => {
                let result = match fixed().or_else(|| handles.blocked_host(&host)) {
                    Some(why) => Err(why),
                    None => hosts.checked_edit(&host, record, &permit),
                };
                let _ = tell.send(reply(hosts.checkpoint(&host), seq, result));
            }
            Ok(Msg::Call(seq, op, tell)) => {
                let mut refused_host = None;
                let op = op.and_then(|op| {
                    if let Some(why) = fixed().filter(|_| origin::writes(&op)) {
                        refused_host = handles::Handles::target(&op)
                            .filter(|h| is_web(h))
                            .map(str::to_owned);
                        return Err(why);
                    }
                    Ok(op)
                });
                let (result, host) = match op {
                    Ok(Op::Why(subject)) if subject.ends_with("/publication") => (
                        Ok(api::Answer::Why(hosts.why_build(&subject).map(Box::new))),
                        subject
                            .strip_suffix("/publication")
                            .filter(|h| is_web(h))
                            .map(str::to_owned),
                    ),
                    Ok(Op::Selection {
                        host: Some(host),
                        query,
                    }) => (hosts.selection(&host, query), Some(host)),
                    Ok(Op::EditStyle {
                        host: Some(host),
                        test_id,
                        property,
                        value,
                        expect,
                    }) => (
                        hosts.edit_style(&host, test_id, property, value, expect.as_deref(), None),
                        Some(host),
                    ),
                    Ok(Op::EditHostToken {
                        host,
                        name,
                        value,
                        range,
                    }) => {
                        let rec = exact_session_host::Record::SetToken { name, value, range };
                        (hosts.edit_token(&host, rec, None), Some(host))
                    }
                    Ok(Op::UndoHost { host, expect }) => {
                        (hosts.undo(&host, expect.as_deref()), Some(host))
                    }
                    Ok(Op::Host { host, record }) => (hosts.record(&host, record), Some(host)),
                    Ok(Op::ReopenHost { host, checkpoint }) => {
                        (hosts.reopen(&host, &checkpoint), Some(host))
                    }
                    op => (
                        op.and_then(|op| local.as_mut().expect("engine operation").handle(op)),
                        refused_host,
                    ),
                };
                response = Some((seq, result, host, tell));
            }
            Err(Woke::Timeout) => {}
            Err(Woke::Disconnected) => break,
        }
        let quiet = local
            .as_mut()
            .is_none_or(|s| s.settle(begun.test_faults.as_ref()));
        if let Some((seq, result, host, tell)) = response {
            if host.is_none() && !quiet {
                held.push(Held {
                    seq,
                    result,
                    by: Instant::now() + HOLD,
                    tell,
                });
            } else {
                let checkpoint = (host.as_deref())
                    .map_or_else(|| engine_checkpoint(&local), |h| hosts.checkpoint(h));
                let _ = tell.send(reply(checkpoint, seq, result));
            }
        }
        let now = Instant::now();
        for h in held.extract_if(.., |h| quiet || h.by <= now) {
            let _ = h
                .tell
                .send(reply(engine_checkpoint(&local), h.seq, h.result));
        }
        handles.wake(|host| work_checkpoint(&local, &hosts, host));
        // Reading one wait can deliver a carrier reply after another wait was checked.
        let mut observed = before;
        loop {
            let current = (turns(&local), hosts.sent);
            let moved = current != observed;
            let now = Instant::now();
            waiting.retain_mut(|w| {
                if let Some(host) = w.host.as_deref() {
                    if let Some(busy) = handles.blocked_host(host) {
                        if w.by > now {
                            w.next = w.by;
                            return true;
                        }
                        let _ = w.tell.send(reply(hosts.checkpoint(host), w.seq, Err(busy)));
                        return false;
                    }
                }
                // A deferred reply can finish the last call without committing a turn.
                let data_ready = quiet && matches!(w.until, api::Until::TestData);
                if !moved && !data_ready && w.next > now {
                    return true;
                }
                // Native wakes have no socket notification. Poll only while a
                // client is waiting on a live host.
                w.next = if w.host.as_deref().is_some_and(|host| hosts.live(host)) {
                    w.by.min(now + Duration::from_millis(50))
                } else {
                    w.by
                };
                let held = match &w.host {
                    None => match local.as_mut().expect("engine wait").holds(&w.until) {
                        Ok(seen) => hosts::Hold::Met(seen),
                        Err(last) => hosts::Hold::Pending(last),
                    },
                    Some(host) => hosts.holds(host, &w.until),
                };
                let answer = match held {
                    hosts::Hold::Met(seen) => Ok(api::Answer::Held(seen)),
                    hosts::Hold::Refused(refused) => Err(refused),
                    hosts::Hold::Pending(last) if w.by <= now => {
                        let message = format!("not within the bound; last seen: {last}");
                        Err(Refused::new(Code::Missed, message))
                    }
                    hosts::Hold::Pending(_) => return true,
                };
                let checkpoint = (w.host.as_deref())
                    .map_or_else(|| engine_checkpoint(&local), |h| hosts.checkpoint(h));
                let _ = w.tell.send(reply(checkpoint, w.seq, answer));
                false
            });
            if hosts.sent == current.1 {
                break;
            }
            observed = current;
        }
    }
    handles.join();
    for msg in inbox.try_iter() {
        match msg {
            Msg::Opened(handle, task, verdict, finished) => {
                hosts.adopt(*task);
                handles.finish(&handle, verdict, finished);
            }
            Msg::Verified(handle, verdict, finished) => handles.finish(&handle, verdict, finished),
            _ => {}
        }
    }
    if let Some(state) = &mut local {
        state.close_board();
    }
    let ended = hosts.close();
    for w in waiting {
        let _ = w.tell.send(refused(w.seq, Code::Closed, CLOSED));
    }
    for h in held {
        let _ = h
            .tell
            .send(reply(engine_checkpoint(&local), h.seq, h.result));
    }
    // Each connection reads its end and stops; a reply already given is still written.
    for stream in streams.values() {
        let _ = stream.shutdown(std::net::Shutdown::Read);
    }
    // A request arriving from here on is refused at once, and a client waiting on a
    // handle is answered `Closed`, neither left to wait out the end.
    drop(begun.inbox);
    drop(handles);
    let result = match local.as_mut().map(|s| s.end()).unwrap_or_default() {
        left if left.unsaved > 0 || left.unstored_replies > 0 || left.store_close.is_some() => {
            api::Answer::Unsaved {
                hosts: ended,
                ended: left,
            }
        }
        _ => api::Answer::Closed(ended),
    };
    // The checkpoint after the end: the record's last turn, which the end's deliveries to
    // the engine do not extend.
    let checkpoint = local.map(|s| s.checkpoint()).unwrap_or_default();
    drop(begun.ending);
    if let Some(close) = closing {
        let _ = std::fs::remove_dir(&begun.dir);
        let reply = reply(checkpoint, close.seq, Ok(result));
        close.answer(reply);
    }
}

fn carry(starts: Result<Starts, String>, tell: mpsc::Sender<Msg>) -> carried::Hostless {
    let carrier = carried::Hostless::new(starts, CarrierStarts::default());
    carried::arm_session(&carrier, tell);
    carrier
}

/// Hand the calls the engine released to the carrier, and deliver what fails at once, until
/// nothing more is released.
fn ask<E: Carries + Resolved + Provenance>(
    state: &mut state::State<E>,
    carried: &mut Option<carried::Hostless>,
    key: &mut u64,
    faults: Option<&test_faults::Faults>,
) {
    use test_faults::Release;
    loop {
        let fetched = faults.is_some_and(|f| state.serve_fetches(f));
        let asked = state.take_asked();
        if asked.is_empty() && !fetched {
            return;
        }
        let replies: Vec<_> = asked
            .into_iter()
            .flat_map(|asked| {
                let capability = (asked.epoch, asked.ticket);
                if let Some(reply) = asked.saved {
                    return vec![(capability, reply)];
                }
                if let Some(faults) = faults {
                    if !state.test_live(asked.ticket) {
                        return vec![];
                    }
                    let mut table = faults.lock();
                    if table.deliver(Release::Call(&asked.source), |reply, fixture| {
                        state.test_delivery(asked.ticket, reply, fixture)
                    }) {
                        return vec![];
                    }
                    if table.hold_browser && asked.source == "openBrowser" && state.hold_browser(asked.ticket) {
                        return vec![];
                    }
                    table.carrier_asks += usize::from(carried.is_some());
                }
                let Some(carrier) = carried.as_mut() else {
                    let why = "no app carrier is configured; start the session with the app's data carrier";
                    return vec![(capability, carried::failed(&asked.source, why))];
                };
                *key += 1;
                carrier.ask(*key, capability, asked.source, asked.args)
            })
            .collect();
        for ((epoch, ticket), reply) in replies {
            state.called(epoch, ticket, reply);
        }
    }
}

/// Ask a session to close, by its directory: what its end left unsaved of the edits the app
/// took for its origin collection, nothing for a clean close.
pub fn close(dir: &Path) -> Result<api::Ended, Refused> {
    let client =
        client::Client::connect(dir).map_err(|e| Refused::new(Code::Closed, e.to_string()));
    client?.call(Op::Close).map(|answer| match answer {
        api::Answer::Unsaved { ended, .. } => ended,
        _ => api::Ended::default(),
    })
}

/// What a run on a session gives once [`close`] ended it: the run's own failure first, then
/// the close's refusal, then one failure if the end left an edit unsaved, which gives the
/// count and says each way as `exact close` says it. Beside a value, what the end said that
/// loses nothing the person did (a served reply not known stored, a store that refused its
/// close), each sentence as `exact close` says it, for the run's output: it fails nothing.
pub fn after_close<T>(
    run: Result<T, String>,
    closed: Result<api::Ended, String>,
) -> Result<(T, Vec<String>), String> {
    let value = run?;
    let left = closed?;
    let (warnings, ways): (Vec<_>, Vec<_>) = cli::not_saved(&left)
        .into_iter()
        .partition(|d| d.severity == exact_diag::Severity::Warning);
    if left.unsaved == 0 {
        let msgs = warnings
            .into_iter()
            .map(|d| match d.lost {
                Some(lost) => format!("{}: {lost}", d.message),
                None => d.message,
            })
            .collect();
        return Ok((value, msgs));
    }
    let ways: Vec<_> = ways.into_iter().map(|d| d.message).collect();
    let edits = if left.unsaved == 1 { "edit" } else { "edits" };
    Err(format!(
        "the session closed with {} {edits} unsaved: {}",
        left.unsaved,
        ways.join("; ")
    ))
}

/// The engine for an app directory, as the session kept under `dir` builds it, once and at
/// each reopen. Every capability it mints carries an identity drawn when the session starts
/// and kept across its reopens, so no other session, of this app or another, accepts its
/// completions (LLP 1172.025 A7).
pub fn core_engine_for(app: &Path, dir: &Path) -> impl Fn() -> Result<CoreEngine, String> + Send {
    core_engine_for_session(app, session_identity(dir), None)
}

/// Mint a non-zero session identity for a host capture directory, kept across candidate
/// rebuilds of that host so old capabilities remain distinguishable as stale generations.
pub fn session_identity(dir: &Path) -> u64 {
    let dir = digest(0, dir.as_os_str().as_encoded_bytes());
    let now = format_args!("{:?}", (std::process::id(), SystemTime::now()));
    (digest_fmt(dir, now) >> 1) | 1
}

/// An engine maker whose compile and checkpoint replay run on a private capture.
pub fn core_engine_for_capture(
    app: &Path,
    dir: &Path,
    host: &'static str,
) -> impl Fn() -> Result<CoreEngine, String> + Send {
    core_engine_for_session(app, session_identity(dir), Some(host))
}

/// [`core_engine_for_capture`] reusing an existing capture's session identity across candidate
/// launches.
pub fn core_engine_for_capture_session(
    app: &Path,
    session: u64,
    host: &'static str,
) -> impl Fn() -> Result<CoreEngine, String> + Send {
    core_engine_for_session(app, session, Some(host))
}

fn core_engine_for_session(
    app: &Path,
    session: u64,
    host: Option<&'static str>,
) -> impl Fn() -> Result<CoreEngine, String> + Send {
    let app = app.join("app.contract");
    move || {
        let compiled = Compiled::with_refusal(&app, |error| match host {
            Some(h) => {
                let root = app.parent().expect("an app directory");
                edit::compile_refusal(error, root, Some(h))
                    .message()
                    .to_owned()
            }
            None => error.to_string(),
        })?;
        CoreEngine::compiled(&compiled, session)
    }
}

/// The engine for an app directory, with an app-derived session identity and its own
/// reply generation.
pub fn core_engine(app: &Path) -> Result<CoreEngine, String> {
    CoreEngine::from_app(&app.join("app.contract"), identity(app))
}

/// [`core_engine`] for an app whose plan has an app source: the engine that issues its calls.
pub fn calling(app: &Path) -> Result<CoreEngine, String> {
    CoreEngine::from_app(&app.join("app.contract"), identity(app))
}

fn identity(app: &Path) -> u64 {
    (digest(0, app.as_os_str().as_encoded_bytes()) >> 1) | 1
}
