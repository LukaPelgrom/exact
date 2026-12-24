//! The Apple worker owns Core, the loader and each transport exchange (LLP 1250.001 D2/D3).
//! Only ticket identities cross to main. Main reads the published frame without waiting on Core.
use exact_apple_session::{
    core_engine, core_styled_engine, host_viewport, let_or_return, return_if, CoreEngine, Measure,
    PlatformMeasure, PlatformStyledMeasure, SessionLoader, StyledMeasure, BODY_CEILING,
};
use exact_engine_api::*;
use exact_engine_worker::{Mailbox, Notification, Sequence, Worker};
use exact_loader::{faults::Faults, Exchange, Loaded};
use exact_scene::{Revision, Target};
use std::collections::{BTreeMap, VecDeque};
use std::ffi::c_void;
use std::ptr;
use std::slice;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Condvar, Mutex,
};

fn trim_deque<T>(q: &mut VecDeque<T>) {
    if q.is_empty() && q.capacity() > 32 {
        q.shrink_to(8);
    }
}

fn pop_trimmed<T>(q: &mut VecDeque<T>) -> Option<T> {
    let item = q.pop_front();
    trim_deque(q);
    item
}

// A scripted burst in the Mac SessionView.swift posts half of this at a time.
const WORKER_QUEUE_CAPACITY: usize = 64;

/// `Send + 'static` capability token crossing between the worker thread and main transport host.
#[derive(Clone, Debug)]
struct WorkerCapability {
    ticket: Ticket,
    info: CapabilityInfo,
    #[cfg(exact_mac_calls)]
    app_call: Option<<CoreEngine as Engine>::Capability>,
    #[cfg(exact_mac_modules)]
    module: Option<modules::Answer>,
}

use exact_apple_session::WakeBox;

/// Metadata published atomically alongside each revision so main never blocks on the worker.
#[derive(Default)]
struct PublishedMeta {
    pending_shown: VecDeque<(Sequence, ShownIdentity)>,
    #[cfg(target_os = "macos")]
    idle_relief: boot::IdleRelief,
    #[cfg(exact_wakelock)]
    wakelock: Option<exact_apple_session::WakeRecord>,
    #[cfg(any(test, feature = "worker-haptics"))]
    haptics: Vec<u8>,
    #[cfg(exact_delivery_check)]
    delivery_check: bool,
    #[cfg(feature = "clipboard-writer")]
    clipboard: Vec<String>,
    #[cfg(not(exact_host_appkit))]
    quiet: BTreeMap<u32, (f64, f64)>,
    #[cfg(any(exact_host_appkit, test))]
    appkit: mac::Projection,
    #[cfg(not(exact_host_appkit))]
    shown_identity: Option<ShownIdentity>,
    armed_deadline: Option<ArmedDeadline>,
    kept_bytes: Option<Vec<u8>>,
    error: Option<String>,
    closed: bool,
    wake: Option<Arc<WakeBox>>,
    ready_cond: bool,
    publish_seq: u64,
}

/// Shared clock state between the main thread and worker thread.
/// Keeps the worker on one monotonic epoch before and after `exact_worker_live_clock`
/// so switching to `hostNow()` never produces an epoch jump.
struct SharedClock {
    now_fn: Option<unsafe extern "C" fn() -> f64>,
    boot: std::time::Instant,
    host_origin: Option<f64>,
    last_ms: f64,
}

impl Default for SharedClock {
    fn default() -> Self {
        Self {
            now_fn: None,
            boot: std::time::Instant::now(),
            host_origin: None,
            last_ms: 0.0,
        }
    }
}

impl SharedClock {
    fn set_host(&mut self, now: unsafe extern "C" fn() -> f64) -> Result<(), &'static str> {
        let host_now = exact_apple_session::validate_live_clock_sample(unsafe { now() })?;
        self.now_fn = Some(now);
        // Align host uptime samples back to the worker's boot epoch so deadlines,
        // wakes, and launch wall time share one monotonic origin even before open.
        if self.host_origin.is_none() {
            let local_now = (self.boot.elapsed().as_secs_f64() * 1000.0).max(self.last_ms);
            self.host_origin = Some(host_now - local_now);
        }
        Ok(())
    }

    fn sample(&mut self) -> f64 {
        let raw = if let Some(f) = self.now_fn {
            let host = unsafe { f() };
            match self.host_origin {
                Some(origin) => host - origin,
                None => host,
            }
        } else {
            self.boot.elapsed().as_secs_f64() * 1000.0
        };
        let value = if raw.is_finite() {
            raw.max(self.last_ms)
        } else {
            self.last_ms
        };
        self.last_ms = value;
        value
    }

    fn project_deadline(&self, deadline: exact_engine_api::Deadline, host_now: f64) -> (f64, f64) {
        crate::entries::project_deadline(deadline, host_now, self.host_origin.unwrap_or(0.0))
    }

    fn to_engine_ms(&self, host_ms: f64) -> f64 {
        match self.host_origin {
            Some(origin) => host_ms - origin,
            None => host_ms,
        }
    }
}

// Each queued clock marker consumes exactly one payload, even if a later
// deadline arrives before the worker reaches an earlier image measurement.
enum WorkerSignal {
    #[cfg(exact_button_metrics)]
    Buttons(exact_apple_session::button_metrics::Snapshot),
    #[cfg(exact_delivery_check)]
    Delivery(u8, u64, bool),
    Deadline(ArmedDeadline, f64),
    #[cfg(exact_wall_clock)]
    WallClock,
    #[cfg(all(exact_host_appkit, exact_native))]
    Shortcut(Target, ShownIdentity, u64),
    #[cfg(exact_canvas_images)]
    ImageSizes(Vec<exact_apple_session::ImageSize>),
    #[cfg(exact_mac_reader)]
    ReaderSize(mac::ReaderSize),
}

fn admit_signal<T>(
    pending: &mut VecDeque<T>,
    payload: T,
    post: impl FnOnce() -> Result<u64, Verdict>,
) -> Result<u64, Verdict> {
    pending.push_back(payload);
    let result = post();
    if result.is_err() {
        pending.pop_back();
    }
    result
}

