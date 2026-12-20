//! Per-session live Rust queries (LLP 1231.000 D28).
use crate::{Answer, Calls};
use exact_engine_api::{CallFailure, Reply};
use exact_engine_carrier::{Asked, Carrier, Heard};
use exact_plan::Value;
use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
    process::Command,
    sync::{
        mpsc::{self, Receiver, RecvTimeoutError},
        Arc, Condvar, Mutex,
    },
    thread,
    time::{Duration, Instant},
};

const MAX_LINE: u64 = 16 << 20;
const MAX_ARGS: usize = 256 << 10;
const MAX_QUEUE: usize = 32;
const DEADLINE: Duration = Duration::from_secs(8);
const DRAIN: Duration = Duration::from_millis(150);
const CLOSING: Duration = Duration::from_millis(20);

struct Request {
    call: Asked,
    answer: Answer,
}

#[derive(Default)]
struct Queue {
    requests: Mutex<Option<VecDeque<Request>>>,
    wake: Condvar,
    #[cfg(all(feature = "signed-network", feature = "vulkan-canvas"))]
    probe: Option<Probe>,
}

pub struct Queries(Arc<Queue>);

impl Queries {
    pub fn start(file: PathBuf) -> Result<(Self, thread::JoinHandle<()>), String> {
        Self::spawn(file, Queue::default())
    }

    #[cfg(all(feature = "signed-network", feature = "vulkan-canvas"))]
    pub(crate) fn observed(
        file: PathBuf,
        probe: Probe,
    ) -> Result<(Self, thread::JoinHandle<()>), String> {
        Self::spawn(
            file,
            Queue {
                probe: Some(probe),
                ..Default::default()
            },
        )
    }

    fn spawn(file: PathBuf, initial: Queue) -> Result<(Self, thread::JoinHandle<()>), String> {
        let queue = Arc::new(Queue {
            requests: Mutex::new(Some(VecDeque::new())),
            ..initial
        });
        let owner = queue.clone();
        let supervisor = thread::Builder::new()
            .name("exact-queries".into())
            .spawn(move || supervise(&file, owner))
            .map_err(|e| e.to_string())?;
        Ok((Self(queue), supervisor))
    }
}

impl Drop for Queries {
    fn drop(&mut self) {
        #[cfg(all(feature = "signed-network", feature = "vulkan-canvas"))]
        if let Some(probe) = &self.0.probe {
            probe.retire();
        }
        self.0.requests.lock().unwrap().take();
        self.0.wake.notify_one();
    }
}

impl Calls for Queries {
    fn cancellable() -> bool {
        true
    }

    fn cancel(&mut self, key: u64) {
        if let Some(queue) = self.0.requests.lock().unwrap().as_mut() {
            queue.retain(|r| r.call.key != key);
        }
    }

    fn call(&mut self, source: &str, args: &[Value], answer: Answer) {
        let mut bytes = exact_plan::bytes::Writer::default();
        Value::List(args.to_vec().into()).encode(&mut bytes);
        let call = Asked {
            key: answer.key(),
            source: source.to_owned(),
            args: bytes.into_vec(),
        };
        if call.args.len() + source.len() > MAX_ARGS {
            return answer.give(Err("Linux query arguments exceed 256 KiB".into()));
        }
        let mut guard = self.0.requests.lock().unwrap();
        let Some(queue) = guard.as_mut().filter(|q| q.len() < MAX_QUEUE) else {
            return answer.give(Err("Linux query queue is full or closed".into()));
        };
        queue.push_back(Request { call, answer });
        self.0.wake.notify_one();
    }
}

impl Queue {
    fn next(&self) -> Option<Request> {
        let mut guard = self.requests.lock().unwrap();
        loop {
            if let Some(request) = guard.as_mut()?.pop_front() {
                return Some(request);
            }
            guard = self.wake.wait(guard).unwrap();
        }
    }
}

struct Generation {
    child: Carrier,
    events: Receiver<Heard>,
}

impl Generation {
    fn start(file: &Path, _owner: &Queue) -> Result<Self, String> {
        #[cfg(all(feature = "signed-network", feature = "vulkan-canvas"))]
        let probe = _owner.probe.clone();
        let (send, events) = mpsc::sync_channel(2);
        let child = Carrier::start_bounded(Command::new(file), MAX_LINE, move |msg| {
            #[cfg(all(feature = "signed-network", feature = "vulkan-canvas"))]
            if !matches!(msg, Heard::Answered(_)) {
                if let Some(p) = &probe {
                    p.fail();
                }
            }
            let _ = send.send(msg);
        })?;
        Ok(Self { child, events })
    }

