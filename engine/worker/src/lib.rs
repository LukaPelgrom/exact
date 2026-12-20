//! A bounded host handle; only `sync` and `turns` wait for engine execution.
#![forbid(unsafe_code)]
use exact_engine_api::*;
#[cfg(exact_native)]
use exact_scene::{
    wheel_payload::{accumulate_wheel, WheelRun},
    NativeEvent, Target,
};
use std::collections::VecDeque;
use std::mem;
use std::sync::{mpsc, Arc, Condvar, Mutex};
/// The sequence returned by an accepted enqueue, scoped to this worker.
pub type Sequence = u64;
type Enqueued = Result<Sequence, Verdict>;
/// A posted call's result, or the terminal report after stop or panic.
#[derive(Debug)]
pub enum Notification {
    Verdict {
        sequence: Sequence,
        verdict: Verdict,
    },
    Opened {
        sequence: Sequence,
        result: Result<String, Refusal>,
    },
    /// Includes the call interrupted by a panic, if any. Keep a mailbox to read after drop.
    Stopped {
        unrun: Vec<Sequence>,
        panicked: bool,
    },
}
/// One atomic mailbox drain. A revision remains in flight until explicitly settled.
pub struct Published<C> {
    pub revision: Result<Option<Revision>, String>,
    /// Last input included in the take that produced this revision.
    pub revision_through: Sequence,
    pub work: Vec<Work<C>>,
    pub cancelled: Vec<Ticket>,
    pub notifications: Vec<Notification>,
}
impl<C> Default for Published<C> {
    fn default() -> Self {
        Self {
            revision: Ok(None),
            revision_through: 0,
            work: vec![],
            cancelled: vec![],
            notifications: vec![],
        }
    }
}
/// Window changes share the input queue so later events see the reported state.
pub enum WindowEvent {
    Page {
        focused: bool,
        kept: bool,
        restores: u16,
    },
    // Keep optional window geometry out of ordinary input queue slots.
    ResizeWithInsets(Viewport, SafeAreaInsets, Option<Box<WindowInsets>>),
    #[cfg(any(exact_host_appkit, test))]
    Owner(ContentOwnerId, Option<OwnerSample>),
    #[cfg(any(exact_host_appkit, test))]
    ScrollGeometry(u64, ContentOwnerId, Option<ScrollMeasurement>),
    #[cfg(any(exact_host_appkit, test))]
    Sheet(ContentOwnerId, OwnerSample, Box<SheetGeometry>),
    #[cfg(any(exact_host_appkit, test))]
    Inspector(u64, ContentOwnerId, bool),
    #[cfg(any(exact_host_appkit, test))]
    Column(
        ContentOwnerId,
        OwnerSample,
        Box<(SheetGeometry, WindowFrames)>,
    ),
    #[cfg(exact_host_appkit)]
    TextScale(f32),
    /// The host applies list placement requests, at this many points per
    /// physical pixel (LLP 1172.002.001).
    #[cfg(exact_host_appkit)]
    PlaceLists(f64),
    PresentedDialogs(Vec<Node>),
}
enum Call<C> {
    Post(Event, Option<Arrival>),
    ReservedEnd(Event, Option<Arrival>),
    Deliver(C, Reply),
    Resize(Viewport),
    Window(WindowEvent),
    Acknowledge(Acknowledgement),
    Refuse(Acknowledgement),
    Open(String),
    Sync(Question, mpsc::Sender<Result<Answered, Verdict>>),
    Turns(u64, mpsc::Sender<Vec<Turn>>),
}
#[derive(PartialEq)]
enum Admission {
    Synchronous,
    Ordinary,
    ReserveSettlement,
    CoalesceScroll,
    ReserveOrWake,
    CoalescePointer,
    #[cfg(any(test, exact_geometry_observers))]
    BeforeRevision,
}

#[cfg(not(exact_native))]
type WheelRun = ();
type Motion = (Observation, WheelRun);

impl<C> Call<C> {
    fn scroll(&self) -> Option<&Observation> {
        let (Self::Post(Event::Observed { record, .. }, _)
        | Self::ReservedEnd(Event::Observed { record, .. }, _)) = self
        else {
            return None;
        };
        (record.kind == Observed::Scroll as u32
            && (record.phase == Phase::Changed as u32 || record.phase == Phase::Completed as u32))
            .then_some(record)
    }

    fn changed_scroll(&self) -> Option<&Observation> {
        self.scroll().filter(|r| r.phase == Phase::Changed as u32)
    }

    #[cfg(exact_host_appkit)]
    fn continues(&mut self, scroll: &Observation, run: &mut WheelRun) -> bool {
        #[cfg(exact_native)]
        if let Some((target, kind, _)) = self.pointer(run) {
            return run.follows(scroll, target, kind);
        }
        #[cfg(not(exact_native))]
        let _ = (scroll, run);
        use WindowEvent::*;
        match self {
            Self::Deliver(..)
            | Self::Window(
                ScrollGeometry(..) | Owner(..) | Sheet(..) | Column(..) | Inspector(..),
            ) => true,
            #[cfg(exact_native)]
            Self::Post(Event::Observed { record, .. }, _) => {
                record.kind == Observed::Placement as u32
            }
            #[cfg(exact_native)]
            Self::Post(event, _) => {
                use NativeEvent::{HoverEnter, HoverLeave, PointerMove};
                let input: &Event = match event {
                    Event::Shown { input, .. } => input,
                    Event::Native { kind, .. } if *kind == PointerMove => return true,
                    other => other,
                };
                matches!(input, Event::Native { kind, .. } if matches!(kind, HoverEnter | HoverLeave))
            }
            _ => false,
        }
    }