/// Worker-owned `Engine` wrapper around `SessionLoader<CoreEngine>`.
struct WorkerCore {
    loaded: SessionLoader<CoreEngine>,
    meta: Arc<(Mutex<PublishedMeta>, Condvar)>,
    fixtures_rx: FixturesRx,
    clock: Arc<Mutex<SharedClock>>,
    pending_signals: Arc<Mutex<VecDeque<WorkerSignal>>>,
    pending_kept_seed: Arc<Mutex<Option<Vec<u8>>>>,
    #[cfg(all(exact_host_appkit, exact_native))]
    requests: mac::WindowRequests,
    #[cfg(any(exact_host_appkit, test))]
    recovery: mac::Recovery,
    #[cfg(any(exact_host_appkit, test))]
    last_frame: Option<Arc<mac::Frame>>,
    #[cfg(any(exact_host_appkit, test))]
    deadline_changed: bool,
    #[cfg(exact_mac_modules)]
    modules: modules::Publisher,
    live_scroll_nodes: Vec<u32>,
    #[cfg(not(exact_host_appkit))]
    quiet: BTreeMap<u32, (f64, f64)>,
    live_exchanges: BTreeMap<Ticket, Exchange>,
    delivery_pending: bool,
    #[cfg(target_os = "macos")]
    burst: bool,
}

impl WorkerCore {
    fn finish_resize(&mut self, verdict: Verdict) -> Verdict {
        #[cfg(all(exact_host_appkit, exact_native))]
        {
            self.requests.resized |= verdict == Verdict::Accepted;
        }
        self.loaded.settle(self.loaded.now());
        self.note_burst(matches!(verdict, Verdict::Accepted | Verdict::Queued));
        verdict
    }

    fn settle_and_forget(&mut self) {
        self.loaded.settle(self.loaded.now());
        self.loaded.forget_turns(self.loaded.next_turn_index());
    }

    fn deliver_reply(&mut self, capability: &WorkerCapability, reply: Reply) -> Verdict {
        #[cfg(exact_mac_modules)]
        if let Some(answer) = capability.module {
            return self.deliver_module(answer, reply);
        }
        #[cfg(exact_mac_calls)]
        if let Some(ticket) = &capability.app_call {
            return self.loaded.engine.deliver(ticket, reply);
        }
        let_or_return!(Some(exchange) = self.live_exchanges.remove(&capability.ticket) => Verdict::Dropped);
        self.loaded.deliver(&exchange, reply)
    }

    fn finish_deliveries(&mut self) {
        if std::mem::take(&mut self.delivery_pending) {
            self.settle_and_forget();
        }
    }

    fn note_burst(&mut self, _active: bool) {
        #[cfg(target_os = "macos")]
        {
            self.burst |= _active;
        }
    }

    fn new_input(&mut self) {
        #[cfg(any(exact_host_appkit, test))]
        self.recovery.resume();
    }

    fn refresh_meta(&mut self) {
        #[cfg(not(exact_host_appkit))]
        let shown = {
            // Query the engine before taking the lock shared with main.
            self.quiet
                .retain(|node, _| self.live_scroll_nodes.binary_search(node).is_ok());
            for &node in &self.live_scroll_nodes {
                if let Some(interval) = self.loaded.engine.scroll_quiet_interval(node) {
                    self.quiet.insert(node, interval);
                } else {
                    self.quiet.remove(&node);
                }
            }
            self.loaded.engine.shown_identity()
        };
        let armed = self.loaded.engine.armed_deadline();
        let kept = self.loaded.take_kept();
        let mut m = self.meta.0.lock().unwrap();
        #[cfg(target_os = "macos")]
        {
            let burst = std::mem::take(&mut self.burst);
            m.idle_relief.activity(&self.meta, burst);
        }
        // Earlier turns may still report a timer already in the worker queue.
        let armed = armed.filter(|a| {
            !self.pending_signals.lock().unwrap().iter().any(|signal| {
                matches!(signal, WorkerSignal::Deadline(b, _) if a.construction == b.construction && a.owner == b.owner)
            })
        });
        #[cfg(not(exact_host_appkit))]
        {
            m.shown_identity = Some(shown);
            std::mem::swap(&mut self.quiet, &mut m.quiet);
        }
        #[cfg(any(exact_host_appkit, test))]
        {
            // A receipt may release a timer without publishing another scene.
            // Advancing the clock alone leaves the existing host wake valid.
            let key =
                |a: ArmedDeadline| (a.construction, a.owner, a.time.at_ms, a.time.tolerance_ms);
            self.deadline_changed |= m.armed_deadline.map(key) != armed.map(key);
        }
        m.armed_deadline = armed;
        if let Some(bytes) = kept {
            m.kept_bytes = Some(bytes);
            // A kept answer can change without producing a scene revision.
            #[cfg(exact_host_appkit)]
            if let Some(wake) = m.wake.clone() {
                drop(m);
                wake.call();
            }
        }
    }

    fn advance_loader_clock(&mut self) {
        let now = self.clock.lock().unwrap().sample();
        if now.is_finite() && now >= 0.0 {
            self.loaded.set_now(now as u64);
        }
    }

    fn apply_pending_fixtures(&mut self) {
        if let Some(faults) = take_faults(&self.fixtures_rx) {
            self.loaded.faults = faults;
            self.loaded.settle(self.loaded.now());
        }
    }

