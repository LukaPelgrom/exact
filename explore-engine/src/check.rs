use crate::{Boundary, CannotTake, Harness, HostPolicy, Prepared, Subject};
use exact_model::{
    Answer, Call, Command, DoorSubject, Life, Model, Observation, OwnerId, OwnerKind, PressMode,
    Response, Schedule, SyncCall, Ticket, Verdict, fixtures::Fixture,
};
use exact_plan::Value;
use std::collections::{BTreeMap, VecDeque};

#[derive(Debug, Default)]
pub struct Comparison {
    pub differences: Vec<Difference>,
    pub reference_cannot_take: Option<CannotTake>,
    pub engine_cannot_take: Option<CannotTake>,
    pub not_driven: Vec<(usize, &'static str)>,
    pub compared: usize,
    pub blocked_steps: usize,
}

#[derive(Debug)]
pub struct Difference {
    pub kind: String,
    pub step: usize,
    pub detail: String,
}

/// Deterministic fixture-projection oracle over `exact_model::Model<Fixture>`.
///
/// Tracks the concrete fixture channels (slot values, authored mutation slots,
/// zero-argument app calls, timer deadline, and rendered `p0/p1/p2/valid` row)
/// implied by the model's transitions without depending on `exact-runner`.
struct FixtureOracle {
    app: Fixture,
    host: HostPolicy,
    model: Model<Fixture>,
    observed: Observation,
    /// Model ticket -> (session, target slot or timer).
    bindings: BTreeMap<Ticket, (u64, OracleWork)>,
    /// Issued work waiting for model ticket release (e.g. ordered reads held behind a send).
    waiting: VecDeque<OracleWork>,
    /// Live occupied mutation targets or `"timer"` bitmask in the current session.
    occupied: u8,
    /// Current concrete slot strings matching `CoreEngine`'s turn write format.
    slots: BTreeMap<&'static str, String>,
    /// Whether the sender is mounted/visible (`visible` slot).
    visible: bool,
    /// Timer state (`serial`, `armed`).
    serial: i64,
    armed: bool,
    /// Mounted first sender owner (owner 3 after setup).
    mounted_owner: Option<OwnerId>,
    /// Whether the host is currently ended.
    ended: bool,
}

#[derive(Clone, Copy, Debug)]
enum OracleWork {
    Mutation { target: &'static str },
    Timer { serial: i64 },
}

fn occ_bit(slot: &str) -> u8 {
    match slot {
        "primary" => 1,
        "secondary" => 2,
        "again" => 4,
        "timer" => 8,
        _ => unreachable!("unknown fixture slot {slot}"),
    }
}

struct StepExpectation {
    verdict: Verdict,
    calls: Vec<(String, String, Vec<u8>)>,
    writes: BTreeMap<String, Vec<String>>,
    deadline: Option<u64>,
    content: String,
}

impl FixtureOracle {
    fn new(app: Fixture, host: HostPolicy) -> Self {
        let model = Model::new(app, 100, PressMode::Posted);
        let observed = model.observe();
        let mut oracle = Self {
            app,
            host,
            model,
            observed,
            bindings: BTreeMap::new(),
            waiting: VecDeque::new(),
            occupied: 0,
            slots: BTreeMap::new(),
            visible: true,
            serial: 0,
            armed: false,
            mounted_owner: None,
            ended: false,
        };
        oracle.reset_slots();
        oracle
    }

    fn reset_slots(&mut self) {
        self.slots.clear();
        for (k, v) in [
            ("p0", "0"),
            ("p1", "0"),
            ("p2", "0"),
            ("visible", "true"),
            ("divisor", "1"),
        ] {
            self.slots.insert(k, v.into());
        }
        self.visible = true;
        if self.app == Fixture::Timer {
            self.serial = 0;
            self.armed = false;
            for (k, v) in [
                ("serial", "0"),
                ("armed", "false"),
                ("timerValue", "1"),
                ("timerFailed", "false"),
                ("timerRefuse", "false"),
            ] {
                self.slots.insert(k, v.into());
            }
        } else if self.app != Fixture::Counter {
            for slot in ["primary", "secondary"] {
                self.slots.insert(slot, "null".into());
            }
            if matches!(self.app, Fixture::RetiredReply | Fixture::MutationRefetch) {
                self.slots.insert("again", "null".into());
            }
        }
        self.occupied = 0;
    }

    fn valid_value(&self) -> i64 {
        match self.app {
            Fixture::Counter | Fixture::Timer => 1,
            Fixture::RetiredReply | Fixture::MutationRefetch => 4,
            _ => 3,
        }
    }