    // The data instance is serial. Only the current request can have
    // reached it. A new child always gets a new reply channel.
    fn answer(
        &mut self,
        call: &Asked,
        owner: &Queue,
    ) -> Result<(Result<Vec<u8>, CallFailure>, bool), String> {
        self.child.ask(call)?;
        let mut until = Instant::now() + DEADLINE;
        let mut draining = false;
        loop {
            if owner.requests.lock().unwrap().is_none() {
                return Err("window closed".into());
            }
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err("Linux query worker timed out".into());
            }
            match self.events.recv_timeout(left.min(CLOSING)) {
                Ok(Heard::Answered(result)) if result.key == call.key => {
                    let Reply::Called(reply) = result.reply else {
                        return Err("expected a query reply".into());
                    };
                    return Ok((reply, draining));
                }
                Ok(Heard::Answered(_)) => return Err("unexpected Linux query key".into()),
                Ok(Heard::WriteFailed(_)) => {
                    self.child.interrupt();
                    until = until.min(Instant::now() + DRAIN);
                    draining = true;
                }
                Ok(Heard::Ended(why)) => return Err(why),
                Err(RecvTimeoutError::Disconnected) => {
                    return Err("Linux query worker stopped".into())
                }
                Err(RecvTimeoutError::Timeout) => {}
            }
        }
    }
}

fn supervise(file: &Path, owner: Arc<Queue>) {
    let mut generation = None::<Generation>;
    let mut starts = VecDeque::new();
    while let Some(Request { call, answer }) = owner.next() {
        if generation
            .as_ref()
            .is_some_and(|g| !matches!(g.events.try_recv(), Err(mpsc::TryRecvError::Empty)))
        {
            generation = None;
        }
        if generation.is_none() {
            let now = Instant::now();
            starts.retain(|&start| now.duration_since(start) < Duration::from_secs(10));
            if starts.len() >= 3 {
                answer.give(Err("Linux query worker restarted too often".into()));
                continue;
            }
            starts.push_back(now);
            match Generation::start(file, &owner) {
                Ok(g) => generation = Some(g),
                Err(reason) => {
                    #[cfg(all(feature = "signed-network", feature = "vulkan-canvas"))]
                    if let Some(p) = &owner.probe {
                        p.fail();
                    }
                    answer.give(Err(reason));
                    continue;
                }
            }
        }
        let result = generation.as_mut().unwrap().answer(&call, &owner);
        #[cfg(all(feature = "signed-network", feature = "vulkan-canvas"))]
        if let Some(p) = &owner.probe {
            if matches!(result, Ok((Ok(_), false))) {
                p.answered();
            } else {
                p.fail();
            }
        }
        match result {
            Ok((reply, drained)) => {
                answer.complete(reply);
                if drained {
                    generation = None
                }
            }
            Err(why) => {
                answer.give(Err(format!("{}: {why}", call.source)));
                generation = None;
            }
        }
    }
}

#[cfg(all(feature = "signed-network", feature = "vulkan-canvas"))]
mod health {
    use super::*;
    type Close = futures_channel::mpsc::UnboundedSender<Result<(), String>>;

    #[derive(Default)]
    pub(super) struct State {
        answered: bool,
        ready: Option<futures_channel::oneshot::Sender<()>>,
        drawn: bool,
        failed: bool,
        retired: bool,
        close: Option<Close>,
    }

    #[derive(Clone, Default)]
    pub(crate) struct Probe(pub(super) Arc<Mutex<State>>);

    impl Probe {
        pub(super) fn retire(&self) {
            let mut state = self.0.lock().unwrap();
            state.retired = true;
            state.close.take();
            state.ready.take();
        }
        pub(crate) fn arm(&self, close: Close) {
            let mut state = self.0.lock().unwrap();
            if state.retired {
                return;
            }
            state.close = Some(close);
            if state.failed {
                Self::stop(&mut state)
            }
        }
        fn stop(state: &mut State) {
            if let Some(tx) = state.close.take() {
                let _ =
                    tx.unbounded_send(Err("The Linux query worker failed during startup.".into()));
            }
        }
        pub(super) fn fail(&self) {
            let mut state = self.0.lock().unwrap();
            state.failed = true;
            state.ready.take();
            Self::stop(&mut state);
        }
        fn update(&self, record: impl FnOnce(&mut State)) {
            let mut state = self.0.lock().unwrap();
            if state.failed || state.retired {
                return;
            }
            record(&mut state);
            if state.drawn && state.answered {
                if let Some(ready) = state.ready.take() {
                    let _ = ready.send(());
                }
            }
        }
        pub(super) fn answered(&self) {
            self.update(|state| state.answered = true);
        }
        pub(crate) fn when_ready(&self) -> futures_channel::oneshot::Receiver<()> {
            let (tx, rx) = futures_channel::oneshot::channel();
            self.update(|state| state.ready = Some(tx));
            rx
        }
        pub(crate) fn drawn(&self) {
            self.update(|state| state.drawn = true);
        }
        pub(crate) fn healthy(&self) -> bool {
            let mut state = self.0.lock().unwrap();
            state.close = None;
            !state.failed && !state.retired && state.answered && state.drawn
        }
    }
}
#[cfg(all(feature = "signed-network", feature = "vulkan-canvas"))]
pub(crate) use health::Probe;

#[cfg(test)]
#[path = "live_tests.rs"]
mod tests;