    fn post_event(&mut self, event: Event) -> Verdict {
        self.new_input();
        self.apply_pending_fixtures();
        self.advance_loader_clock();
        match event {
            Event::Clock { by_ms: None } => match {
                let mut signals = self.pending_signals.lock().unwrap();
                pop_trimmed(&mut signals)
            } {
                #[cfg(all(exact_host_appkit, exact_native))]
                Some(WorkerSignal::Shortcut(target, shown, request)) => {
                    self.requests.shortcut = Some(request);
                    self.loaded.engine.post_shown(
                        shown,
                        target.revision,
                        target.generation,
                        Event::Press { node: target.node },
                    )
                }
                #[cfg(exact_button_metrics)]
                Some(WorkerSignal::Buttons(snapshot)) => snapshot.install(&mut self.loaded.engine),
                #[cfg(exact_wall_clock)]
                Some(WorkerSignal::WallClock) => match self.loaded.engine.refresh_wall_clock() {
                    Ok(()) => Verdict::Accepted,
                    Err(_) => Verdict::CommitRefused,
                },
                #[cfg(exact_delivery_check)]
                Some(WorkerSignal::Delivery(status, seq, staged)) => {
                    self.loaded.engine.delivery_checked(status, seq, staged)
                }
                Some(WorkerSignal::Deadline(arm, now_ms)) => {
                    self.loaded.engine.post_deadline(arm, now_ms)
                }
                #[cfg(exact_canvas_images)]
                Some(WorkerSignal::ImageSizes(sizes)) => self.loaded.engine.image_sizes(&sizes),
                #[cfg(exact_mac_reader)]
                Some(WorkerSignal::ReaderSize(size)) => size.apply(&mut self.loaded.engine),
                None => Verdict::Dropped,
            },
            Event::Shown {
                revision,
                generation,
                input,
            } => {
                let mut meta = self.meta.0.lock().unwrap();
                let Some((_sequence, identity)) = pop_trimmed(&mut meta.pending_shown) else {
                    return Verdict::WrongSession;
                };
                #[cfg(all(exact_host_appkit, exact_native))]
                {
                    use exact_scene::NativeEvent;
                    self.requests.probe_press = _sequence <= meta.appkit.probe_through
                        && matches!(
                            *input,
                            Event::Press { .. }
                                | Event::Native {
                                    kind: NativeEvent::Activate | NativeEvent::Navigate,
                                    ..
                                }
                        );
                }
                drop(meta);
                #[cfg(any(exact_mac_selection, exact_mac_replacements))]
                {
                    self.requests.input_through = Some(_sequence);
                }
                #[cfg(exact_mac_reader)]
                return_if!(!self.reader_event_current(&input) => Verdict::Dropped);
                return self
                    .loaded
                    .engine
                    .post_shown(identity, revision, generation, *input);
            }
            other => self.loaded.post(other),
        }
    }

    fn record_scroll_nodes_from(live: &mut Vec<u32>, rev: &Revision) -> bool {
        let mut changed = rev.header.whole != 0;
        let remove = |live: &mut Vec<u32>, id: u32| -> bool {
            if !live.is_empty() && id >= live[0] && id <= live[live.len() - 1] {
                if let Ok(pos) = live.binary_search(&id) {
                    live.remove(pos);
                    return true;
                }
            }
            false
        };
        if changed {
            live.clear();
        } else if !live.is_empty() {
            for rem in &rev.removals {
                if rem.table == exact_scene::Table::Node as u32 {
                    changed |= remove(live, rem.key as u32);
                }
            }
        }
        for n in &rev.nodes {
            if n.flags & exact_scene::flag::SCROLLS != 0 {
                if let Err(pos) = live.binary_search(&n.node) {
                    live.insert(pos, n.node);
                    changed = true;
                }
            } else {
                changed |= remove(live, n.node);
            }
        }
        if live.capacity() > 32 && live.len() * 4 <= live.capacity() {
            live.shrink_to(live.len().max(16));
        }
        changed
    }
}

impl Engine for WorkerCore {
    type Capability = WorkerCapability;

    fn info(c: &Self::Capability) -> CapabilityInfo {
        c.info.clone()
    }

    fn post(&mut self, event: Event) -> Verdict {
        #[cfg(exact_mac_modules)]
        let gesture = modules::gesture(&event);
        let v = self.post_event(event);
        #[cfg(exact_mac_modules)]
        self.modules.posted(gesture, v);
        v
    }

    fn post_worker(&mut self, event: Event, _arrival: Option<Arrival>) -> Result<Verdict, Event> {
        #[cfg(all(exact_host_appkit, exact_native))]
        return Ok(self.post_window_input(event));
        #[cfg(not(all(exact_host_appkit, exact_native)))]
        Ok(self.post(event))
    }

    fn run(&mut self) -> Verdict {
        self.apply_pending_fixtures();
        self.advance_loader_clock();
        let v = self.loaded.run();
        #[cfg(exact_mac_modules)]
        self.modules.committed(v);
        #[cfg(all(exact_host_appkit, exact_native))]
        self.finish_window_input(v);
        self.settle_and_forget();
        v
    }

    fn sync(&mut self, question: Question) -> Result<Answered, Verdict> {
        self.finish_deliveries();
        self.apply_pending_fixtures();
        self.loaded.sync(question)
    }

    fn deliver(&mut self, capability: &Self::Capability, reply: Reply) -> Verdict {
        self.delivery_pending = true;
        self.new_input();
        self.advance_loader_clock();
        let verdict = self.deliver_reply(capability, reply);
        self.note_burst(verdict != Verdict::Dropped);
        verdict
    }

    fn resize(&mut self, viewport: Viewport) -> Verdict {
        self.new_input();
        self.apply_pending_fixtures();
        self.advance_loader_clock();
        let verdict = self.loaded.resize(viewport);
        self.finish_resize(verdict)
    }

    fn acknowledge(&mut self, a: Acknowledgement) -> Verdict {
        #[cfg(all(exact_host_appkit, exact_native))]
        let v = self.acknowledge_window(a);
        #[cfg(not(all(exact_host_appkit, exact_native)))]
        let v = self.loaded.acknowledge(a);
        v
    }

    fn refuse(&mut self, a: Acknowledgement) -> Verdict {
        let v = self.loaded.refuse(a);
        #[cfg(any(exact_host_appkit, test))]
        self.recovery.refused(v);
        v
    }

    fn open(&mut self, url: &str) -> Result<String, Refusal> {
        self.new_input();
        self.apply_pending_fixtures();
        self.advance_loader_clock();
        let kept_seed = self.pending_kept_seed.lock().unwrap().take();
        let res = match kept_seed {
            Some(bytes) => self.loaded.open_kept(url, &bytes),
            None => self.loaded.open(url),
        };
        if res.is_ok() {
            self.settle_and_forget();
        }
        self.note_burst(res.is_ok());
        res
    }

    fn take_revision(&mut self) -> Result<Option<Revision>, String> {
        self.finish_deliveries();
        #[cfg(all(exact_host_appkit, exact_core_product))]
        self.loaded.engine.sync_auth_fence();
        #[cfg(any(exact_host_appkit, test))]
        return_if!(matches!(self.recovery, mac::Recovery::Waiting) => Ok(None));
        #[cfg(exact_host_appkit)]
        self.loaded
            .engine
            .prepare_list_viewports()
            .map_err(|v| format!("initial list measurement: {v:?}"))?;
        let rev = self.loaded.take_revision()?;
        if let Some(ref r) = rev {
            let _scrolls_changed = Self::record_scroll_nodes_from(&mut self.live_scroll_nodes, r);
            #[cfg(any(exact_host_appkit, test))]
            self.prepare_frame(r, _scrolls_changed);
        }
        #[cfg(all(exact_host_appkit, exact_native))]
        self.finish_window_projection(rev.is_some());
        self.note_burst(rev.is_some());
        Ok(rev)
    }