    fn content(&self) -> String {
        if self.ended {
            return String::new();
        }
        let p0 = self.slots.get("p0").map_or("0", String::as_str);
        let p1 = self.slots.get("p1").map_or("0", String::as_str);
        let p2 = self.slots.get("p2").map_or("0", String::as_str);
        format!("{p0}/{p1}/{p2}/{}", self.valid_value())
    }

    fn deadline(&self) -> Option<u64> {
        (self.app == Fixture::Timer && !self.ended && self.visible && self.armed)
            .then_some(1.0_f64.to_bits())
    }

    fn can_step(
        &self,
        command: &Command,
    ) -> Result<Option<(Model<Fixture>, Response)>, CannotTake> {
        let preview = self.check_actions(command)?;
        let lacks = match command {
            Command::Suspend | Command::Resume => Some("oracle models running sessions only"),
            Command::Life {
                life: Life::HiddenPaused,
                ..
            } => Some("the fixture has no owner-pause input"),
            Command::Call {
                call: Call::Sync(SyncCall::Press),
                ..
            } => Some("the posted comparison drives posted presses only"),
            Command::Reload => Some("the fixture has no reload input"),
            Command::RestoreFrom(_) => Some("the fixture has no durable checkpoint import"),
            Command::Retire(owner)
            | Command::Life {
                owner,
                life: Life::Inactive | Life::Retired,
            } if !matches!(
                self.app,
                Fixture::Counter | Fixture::Timer | Fixture::Subscription
            ) && self
                .mounted_owner
                .is_some_and(|sender| descends_from(&self.observed, sender, *owner)) =>
            {
                Some(
                    "Contract work belongs to the mounted root; child unmount cannot retire its request",
                )
            }
            Command::Call {
                owner, action: 0, ..
            } if self.mounted_owner.is_some_and(|sender| sender != *owner)
                && owner_refusal(&self.observed, *owner).is_none() =>
            {
                Some("the fixture has one mounted sender bound to its requesting owner")
            }
            _ => None,
        };
        match lacks {
            Some(lacks) => Err(CannotTake {
                transition: command.to_text(),
                lacks: lacks.into(),
            }),
            None => Ok(preview),
        }
    }

    fn check_actions(
        &self,
        command: &Command,
    ) -> Result<Option<(Model<Fixture>, Response)>, CannotTake> {
        if self.ended
            || self.app == Fixture::Counter
            || !matches!(
                command,
                Command::Drain
                    | Command::Call {
                        call: Call::Sync(_),
                        ..
                    }
            )
        {
            return Ok(None);
        }
        let mut occupied = self.occupied;
        let mut preview = self.model.clone();
        let response = preview.step(command.clone());
        let actions = response
            .waited
            .iter()
            .enumerate()
            .map(|(index, waited)| (self.observed.queued[index].1, waited.verdict))
            .chain(std::iter::once((
                match command {
                    Command::Drain => self.observed.queued.first().map_or(2, |(_, a)| *a),
                    Command::Call { action, .. } => *action,
                    _ => unreachable!(),
                },
                response.verdict,
            )));
        for (action, verdict) in actions {
            if action > 1 || verdict != Verdict::Accepted {
                continue;
            }
            let slots: &[&str] = match (self.app, action) {
                (Fixture::Timer, _) => &["timer"],
                (Fixture::Overlap, 0) => &["primary", "secondary"],
                (Fixture::RetiredReply, 0) if occupied & occ_bit("primary") != 0 => &["again"],
                (Fixture::MutationRefetch, 1) if occupied & occ_bit("secondary") != 0 => &["again"],
                (_, 0) => &["primary"],
                _ => &["secondary"],
            };
            for slot in slots {
                let bit = occ_bit(slot);
                if occupied & bit != 0 {
                    return Err(CannotTake {
                        transition: command.to_text(),
                        lacks: "the native task or mutation supersedes its pending instance; the fixture asks for independent work".into(),
                    });
                }
                occupied |= bit;
            }
        }
        Ok(Some((preview, response)))
    }