    fn follows_scroll(&self, held: &Observation) -> bool {
        let Some(next) = self.changed_scroll() else {
            return false;
        };
        held.session == next.session
            && held.generation == next.generation
            && held.node == next.node
            && held.node_generation == next.node_generation
            && held.revision <= next.revision
    }

    #[cfg(exact_native)]
    fn pointer(&mut self, run: &mut WheelRun) -> Option<(Target, NativeEvent, &mut String)> {
        let Self::Post(
            Event::Shown {
                revision,
                generation,
                input,
            },
            _,
        ) = self
        else {
            return None;
        };
        let Event::Native {
            target,
            kind,
            request,
            value,
        } = input.as_mut()
        else {
            return None;
        };
        if *revision != target.revision || *generation != target.generation {
            return None;
        }
        match kind {
            NativeEvent::PointerMove => {}
            NativeEvent::Wheel if cfg!(exact_host_appkit) => run.include(*request, value)?,
            _ => return None,
        }
        Some((*target, *kind, value))
    }

    #[cfg(exact_host_appkit)]
    fn motion_tail(queue: &mut VecDeque<(Sequence, Self)>, (scroll, run): &mut Motion) -> bool {
        let check = move |run: &mut WheelRun| {
            queue.iter_mut().all(|(_, call)| {
                (scroll.phase == Phase::Changed as u32 && call.follows_scroll(scroll))
                    || call.continues(scroll, run)
            })
        };
        #[cfg(exact_native)]
        return run.preview(check);
        #[cfg(not(exact_native))]
        {
            let mut check = check;
            check(run)
        }
    }

    // The first non-motion call or incompatible wheel ends the search.
    // A stale sample must never reach past a newer one for the same node.
    fn replacement(
        &mut self,
        admission: &Admission,
        queue: &mut VecDeque<(Sequence, Self)>,
    ) -> Option<usize> {
        #[cfg(exact_native)]
        let mut run = WheelRun::default();
        #[cfg(exact_native)]
        let mut pointer = None;
        let scroll = match admission {
            #[cfg(exact_host_appkit)]
            Admission::ReserveSettlement => {
                let viewport =
                    |call: &Self| matches!(call, Self::Window(WindowEvent::ResizeWithInsets(..)));
                return (viewport(self) && viewport(&queue.back()?.1)).then(|| queue.len() - 1);
            }
            Admission::CoalesceScroll | Admission::ReserveOrWake => {
                Some(self.changed_scroll()?.node)
            }
            #[cfg(exact_native)]
            Admission::CoalescePointer => {
                pointer = Some(self.pointer(&mut run)?);
                None
            }
            _ => return None,
        };
        for (i, (_, held)) in queue.iter_mut().enumerate().rev() {
            if let Some(record) = held.changed_scroll() {
                if scroll == Some(record.node) {
                    return self.follows_scroll(record).then_some(i);
                }
                continue;
            }
            #[cfg(not(exact_native))]
            return None;
            #[cfg(exact_native)]
            {
                let (target, kind, previous) = held.pointer(&mut run)?;
                let Some((next, event, value)) = &mut pointer else {
                    continue;
                };
                if kind != *event || target.node != next.node {
                    continue;
                }
                let compatible =
                    target.generation == next.generation && target.revision <= next.revision;
                return (compatible
                    && (kind == NativeEvent::PointerMove || accumulate_wheel(previous, value)))
                .then_some(i);
            }
        }
        None
    }
}

const QUEUE_TRIM_HIGH_WATER: usize = 32;
const QUEUE_TRIM_IDLE_TURNS: u16 = 16;
const PUBLISHED_TRIM_HIGH_WATER: usize = 64;
const TRIM_KEEP: usize = 16;

fn trim_published_vec<T>(v: &mut Vec<T>) {
    v.clear();
    if v.capacity() > PUBLISHED_TRIM_HIGH_WATER {
        v.shrink_to(TRIM_KEEP);
    }
}

#[derive(PartialEq)]
enum Activity {
    Running,
    Taking,
    Idle,
    Sleeping,
}

struct State<C> {
    queue: VecDeque<(Sequence, Call<C>)>,
    capacity: usize,
    reserved_ends: usize,
    reserved_swipes: usize,
    next: Sequence,
    active: Option<Sequence>,
    activity: Activity,
    sync_waiters: bool,
    empty_pops: u16,
    stopping: bool,
    notified: bool,
    pending_revision: bool,
    #[cfg(any(exact_mac_replacements, test))]
    revision_holds: usize,
    waiting_to_deliver: bool,
    url: Option<String>,
    published: Published<C>,
    #[cfg(test)]
    seed: tests::Seed,
}
impl<C> State<C> {
    fn reserve_count(&mut self, call: &Call<C>) -> &mut usize {
        match call {
            Call::ReservedEnd(Event::Shown { .. }, _) => &mut self.reserved_swipes,
            _ => &mut self.reserved_ends,
        }
    }