    fn take_work(&mut self) -> Vec<Work<Self::Capability>> {
        self.finish_deliveries();
        self.apply_pending_fixtures();
        self.advance_loader_clock();
        #[cfg(all(exact_mac_calls, not(exact_mac_modules)))]
        self.publish_calls();
        let pending = self.loaded.take_work();
        // Every handover takes work, including batches behind an unread frame.
        self.refresh_meta();
        let mut out = Vec::with_capacity(pending.len());
        for work in pending {
            let info = work.capability.info();
            let ticket = info.ticket;
            self.live_exchanges.insert(ticket, work.capability);
            out.push(Work {
                capability: WorkerCapability {
                    ticket,
                    info,
                    #[cfg(exact_mac_calls)]
                    app_call: None,
                    #[cfg(exact_mac_modules)]
                    module: None,
                },
                target: work.target,
                method: work.method,
                url: work.url,
                headers: work.headers,
                body: work.body,
                forced: work.forced,
                cacheable: work.cacheable,
            });
        }
        out
    }

    fn take_cancelled(&mut self) -> Vec<Ticket> {
        let cancelled = self.loaded.take_cancelled();
        #[cfg(all(exact_mac_calls, exact_app_http))]
        if !cancelled.is_empty() {
            let app = &mut self.meta.0.lock().unwrap().appkit;
            app.calls
                .retain(|c| !cancelled.contains(&c.capability.ticket()));
            app.retired.extend_from_slice(&cancelled);
        }
        for t in &cancelled {
            self.live_exchanges.remove(t);
        }
        cancelled
    }

    fn url(&self) -> String {
        self.loaded.url()
    }

    fn turns(&self, from: u64) -> Vec<Turn> {
        self.loaded.turns(from)
    }

    fn forget_turns(&mut self, before: u64) {
        self.loaded.forget_turns(before);
    }

    fn next_turn_index(&self) -> u64 {
        self.loaded.next_turn_index()
    }
}

/// Main-thread handle to an off-main `CoreEngine` session (`LLP 1250.001`).
#[derive(Default)]
pub struct WorkerSession {
    worker: Option<Worker<WorkerCore>>,
    meta: Arc<(Mutex<PublishedMeta>, Condvar)>,
    fixtures_rx: FixturesRx,
    clock: Arc<Mutex<SharedClock>>,
    pending_signals: Arc<Mutex<VecDeque<WorkerSignal>>>,
    pending_kept_seed: Arc<Mutex<Option<Vec<u8>>>>,
    drained: exact_engine_worker::Published<WorkerCapability>,
    output: String,
    error: String,
    work_queue: VecDeque<Work<WorkerCapability>>,
    cancelled_queue: VecDeque<Ticket>,
    pending_replies: VecDeque<(WorkerCapability, Reply)>,
    wait_next_take_ms: u64,
    last_scroll_offset: BTreeMap<u32, f64>,
    #[cfg(exact_host_appkit)]
    scroll_interactive: bool,
    viewport_height: f64,
}

impl WorkerSession {
    // Report even a full queue as an error. Retryable placement answers use post_window.
    fn post_required(
        &mut self,
        name: &str,
        send: impl FnOnce(&Worker<WorkerCore>) -> Result<u64, Verdict>,
    ) -> bool {
        let_or_return!(Some(worker) = &self.worker => false);
        if let Err(error) = send(worker) {
            self.error = format!("worker {name} {error:?}");
            return false;
        }
        true
    }

    fn queue_signal(&self, signal: WorkerSignal) -> Result<u64, Verdict> {
        let worker = self.worker.as_ref().ok_or(Verdict::Ended)?;
        let mut pending = self.pending_signals.lock().unwrap();
        admit_signal(&mut pending, signal, || {
            worker.post_reserving_slot(Event::Clock { by_ms: None })
        })
    }

    fn start(
        construct: impl FnOnce(Mailbox<WorkerCapability>) -> Result<CoreEngine, String> + Send + 'static,
        open_at_creation: bool,
        viewport_height: f64,
    ) -> Self {
        let mut session = Self::default();
        session.viewport_height = viewport_height;
        let meta_construct = session.meta.clone();
        let fixtures_construct = session.fixtures_rx.clone();
        let clock_construct = session.clock.clone();
        let clock_core = session.clock.clone();
        let signals_construct = session.pending_signals.clone();
        let kept_construct = session.pending_kept_seed.clone();
        let meta_wake = session.meta.clone();

        let started = Worker::start_with_host(
            WORKER_QUEUE_CAPACITY,
            move |mailbox| {
                // Run the dedicated engine thread at QOS_CLASS_USER_INTERACTIVE (0x21)
                // on Apple silicon so scroll layout executes on P-cores immediately.
                #[cfg(any(target_os = "ios", target_os = "macos"))]
                unsafe {
                    extern "C" {
                        fn pthread_set_qos_class_self_np(qos: u32, rel_prio: i32) -> i32;
                    }
                    let _ = pthread_set_qos_class_self_np(0x21, 0);
                }
                let engine = construct(mailbox);
                #[cfg(all(exact_host_appkit, exact_native))]
                let engine = engine.and_then(|e| mac::install_inputs(e, &meta_construct));
                let engine = match engine {
                    Ok(mut e) => {
                        let _ = e
                            .live_clock(Box::new(move || clock_construct.lock().unwrap().sample()));
                        e
                    }
                    Err(err) => {
                        let mut m = meta_construct.0.lock().unwrap();
                        m.error = Some(err);
                        m.ready_cond = true;
                        meta_construct.1.notify_all();
                        panic!("worker core construction failed");
                    }
                };
                let faults = take_faults(&fixtures_construct).unwrap_or_default();
                let mut loaded: SessionLoader<CoreEngine> =
                    Loaded::with_turn_count(engine, faults, BODY_CEILING, |e| {
                        e.next_turn_index() as usize
                    });
                if open_at_creation {
                    let _ = loaded.open("/");
                    loaded.settle(0);
                    loaded.forget_turns(loaded.next_turn_index());
                }
                let mut core = WorkerCore {
                    loaded,
                    meta: meta_construct.clone(),
                    fixtures_rx: fixtures_construct,
                    clock: clock_core,
                    pending_signals: signals_construct,
                    pending_kept_seed: kept_construct,
                    #[cfg(all(exact_host_appkit, exact_native))]
                    requests: mac::WindowRequests::default(),
                    #[cfg(any(exact_host_appkit, test))]
                    recovery: mac::Recovery::Ready,
                    #[cfg(any(exact_host_appkit, test))]
                    last_frame: None,
                    #[cfg(any(exact_host_appkit, test))]
                    deadline_changed: false,
                    #[cfg(exact_mac_modules)]
                    modules: modules::Publisher::default(),
                    live_scroll_nodes: Vec::new(),
                    #[cfg(not(exact_host_appkit))]
                    quiet: BTreeMap::new(),
                    live_exchanges: BTreeMap::new(),
                    delivery_pending: false,
                    #[cfg(target_os = "macos")]
                    burst: false,
                };
                core.note_burst(true);
                core.refresh_meta();
                {
                    let mut m = meta_construct.0.lock().unwrap();
                    m.ready_cond = true;
                    meta_construct.1.notify_all();
                }
                core
            },
            move || {
                let wake = {
                    let mut m = meta_wake.0.lock().unwrap();
                    m.publish_seq = m.publish_seq.wrapping_add(1);
                    meta_wake.1.notify_all();
                    if m.closed {
                        None
                    } else {
                        m.wake.clone()
                    }
                };
                if let Some(w) = wake {
                    w.call();
                }
            },
            #[cfg(exact_host_appkit)]
            Some(mac::apply_window),
            #[cfg(not(exact_host_appkit))]
            None,
            WorkerCore::publish_host_commands,
        );

        match started {
            Ok(worker) => session.worker = Some(worker),
            Err(e) => session.error = format!("start Apple worker thread: {e}"),
        }
        session
    }

