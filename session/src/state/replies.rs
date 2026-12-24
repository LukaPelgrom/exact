//! Authorize, deliver and report a reply from its own turn.
use super::*;
use crate::test_faults::{Faults, Hit, Release, Table};

#[derive(Default)]
pub(super) struct Deferred {
    pub(super) burst: bool,
    pub(super) collected: bool,
    replies: Vec<Pending>,
}

enum Pending {
    Carrier(CapabilityInfo, Reply),
    Fixture(CapabilityInfo, Reply),
}

impl<E: Carries + crate::Resolved + crate::Provenance> State<E> {
    pub(super) fn answer_report(
        &mut self,
        capability: CapabilityInfo,
        reply: Reply,
    ) -> api::DeliveryReport {
        let turn = self.turns();
        let ticket = capability.ticket;
        let verdict = self.answer(capability, reply);
        let refusal = if matches!(verdict, Verdict::CommitRefused | Verdict::ReplyRefused) {
            self.engine
                .turns(turn)
                .into_iter()
                .find(|turn| turn.cause == Cause::Deliver(ticket))
                .and_then(|turn| self.engine.detail(turn.index))
                .and_then(|detail| detail.refusal)
        } else {
            None
        };
        api::DeliveryReport { verdict, refusal }
    }

    pub(super) fn answer(&mut self, capability: CapabilityInfo, reply: Reply) -> Verdict {
        match self.authorize(&capability) {
            Ok(held) => self.land(capability.ticket, held.clone(), reply),
            Err(verdict) => {
                if verdict == Verdict::OwnerGone && capability.owner == 0 {
                    self.offer_current(&capability);
                }
                verdict
            }
        }
    }

    pub(super) fn land(&mut self, ticket: Ticket, held: E::Capability, reply: Reply) -> Verdict {
        if self.test_work.is_some() && self.test_live(ticket) {
            let work = &self.books.held[&ticket].1;
            if let Some(ready) = self.sends.replies(&work.target) {
                if ready.iter().any(|(cap, _)| cap.ticket == ticket) {
                    return Verdict::Consumed;
                }
                ready.push((work.capability.clone(), reply));
                return Verdict::Delayed;
            }
        }
        let mut saved = None;
        let landed = self
            .engine
            .deliver_recorded(&held, reply, |reply| saved = Some(reply.clone()));
        match landed {
            Err(refused) => {
                if self.engine.next_turn_index() > self.turns() {
                    self.absorb(None);
                }
                refused
            }
            Ok(verdict) => {
                self.books.outstanding.remove(&ticket);
                self.absorb(Some((
                    ticket,
                    saved.expect("admitted reply has no journal record"),
                )));
                self.record_test_failure(ticket, verdict);
                verdict
            }
        }
    }

    pub fn enable_test_work(&mut self, table: &Table) {
        self.deferred = table.before_data.then(Deferred::default);
        self.pending_failures = table.watch_failures.then(|| Ok(Vec::new()));
        self.test_work = Some(std::mem::take(&mut self.work));
    }

    /// Observe each release once, independently of when its reply lands.
    pub fn serve_fetches(&mut self, faults: &Faults) -> bool {
        let mut served = false;
        for work in std::mem::take(self.test_work.as_mut().expect("test session")) {
            let mut table = faults.lock();
            let ticket = work.capability.ticket;
            if self.test_live(ticket) {
                served |= table.deliver(Release::Fetch(&work), |reply, fixture| {
                    self.test_delivery(ticket, reply, fixture)
                });
            } else {
                table.cancelled(&work);
            }
            self.work.push(work);
        }
        served
    }

    pub fn test_live(&self, ticket: Ticket) -> bool {
        self.books.outstanding.contains(&ticket)
    }

    /// A second delivery can clear this failure before the driver reads the next step.
    fn record_test_failure(&mut self, ticket: Ticket, verdict: Verdict) {
        let Some(Ok(events)) = &mut self.pending_failures else {
            return;
        };
        if !matches!(verdict, Verdict::Accepted | Verdict::ReplyRefused) {
            return;
        }
        match self.engine.test_failure(&self.books.held[&ticket].1) {
            Ok(Some(failure)) => events.push(failure),
            Ok(None) => {}
            Err(why) => self.pending_failures = Some(Err(why)),
        }
    }

    pub(super) fn test_failures(&mut self) -> Result<Vec<api::TestFailure>, String> {
        match &mut self.pending_failures {
            Some(Ok(events)) => Ok(std::mem::take(events)),
            Some(Err(why)) => Err(why.clone()),
            None => Err("reading failures requires an authored failure assertion".into()),
        }
    }

    pub fn hold_browser(&mut self, ticket: Ticket) -> bool {
        let target = &self.books.held[&ticket].1.target;
        let plan = self.engine.read_engine().plan();
        plan.mutations.iter().any(|m| plan.str(m.name) == target) && self.browsers.insert(ticket)
    }