    fn can_take_revision(&self) -> bool {
        #[cfg(exact_mac_replacements)]
        if self.revision_holds != 0 {
            return false;
        }
        matches!(self.published.revision, Ok(None))
    }

    fn full(&self, reserve: bool) -> bool {
        let reserved = usize::from(reserve) + usize::from(reserve && self.active.is_some());
        let full = self.queue.len() - self.reserved_ends - self.reserved_swipes + reserved
            >= self.capacity;
        #[cfg(test)]
        let full = full && self.seed != tests::Seed::Unbounded;
        full
    }

    fn push(&mut self, call: Call<C>, synchronous: bool) -> Sequence {
        self.next += u64::from(!synchronous);
        let sequence = if synchronous { 0 } else { self.next };
        self.queue.push_back((sequence, call));
        #[cfg(test)]
        tests::after_enqueue(self);
        sequence
    }
}
struct Shared<C> {
    state: Mutex<State<C>>,
    ready: Condvar,
}
impl<C> Shared<C> {
    fn pop(&self, mut s: Guard<'_, C>, completed: usize) -> Option<(Sequence, Call<C>)> {
        if s.stopping || completed >= s.capacity {
            return None;
        }
        let item = s
            .queue
            .pop_front_if(|(_, call)| completed == 0 || matches!(call, Call::Deliver(..)))?;
        if matches!(item.1, Call::ReservedEnd(..)) {
            *s.reserve_count(&item.1) -= 1;
        }
        if s.queue.len() > TRIM_KEEP {
            s.empty_pops = 0;
        } else if s.queue.is_empty() && s.queue.capacity() > QUEUE_TRIM_HIGH_WATER {
            s.empty_pops += 1;
            if s.queue.capacity() > 2 * QUEUE_TRIM_HIGH_WATER
                || s.empty_pops >= QUEUE_TRIM_IDLE_TURNS
            {
                s.queue.shrink_to(TRIM_KEEP);
                s.empty_pops = 0;
            }
        }
        s.active = (item.0 != 0).then_some(item.0);
        if mem::take(&mut s.sync_waiters) {
            drop(s);
            self.ready.notify_all();
        }
        Some(item)
    }

    fn signal(&self, mut s: Guard<'_, C>) {
        if s.activity == Activity::Sleeping {
            s.activity = Activity::Idle;
            drop(s);
            // A synchronous caller can join this condition variable between
            // unlock and notify. Waking that caller alone strands the worker.
            self.ready.notify_all();
        }
    }
}
type Guard<'a, C> = std::sync::MutexGuard<'a, State<C>>;
/// Cloneable publication access, independent of the handle's lifetime.
/// Locks protect transfers only; engine calls and the wake never hold them.
pub struct Mailbox<C> {
    shared: Arc<Shared<C>>,
}
impl<C> Clone for Mailbox<C> {
    fn clone(&self) -> Self {
        Self {
            shared: self.shared.clone(),
        }
    }
}
/// Keep a command batch on its displayed revision while the worker still runs each input.
#[cfg(exact_mac_replacements)]
#[must_use]
pub struct RevisionHold<C>(Mailbox<C>);

#[cfg(exact_mac_replacements)]
impl<C> Drop for RevisionHold<C> {
    fn drop(&mut self) {
        let shared = &self.0.shared;
        let mut state = shared.state.lock().unwrap();
        state.revision_holds -= 1;
        if state.pending_revision && state.can_take_revision() {
            shared.signal(state);
        }
    }
}

impl<C> Mailbox<C> {
    #[cfg(exact_mac_replacements)]
    pub fn hold_revisions(&self) -> RevisionHold<C> {
        self.shared.state.lock().unwrap().revision_holds += 1;
        RevisionHold(self.clone())
    }

    /// A sibling window changed shared app state. Schedule a take on the owner
    /// even when there are no input slots left. An unread frame keeps its turn.
    pub fn request_revision(&self) {
        let mut s = self.shared.state.lock().unwrap();
        if !s.stopping {
            s.pending_revision = true;
            self.shared.signal(s);
        }
    }

    /// Check without waiting for execution. A take can still be publishing
    /// after the last input left the queue, even for a sibling refresh.
    pub fn is_settled(&self) -> bool {
        let s = self.shared.state.lock().unwrap();
        !s.stopping
            && matches!(s.activity, Activity::Idle | Activity::Sleeping)
            && s.queue.is_empty()
            && !s.pending_revision
            && !s.waiting_to_deliver
            && s.can_take_revision()
            && s.published.work.is_empty()
            && s.published.cancelled.is_empty()
    }

    /// Drain all availability and rearm the coalesced wake atomically.
    pub fn drain(&self) -> Published<C> {
        let mut published = Published::default();
        self.drain_into(&mut published);
        published
    }

