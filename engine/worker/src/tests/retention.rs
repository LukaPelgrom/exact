use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};

fn flush(w: &Worker<BurstEngine>) {
    let _ = w.turns(0).unwrap();
}

struct BurstEngine {
    gate: Arc<(Mutex<bool>, Condvar)>,
    entered: mpsc::Sender<()>,
    url: String,
    url_reads: Arc<AtomicUsize>,
    rev: u64,
    pending_rev: Option<Revision>,
    pending_work: Vec<Work<u64>>,
    pending_cancelled: Vec<Ticket>,
    log: mpsc::Sender<String>,
}

impl BurstEngine {
    fn new(
        gate: Arc<(Mutex<bool>, Condvar)>,
        entered: mpsc::Sender<()>,
        log: mpsc::Sender<String>,
    ) -> Self {
        Self {
            gate,
            entered,
            url: "/initial".into(),
            url_reads: Default::default(),
            rev: 0,
            pending_rev: None,
            pending_work: Vec::new(),
            pending_cancelled: Vec::new(),
            log,
        }
    }

    fn wait_gate(&self) {
        let mut paused = self.gate.0.lock().unwrap();
        if *paused {
            let _ = self.entered.send(());
            while *paused {
                paused = self.gate.1.wait(paused).unwrap();
            }
        }
    }
}

impl Engine for BurstEngine {
    type Capability = u64;
    fn info(c: &u64) -> CapabilityInfo {
        CapabilityInfo {
            session: 1,
            generation: 1,
            owner: 1,
            ticket: *c,
            kind: exact_engine_api::Kind::OneShot,
        }
    }
    fn post(&mut self, event: Event) -> Verdict {
        self.wait_gate();
        match event {
            Event::Press { node } => {
                self.rev += 1;
                if node == 99 {
                    self.url = format!("/pressed/{}", self.rev);
                }
                if node == 77 {
                    for i in 0..80u64 {
                        self.pending_work.push(Work {
                            capability: i + 1,
                            target: "t".into(),
                            method: "GET".into(),
                            url: "https://example.invalid".into(),
                            headers: vec![],
                            body: vec![],
                            forced: false,
                            cacheable: false,
                        });
                        self.pending_cancelled.push(i + 1000);
                    }
                }
                let mut r = Revision::default();
                r.header.session = 1;
                r.header.revision = self.rev;
                r.header.generation = 1;
                self.pending_rev = Some(r);
                let _ = self.log.send(format!("press {node}"));
            }
            Event::Back => {
                let _ = self.log.send("back".into());
            }
            _ => {}
        }
        Verdict::Queued
    }
    fn run(&mut self) -> Verdict {
        Verdict::Accepted
    }
    fn sync(&mut self, _: Question) -> Result<Answered, Verdict> {
        Ok(Answered::Texts(vec![]))
    }
    fn deliver(&mut self, c: &u64, _: Reply) -> Verdict {
        let _ = self.log.send(format!("deliver {c}"));
        Verdict::Accepted
    }
    fn resize(&mut self, viewport: Viewport) -> Verdict {
        // A resize drains earlier navigation before it validates the sample.
        if viewport.width < 400. {
            self.url = "/compact".into();
            self.pending_rev = Some(Revision::default());
            if viewport.height < 0. {
                return Verdict::AppRefused;
            }
        }
        Verdict::Accepted
    }
    fn acknowledge(&mut self, a: Acknowledgement) -> Verdict {
        let _ = self.log.send(format!("ack {}", a.revision));
        Verdict::Accepted
    }
    fn refuse(&mut self, _: Acknowledgement) -> Verdict {
        Verdict::Accepted
    }
    fn open(&mut self, url: &str) -> Result<String, Refusal> {
        self.url = url.into();
        Ok(self.url.clone())
    }
    fn take_revision(&mut self) -> Result<Option<Revision>, String> {
        Ok(self.pending_rev.take())
    }
    fn take_work(&mut self) -> Vec<Work<u64>> {
        std::mem::take(&mut self.pending_work)
    }
    fn take_cancelled(&mut self) -> Vec<Ticket> {
        std::mem::take(&mut self.pending_cancelled)
    }
    fn url(&self) -> String {
        self.url_reads.fetch_add(1, Ordering::Relaxed);
        self.url.clone()
    }
    fn turns(&self, _: u64) -> Vec<Turn> {
        vec![]
    }
}

