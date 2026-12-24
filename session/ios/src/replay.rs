use super::*;
use exact_apple_tool::calls_wire::{AppCallExchange, AppCallRequest};
use exact_engine_api::{Call, Reply};
use exact_session_host::{
    same_request, Applied, HostedCalls, Reopened, ReplayCheck, ReplayPoint, ScrollPosition,
    Through, Verdict, Work,
};

type Request = Work<CapabilityInfo>;
pub(super) type Reached = (String, Vec<Request>);
pub(super) type PendingCalls = BTreeMap<Ticket, Call<CapabilityInfo>>;

#[cfg(test)]
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum CheckpointSeed {
    #[default]
    None,
    ChangeReply,
    Abort,
    Scan,
}

#[cfg(test)]
#[derive(Default)]
pub(super) struct CheckpointProbe {
    pub seed: std::sync::Mutex<CheckpointSeed>,
    pub points: std::sync::atomic::AtomicUsize,
    pub entries: std::sync::atomic::AtomicUsize,
}

#[cfg(test)]
use std::sync::atomic::Ordering::Relaxed;

pub(super) enum CheckpointEdit {
    Rebuilt {
        source: Option<String>,
        design: Option<String>,
        input: Option<BuildInput>,
    },
    Kept {
        publication: KeptPublication,
        design: String,
    },
}