    /// Wait up to `timeout_ms` for the worker to publish a revision (bounded non-deadlocking
    /// synchronous fast-path for discontinuous teleports/jumps so landing completes in < 12 ms).
    fn take_waiting_ms(&mut self, timeout_ms: u64) -> Option<Revision> {
        if let Some(rev) = self.drain_mailbox() {
            return Some(rev);
        }
        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(timeout_ms);
        let mut seen_seq = self.meta.0.lock().unwrap().publish_seq;
        loop {
            if let Some(rev) = self.drain_mailbox() {
                return Some(rev);
            }
            let now = std::time::Instant::now();
            if now >= deadline {
                break;
            }
            let m = self.meta.0.lock().unwrap();
            if m.closed {
                break;
            }
            if m.publish_seq != seen_seq {
                seen_seq = m.publish_seq;
                drop(m);
                continue;
            }
            let (guard, res) = self.meta.1.wait_timeout(m, deadline - now).unwrap();
            seen_seq = guard.publish_seq;
            drop(guard);
            if res.timed_out() {
                break;
            }
        }
        self.drain_mailbox()
    }

    fn drain_mailbox(&mut self) -> Option<Revision> {
        let_or_return!(Some(ref worker) = self.worker => None);
        #[cfg(all(exact_host_appkit, exact_native))]
        {
            // A command may arrive after AppKit drained its updates. Its wake
            // must deliver it before a later frame can replace the target.
            let meta = self.meta.0.lock().unwrap();
            return_if!(!meta.appkit.updates.is_empty() => None);
            worker.drain_into(&mut self.drained);
        }
        #[cfg(not(all(exact_host_appkit, exact_native)))]
        worker.drain_into(&mut self.drained);
        let work = std::mem::take(&mut self.drained.work);
        let cancelled = std::mem::take(&mut self.drained.cancelled);
        self.receive_requests(work, cancelled);
        // Retry after rearming the mailbox so a concurrent drain cannot lose the wake.
        self.retry_replies();
        for n in self.drained.notifications.drain(..) {
            match n {
                Notification::Verdict { verdict, .. } => match verdict {
                    Verdict::Accepted
                    | Verdict::Queued
                    | Verdict::Idle
                    | Verdict::Dropped
                    | Verdict::StaleGeneration
                    | Verdict::OwnerGone => {}
                    // A newer edit may supersede a pending app reply.
                    #[cfg(any(exact_mac_calls, exact_mac_modules))]
                    Verdict::Cancelled => {}
                    v => {
                        self.error = format!("worker turn {v:?}");
                    }
                },
                Notification::Opened { result: Err(r), .. } => {
                    self.error = format!("open refused: {r:?}");
                }
                Notification::Stopped { panicked: true, .. } => {
                    if let Some(err) = self.meta.0.lock().unwrap().error.take() {
                        self.error = err;
                    }
                }
                _ => {}
            }
        }
        if self.drained.notifications.capacity() > 64 {
            self.drained.notifications.shrink_to(16);
        }
        match std::mem::replace(&mut self.drained.revision, Ok(None)) {
            Ok(rev) => {
                if let Some(ref r) = rev {
                    if !self.last_scroll_offset.is_empty() {
                        if r.header.whole != 0 {
                            self.last_scroll_offset.retain(|&n, _| {
                                r.nodes.iter().any(|row| {
                                    row.node == n && row.flags & exact_scene::flag::SCROLLS != 0
                                })
                            });
                        } else {
                            for rem in &r.removals {
                                if rem.table == exact_scene::Table::Node as u32 {
                                    self.last_scroll_offset.remove(&(rem.key as u32));
                                }
                            }
                        }
                    }
                    #[cfg(any(exact_host_appkit, test))]
                    {
                        let mut meta = self.meta.0.lock().unwrap();
                        meta.appkit.settle_edits(self.drained.revision_through);
                        let _previous = meta.appkit.take();
                        drop(meta);
                    }
                }
                rev
            }
            Err(err) => {
                self.error = err;
                None
            }
        }
    }
}

impl Drop for WorkerSession {
    fn drop(&mut self) {
        let old_wake = {
            let mut m = self.meta.0.lock().unwrap();
            m.closed = true;
            self.meta.1.notify_all();
            m.wake.take()
        };
        // Dropping the handle signals stop. The AppKit worker owns every
        // callback context, so the window never needs to wait for the join.
        #[cfg(not(exact_host_appkit))]
        if let Some(worker) = self.worker.take() {
            worker.stop_and_join();
        }
        drop(old_wake);
    }
}