#[test]
fn mailbox_drain_into_matches_drain_and_trims_after_burst() {
    let gate = Arc::new((Mutex::new(false), Condvar::new()));
    let (entered_tx, _entered_rx) = channel();
    let (log_tx, _log_rx) = channel();
    let gate_c = gate.clone();
    let worker = Worker::start(
        128,
        move || BurstEngine::new(gate_c, entered_tx, log_tx),
        || {},
    )
    .unwrap();
    let mailbox = worker.mailbox();
    flush(&worker);

    let mut reusable = Published::default();
    mailbox.drain_into(&mut reusable);

    worker.post(Event::Press { node: 77 }).unwrap();
    for _ in 0..80 {
        worker.post(Event::Back).unwrap();
    }
    flush(&worker);

    mailbox.drain_into(&mut reusable);
    assert_eq!(
        reusable
            .revision
            .as_ref()
            .unwrap()
            .as_ref()
            .unwrap()
            .header
            .revision,
        1
    );
    assert!(reusable.revision_through > 0);
    assert_eq!(reusable.work.len(), 80);
    assert_eq!(reusable.cancelled.len(), 80);
    assert!(reusable.notifications.len() >= 81);
    assert!(reusable.work.capacity() > PUBLISHED_TRIM_HIGH_WATER);
    assert!(reusable.cancelled.capacity() > PUBLISHED_TRIM_HIGH_WATER);
    assert!(reusable.notifications.capacity() > PUBLISHED_TRIM_HIGH_WATER);

    // Draining a quiet turn returns trimmed reusable buffers to the mailbox and
    // swaps empty buffers out without retaining the burst high-water mark.
    worker.post(Event::Back).unwrap();
    flush(&worker);
    mailbox.drain_into(&mut reusable);
    // Second drain swaps the trimmed buffers back into `reusable`.
    worker.post(Event::Back).unwrap();
    flush(&worker);
    mailbox.drain_into(&mut reusable);
    assert!(
        reusable.work.capacity() <= PUBLISHED_TRIM_HIGH_WATER,
        "work capacity stayed bloated: {}",
        reusable.work.capacity()
    );
    assert!(
        reusable.cancelled.capacity() <= PUBLISHED_TRIM_HIGH_WATER,
        "cancelled capacity stayed bloated: {}",
        reusable.cancelled.capacity()
    );
    assert!(
        reusable.notifications.capacity() <= PUBLISHED_TRIM_HIGH_WATER,
        "notifications capacity stayed bloated: {}",
        reusable.notifications.capacity()
    );
    worker.stop_and_join();
}

#[test]
fn worker_queue_reclaims_burst_capacity_after_drain() {
    let gate = Arc::new((Mutex::new(true), Condvar::new()));
    let (entered_tx, entered_rx) = channel();
    let (log_tx, _log_rx) = channel();
    let gate_c = gate.clone();
    let worker = Worker::start(
        256,
        move || BurstEngine::new(gate_c, entered_tx, log_tx),
        || {},
    )
    .unwrap();

    // First post blocks inside the engine while we queue a burst > 2 * QUEUE_TRIM_HIGH_WATER.
    worker.post(Event::Press { node: 1 }).unwrap();
    entered_rx.recv_timeout(Duration::from_secs(2)).unwrap();
    for _ in 0..160 {
        worker.post(Event::Back).unwrap();
    }
    let burst_cap = worker.mailbox.shared.state.lock().unwrap().queue.capacity();
    assert!(
        burst_cap > QUEUE_TRIM_HIGH_WATER * 2,
        "burst cap={burst_cap}"
    );

    *gate.0.lock().unwrap() = false;
    gate.1.notify_all();
    flush(&worker);

    let after_large = worker.mailbox.shared.state.lock().unwrap().queue.capacity();
    assert!(
        after_large <= QUEUE_TRIM_HIGH_WATER,
        "queue did not trim after large burst: cap={after_large}"
    );

    // Verify medium-burst (32 < cap <= 64) hysteresis trim after QUEUE_TRIM_IDLE_TURNS quiet turns.
    *gate.0.lock().unwrap() = true;
    worker.post(Event::Press { node: 2 }).unwrap();
    entered_rx.recv_timeout(Duration::from_secs(2)).unwrap();
    for _ in 0..48 {
        worker.post(Event::Back).unwrap();
    }
    let mid_cap = worker.mailbox.shared.state.lock().unwrap().queue.capacity();
    assert!(mid_cap > QUEUE_TRIM_HIGH_WATER && mid_cap <= 2 * QUEUE_TRIM_HIGH_WATER);
    *gate.0.lock().unwrap() = false;
    gate.1.notify_all();
    flush(&worker);
    assert_eq!(
        worker.shared.state.lock().unwrap().queue.capacity(),
        mid_cap
    );
    for _ in 0..QUEUE_TRIM_IDLE_TURNS {
        worker.post(Event::Back).unwrap();
        flush(&worker);
    }
    let after_mid = worker.mailbox.shared.state.lock().unwrap().queue.capacity();
    assert!(
        after_mid <= QUEUE_TRIM_HIGH_WATER,
        "queue did not trim after idle hysteresis: cap={after_mid}"
    );
    worker.stop_and_join();
}