    /// Drain all availability into reusable buffers and rearm the coalesced wake atomically.
    pub fn drain_into(&self, target: &mut Published<C>) {
        target.revision = Ok(None);
        target.revision_through = 0;
        trim_published_vec(&mut target.work);
        trim_published_vec(&mut target.cancelled);
        trim_published_vec(&mut target.notifications);
        let mut s = self.shared.state.lock().unwrap();
        s.notified = false;
        #[cfg(test)]
        tests::after_drain(&mut s);
        mem::swap(target, &mut s.published);
        if s.pending_revision && !matches!(target.revision, Ok(None)) {
            self.shared.signal(s);
        }
    }
    /// Last canonical URL; `None` means construction has not published yet.
    pub fn url(&self) -> Option<String> {
        self.shared.state.lock().unwrap().url.clone()
    }
    /// Reuse the host buffer, leaving it empty before the first publication.
    pub fn url_into(&self, out: &mut String) {
        let s = self.shared.state.lock().unwrap();
        out.clear();
        out.push_str(s.url.as_deref().unwrap_or_default());
    }
    /// Taking individual fields does not rearm the wake: finish each host turn with `drain`.
    pub fn take_revision(&self) -> Result<Option<Revision>, String> {
        let mut s = self.shared.state.lock().unwrap();
        let revision = mem::replace(&mut s.published.revision, Ok(None));
        if s.pending_revision && !matches!(revision, Ok(None)) {
            self.shared.signal(s);
        }
        revision
    }
    /// Poll both lists at the same instant so a cancellation cannot overtake its request.
    pub fn take_requests(&self) -> (Vec<Work<C>>, Vec<Ticket>) {
        let batch = &mut self.shared.state.lock().unwrap().published;
        (mem::take(&mut batch.work), mem::take(&mut batch.cancelled))
    }
    pub fn take_work(&self) -> Vec<Work<C>> {
        mem::take(&mut self.shared.state.lock().unwrap().published.work)
    }
    pub fn take_cancelled(&self) -> Vec<Ticket> {
        mem::take(&mut self.shared.state.lock().unwrap().published.cancelled)
    }
}
/// One engine and platform, constructed and destroyed on one owned thread.
/// Nothing that does not construct a worker links its scheduling code.
pub struct Worker<E: Engine> {
    mailbox: Mailbox<E::Capability>,
    sample: Option<Clock>,
    handle: Option<std::thread::JoinHandle<()>>,
}
type Clock = Box<dyn Fn() -> f64 + Send + Sync>;
type PostAt<E> = fn(&mut E, Event, f64) -> Verdict;
impl<E: Engine> std::ops::Deref for Worker<E> {
    type Target = Mailbox<E::Capability>;
    fn deref(&self) -> &Self::Target {
        &self.mailbox
    }
}
impl<E: Engine + 'static> Worker<E>
where
    E::Capability: Send + 'static,
{
    /// Starts without waiting for construction. A zero capacity is refused.
    /// `wake` schedules a host turn; it must return promptly and must not wait for the host.
    pub fn start(
        capacity: usize,
        construct: impl FnOnce() -> E + Send + 'static,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> std::io::Result<Self> {
        Self::start_with_window_events(capacity, construct, wake, None)
    }

    /// Deliver window changes on the owning thread in the same FIFO as typing and opens.
    pub fn start_with_window_events(
        capacity: usize,
        construct: impl FnOnce() -> E + Send + 'static,
        wake: impl Fn() + Send + Sync + 'static,
        window: Option<fn(&mut E, WindowEvent) -> Verdict>,
    ) -> std::io::Result<Self> {
        Self::start_with_host(capacity, move |_| construct(), wake, window, |_| false)
    }

    /// Publish additional host output on the engine thread before each mailbox handover.
    /// Return true when the output needs a host turn. It shares the mailbox's coalesced wake.
    pub fn start_with_host(
        capacity: usize,
        construct: impl FnOnce(Mailbox<E::Capability>) -> E + Send + 'static,
        wake: impl Fn() + Send + Sync + 'static,
        window: Option<fn(&mut E, WindowEvent) -> Verdict>,
        output: impl Fn(&mut E) -> bool + Send + 'static,
    ) -> std::io::Result<Self> {
        Self::start_worker(capacity, construct, wake, None, window, output)
    }

    /// Start a worker whose posts carry the host's clock reading at admission.
    /// `sample` reads the same session clock as the engine and must return promptly.
    /// `post_at` adapts engines that do not provide their own worker receiver.
    pub fn start_with_clock(
        capacity: usize,
        construct: impl FnOnce() -> E + Send + 'static,
        wake: impl Fn() + Send + Sync + 'static,
        sample: impl Fn() -> f64 + Send + Sync + 'static,
        post_at: PostAt<E>,
    ) -> std::io::Result<Self> {
        let clock = (Box::new(sample) as Clock, post_at);
        let construct = move |_| construct();
        Self::start_worker(capacity, construct, wake, Some(clock), None, |_| false)
    }

    fn start_worker(
        capacity: usize,
        construct: impl FnOnce(Mailbox<E::Capability>) -> E + Send + 'static,
        wake: impl Fn() + Send + Sync + 'static,
        clock: Option<(Clock, PostAt<E>)>,
        window: Option<fn(&mut E, WindowEvent) -> Verdict>,
        output: impl Fn(&mut E) -> bool + Send + 'static,
    ) -> std::io::Result<Self> {
        if capacity == 0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "supply a positive queue capacity",
            ));
        }
        let (sample, post_at) = clock.unzip();
        let shared = Arc::new(Shared {
            state: Mutex::new(State {
                queue: VecDeque::new(),
                capacity,
                reserved_ends: 0,
                reserved_swipes: 0,
                next: 0,
                active: None,
                activity: Activity::Running,
                sync_waiters: false,
                empty_pops: 0,
                stopping: false,
                notified: false,
                pending_revision: false,
                #[cfg(any(exact_mac_replacements, test))]
                revision_holds: 0,
                waiting_to_deliver: false,
                url: None,
                published: Published::default(),
                #[cfg(test)]
                seed: tests::Seed::None,
            }),
            ready: Condvar::new(),
        });
        let mailbox = Mailbox { shared };
        let owner = mailbox.clone();
        let handle = std::thread::Builder::new()
            .name("exact.engine".into())
            .spawn(move || {
                let thread = owner.shared.clone();
                // Completed verdicts survive a panic in a later delivery.
                let mut completed = Vec::new();
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    let mut e = construct(owner);
                    let publish = |e: &mut E,
                                   notes: &mut Vec<Notification>,
                                   motion: Option<&mut Motion>,
                                   read_url: bool| {
                        publish(&thread, e, notes, motion, read_url, &wake, &output)
                    };
                    let mut held = publish(&mut e, &mut completed, None, true);
                    let mut active_scroll: Option<Motion> = None;
                    loop {
                        let mut s = held.take().unwrap_or_else(|| thread.state.lock().unwrap());
                        while s.queue.is_empty()
                            && !(s.pending_revision && s.can_take_revision())
                            && !s.stopping
                        {
                            s.activity = Activity::Sleeping;
                            s = thread.ready.wait(s).unwrap();
                        }
                        if s.stopping {
                            break;
                        }
                        s.activity = Activity::Running;
                        if s.queue.is_empty() {
                            s.pending_revision = false;
                        }
                        let Some((sequence, call)) = thread.pop(s, 0) else {
                            held = publish(&mut e, &mut completed, None, true);
                            continue;
                        };
                        #[cfg(exact_host_appkit)]
                        let mut call = call;
                        #[cfg(exact_host_appkit)]
                        let ack = matches!(call, Call::Acknowledge(_));
                        #[cfg(exact_host_appkit)]
                        if !ack
                            && !active_scroll
                                .as_mut()
                                .is_some_and(|(r, run)| call.continues(r, run))
                        {
                            active_scroll = call.scroll().copied().map(|r| {
                                #[cfg(exact_native)]
                                let run = WheelRun::bounded(capacity);
                                #[cfg(not(exact_native))]
                                let run = ();
                                (r, run)
                            });
                        }
                        // Even a refused resize can drain a navigation.
                        let read_url = !matches!(call, Call::Acknowledge(_) | Call::Refuse(_));
                        let verdict = match call {
                            Call::Post(event, arrival) | Call::ReservedEnd(event, arrival) => {
                                let posted = e.post_worker(event, arrival);
                                let verdict = match (posted, arrival, post_at) {
                                    (Ok(v), _, _) => v,
                                    (Err(event), Some(at), Some(post)) => {
                                        post(&mut e, event, at.ms())
                                    }
                                    (Err(event), None, _) => e.post(event),
                                    _ => unreachable!("a stamped worker post has a receiver"),
                                };
                                match verdict {
                                    Verdict::Queued => e.run(),
                                    other => other,
                                }
                            }
                            Call::Deliver(..) => {
                                let mut next = Some((sequence, call));
                                while let Some((sequence, Call::Deliver(c, r))) = next {
                                    let verdict = e.deliver(&c, r);
                                    completed.push(Notification::Verdict { sequence, verdict });
                                    next =
                                        thread.pop(thread.state.lock().unwrap(), completed.len());
                                }
                                held =
                                    publish(&mut e, &mut completed, active_scroll.as_mut(), true);
                                continue;
                            }
                            Call::Resize(v) => e.resize(v),
                            Call::Window(event) => {
                                window.map_or(Verdict::AppRefused, |apply| apply(&mut e, event))
                            }
                            Call::Acknowledge(a) => e.acknowledge(a),
                            Call::Refuse(a) => e.refuse(a),
                            Call::Open(url) => {
                                let result = e.open(&url);
                                completed.push(Notification::Opened { sequence, result });
                                held = publish(&mut e, &mut completed, None, true);
                                continue;
                            }
                            Call::Sync(q, answer) => {
                                let result = e.sync(q);
                                drop(publish(&mut e, &mut completed, None, true));
                                let _ = answer.send(result);
                                continue;
                            }
                            Call::Turns(from, answer) => {
                                let result = e.turns(from);
                                drop(publish(&mut e, &mut completed, None, false));
                                let _ = answer.send(result);
                                continue;
                            }
                        };
                        completed.push(Notification::Verdict { sequence, verdict });
                        held = publish(&mut e, &mut completed, active_scroll.as_mut(), read_url);
                        #[cfg(exact_host_appkit)]
                        if ack {
                            // A completed scroll may still owe a refill until this publication.
                            active_scroll.take_if(|(r, _)| r.phase == Phase::Completed as u32);
                        }
                    }
                    while !e.retire_step() {
                        std::thread::yield_now();
                    }
                }));
                let mut s = thread.state.lock().unwrap();
                s.stopping = true;
                // A panic during publication can leave the last completed call active.
                if let Some(
                    Notification::Verdict { sequence, .. } | Notification::Opened { sequence, .. },
                ) = completed.last()
                {
                    s.active = s.active.filter(|n| n != sequence);
                }
                s.published.notifications.append(&mut completed);
                let mut unrun: Vec<_> = s.active.take().into_iter().collect();
                let queued = mem::take(&mut s.queue);
                unrun.extend(queued.iter().filter_map(|(n, _)| (*n != 0).then_some(*n)));
                s.published.notifications.push(Notification::Stopped {
                    unrun,
                    panicked: result.is_err(),
                });
                let notify = !mem::replace(&mut s.notified, true);
                drop(s);
                thread.ready.notify_all();
                if notify {
                    wake();
                }
                // Payload destruction may call back into this mailbox.
                drop(queued);
            })?;
        Ok(Self {
            mailbox,
            sample,
            handle: Some(handle),
        })
    }
    pub fn mailbox(&self) -> Mailbox<E::Capability> {
        self.mailbox.clone()
    }
    fn enqueue(&self, call: Call<E::Capability>, admission: Admission) -> Enqueued {
        self.enqueue_replacing(call, admission)
            .map(|(sequence, _)| sequence)
    }
    fn enqueue_replacing(
        &self,
        mut call: Call<E::Capability>,
        admission: Admission,
    ) -> Result<(Sequence, bool), Verdict> {
        let synchronous = admission == Admission::Synchronous;
        let reserve = !matches!(admission, Admission::Synchronous | Admission::Ordinary);
        let mut s = self.shared.state.lock().unwrap();
        while synchronous && s.queue.len() >= s.capacity && !s.stopping {
            s.sync_waiters = true;
            s = self.shared.ready.wait(s).unwrap();
        }
        if s.stopping {
            return Err(Verdict::Ended);
        }
        #[cfg(any(test, exact_geometry_observers))]
        if admission == Admission::BeforeRevision
            && (s.activity == Activity::Taking || !matches!(s.published.revision, Ok(None)))
        {
            return Err(Verdict::Dropped);
        }
        let replace = call.replacement(&admission, &mut s.queue);
        if !synchronous && replace.is_none() && s.full(reserve) {
            // An accepted swipe owes one terminal even when scroll completions
            // fill their reserve. Both remain bounded and keep their FIFO order.
            let end = match &call {
                #[cfg(all(exact_native, exact_host_appkit))]
                Call::Post(Event::Shown { input, .. }, _) => {
                    use exact_scene::wheel_payload::HistorySwipePayload;
                    use NativeEvent::HistorySwipe;
                    s.reserved_swipes < s.capacity
                        && matches!(&**input, Event::Native { kind: HistorySwipe, value, .. }
                            if HistorySwipePayload::parse(value)
                                .is_some_and(|p| matches!(p.phase, "ended" | "cancelled")))
                }
                _ => {
                    s.reserved_ends < s.capacity
                        && call
                            .scroll()
                            .is_some_and(|r| r.phase == Phase::Completed as u32)
                }
            };
            if !reserve || !end {
                s.waiting_to_deliver |= admission == Admission::ReserveOrWake && s.capacity > 1;
                return Err(Verdict::QueueFull);
            }
            if let Call::Post(event, arrival) = call {
                call = Call::ReservedEnd(event, arrival);
            }
        }
        if let Call::Post(_, arrival) | Call::ReservedEnd(_, arrival) = &mut call {
            if let Some(sample) = &self.sample {
                *arrival = Some(Arrival::try_from(sample()).map_err(|_| Verdict::AppRefused)?);
            }
        }
        if let Some(i) = replace {
            // Only replace after validating the clock. The queued call already has a wake.
            let (seq, tail) = &mut s.queue[i];
            *tail = call;
            return Ok((*seq, true));
        }
        #[cfg(test)]
        let seed = s.seed;
        if matches!(call, Call::ReservedEnd(..)) {
            *s.reserve_count(&call) += 1;
        }
        let sequence = s.push(call, synchronous);
        self.shared.signal(s);
        #[cfg(test)]
        if seed == tests::Seed::Wait && !synchronous {
            self.turns(0)?;
        }
        Ok((sequence, false))
    }
    /// Nonblocking admission. `QueueFull` enqueues nothing; retry after a host drain.
    /// The notification carries the eventual turn verdict, rather than `Queued`.
    pub fn post(&self, event: Event) -> Enqueued {
        self.enqueue(Call::Post(event, None), Admission::Ordinary)
    }
    /// Admit input while reserving one queue slot for settlement, counting active work too.
    pub fn post_reserving_slot(&self, event: Event) -> Enqueued {
        self.enqueue(Call::Post(event, None), Admission::ReserveSettlement)
    }
    /// Reserve settlement and enqueue before the next take. A take in progress
    /// or an unread revision returns Dropped so the host can sample again.
    #[cfg(any(test, exact_geometry_observers))]
    pub fn post_before_revision(&self, event: Event) -> Enqueued {
        self.enqueue(Call::Post(event, None), Admission::BeforeRevision)
    }
    /// Reserve settlement and report whether a move or wheel tick reused a
    /// sequence in the contiguous motion tail for the same shown target.
    pub fn post_pointer_coalesced(&self, event: Event) -> Result<(Sequence, bool), Verdict> {
        self.enqueue_replacing(Call::Post(event, None), Admission::CoalescePointer)
    }
    /// Replace a changed offset for the same target in the motion tail.
    /// A completion keeps its own sequence even under pressure (LLP 1250.001 D2).
    pub fn post_scroll_coalesced(&self, event: Event) -> Enqueued {
        self.enqueue(Call::Post(event, None), Admission::CoalesceScroll)
    }
    /// Like post_scroll_coalesced, but on QueueFull wake the host when another
    /// input fits, even after a quiet turn: it samples the live view again, or
    /// sends again a placement answer, which nothing later replaces.
    pub fn post_scroll_or_wake(&self, event: Event) -> Enqueued {
        self.enqueue(Call::Post(event, None), Admission::ReserveOrWake)
    }
    pub fn deliver(&self, capability: E::Capability, reply: Reply) -> Enqueued {
        self.enqueue(Call::Deliver(capability, reply), Admission::Ordinary)
    }
    /// Move as many completed replies as fit without taking the settlement
    /// slot. Drain the next wake and retry any remaining replies in order.
    pub fn deliver_pending(
        &self,
        pending: &mut VecDeque<(E::Capability, Reply)>,
    ) -> Result<(), Verdict> {
        self.deliver_or_push(pending, None)
    }

    /// Admit the pending prefix first. A lone new reply needs no staging buffer.
    pub fn deliver_or_push(
        &self,
        pending: &mut VecDeque<(E::Capability, Reply)>,
        mut incoming: Option<(E::Capability, Reply)>,
    ) -> Result<(), Verdict> {
        let mut s = self.shared.state.lock().unwrap();
        if s.stopping {
            return Err(Verdict::Ended);
        }
        if s.capacity < 2 {
            return Err(Verdict::QueueFull);
        }
        while !s.full(true) {
            let Some((cap, reply)) = pending.pop_front().or_else(|| incoming.take()) else {
                break;
            };
            s.push(Call::Deliver(cap, reply), false);
        }
        pending.extend(incoming);
        s.waiting_to_deliver |= !pending.is_empty();
        if !s.queue.is_empty() {
            self.shared.signal(s);
        }
        Ok(())
    }
    pub fn set_window_page(&self, focused: bool, kept: bool, restores: u16) -> Enqueued {
        let page = WindowEvent::Page {
            focused,
            kept,
            restores,
        };
        self.window(page, Admission::Ordinary)
    }
    fn window(&self, event: WindowEvent, admission: Admission) -> Enqueued {
        self.enqueue(Call::Window(event), admission)
    }
    pub fn set_presented_dialogs(&self, open: Vec<Node>) -> Enqueued {
        let event = WindowEvent::PresentedDialogs(open);
        self.window(event, Admission::ReserveSettlement)
    }
    #[cfg(exact_host_appkit)]
    pub fn set_text_scale(&self, scale: f32) -> Enqueued {
        self.window(WindowEvent::TextScale(scale), Admission::ReserveSettlement)
    }
    #[cfg(exact_host_appkit)]
    pub fn place_lists(&self, pixel: f64) -> Enqueued {
        self.window(WindowEvent::PlaceLists(pixel), Admission::ReserveSettlement)
    }

    /// An owner can stop resizing after a refused report. Wake the host
    /// when it can retry without taking the settlement slot.
    #[cfg(any(exact_host_appkit, test))]
    pub fn update_owner(&self, owner: ContentOwnerId, sample: Option<OwnerSample>) -> Enqueued {
        self.window(WindowEvent::Owner(owner, sample), Admission::ReserveOrWake)
    }

    #[cfg(any(exact_host_appkit, test))]
    pub fn update_scroll_geometry(
        &self,
        revision: u64,
        owner: ContentOwnerId,
        sample: Option<ScrollMeasurement>,
    ) -> Enqueued {
        let event = WindowEvent::ScrollGeometry(revision, owner, sample);
        self.window(event, Admission::ReserveOrWake)
    }

    #[cfg(any(exact_host_appkit, test))]
    pub fn update_sheet(
        &self,
        owner: ContentOwnerId,
        sample: OwnerSample,
        geometry: SheetGeometry,
    ) -> Enqueued {
        let event = WindowEvent::Sheet(owner, sample, Box::new(geometry));
        self.window(event, Admission::ReserveOrWake)
    }

    #[cfg(any(exact_host_appkit, test))]
    pub fn attach_inspector(&self, visit: u64, owner: ContentOwnerId, attached: bool) -> Enqueued {
        let event = WindowEvent::Inspector(visit, owner, attached);
        self.window(event, Admission::ReserveOrWake)
    }

    #[cfg(any(exact_host_appkit, test))]
    pub fn update_column(
        &self,
        owner: ContentOwnerId,
        sample: OwnerSample,
        geometry: SheetGeometry,
        frames: WindowFrames,
    ) -> Enqueued {
        let event = WindowEvent::Column(owner, sample, Box::new((geometry, frames)));
        self.window(event, Admission::ReserveOrWake)
    }

    pub fn resize_with_insets(&self, viewport: Viewport, insets: SafeAreaInsets) -> Enqueued {
        self.resize_with_window_insets(viewport, insets, None)
    }

    pub fn resize_with_window_insets(
        &self,
        viewport: Viewport,
        insets: SafeAreaInsets,
        window: Option<WindowInsets>,
    ) -> Enqueued {
        let event = WindowEvent::ResizeWithInsets(viewport, insets, window.map(Box::new));
        self.window(event, Admission::ReserveSettlement)
    }
    pub fn resize(&self, viewport: Viewport) -> Enqueued {
        self.enqueue(Call::Resize(viewport), Admission::Ordinary)
    }
    pub fn acknowledge(&self, a: Acknowledgement) -> Enqueued {
        self.enqueue(Call::Acknowledge(a), Admission::Ordinary)
    }
    pub fn refuse(&self, a: Acknowledgement) -> Enqueued {
        self.enqueue(Call::Refuse(a), Admission::Ordinary)
    }
    pub fn open(&self, url: impl Into<String>) -> Enqueued {
        self.enqueue(Call::Open(url.into()), Admission::Ordinary)
    }
    /// Waits behind all earlier calls. Presenters must not call this on a thread that must stay live.
    pub fn sync(&self, question: Question) -> Result<Answered, Verdict> {
        let (tx, rx) = mpsc::channel();
        self.enqueue(Call::Sync(question, tx), Admission::Synchronous)?;
        rx.recv().unwrap_or(Err(Verdict::Ended))
    }
    /// Waits behind all earlier calls. Presenters must not call this on a thread that must stay live.
    pub fn turns(&self, from: u64) -> Result<Vec<Turn>, Verdict> {
        let (tx, rx) = mpsc::channel();
        self.enqueue(Call::Turns(from, tx), Admission::Synchronous)?;
        rx.recv().map_err(|_| Verdict::Ended)
    }
    /// Signal the worker thread to stop and wait until it has exited.
    pub fn stop_and_join(mut self) {
        let handle = self.handle.take().unwrap();
        drop(self);
        if handle.thread().id() != std::thread::current().id() {
            let _ = handle.join();
        }
    }
}
impl<E: Engine> Drop for Worker<E> {
    fn drop(&mut self) {
        self.shared.state.lock().unwrap().stopping = true;
        self.shared.ready.notify_all();
    }
}
fn append<T>(buffer: &mut Vec<T>, incoming: Vec<T>) {
    if !incoming.is_empty() && buffer.is_empty() {
        *buffer = incoming;
    } else {
        buffer.extend(incoming);
    }
}