    pub(super) fn test_schedule(&self) -> Result<api::TestSchedule, String> {
        self.require_test()?;
        Ok(api::TestSchedule {
            next: self.engine.read_engine().deadline(),
            held_sends: self.sends.counts(),
        })
    }

    pub(super) fn test_send(&mut self, slot: String, defer: bool) -> Result<(), String> {
        let plan = self.engine.read_engine().plan();
        if !plan.mutations.iter().any(|m| plan.str(m.name) == slot) {
            return Err(format!(
                "Unknown mutation `{slot}`. Use the slot named by `send`."
            ));
        }
        if defer {
            return self.sends.defer(slot);
        }
        // A continuation can cancel another reply or start a queued send.
        for (capability, reply) in self.sends.release(&slot)? {
            if self.test_live(capability.ticket) {
                let verdict = self.answer(capability, reply);
                if !verdict.delivered() {
                    return Err(format!("Could not release send {slot} ({verdict:?})"));
                }
            }
        }
        Ok(())
    }

    pub(super) fn dismiss_browser(&mut self) -> Verdict {
        let mut live = self.browsers.intersection(&self.books.outstanding);
        let Some(&ticket) = live.next() else {
            return Verdict::Dropped;
        };
        if live.next().is_some() {
            return Verdict::AppRefused;
        }
        self.browsers.remove(&ticket);
        let value = exact_plan::Value::record(vec![exact_plan::Value::str("dismissed")]);
        self.answer(
            self.books.held[&ticket].1.capability.clone(),
            Reply::Called(Ok(value.to_bytes())),
        )
    }

    pub fn waiting_for_calls(&self) -> bool {
        self.deferred.is_none()
            && self.books.outstanding.iter().any(|t| {
                self.books.is_call(t)
                    && !self.browsers.contains(t)
                    && !self.sends.holds(&self.books.held[t].1)
            })
    }

    /// Deliver only to the verified release the carrier was asked for.
    pub fn called(&mut self, epoch: u64, ticket: Ticket, reply: Reply) -> bool {
        let Some((capability, seen)) = self.books.held.get(&ticket) else {
            return false;
        };
        if seen.capability.generation != epoch
            || seen.method != CALL
            || !self.dispatched_calls.contains(&ticket)
        {
            return false;
        }
        let live = self.books.outstanding.contains(&ticket);
        #[cfg(test)]
        let live = live || self.seed == Some(crate::calls_tests::Seed::AppliesLate);
        if !live {
            if self.books.retired.contains(&ticket) {
                // This is the carrier's completed execution. Keep its outcome for a
                // rewind of that release. A retired answer has no delivery journal entry.
                self.saved_calls.entry(ticket).or_insert(reply);
            }
            return false;
        }
        if let Some(pending) = &mut self.deferred {
            pending
                .replies
                .push(Pending::Carrier(seen.capability.clone(), reply));
            return false;
        }
        self.land(ticket, capability.clone(), reply) != Verdict::Delayed
    }

    pub fn release_data(&mut self, until: &Until, faults: &Faults) {
        match until {
            Until::TestData => {}
            Until::TestState { .. } if self.deferred.is_some() && self.holds(until).is_err() => {}
            _ => return,
        }
        let Some(held) = self.deferred.take() else {
            return;
        };
        for pending in held.replies {
            match pending {
                Pending::Carrier(cap, reply) => {
                    self.called(cap.generation, cap.ticket, reply);
                }
                Pending::Fixture(cap, reply) if self.test_live(cap.ticket) => {
                    let mut table = faults.lock();
                    match self.inject(cap, reply.clone()) {
                        Ok(work) => table.hits.push(Hit { work, reply }),
                        Err(why) => table.error(why),
                    }
                }
                Pending::Fixture(..) => {}
            }
        }
        if held.collected {
            self.collected();
        }
    }

    pub fn test_delivery(
        &mut self,
        ticket: Ticket,
        reply: Reply,
        fixture: bool,
    ) -> Result<Option<Seen>, String> {
        let capability = self.books.held[&ticket].1.capability.clone();
        // Only a burst holds explicit faults and synchronous module replies.
        if let Some(held) = self
            .deferred
            .as_mut()
            .filter(|d| d.burst || matches!(reply, Reply::Response { .. }))
        {
            held.replies.push(if fixture {
                Pending::Fixture(capability, reply)
            } else {
                Pending::Carrier(capability, reply)
            });
            return Ok(None);
        }
        self.inject(capability, reply).map(Some)
    }

    fn inject(&mut self, capability: CapabilityInfo, reply: Reply) -> Result<Seen, String> {
        let ticket = capability.ticket;
        let verdict = self.answer(capability, reply);
        if verdict.delivered() || verdict == Verdict::Delayed {
            Ok(self.books.held[&ticket].1.clone())
        } else {
            Err(format!("the door refused the test reply: {verdict:?}"))
        }
    }
}
