use exact_engine_api::*;
use exact_model::{Answer, Completion, State};
use exact_plan::Value;
use exact_scene::{Snapshot, Text};
use std::borrow::Cow;
use std::collections::BTreeMap;

/// The capabilities used after fixture construction.
///
/// ```compile_fail,E0599
/// use exact_explore_engine::Boundary;
/// fn read_private_slots(engine: &impl Boundary) {
///     engine.state(&["p0".into()]);
/// }
/// ```
pub trait Boundary: Engine + Calls + Deadlines + ShownInputs {}
impl<E: Engine + Calls + Deadlines + ShownInputs> Boundary for E {}

#[derive(Clone, Debug)]
pub(crate) enum Work<C> {
    Source(Call<C>),
    Clock { arm: ArmedDeadline, serial: u64 },
}

#[derive(Debug, Default)]
pub(crate) struct Effects {
    pub calls: Vec<(String, String, Vec<u8>)>,
    pub writes: BTreeMap<String, Vec<String>>,
    pub deadline: Option<u64>,
    /// Settled turns whose writes changed a rendered slot: the revisions they advance.
    pub changes: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TurnOutcome {
    pub verdict: Verdict,
    pub writes: Vec<(u16, i64)>,
}

pub(crate) struct Host<E: Boundary> {
    engine: E,
    shown: Snapshot,
    identity: ShownIdentity,
    pub(super) controls: BTreeMap<String, Node>,
    clock: bool,
    activity: SessionActivity,
    timer: Option<(u64, u64)>,
    pub content: String,
    pub turn: u64,
    pub effects: Effects,
}

impl<E: Boundary> Host<E> {
    pub(crate) fn new(mut engine: E, clock: bool) -> Self {
        engine.open("/").expect("open fixture");
        let identity = engine.shown_identity();
        let mut host = Self {
            engine,
            shown: Snapshot::default(),
            identity,
            controls: BTreeMap::new(),
            clock,
            activity: SessionActivity::Running,
            timer: None,
            content: String::new(),
            turn: 0,
            effects: Effects::default(),
        };
        host.present(false);
        host
    }

    pub(crate) fn post(&mut self, id: &str, text: Option<String>) -> Option<Verdict> {
        let &node = self.controls.get(id)?;
        let item = self.shown.item(node).expect("displayed control");
        let input = text.map_or(Event::Press { node }, |text| Event::Text { node, text });
        Some(self.engine.post_shown(
            self.identity,
            self.shown.header.revision,
            item.node.generation,
            input,
        ))
    }

    pub(crate) fn action(&mut self, action: u16, refuse: bool, second: bool) -> Option<Verdict> {
        let id: Cow<'static, str> = match (action, refuse, second) {
            (0, false, false) => Cow::Borrowed("Ask"),
            (0, false, true) => Cow::Borrowed("Ask again"),
            (0, true, true) => Cow::Borrowed("ask-again-refusing"),
            _ => Cow::Owned(format!("a{action}-{refuse}")),
        };
        self.post(&id, None)
    }

    pub(crate) fn control(&mut self, id: &str) -> Verdict {
        let posted = self.post(id, None).expect("authored fixture control");
        self.run_if_posted(posted)
    }

    pub(crate) fn post_activity(
        &mut self,
        activity: SessionActivity,
        post: fn(&mut E, SessionActivity) -> Verdict,
    ) -> Verdict {
        let verdict = post(&mut self.engine, activity);
        if verdict == Verdict::Accepted {
            self.activity = activity;
        }
        self.present(false);
        verdict
    }

    pub(crate) fn run(&mut self) -> Verdict {
        let verdict = self.engine.run();
        self.present(false);
        verdict
    }

    pub(crate) fn barrier(&mut self) -> Result<Vec<TurnOutcome>, Verdict> {
        self.engine.sync(Question::Find {
            test_id: "ask".into(),
        })?;
        Ok(self.present(true))
    }

    #[cfg(test)]
    pub(crate) fn barrier_verdicts(&mut self) -> Result<Vec<Verdict>, Verdict> {
        self.barrier()
            .map(|turns| turns.into_iter().map(|turn| turn.verdict).collect())
    }

    fn run_if_posted(&mut self, verdict: Verdict) -> Verdict {
        match verdict {
            Verdict::Queued => self.run(),
            verdict => verdict,
        }
    }

    pub(crate) fn deliveries(&mut self) -> Vec<Work<E::Capability>> {
        let calls = self.engine.take_calls();
        self.effects.calls = calls
            .iter()
            .map(|call| (call.target.clone(), call.source.clone(), call.args.clone()))
            .collect();
        let mut output: Vec<_> = calls.into_iter().map(Work::Source).collect();
        assert!(self.engine.take_work().is_empty(), "unexpected HTTP work");
        if self.clock && self.activity == SessionActivity::Running {
            let arm = self.current_arm();
            let timer = arm.map(|(arm, serial)| (arm.time.at_ms.to_bits(), serial));
            if timer != self.timer
                && let Some((arm, serial)) = arm
            {
                output.push(Work::Clock { arm, serial });
            }
            self.timer = timer;
        }
        self.effects.deadline = self.timer.map(|(due, _)| due);
        output
    }