fn publish<'a, E: Engine>(
    shared: &'a Shared<E::Capability>,
    e: &mut E,
    notifications: &mut Vec<Notification>,
    _motion: Option<&mut Motion>,
    read_url: bool,
    wake: &impl Fn(),
    output: &impl Fn(&mut E) -> bool,
) -> Option<Guard<'a, E::Capability>> {
    // Queued calls coalesce before a take; an unread handover keeps its slot and
    // marks pending_revision so draining the occupied slot wakes a deferred take.
    let take = {
        let mut s = shared.state.lock().unwrap();
        // A continuous stream of samples can keep the queue nonempty.
        // Only the call that finished belongs to this frame.
        #[cfg(exact_host_appkit)]
        let continuous =
            !s.queue.is_empty() && _motion.is_some_and(|m| Call::motion_tail(&mut s.queue, m));
        #[cfg(not(exact_host_appkit))]
        let continuous = false;
        let through = match (s.queue.is_empty(), continuous) {
            (true, _) => Some(s.next),
            (false, true) => s.active,
            _ => None,
        };
        if through.is_some() {
            s.pending_revision = !s.can_take_revision();
        }
        let take = through.filter(|_| !s.pending_revision);
        if take.is_some() {
            s.activity = Activity::Taking;
        }
        take
    };
    let revision = take.map_or(Ok(None), |_| e.take_revision());
    let work = e.take_work();
    let cancelled = e.take_cancelled();
    let host_output = output(e);
    let url = read_url.then(|| e.url());
    let mut s = shared.state.lock().unwrap();
    let actionable = notifications.iter().any(|note| {
        use Verdict::{Accepted, Dropped, Idle, Queued};
        let wake = match note {
            Notification::Verdict { verdict, .. } => {
                !matches!(verdict, Accepted | Queued | Idle | Dropped)
            }
            _ => true,
        };
        #[cfg(test)]
        let wake = tests::seed_wake(s.seed, note, wake);
        wake
    });
    s.active = None;
    s.activity = Activity::Idle;
    let retry = !s.full(true) && mem::take(&mut s.waiting_to_deliver);
    let available = retry
        || !matches!(revision, Ok(None))
        || !work.is_empty()
        || !cancelled.is_empty()
        || actionable
        || host_output;
    let old_url = url.and_then(|u| s.url.replace(u));
    if !matches!(revision, Ok(None)) {
        s.published.revision = revision;
        s.published.revision_through = take.expect("only a take publishes a revision");
    }
    append(&mut s.published.work, work);
    append(&mut s.published.cancelled, cancelled);
    if s.published.notifications.capacity() == 0 && !notifications.is_empty() {
        mem::swap(&mut s.published.notifications, notifications);
    } else {
        s.published.notifications.append(notifications);
    }
    trim_published_vec(notifications);
    let notify = available && !s.notified;
    #[cfg(test)]
    let notify = notify || (available && s.seed == tests::Seed::PerItem);
    s.notified |= available;
    if !notify && old_url.is_none() {
        return Some(s);
    }
    drop(s);
    drop(old_url);
    if notify {
        wake();
    }
    None
}
#[cfg(test)]
mod tests;