#[path = "worker_text.rs"]
mod worker_text;
use worker_text::ContextStyledMeasure;
pub use worker_text::{WorkerCtxCreate, WorkerCtxDrop, WorkerPlainMeasure, WorkerStyledMeasure};

/// # Safety
/// Transient bytes are copied before spawning the worker thread. `create_ctx`/`measure`/`drop_ctx`
/// execute exclusively on the worker thread (zero global state, `P12`).
#[no_mangle]
pub unsafe extern "C" fn exact_worker_create_styled_ctx_inputs(
    bytes: *const u8,
    len: usize,
    id: u64,
    width: f32,
    height: f32,
    font: f32,
    create_ctx: WorkerCtxCreate,
    drop_ctx: WorkerCtxDrop,
    measure: WorkerStyledMeasure,
    links: *mut c_void,
) -> *mut c_void {
    start_styled(
        bytes,
        len,
        id,
        host_viewport(width, height, font),
        links,
        move || {
            Box::new(ContextStyledMeasure {
                ctx: create_ctx(),
                measure,
                drop_fn: drop_ctx,
            })
        },
    )
}

fn failed_worker(msg: &str) -> *mut c_void {
    let mut session = WorkerSession::default();
    session.viewport_height = 844.0;
    session.error = msg.into();
    Box::into_raw(Box::new(session)).cast()
}

unsafe fn start_styled(
    bytes: *const u8,
    len: usize,
    id: u64,
    viewport: Viewport,
    links: *mut c_void,
    platform: impl FnOnce() -> Box<dyn StyledPlatform> + Send + 'static,
) -> *mut c_void {
    if bytes.is_null() || len == 0 {
        return failed_worker("empty plan; embed a compiled plan");
    }
    let plan_bytes = exact_apple_session::BootBytes::from(slice::from_raw_parts(bytes, len));
    let session = WorkerSession::start(
        move |_| core_styled_engine(&plan_bytes, id, platform(), viewport),
        links.is_null(),
        f64::from(viewport.height).max(200.0),
    );
    Box::into_raw(Box::new(session)).cast()
}

// SAFETY: Measure is a function pointer passed from Swift that uses pure
// thread-safe CoreText off-main (LLP 1250.001 D1).
struct SendMeasure(Measure);
unsafe impl Send for SendMeasure {}

/// # Safety
/// Transient plans are copied before the worker starts. `measure` must be thread-safe.
#[no_mangle]
pub unsafe extern "C" fn exact_worker_create_inputs(
    bytes: *const u8,
    len: usize,
    id: u64,
    width: f32,
    height: f32,
    font: f32,
    measure: Option<Measure>,
    links: *mut c_void,
) -> *mut c_void {
    if bytes.is_null() || len == 0 {
        return failed_worker("empty plan; embed a compiled plan");
    }
    let Some(measure) = measure else {
        return failed_worker("missing text measurer; supply the platform callback");
    };
    let plan_bytes = exact_apple_session::BootBytes::from(slice::from_raw_parts(bytes, len));
    let viewport = host_viewport(width, height, font);
    let m = SendMeasure(measure);
    let session = WorkerSession::start(
        move |_| core_engine(&plan_bytes, id, Box::new(PlatformMeasure(m.0)), viewport),
        links.is_null(),
        f64::from(height).max(200.0),
    );
    Box::into_raw(Box::new(session)).cast()
}

/// # Safety
/// Transient plans are copied before the worker starts. `measure` must be thread-safe.
#[no_mangle]
pub unsafe extern "C" fn exact_worker_create_styled_inputs(
    bytes: *const u8,
    len: usize,
    id: u64,
    width: f32,
    height: f32,
    font: f32,
    measure: StyledMeasure,
    links: *mut c_void,
) -> *mut c_void {
    start_styled(
        bytes,
        len,
        id,
        host_viewport(width, height, font),
        links,
        move || Box::new(PlatformStyledMeasure(measure)),
    )
}

/// # Safety
/// Install a host wake callback called from the worker thread when a revision or work lands.
#[no_mangle]
pub unsafe extern "C" fn exact_worker_set_wake(
    raw: *mut c_void,
    ctx: *mut c_void,
    wake_fn: Option<unsafe extern "C" fn(*mut c_void)>,
    drop_fn: Option<unsafe extern "C" fn(*mut c_void)>,
) {
    let Some(session) = raw.cast::<WorkerSession>().as_ref() else {
        return;
    };
    let host_wake = Arc::new(WakeBox::new(ctx, wake_fn, drop_fn));
    let (old_wake, trigger_wake) = {
        let mut m = session.meta.0.lock().unwrap();
        let old = m.wake.replace(host_wake.clone());
        let trigger = (m.ready_cond && !m.closed).then_some(host_wake);
        (old, trigger)
    };
    drop(old_wake);
    if let Some(w) = trigger_wake {
        w.call();
    }
}