    pub(crate) fn cancelled(&mut self) -> Vec<Ticket> {
        self.engine.take_cancelled()
    }

    fn current_arm(&mut self) -> Option<(ArmedDeadline, u64)> {
        let arm = self.engine.armed_deadline()?;
        let nodes = self.shown.reading_order();
        let serial = nodes
            .into_iter()
            .find_map(|node| self.shown.row::<Text>(node)?.1.strip_prefix("timer:"))
            .expect("timer fixture renders its serial");
        Some((arm, serial.parse().expect("timer serial")))
    }

    pub(crate) fn holds_timer(&mut self, work: &Work<E::Capability>) -> bool {
        let Work::Clock { arm, serial } = work else {
            return true;
        };
        self.current_arm()
            .is_some_and(|(current, id)| current.time.at_ms == arm.time.at_ms && id == *serial)
    }

    pub(crate) fn deliver(
        &mut self,
        work: &Work<E::Capability>,
        completion: Completion,
        refuse: bool,
        current: bool,
    ) -> Verdict {
        let (value, failed) = match completion.answer {
            Answer::Value(n) => (n, false),
            Answer::Failed(_) => (0, true),
        };
        match work {
            Work::Source(call) => {
                let answer = Value::record(vec![
                    Value::Number(value as f64),
                    Value::Number(completion.sequence as f64),
                    Value::Bool(failed),
                    Value::Bool(refuse),
                ]);
                let reply = Reply::Called(Ok(answer.to_bytes()));
                let verdict = self.engine.deliver(&call.capability, reply);
                self.present(false);
                verdict
            }
            Work::Clock { arm, .. } => {
                let mut captured = *arm;
                if self.activity == SessionActivity::Running && current && self.holds_timer(work) {
                    const IDS: [&str; 4] = [
                        "timer-false-false",
                        "timer-false-true",
                        "timer-true-false",
                        "timer-true-true",
                    ];
                    let id = IDS[usize::from(failed) * 2 + usize::from(refuse)];
                    let posted = self
                        .post(id, Some(value.to_string()))
                        .expect("authored payload control");
                    let configured = self.run_if_posted(posted);
                    if configured != Verdict::Accepted {
                        return configured;
                    }
                    // The authored configuration publishes another arm for the same task.
                    captured = self.current_arm().expect("configuration keeps the timer").0;
                }
                let posted = self.engine.post_deadline(captured, captured.time.at_ms);
                self.run_if_posted(posted)
            }
        }
    }

    pub(crate) fn state(&self) -> State {
        (0..)
            .zip(
                self.content
                    .split('/')
                    .take(3)
                    .map(|t| parse_slot(t).expect("fixture renders numeric slots")),
            )
            .collect()
    }

    fn present(&mut self, collect: bool) -> Vec<TurnOutcome> {
        let turns = self.engine.turns(self.turn);
        self.turn += turns.len() as u64;
        let mut outcomes = Vec::with_capacity(if collect { turns.len() } else { 0 });
        if !turns.is_empty() {
            let mut slots = [None; 3];
            if !self.content.is_empty() {
                for (dst, text) in slots.iter_mut().zip(self.content.split('/').take(3)) {
                    *dst = Some(parse_slot(text).expect("fixture renders numeric slots"));
                }
            }
            for turn in turns {
                let before = slots;
                let mut slot_writes = Vec::new();
                for write in turn.writes {
                    if let Some(Ok(key)) = write.slot.strip_prefix('p').map(str::parse::<u16>)
                        && let Some(value) = parse_slot(&write.value)
                    {
                        if collect {
                            slot_writes.push((key, value));
                        }
                        if let Some(slot) = slots.get_mut(usize::from(key)) {
                            *slot = Some(value);
                        }
                    }
                    self.effects
                        .writes
                        .entry(write.slot)
                        .or_default()
                        .push(write.value);
                }
                self.effects.changes += u64::from(slots != before);
                if collect {
                    outcomes.push(TurnOutcome {
                        verdict: turn.verdict,
                        writes: slot_writes,
                    });
                }
            }
        }
        if let Some(revision) = self.engine.take_revision().expect("take fixture revision") {
            let header = revision.header;
            self.shown.apply(&revision).expect("apply fixture revision");
            let ack = Acknowledgement::new(header.session, header.revision, header.generation);
            assert_eq!(self.engine.acknowledge(ack), Verdict::Accepted);
            self.controls.clear();
            self.content.clear();
            for node in self.shown.reading_order() {
                if self.shown.takes_input(node)
                    && let Some(name) = self.shown.name(node)
                {
                    self.controls.insert(name, node);
                }
                if let Some((_, text)) = self.shown.row::<Text>(node)
                    && text.split('/').count() == 4
                {
                    self.content.clone_from(text);
                }
            }
            assert!(!self.content.is_empty(), "fixture renders p0/p1/p2/valid");
        }
        outcomes
    }
}

fn parse_slot(text: &str) -> Option<i64> {
    let value: f64 = text.parse().ok()?;
    (value.fract() == 0.0 && (i64::MIN as f64..-(i64::MIN as f64)).contains(&value))
        .then_some(value as i64)
}