#[test]
fn deliver_or_push_fast_path_and_backpressure_match_deliver_pending() {
    let h = harness(4, true, Seed::None);
    let mut pending = VecDeque::new();

    // Fast path when queue has space and pending is empty leaves pending untouched.
    h.worker
        .deliver_or_push(&mut pending, Some((10, Reply::Called(Ok(vec![10])))))
        .unwrap();
    assert!(pending.is_empty());
    barrier(&h.worker);
    assert_eq!(h.log.try_iter().collect::<Vec<_>>(), ["deliver 10"]);

    // Hold the worker busy so queue fills up to the settlement-slot boundary.
    h.worker.post(Event::Back).unwrap();
    h.entered.recv_timeout(Duration::from_secs(2)).unwrap();
    for i in 1..=4u64 {
        h.worker
            .deliver_or_push(&mut pending, Some((i, Reply::Called(Ok(vec![i as u8])))))
            .unwrap();
    }
    let settlement = h.worker.acknowledge(ack(7));
    h.release.send(()).unwrap();
    assert!(settlement.is_ok());
    assert_eq!(pending.len(), 2);
    assert_eq!(pending.front(), Some(&(3, Reply::Called(Ok(vec![3])))));
    h.wakes.recv_timeout(Duration::from_secs(2)).unwrap();
    barrier(&h.worker);
    assert!(h.worker.drain().revision.unwrap().is_none());

    // Passing a new reply while pending is non-empty preserves FIFO order.
    h.worker
        .deliver_or_push(&mut pending, Some((5, Reply::Called(Ok(vec![5])))))
        .unwrap();
    assert!(pending.is_empty());
    barrier(&h.worker);
    assert_eq!(
        h.log.try_iter().collect::<Vec<_>>(),
        [
            "Back",
            "deliver 1",
            "deliver 2",
            "ack 7",
            "deliver 3",
            "deliver 4",
            "deliver 5"
        ]
    );

    // Capacity < 2 refuses without mutating pending.
    let small = harness(1, false, Seed::None);
    assert_eq!(
        small
            .worker
            .deliver_or_push(&mut pending, Some((9, Reply::Called(Ok(vec![]))))),
        Err(Verdict::QueueFull)
    );
    assert!(pending.is_empty());

    // Stopped worker returns Ended.
    h.worker.mailbox.shared.state.lock().unwrap().stopping = true;
    assert_eq!(
        h.worker
            .deliver_or_push(&mut pending, Some((9, Reply::Called(Ok(vec![]))))),
        Err(Verdict::Ended)
    );
}

#[test]
fn url_updates_on_navigation_and_persists_across_acks_and_resizes() {
    let gate = Arc::new((Mutex::new(false), Condvar::new()));
    let (entered_tx, _entered_rx) = channel();
    let (log_tx, _log_rx) = channel();
    let engine = BurstEngine::new(gate, entered_tx, log_tx);
    let reads = engine.url_reads.clone();
    let worker = Worker::start(16, move || engine, || {}).unwrap();
    let mailbox = worker.mailbox();
    flush(&worker);
    assert_eq!(mailbox.url().as_deref(), Some("/initial"));

    worker.open("/docs").unwrap();
    flush(&worker);
    assert_eq!(mailbox.url().as_deref(), Some("/docs"));

    let before = reads.load(Ordering::Relaxed);
    worker.acknowledge(ack(1)).unwrap();
    worker.refuse(ack(1)).unwrap();
    flush(&worker);
    assert_eq!(reads.load(Ordering::Relaxed), before);
    worker
        .resize(Viewport {
            width: 800.,
            height: 600.,
            font: 16.,
        })
        .unwrap();
    let _ = worker.turns(0).unwrap();
    assert_eq!(mailbox.url().as_deref(), Some("/docs"));

    worker.post(Event::Press { node: 99 }).unwrap();
    flush(&worker);
    assert_eq!(mailbox.url().as_deref(), Some("/pressed/1"));
    worker.stop_and_join();
}

#[test]
fn resize_publishes_the_url_after_draining_input() {
    for height in [600., -1.] {
        let gate = Arc::new((Mutex::new(false), Condvar::new()));
        let (wake, ready) = channel();
        let worker = Worker::start(
            4,
            move || BurstEngine::new(gate, channel().0, channel().0),
            move || {
                let _ = wake.send(());
            },
        )
        .unwrap();
        worker
            .resize(Viewport {
                width: 320.,
                height,
                font: 16.,
            })
            .unwrap();
        ready.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(worker.url().as_deref(), Some("/compact"));
    }
}

#[test]
fn a_delivery_batch_can_empty_and_trim_the_queue_before_the_next_input() {
    let gate = Arc::new((Mutex::new(false), Condvar::new()));
    let (log, received) = channel();
    let worker =
        Worker::start(256, move || BurstEngine::new(gate, channel().0, log), || {}).unwrap();
    let mut replies = (0..160).map(|id| (id, Reply::Called(Ok(vec![])))).collect();
    worker.deliver_pending(&mut replies).unwrap();
    assert!(replies.is_empty());
    for id in 0..160 {
        assert_eq!(
            received.recv_timeout(Duration::from_secs(5)).unwrap(),
            format!("deliver {id}")
        );
    }
    let capacity = worker.shared.state.lock().unwrap().queue.capacity();
    assert!(
        capacity <= QUEUE_TRIM_HIGH_WATER,
        "retained {capacity} slots"
    );
}