// These calls borrow a live session for one turn. Entries that accept null,
// transfer ownership or validate other inputs before borrowing stay separate.
macro_rules! worker_ffi {
    (@borrow $raw:ident, mut $session:ident) => {
        let $session = &mut *$raw.cast::<WorkerSession>();
    };
    (@borrow $raw:ident, $session:ident) => {
        let $session = &*$raw.cast::<WorkerSession>();
    };
    ($(
        $(#[$attr:meta])*
        unsafe fn $name:ident(&$first:ident $($second:ident)? $(, $arg:ident: $ty:ty)* $(,)?)
            $(-> $result:ty)? $body:block
    )+) => {$(
        $(#[$attr])*
        #[no_mangle]
        pub unsafe extern "C" fn $name(raw: *mut c_void, $($arg: $ty),*) $(-> $result)? {
            worker_ffi!(@borrow raw, $first $($second)?);
            $body
        }
    )+};
}

worker_ffi! {
    unsafe fn exact_worker_take(&mut s) -> *mut c_void {
        let wait_ms = core::mem::take(&mut s.wait_next_take_ms);
        let rev = if wait_ms > 0 {
            s.take_waiting_ms(wait_ms)
        } else {
            s.drain_mailbox()
        };
        rev.map_or(ptr::null_mut(), |r| Box::into_raw(Box::new(r)).cast())
    }

    unsafe fn exact_worker_acknowledge(&mut s, ack: *const Acknowledgement) -> bool {
        s.post_required("acknowledge", |worker| worker.acknowledge(*ack))
    }

    unsafe fn exact_worker_refuse(&mut s, ack: *const Acknowledgement) -> bool {
        s.post_required("refuse", |worker| worker.refuse(*ack))
    }

    unsafe fn exact_worker_scrolled(
        &mut s,
        session: u64,
        publication_generation: u32,
        target: *const Target,
        offset: f64,
        maximum: f64,
        completed: bool,
    ) -> bool {
        let_or_return!(Some(ref worker) = s.worker => false);
        if !offset.is_finite() || !maximum.is_finite() || maximum < 0. {
            s.error = "invalid worker scroll offset or range".into();
            return false;
        }
        let t = *target;
        let (record, value) = scroll_observation(
            session,
            publication_generation,
            t,
            offset,
            maximum,
            completed,
        );
        // The gesture can end on main before the worker reads this sample.
        #[cfg(exact_host_appkit)]
        let record = Observation {
            interaction: u32::from(s.scroll_interactive),
            ..record
        };
        let event = Event::Observed { record, value };
        let result = if cfg!(exact_host_appkit) && !completed {
            worker.post_scroll_or_wake(event)
        } else {
            worker.post_scroll_coalesced(event)
        };
        match result {
            Ok(_) if cfg!(exact_host_appkit) => true,
            Ok(_) => {
                if !s.last_scroll_offset.contains_key(&t.node) && s.last_scroll_offset.len() >= 32 {
                    s.last_scroll_offset.pop_first();
                }
                let prev = s.last_scroll_offset.insert(t.node, offset);
                if prev.is_some_and(|p| (offset - p).abs() > s.viewport_height * 3.0) {
                    // Allow the next take to wait for rows at a distant destination.
                    s.wait_next_take_ms = 24;
                }
                true
            }
            Err(Verdict::QueueFull) if !completed => !cfg!(exact_host_appkit),
            Err(v) => {
                s.error = format!("worker scroll {v:?}");
                false
            }
        }
    }

    unsafe fn exact_worker_scroll_quiet(&s, node: u32, min: *mut f64, max: *mut f64) -> bool {
        let m = s.meta.0.lock().unwrap();
        #[cfg(exact_host_appkit)]
        let interval = m
            .appkit
            .visible
            .as_ref()
            .and_then(|frame| mac::lookup(&frame.quiet, node));
        #[cfg(not(exact_host_appkit))]
        let interval = m.quiet.get(&node);
        let_or_return!(Some(&(lo, hi)) = interval => false);
        *min = lo;
        *max = hi;
        true
    }
}

#[no_mangle]
pub unsafe extern "C" fn exact_worker_scroll_interactive(_raw: *mut c_void, _active: bool) {
    #[cfg(exact_host_appkit)]
    {
        (*_raw.cast::<WorkerSession>()).scroll_interactive = _active;
    }
}

/// A gesture can outlast a report batch or produce no reports at all.
/// # Safety
/// Main owns a live worker session and pairs each start with one end.
#[cfg(target_os = "macos")]
#[no_mangle]
pub unsafe extern "C" fn exact_worker_scroll_active(raw: *mut c_void, active: bool) {
    if let Some(session) = raw.cast::<WorkerSession>().as_ref() {
        let meta = &session.meta;
        meta.0.lock().unwrap().idle_relief.scroll(meta, active);
    }
}

#[no_mangle]
pub unsafe extern "C" fn exact_worker_take_renewed(
    _raw: *mut c_void,
    _context: *mut c_void,
    _emit: extern "C" fn(*mut c_void, u32),
) {
}

worker_ffi! {
    unsafe fn exact_worker_open(&mut s, url: *const u8, len: usize) -> bool {
        let_or_return!(Some(ref worker) = s.worker => false);
        let slice = if url.is_null() || len == 0 {
            b"/"
        } else {
            slice::from_raw_parts(url, len)
        };
        let_or_return!(Ok(u) = core::str::from_utf8(slice) => false);
        let stripped = exact_apple_session::strip_app_scheme(u);
        worker.open(stripped).is_ok()
    }

    unsafe fn exact_worker_resize(&mut s, width: f32, height: f32, font: f32) -> bool {
        s.viewport_height = f64::from(height).max(200.0);
        let_or_return!(Some(ref worker) = s.worker => false);
        worker.resize(host_viewport(width, height, font)).is_ok()
    }
}

#[no_mangle]
pub unsafe extern "C" fn exact_worker_run(_raw: *mut c_void) -> bool {
    true
}

#[no_mangle]
pub unsafe extern "C" fn exact_worker_run_shown(_raw: *mut c_void, ran: *mut bool) -> bool {
    if !ran.is_null() {
        *ran = false;
    }
    true
}

#[cfg(all(exact_native, exact_geometry_observers, any(exact_host_appkit, test)))]
fn geometry_observation(input: &Event) -> bool {
    matches!(
        input,
        Event::Native {
            kind: exact_scene::NativeEvent::Resize | exact_scene::NativeEvent::Intersect,
            ..
        }
    )
}

impl WorkerSession {
    fn shown(&self) -> Option<ShownIdentity> {
        let m = self.meta.0.lock().unwrap();
        #[cfg(exact_host_appkit)]
        {
            m.appkit.visible.as_ref().and_then(|frame| frame.shown)
        }
        #[cfg(not(exact_host_appkit))]
        {
            m.shown_identity
        }
    }

    unsafe fn queue_input(
        &mut self,
        target: Target,
        identity: *const ShownIdentity,
        input: Event,
        queued: *mut bool,
    ) -> bool {
        if let Some(q) = queued.as_mut() {
            *q = false
        }
        let Some(identity) = identity.as_ref().copied().or_else(|| self.shown()) else {
            self.error = "missing shown identity; query shown_identity first".into();
            return false;
        };
        let_or_return!(Some(worker) = &self.worker => false);
        #[cfg(any(exact_host_appkit, test))]
        let editing = match input {
            Event::Text { .. } => true,
            #[cfg(all(exact_native, exact_mac_replacements))]
            Event::Native {
                kind: exact_scene::NativeEvent::RangeReplacement,
                ..
            } => true,
            _ => false,
        };
        #[cfg(all(exact_native, exact_geometry_observers, any(exact_host_appkit, test)))]
        let geometry = geometry_observation(&input);
        #[cfg(exact_mac_reader)]
        let reader = mac::reader_target(&input);
        let event = Event::Shown {
            revision: target.revision,
            generation: target.generation,
            input: Box::new(input),
        };
        // Keep each shown identity and its edit sequence paired with the queued input.
        let mut meta = self.meta.0.lock().unwrap();
        let post = || {
            #[cfg(all(exact_native, exact_geometry_observers, any(exact_host_appkit, test)))]
            if geometry {
                return worker.post_before_revision(event).map(|seq| (seq, false));
            }
            worker.post_pointer_coalesced(event)
        };
        match post() {
            Ok((sequence, replaced)) => {
                let pending = &mut meta.pending_shown;
                if replaced {
                    // Interleaved wheel listeners can replace an earlier slot.
                    let slot = pending
                        .iter_mut()
                        .rev()
                        .find(|(seq, _)| *seq == sequence)
                        .expect("a replaced shown input is still queued");
                    slot.1 = identity;
                } else {
                    pending.push_back((sequence, identity));
                }
                #[cfg(any(exact_host_appkit, test))]
                if editing {
                    meta.appkit
                        .edits
                        .insert(target.node, (target.generation, sequence));
                }
                if let Some(q) = queued.as_mut() {
                    *q = true
                }
                true
            }
            // The observer keeps the unposted reading and reports it on a later pass.
            #[cfg(all(exact_native, exact_geometry_observers, any(exact_host_appkit, test)))]
            Err(Verdict::QueueFull | Verdict::Dropped) if geometry => false,
            // Only a live reader retains these events for retry.
            #[cfg(exact_mac_reader)]
            Err(Verdict::QueueFull) if reader.is_some_and(|t| meta.appkit.has_reader(t)) => false,
            Err(v) => {
                self.error = format!("worker input {v:?}");
                false
            }
        }
    }
}

worker_ffi! {
    unsafe fn exact_worker_shown_identity(&s) -> *mut ShownIdentity {
        s.shown()
            .map_or(ptr::null_mut(), |id| Box::into_raw(Box::new(id)))
    }

    unsafe fn exact_worker_press(
        &mut s,
        target: *const Target,
        identity: *const ShownIdentity,
        queued: *mut bool,
    ) -> bool {
        let target = *target;
        s.queue_input(target, identity, Event::Press { node: target.node }, queued)
    }

    unsafe fn exact_worker_text(
        &mut s,
        target: *const Target,
        identity: *const ShownIdentity,
        bytes: *const u8,
        len: usize,
        queued: *mut bool,
    ) -> bool {
        let Ok(text) = exact_apple_session::captured_session::read(bytes, len) else {
            if let Some(q) = queued.as_mut() {
                *q = false;
            }
            return false;
        };
        let input = Event::Text {
            node: (*target).node,
            text: text.into(),
        };
        s.queue_input(*target, identity, input, queued)
    }

    unsafe fn exact_worker_back(&mut s) -> bool {
        #[cfg(all(exact_host_appkit, exact_native))]
        let mut meta = s.meta.0.lock().unwrap();
        let posted = s.worker.as_ref().is_some_and(|w| w.post_reserving_slot(Event::Back).is_ok());
        // Toolbar Back has no shown identity. Its inputs run in posting order.
        #[cfg(all(exact_host_appkit, exact_native))]
        if posted && meta.appkit.probe_through == Sequence::MAX {
            meta.appkit.probe_backs += 1;
        }
        posted
    }

    unsafe fn exact_worker_dismiss_modal(&mut s, modal_root_visit: u64, _count: u32) -> bool {
        s.worker.as_ref().is_some_and(|w| {
            w.post_reserving_slot(Event::DismissModal { modal_root_visit })
                .is_ok()
        })
    }

    unsafe fn exact_worker_error(&mut s, len: *mut usize) -> *const u8 {
        s.output = core::mem::take(&mut s.error);
        *len = s.output.len();
        s.output.as_ptr()
    }

    unsafe fn exact_worker_url(&mut s, len: *mut usize) -> *const u8 {
        if let Some(w) = &s.worker {
            w.url_into(&mut s.output);
        } else {
            s.output.clear();
        }
        if s.output.capacity() > 512 && s.output.len() < 128 {
            s.output.shrink_to(128);
        }
        *len = s.output.len();
        s.output.as_ptr()
    }
}

#[no_mangle]
pub unsafe extern "C" fn exact_worker_free(raw: *mut c_void) {
    if !raw.is_null() {
        drop(Box::from_raw(raw.cast::<WorkerSession>()));
    }
}

/// # Safety
/// The session handle is exclusive. The immutable snapshot transfers even on queue refusal.
#[cfg(exact_button_metrics)]
#[no_mangle]
pub unsafe extern "C" fn exact_worker_button_metrics(
    raw: *mut c_void,
    generation: u64,
    context: *mut c_void,
    measure: exact_apple_session::button_metrics::Measure,
    symbol: Option<exact_apple_session::button_metrics::Symbol>,
    release: unsafe extern "C" fn(*mut c_void),
) -> bool {
    let snapshot = exact_apple_session::button_metrics::Snapshot::take(
        generation, context, measure, symbol, release,
    );
    (*raw.cast::<WorkerSession>())
        .queue_signal(WorkerSignal::Buttons(snapshot))
        .is_ok()
}

#[cfg(target_os = "macos")]
#[path = "worker_boot.rs"]
mod boot;
#[path = "worker_commands.rs"]
mod commands;
#[cfg(any(test, feature = "worker-haptics"))]
#[path = "worker_haptics.rs"]
mod haptics;
#[cfg(exact_mac_modules)]
#[path = "worker_modules.rs"]
mod modules;
#[cfg(any(test, feature = "worker-haptics"))]
pub use haptics::exact_worker_take_haptics;

#[cfg(any(exact_host_appkit, test))]
#[path = "worker_mac.rs"]
mod mac;
#[cfg(any(exact_host_appkit, test))]
pub use mac::*;

#[path = "worker_carrier.rs"]
mod carrier_ffi;
pub use carrier_ffi::*;

#[cfg(all(test, not(feature = "shown-archive"), not(exact_core_product)))]
#[path = "worker_tests.rs"]
mod worker_tests;