impl CheckpointEdit {
    fn kept(&self) -> Option<&KeptPublication> {
        match self {
            Self::Kept { publication, .. } => Some(publication),
            Self::Rebuilt { .. } => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Outcome {
    Open(String),
    Input(Verdict, Through),
    Scroll(ScrollPosition, Through),
    Clock(f64),
    Cancelled(Vec<Ticket>),
    Reply(Verdict),
    #[cfg(test)]
    Build,
}

impl Outcome {
    fn read(record: &Record, answer: &Answered) -> Option<Self> {
        if !answer.admits_event() {
            return None;
        }
        Some(match (record, answer) {
            (Record::Open(_), Answered::Opened(Ok(url))) => Self::Open(url.clone()),
            (
                Record::Press(_) | Record::Type { .. } | Record::Back,
                Answered::Input { verdict, through },
            ) => Self::Input(*verdict, through.clone()),
            (Record::Scroll { .. }, Answered::Scrolled { position, through }) => {
                Self::Scroll(*position, through.clone())
            }
            (Record::Clock { .. }, Answered::Clocked { now_ms }) => Self::Clock(*now_ms),
            (Record::Cancelled, Answered::Cancelled(tickets)) => Self::Cancelled(tickets.clone()),
            (Record::Reply { .. }, answer) => Self::Reply(answer.reply_verdict()?),
            _ => return None,
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Entry {
    Record(Recorded),
    SecureType,
    AppCall(Call<CapabilityInfo>, Reply, Verdict),
}

#[cfg(test)]
impl Entry {
    pub(super) fn journaled_build() -> Self {
        Self::Record(Recorded {
            record: Record::Build,
            outcome: Outcome::Build,
            request: None,
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Recorded {
    record: Record,
    outcome: Outcome,
    request: Option<Request>,
}

pub(super) fn compare(
    (url, work): &Reached,
    (new_url, new_work): &Reached,
) -> Result<(), Box<Diagnostic>> {
    if url != new_url {
        return Err(refused(format!(
            "the edit changes the final URL from {url:?} to {new_url:?}"
        )));
    }
    if work.len() != new_work.len() || !work.iter().zip(new_work).all(|(a, b)| same_request(a, b)) {
        return Err(refused("the edit changes the final outstanding work"));
    }
    Ok(())
}

fn remember_calls(available: &mut PendingCalls, batch: AppCallExchange) {
    available.extend(
        batch
            .released
            .into_iter()
            .map(|call| (call.capability.ticket, call)),
    );
    for ticket in batch.cancelled {
        available.remove(&ticket);
    }
}

impl Ios {
    pub(super) fn record_event(
        &mut self,
        mut record: Record,
    ) -> Result<(Answered, JournalDisposition), Box<Diagnostic>> {
        if self.live || matches!(record, Record::OpenLive(_)) {
            if !self.journal.is_empty() {
                return Err(refused(
                    "Close the replayable host before opening on live time.",
                ));
            }
            if let Record::Open(url) = record {
                record = Record::OpenLive(url);
            }
            let answer = self.exchange(&record);
            if matches!(answer, Ok(Answered::Opened(Ok(_)))) {
                self.live = true;
                self.open_reused = Some(self.open_reused.is_some());
            } else if !self.live {
                // Clock setup precedes routing. Only a fresh listener can safely retry.
                self.stream = None;
            }
            return Ok((answer?, JournalDisposition::Omit));
        }
        if matches!(record, Record::Open(_)) {
            let answer = self.open_event(&record)?;
            if matches!(answer, Answered::Opened(Ok(_))) {
                // A style or token replay presents the accepted candidate before any new open.
                let already_presented = self.active.is_some() && !self.reinstalled;
                self.open_reused = Some(self.open_reused.is_some() || already_presented);
            }
            self.remember_event(record, &answer, None);
            return Ok((answer, JournalDisposition::Keep));
        }
        if let Record::Reply { capability, .. } = &mut record {
            if let Some((old, current)) = self.restored_capabilities.get(&capability.ticket) {
                if capability == old {
                    *capability = current.clone();
                }
            }
        }
        let request = match &record {
            Record::Reply { capability, .. } => self
                .work()?
                .into_iter()
                .find(|row| &row.capability == capability),
            _ => None,
        };
        let (mut answer, captured) = if matches!(&record, Record::Type { .. }) {
            self.exchange_wire_captured(&serde_json::to_value(&record).map_err(refused)?)?
        } else {
            (self.exchange(&record)?, None)
        };
        if let Answered::Requests(work) = &mut answer {
            for row in work {
                if let Some((old, current)) = self.restored_capabilities.get(&row.capability.ticket)
                {
                    if current == &row.capability {
                        row.capability = old.clone();
                    }
                }
            }
        }
        let disposition = match (record, captured, &answer) {
            (
                Record::Type { .. },
                Some(true),
                Answered::Input {
                    verdict: Verdict::Accepted,
                    ..
                },
            ) => {
                self.journal.push(Entry::SecureType);
                JournalDisposition::SecureType
            }
            (Record::Type { .. }, Some(true), _) => JournalDisposition::Omit,
            (Record::Type { .. }, None, _) => {
                return Err(refused(
                    "resident type omitted its capture policy; rebuild the development app",
                ))
            }
            (record, _, _) => {
                self.remember_event(record, &answer, request);
                JournalDisposition::Keep
            }
        };
        Ok((answer, disposition))
    }

    fn open_event(&mut self, record: &Record) -> Result<Answered, Box<Diagnostic>> {
        let started = !self.journal.is_empty();
        let previous = started.then(|| self.reached()).transpose()?;
        let at = self.at;
        let mut answer = self.exchange(record);
        if let Err(error) = &mut answer {
            #[cfg(test)]
            if self.seed == "leaves-refused-open" {
                return answer;
            }
            if error.id == ids::SESSION_REFUSED.name && self.stream.is_some() {
                // A refused frame can follow a committed navigation. Opening the old URL
                // runs the handler again, and the journal has no secure text to replay.
                if self.journal.contains(&Entry::SecureType) {
                    self.stream = None;
                    error.message.push_str(
                        ". Automatic recovery failed after secure input. To continue, reopen a checkpoint before the first secure edit.",
                    );
                } else if let Err(recovery) = self.restore_open(previous) {
                    self.stream = None;
                    self.at = at;
                    return Err(refused(format!(
                        "{}; recovery failed: {}; reopen the checkpoint",
                        error.message, recovery.message
                    )));
                }
            }
        }
        answer
    }

    fn remember_event(&mut self, record: Record, answer: &Answered, request: Option<Request>) {
        if let Some(outcome) = Outcome::read(&record, answer) {
            self.journal.push(Entry::Record(Recorded {
                record,
                outcome,
                request,
            }));
        }
    }

    fn restore_open(&mut self, previous: Option<Reached>) -> Result<(), Box<Diagnostic>> {
        self.stop().map_err(refused)?;
        fs::remove_file(&self.socket).map_err(refused)?;
        self.start().map_err(refused)?;
        let Some(previous) = previous else {
            return Ok(());
        };
        let journal = std::mem::take(&mut self.journal);
        let publications = std::mem::take(&mut self.kept_publications);
        let restored = self.play_events(&journal, publications.iter(), |_, _, _| Ok(()));
        self.journal = journal;
        self.kept_publications = publications;
        let pending = restored?;
        let reached = self.reached()?;
        compare(&previous, &reached)?;
        let mut capabilities = BTreeMap::new();
        for (old, current) in previous.1.into_iter().zip(reached.1) {
            let ticket = old.capability.ticket;
            if current.capability.ticket != ticket {
                return Err(refused(
                    "replay released outstanding requests in a different order",
                ));
            }
            let logical = self
                .restored_capabilities
                .get(&ticket)
                .filter(|(_, actual)| actual == &old.capability)
                .map_or(old.capability, |(logical, _)| logical.clone());
            capabilities.insert(ticket, (logical, current.capability));
        }
        self.restored_capabilities = capabilities;
        self.adopt_calls(pending);
        Ok(())
    }

    fn work(&mut self) -> Result<Vec<Request>, Box<Diagnostic>> {
        let Answered::Requests(work) = self.exchange(&Record::Requests)? else {
            return Err(refused("app did not answer its outstanding work"));
        };
        Ok(work)
    }

    pub(super) fn reached(&mut self) -> Result<Reached, Box<Diagnostic>> {
        let Answered::Url(url) = self.exchange(&Record::Url)? else {
            return Err(refused("app did not answer its URL"));
        };
        Ok((url, self.work()?))
    }

    fn replay_answer(&mut self, record: &Record) -> Result<Answered, Box<Diagnostic>> {
        let answer = self.exchange(record)?;
        #[cfg(test)]
        let answer = super::typed_tests::replay_answer(answer, &self.seed);
        Ok(answer)
    }

    pub(super) fn play(
        &mut self,
        journal: &[Entry],
        after: impl FnMut(&mut Self, &Record, &Answered) -> Result<(), Box<Diagnostic>>,
    ) -> Result<PendingCalls, Box<Diagnostic>> {
        self.play_events(journal, std::iter::empty(), after)
    }

    fn play_events<'a>(
        &mut self,
        journal: &[Entry],
        publications: impl Iterator<Item = &'a KeptPublication>,
        mut after: impl FnMut(&mut Self, &Record, &Answered) -> Result<(), Box<Diagnostic>>,
    ) -> Result<PendingCalls, Box<Diagnostic>> {
        let mut publications = publications.peekable();
        let mut calls = BTreeMap::new();
        for (point, entry) in std::iter::once(None)
            .chain(journal.iter().map(Some))
            .enumerate()
        {
            #[cfg(test)]
            if let (Some(_), Some(probe)) = (entry, self.checkpoint_probe()) {
                probe.entries.fetch_add(1, Relaxed);
            }
            match entry {
                Some(Entry::Record(record)) => self.play_record(point - 1, record, &mut after)?,
                Some(Entry::SecureType) => return Err(refused(format!(
                    "replay event {} is secure field input and cannot be replayed; reopen a checkpoint before it",
                    point - 1,
                ))),
                Some(Entry::AppCall(call, reply, verdict)) => {
                    self.play_call(call, reply, *verdict, &mut calls)?;
                }
                None => {}
            }
            while let Some(kept) = publications.next_if(|kept| kept.point == point) {
                let answer = self.exchange_wire(&kept.wire)?;
                if !matches!(answer, Answered::TokenSet(Applied::Kept)) {
                    return Err(refused(
                        "replay did not restore the accepted token publication",
                    ));
                }
            }
        }
        if self.carrier.is_some() {
            remember_calls(&mut calls, self.call_exchange(AppCallRequest::Take)?);
        }
        Ok(calls)
    }

    fn play_record(
        &mut self,
        index: usize,
        entry: &Recorded,
        after: &mut impl FnMut(&mut Self, &Record, &Answered) -> Result<(), Box<Diagnostic>>,
    ) -> Result<(), Box<Diagnostic>> {
        let rebound;
        let record = match &entry.record {
            Record::Reply { capability, reply } => {
                let ticket = capability.ticket;
                let missing = || {
                    refused(format!(
                        "replay event {index} cannot match recorded request {ticket}"
                    ))
                };
                let request = entry.request.as_ref().ok_or_else(missing)?;
                let Answered::Requests(work) = self.replay_answer(&Record::Requests)? else {
                    return Err(missing());
                };
                let fresh = work
                    .into_iter()
                    .find(|row| row.capability.ticket == ticket && same_request(request, row))
                    .ok_or_else(missing)?;
                rebound = Record::Reply {
                    capability: fresh.capability,
                    reply: reply.clone(),
                };
                &rebound
            }
            record => record,
        };
        let answer = self.replay_answer(record)?;
        after(self, record, &answer)?;
        if Outcome::read(record, &answer).as_ref() != Some(&entry.outcome) {
            return Err(refused(format!(
                "replay event {index} returned {answer:?}. Expected {:?}",
                entry.outcome
            )));
        }
        Ok(())
    }

    fn play_call(
        &mut self,
        old: &Call<CapabilityInfo>,
        reply: &Reply,
        verdict: Verdict,
        available: &mut PendingCalls,
    ) -> Result<(), Box<Diagnostic>> {
        let take = self.call_exchange(AppCallRequest::Take)?;
        remember_calls(available, take);
        let fresh = available
            .remove(&old.capability.ticket)
            .filter(|fresh| {
                fresh.target == old.target && fresh.source == old.source && fresh.args == old.args
            })
            .ok_or_else(|| {
                refused(format!(
                    "replay could not match app call {} to {}",
                    old.capability.ticket, old.source
                ))
            })?;
        #[cfg(test)]
        let changed;
        #[cfg(test)]
        let reply = if old.source == "nearest"
            && self
                .checkpoint_probe()
                .is_some_and(|probe| *probe.seed.lock().unwrap() == CheckpointSeed::ChangeReply)
        {
            changed = Reply::Called(Ok(exact_plan::Value::record(vec![
                exact_plan::Value::from("Station near Hello First 19"),
            ])
            .to_bytes()));
            &changed
        } else {
            reply
        };
        let next = self.call_exchange(AppCallRequest::Deliver {
            capability: fresh.capability,
            reply: reply.clone(),
        })?;
        if next.verdict != Some(verdict) {
            return Err(refused(format!(
                "replay app call {} to {} returned {:?}, expected {verdict:?}",
                old.capability.ticket, old.source, next.verdict
            )));
        }
        remember_calls(available, next);
        Ok(())
    }
}

impl HostedCalls for Ios {
    fn set_wake(&mut self, wake: Option<exact_session_host::HostWake>) {
        self.set_carrier_wake(wake);
    }

    fn wake(&mut self) -> Result<(), String> {
        self.carrier_notice()
    }

    fn replay_point(&self) -> ReplayPoint {
        #[cfg(test)]
        if let Some(probe) = self.checkpoint_probe() {
            probe.points.fetch_add(1, Relaxed);
        }
        ReplayPoint {
            events: self.journal.len(),
            edits: self.edits.len(),
            answer: self.carrier.as_ref().map_or(0, |carrier| carrier.answer),
            pending_calls: self.carrier.as_ref().is_some_and(carrier::Carrier::pending),
        }
    }

    fn observe(&mut self) -> Result<Reopened, String> {
        let (url, work) = self.reached().map_err(|error| error.message)?;
        Ok(Reopened {
            at: self.at,
            url,
            work,
        })
    }

    fn reopen(&mut self, point: ReplayPoint, check: ReplayCheck<'_>) -> Result<Reopened, String> {
        if self.live {
            return Err("The live iOS host has no replay checkpoints.".into());
        }
        if point.events > self.journal.len() || point.edits > self.edits.len() {
            return Err("the iOS journal no longer holds this checkpoint".into());
        }
        if point.pending_calls {
            return Err(
                "the iOS checkpoint has outstanding app calls; reopen a settled checkpoint".into(),
            );
        }
        #[cfg(test)]
        if let Some(probe) = self.checkpoint_probe() {
            if *probe.seed.lock().unwrap() == CheckpointSeed::Scan {
                for entry in &self.journal {
                    std::hint::black_box(entry);
                    probe.entries.fetch_add(1, Relaxed);
                }
            }
        }
        let mut edits = std::mem::take(&mut self.edits);
        let mut journal = std::mem::take(&mut self.journal);
        let result = self.reopen_prefix(
            point,
            check,
            &journal[..point.events],
            &edits[..point.edits],
        );
        if result.is_ok() {
            edits.truncate(point.edits);
            journal.truncate(point.events);
        }
        self.edits = edits;
        self.journal = journal;
        result.map_err(|error| error.message)
    }
}

impl Ios {
    #[cfg(test)]
    pub(super) fn checkpoint_probe(&self) -> Option<&CheckpointProbe> {
        self.carrier.as_ref()?.probe.as_deref()
    }

    fn reopen_prefix(
        &mut self,
        point: ReplayPoint,
        check: ReplayCheck<'_>,
        journal: &[Entry],
        edits: &[CheckpointEdit],
    ) -> Result<Reopened, Box<Diagnostic>> {
        let private_source = self.captured_source().map_err(refused)?;
        let (mut source, mut design, mut input) = (None, None, None);
        let mut kept = edits;
        if let Some(index) = edits
            .iter()
            .rposition(|edit| matches!(edit, CheckpointEdit::Rebuilt { .. }))
        {
            let CheckpointEdit::Rebuilt {
                source: text,
                design: tokens,
                input: change,
            } = &edits[index]
            else {
                unreachable!("found a rebuilt publication")
            };
            (source, design, input) = (text.as_ref(), tokens.as_ref(), change.clone());
            kept = &edits[index + 1..];
        }
        let product = self
            .replacement(
                &private_source,
                source.map(String::as_str),
                design.map(String::as_str),
                input,
            )
            .map_err(refused)?;
        let mut opens = 0;
        let reopened = self.with_candidate(product, |candidate, _| {
            let pending = candidate.play_events(
                journal,
                kept.iter().filter_map(CheckpointEdit::kept),
                |_host, record, _| {
                    if matches!(record, Record::Open(_)) {
                        opens += 1;
                        #[cfg(test)]
                        if _host.checkpoint_probe().is_some_and(|probe| {
                            *probe.seed.lock().unwrap() == CheckpointSeed::Abort
                        }) {
                            return Err(refused("checkpoint replay aborted after accepted open"));
                        }
                    }
                    Ok(())
                },
            )?;
            if let Some(call) = pending.values().next() {
                return Err(refused(format!(
                    "checkpoint replay has an unrecorded outstanding app call to {}",
                    call.source
                )));
            }
            candidate.exchange(&Record::Cancelled)?;
            let (url, work) = candidate.reached()?;
            (check.reached)(url.clone(), &work).map_err(refused)?;
            for (_, id, expected) in check.texts {
                let answer = candidate.exchange(&Record::Texts(id.clone()))?;
                if !matches!(&answer, Answered::Texts(texts) if texts == expected) {
                    return Err(refused(format!(
                        "checkpoint replay reaches {id:?}: {answer:?}, expected {expected:?}"
                    )));
                }
            }
            let at = candidate.at;
            Ok(Reopened { at, url, work })
        })?;
        if let Some(CheckpointEdit::Kept { design: text, .. }) = kept.last() {
            design = Some(text);
        }
        self.source = source.cloned();
        self.design = design.cloned();
        self.open_reused = (opens != 0).then_some(opens > 1);
        self.reinstalled = true;
        self.kept_publications = kept
            .iter()
            .filter_map(CheckpointEdit::kept)
            .cloned()
            .collect();
        self.restored_capabilities.clear();
        if let Some(carrier) = self.carrier.as_mut() {
            carrier.retire();
            carrier.answer = point.answer;
            carrier.arm();
        }
        Ok(reopened)
    }
}