    fn next_target(&self, primary: &'static str) -> &'static str {
        if self.occupied & occ_bit(primary) != 0 {
            "again"
        } else {
            primary
        }
    }

    fn disarm(&mut self, writes: &mut BTreeMap<String, Vec<String>>) {
        self.armed = false;
        self.occupied &= !occ_bit("timer");
        self.set_slot(writes, "armed", "false");
    }

    fn set_slot_bool(&mut self, w: &mut BTreeMap<String, Vec<String>>, k: &'static str, v: bool) {
        self.set_slot(w, k, if v { "true" } else { "false" });
    }

    fn apply_answer(&mut self, w: &mut BTreeMap<String, Vec<String>>, failed: bool, value: i64) {
        let (slot, delta) = if failed { ("p2", 1) } else { ("p0", value) };
        let next = self.slot_i64(slot) + delta;
        self.set_slot(w, slot, &next.to_string());
    }

    fn set_slot(&mut self, w: &mut BTreeMap<String, Vec<String>>, name: &'static str, value: &str) {
        if self.slots.get(name).map(String::as_str) != Some(value) {
            self.slots.insert(name, value.to_owned());
            w.entry(name.into()).or_default().push(value.to_owned());
        }
    }

    fn send_target(
        &mut self,
        target: &'static str,
        calls: &mut Vec<(String, String, Vec<u8>)>,
        issued: &mut Vec<OracleWork>,
    ) {
        let source = match (self.app, target) {
            (Fixture::MutationRefetch | Fixture::DurableOrdered, "primary")
            | (Fixture::Subscription, "secondary") => "mutate",
            _ => "reply",
        };
        let args = Value::list(vec![]).to_bytes();
        calls.push((target.into(), source.into(), args));
        self.occupied |= occ_bit(target);
        issued.push(OracleWork::Mutation { target });
    }

    fn apply_action(
        &mut self,
        action: u16,
        writes: &mut BTreeMap<String, Vec<String>>,
        calls: &mut Vec<(String, String, Vec<u8>)>,
        issued: &mut Vec<OracleWork>,
    ) {
        let p0 = self.slot_i64("p0");
        let p1 = self.slot_i64("p1");
        match (self.app, action) {
            (_, 2) => {}
            (Fixture::Counter, 0) => self.set_slot(writes, "p0", &(p0 + 1).to_string()),
            (Fixture::Counter, 3) => {
                // a3 writes p0 = before + 1 then p0 = before; net slot change is none.
            }
            (Fixture::Counter, 4) => self.set_slot(writes, "p0", &(p0 * 10 + 2).to_string()),
            (Fixture::Timer, 0 | 1) => {
                self.serial += 1;
                self.armed = true;
                self.occupied |= occ_bit("timer");
                let s = self.serial.to_string();
                self.set_slot(writes, "serial", &s);
                self.set_slot(writes, "armed", "true");
                issued.push(OracleWork::Timer {
                    serial: self.serial,
                });
            }
            (Fixture::RetiredReply, 0) => {
                self.send_target(self.next_target("primary"), calls, issued);
            }
            (Fixture::RetiredReply, 3) => self.send_target("primary", calls, issued),
            (Fixture::MutationRefetch, 0) => {
                self.set_slot(writes, "p1", &(p1 + 1).to_string());
                self.send_target("primary", calls, issued);
            }
            (Fixture::MutationRefetch, 1) => {
                self.send_target(self.next_target("secondary"), calls, issued);
            }
            (Fixture::Overlap, 0) => {
                self.send_target("primary", calls, issued);
                self.send_target("secondary", calls, issued);
            }
            (Fixture::RefusedCommit, 0) => {
                self.set_slot(writes, "p0", &(p0 + 1).to_string());
                self.send_target("primary", calls, issued);
            }
            (_, 0) => self.send_target("primary", calls, issued),
            (_, 1) => self.send_target("secondary", calls, issued),
            _ => {}
        }
    }

    fn slot_i64(&self, name: &str) -> i64 {
        self.slots
            .get(name)
            .and_then(|s| s.parse::<i64>().ok())
            .unwrap_or(0)
    }

    fn try_step(&mut self, command: Command) -> Result<StepExpectation, CannotTake> {
        let preview = self.can_step(&command)?;
        let before_session = self.observed.session;
        let before_refuse = self.observed.refuse_next;
        let before_queued = self.observed.queued.first().map(|&(_, action)| action);
        let before_owner_live = self
            .mounted_owner
            .map(|owner| owner_refusal(&self.observed, owner).is_none());
        let response = match preview {
            Some((next_model, resp)) => {
                self.model = next_model;
                resp
            }
            None => self.model.step(command.clone()),
        };
        let mut writes = BTreeMap::new();
        let mut calls = Vec::new();
        let mut issued = Vec::new();
        let mut verdict = response.verdict;

        match &command {
            Command::Create {
                kind: OwnerKind::Argument,
                ..
            } if verdict == Verdict::Accepted && self.mounted_owner.is_none() => {
                self.mounted_owner = response.observation.owners.last().map(|o| o.id);
            }
            Command::End if verdict == Verdict::Accepted => {
                self.ended = true;
                self.mounted_owner = None;
                if self.host == HostPolicy::Discard {
                    self.bindings.clear();
                }
                self.waiting.clear();
                self.occupied = 0;
            }
            Command::Restore if verdict == Verdict::Accepted => {
                self.ended = false;
                self.reset_slots();
                for (&name, value) in &self.slots {
                    writes.insert(name.into(), vec![value.clone()]);
                }
                if !response
                    .records
                    .last()
                    .is_none_or(|r| r.released.is_empty())
                {
                    // Cold engine does not replay persisted durable calls; model releases them.
                    verdict = Verdict::AppRefused;
                }
            }
            Command::Drain if verdict == Verdict::Accepted => {
                if let Some(action) = before_queued {
                    self.apply_action(action, &mut writes, &mut calls, &mut issued);
                }
            }
            Command::Deliver { ticket, completion } => {
                if !self.ended
                    && let Some(&(session, work)) = self.bindings.get(ticket)
                {
                    if session != before_session {
                        verdict = Verdict::WrongSession;
                    } else {
                        match work {
                            OracleWork::Mutation { target } => {
                                let bit = occ_bit(target);
                                if self.occupied & bit != 0 {
                                    if before_refuse {
                                        verdict = Verdict::CommitRefused;
                                        self.armed = false;
                                        self.occupied &= !occ_bit("timer");
                                    } else {
                                        self.occupied &= !bit;
                                        verdict = Verdict::Accepted;
                                        let (value, failed) = match completion.answer {
                                            Answer::Value(v) => (v, false),
                                            Answer::Failed(_) => (0, true),
                                        };
                                        let encoded = format!(
                                            "[{value},{},{failed},false]",
                                            completion.sequence
                                        );
                                        self.set_slot(&mut writes, target, &encoded);
                                        self.apply_answer(&mut writes, failed, value);
                                        if !failed {
                                            if self.app == Fixture::Subscription {
                                                let p1 = self.slot_i64("p1");
                                                let next = p1 * 10 + completion.sequence as i64 + 1;
                                                self.set_slot(&mut writes, "p1", &next.to_string());
                                            }
                                            if self.app == Fixture::MutationRefetch
                                                && target == "primary"
                                            {
                                                let next = self.next_target("secondary");
                                                self.send_target(next, &mut calls, &mut issued);
                                            }
                                        }
                                    }
                                }
                            }
                            OracleWork::Timer { serial } => {
                                if self.armed && self.visible && self.serial == serial {
                                    let (value, failed) = match completion.answer {
                                        Answer::Value(v) => (v, false),
                                        Answer::Failed(_) => (0, true),
                                    };
                                    self.set_slot(&mut writes, "timerValue", &value.to_string());
                                    self.set_slot_bool(&mut writes, "timerFailed", failed);
                                    self.set_slot_bool(&mut writes, "timerRefuse", before_refuse);
                                    if before_refuse {
                                        self.armed = false;
                                        self.occupied &= !occ_bit("timer");
                                        verdict = Verdict::CommitRefused;
                                    } else {
                                        verdict = Verdict::Accepted;
                                        self.disarm(&mut writes);
                                        self.apply_answer(&mut writes, failed, value);
                                    }
                                }
                            }
                        }
                    }
                }
            }
            Command::Drop(ticket) if verdict == Verdict::Dropped && !self.ended => {
                if let Some((session, work)) = self.bindings.remove(ticket)
                    && session == before_session
                {
                    match work {
                        OracleWork::Mutation { target } => {
                            let bit = occ_bit(target);
                            if self.occupied & bit != 0 {
                                self.occupied &= !bit;
                                self.set_slot(&mut writes, target, "null");
                            }
                        }
                        OracleWork::Timer { serial } if self.armed && self.serial == serial => {
                            self.disarm(&mut writes);
                        }
                        OracleWork::Timer { .. } => {}
                    }
                }
            }
            Command::Retire(_) | Command::Life { .. }
                if verdict == Verdict::Accepted && !self.ended =>
            {
                if let (Some(owner), Some(was_live)) = (self.mounted_owner, before_owner_live) {
                    let live = owner_refusal(&response.observation, owner).is_none();
                    if was_live != live {
                        self.visible = live;
                        self.set_slot_bool(&mut writes, "visible", live);
                        if !live && self.app == Fixture::Timer && self.armed {
                            self.disarm(&mut writes);
                        }
                        if !live && self.app == Fixture::Subscription {
                            self.occupied &= !occ_bit("primary");
                            self.set_slot(&mut writes, "primary", "null");
                        }
                    }
                }
            }
            _ => {}
        }

        self.waiting.extend(issued);
        if let Some(record) = response.records.last() {
            for &ticket in &record.released {
                if let Some(work) = self.waiting.pop_front() {
                    self.bindings
                        .insert(ticket, (response.observation.session, work));
                }
            }
        }
        self.observed = response.observation;
        Ok(StepExpectation {
            verdict,
            calls,
            writes,
            deadline: self.deadline(),
            content: self.content(),
        })
    }
}

fn descends_from(observation: &Observation, mut owner: OwnerId, ancestor: OwnerId) -> bool {
    loop {
        if owner == ancestor {
            return true;
        }
        match observation
            .owners
            .iter()
            .find(|row| row.id == owner)
            .and_then(|row| row.parent)
        {
            Some(parent) => owner = parent,
            None => return false,
        }
    }
}

fn owner_refusal(observation: &Observation, mut owner: OwnerId) -> Option<Verdict> {
    loop {
        let Some(row) = observation.owners.iter().find(|row| row.id == owner) else {
            return Some(Verdict::OwnerGone);
        };
        match row.life {
            Life::Retired => return Some(Verdict::OwnerGone),
            Life::Inactive => return Some(Verdict::OwnerInactive),
            Life::HiddenPaused => return Some(Verdict::OwnerPaused),
            Life::Active | Life::HiddenKept => {}
        }
        owner = row.parent?;
    }
}

impl Harness {
    pub fn compare(&self, prepared: &Prepared, schedule: &Schedule) -> Comparison {
        self.compare_on(prepared, schedule, self.subject(PressMode::Posted))
    }

    pub(crate) fn compare_on<E: Boundary>(
        &self,
        prepared: &Prepared,
        schedule: &Schedule,
        mut engine: Subject<'_, E>,
    ) -> Comparison {
        let mut report = Comparison::default();
        let mut oracle = FixtureOracle::new(prepared.app, prepared.host);
        for (step, command) in schedule.commands.iter().enumerate() {
            let expected = advance(&mut report.reference_cannot_take, || {
                oracle.try_step(command.clone())
            });
            let observed = advance(&mut report.engine_cannot_take, || {
                engine.try_step(command.clone())
            });
            let (Some(expected), Some(observed)) = (expected, observed) else {
                report.blocked_steps += 1;
                continue;
            };
            if let Some(reason) = engine.not_driven() {
                report.not_driven.push((step, reason));
            } else {
                report.compared += 1;
                let differences = &mut report.differences;
                let mut add = |kind: &str, detail: String| {
                    differences.push(Difference {
                        kind: kind.into(),
                        step,
                        detail,
                    });
                };
                // Drop runs the fixture's cancellation action. The model's transport
                // label distinguishes Drop from a delivered reply, while the action returns Accepted.
                let expected_verdict = if engine.dropped && expected.verdict == Verdict::Dropped {
                    Verdict::Accepted
                } else {
                    expected.verdict
                };
                if observed.verdict != expected_verdict {
                    add(
                        &format!("verdict/{expected_verdict:?}/{:?}", observed.verdict),
                        format!("oracle {expected_verdict:?}, engine {:?}", observed.verdict),
                    );
                }
                if let Some(host) = &engine.host {
                    let actual = &host.effects;
                    for (kind, detail) in [
                        unequal("calls", &expected.calls, &actual.calls),
                        unequal("writes", &expected.writes, &actual.writes),
                        unequal("deadlines", &expected.deadline, &actual.deadline),
                        unequal("content", &expected.content, &host.content),
                    ]
                    .into_iter()
                    .flatten()
                    {
                        add(kind, detail);
                    }
                }
            }
        }
        report
    }
}

fn advance<T>(
    blocked: &mut Option<CannotTake>,
    step: impl FnOnce() -> Result<T, CannotTake>,
) -> Option<T> {
    if blocked.is_some() {
        return None;
    }
    step().map_err(|reason| *blocked = Some(reason)).ok()
}

fn unequal<T: std::fmt::Debug + PartialEq>(
    kind: &'static str,
    expected: &T,
    actual: &T,
) -> Option<(&'static str, String)> {
    (expected != actual).then(|| (kind, format!("oracle {expected:?}, engine {actual:?}")))
}
