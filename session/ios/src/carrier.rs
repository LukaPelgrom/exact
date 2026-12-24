use super::*;
use exact_apple_tool::calls_wire::{AppCallExchange, AppCallRequest, AppCalls};
use exact_engine_api::{Call, Reply, Verdict};
use exact_session::{CarrierChannel, CarrierStarts, Starts};
use exact_session_host::HostWake;
use std::collections::VecDeque;

#[cfg(test)]
#[derive(Clone, Copy, Default)]
pub(super) enum WakeSeed {
    #[default]
    None,
    Drop,
    Duplicate,
}

#[cfg(test)]
pub(super) struct IdleProbe {
    pub presented: std::sync::mpsc::Sender<Revisions>,
    pub wakes: std::sync::atomic::AtomicUsize,
    pub seed: std::sync::Mutex<WakeSeed>,
}

#[derive(Clone, Copy)]
enum Pump {
    Record,
    Read,
    Notice,
}

pub(super) struct Carrier {
    channel: CarrierChannel,
    waiting: BTreeMap<Ticket, Call<CapabilityInfo>>,
    replies: VecDeque<(CapabilityInfo, Reply)>,
    failure: Option<String>,
    pub(super) answer: u64,
    next_answer: u64,
    #[cfg(test)]
    pub(super) probe: Option<std::sync::Arc<replay::CheckpointProbe>>,
    #[cfg(test)]
    pub(super) idle: Option<std::sync::Arc<IdleProbe>>,
}

impl Carrier {
    pub fn new(starts: Starts, starts_seen: CarrierStarts) -> Self {
        Self {
            channel: CarrierChannel::waking(starts, starts_seen),
            waiting: BTreeMap::new(),
            replies: VecDeque::new(),
            failure: None,
            answer: 0,
            next_answer: 0,
            #[cfg(test)]
            probe: None,
            #[cfg(test)]
            idle: None,
        }
    }

    pub fn retire(&mut self) {
        self.channel.begin_pump(false);
        self.channel.retire();
        self.waiting.clear();
        self.replies.clear();
        self.failure = None;
    }

    pub(super) fn pending(&self) -> bool {
        !self.waiting.is_empty() || self.failure.is_some()
    }

    pub(super) fn arm(&mut self) {
        self.channel.arm(!self.replies.is_empty());
    }

    fn accept(&mut self, batch: AppCallExchange) {
        for ticket in batch.cancelled {
            self.channel.cancel(ticket);
            self.waiting.remove(&ticket);
        }
        for call in batch.released {
            self.release(call);
        }
    }

    fn release(&mut self, call: Call<CapabilityInfo>) {
        self.waiting.insert(call.capability.ticket, call.clone());
        self.replies.extend(self.channel.ask(call));
    }
}

#[derive(Default)]
pub(super) struct Exchange {
    seq: u64,
    pending: Option<AppCallRequest>,
}

#[derive(serde::Deserialize)]
#[serde(untagged, deny_unknown_fields)]
enum CallResponse {
    Batch {
        seq: u64,
        at: Revisions,
        #[serde(rename = "appCalls")]
        batch: AppCallExchange,
    },
    Rejected {
        error: String,
        #[serde(rename = "at")]
        _at: Option<Revisions>,
    },
}

fn app_call_name(request: &AppCallRequest) -> &'static str {
    match request {
        AppCallRequest::Take => "take",
        AppCallRequest::Deliver { .. } => "deliver",
        AppCallRequest::Inspect => "inspect",
    }
}

fn decode_call_response(name: &str, line: &[u8]) -> std::io::Result<CallResponse> {
    serde_json::from_slice(line).map_err(|error| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("invalid app-call response for {name}: {error}"),
        )
    })
}

#[cfg(test)]
mod response_tests {
    use super::*;
    use serde_json::{json, Value};

    fn inspection() -> Value {
        json!({
            "seq": 1,
            "at": {"applied": 146, "presented": 146},
            "appCalls": {
                "released": [], "cancelled": [], "verdict": null,
                "work": {"keys": 0, "turns": 0, "ticket_visits": 0},
                "inspection": {"calls": [], "turns": [{
                    "index": 493,
                    "cause": {"Event": {"Native": {
                        "value": "", "kind": "Focus", "request": 0,
                        "target": {"generation": 1, "node": 322, "revision": 18}
                    }}},
                    "reads": [],
                    "writes": [{"slot": "searchFocused", "value": "true", "source": null}],
                    "verdict": "Accepted", "released": [], "cancelled": [],
                    "url": "/stations"
                }]}
            }
        })
    }

    #[test]
    fn inspect_decodes_native_turns() {
        let focus = inspection();
        let mut submit = focus.clone();
        let turn = &mut submit["appCalls"]["inspection"]["turns"][0];
        let target = turn["cause"]["Event"]["Native"]["target"].clone();
        turn["cause"] = json!({"Event": {"Submit": {"target": target}}});
        turn["writes"] = json!([]);

        for reply in [focus, submit] {
            let bytes = serde_json::to_vec(&reply).unwrap();
            let response =
                decode_call_response(app_call_name(&AppCallRequest::Inspect), &bytes).unwrap();
            let CallResponse::Batch { batch, .. } = response else {
                panic!("inspect returned a refusal");
            };
            let turns = batch.inspection.unwrap().turns;
            assert_eq!(
                serde_json::to_value(turns).unwrap(),
                reply["appCalls"]["inspection"]["turns"]
            );
        }
    }

    #[test]
    fn seeded_inspect_response_names_the_call() {
        let mut reply = inspection();
        reply["appCalls"]["inspection"]["turns"][0]["cause"]["Event"]["Native"]["target"]["node"] =
            json!("not a node");
        let bytes = serde_json::to_vec(&reply).unwrap();
        let error = decode_call_response(app_call_name(&AppCallRequest::Inspect), &bytes)
            .err()
            .expect("inspect accepted a malformed native target");
        assert_eq!(error.kind(), std::io::ErrorKind::InvalidData);
        assert!(
            error
                .to_string()
                .contains("invalid app-call response for inspect:"),
            "the reply refusal must name the inspect call: {error}"
        );
    }
}

impl Ios {
    pub(super) fn set_carrier_wake(&mut self, wake: Option<HostWake>) {
        let Some(carrier) = self.carrier.as_mut() else {
            return;
        };
        #[cfg(test)]
        let wake = match (wake, &carrier.idle) {
            (Some(wake), Some(probe)) => {
                let probe = probe.clone();
                let wrapped: HostWake =
                    std::sync::Arc::new(move || match *probe.seed.lock().unwrap() {
                        WakeSeed::None => wake(),
                        WakeSeed::Drop => {}
                        WakeSeed::Duplicate => {
                            wake();
                            wake();
                            wake();
                        }
                    });
                Some(wrapped)
            }
            (wake, _) => wake,
        };
        carrier.channel.set_wake(wake);
        carrier.arm();
    }

    pub(super) fn carrier_notice(&mut self) -> Result<(), String> {
        if self.carrier.is_none() {
            return Ok(());
        }
        #[cfg(test)]
        if let Some(probe) = self
            .carrier
            .as_ref()
            .and_then(|carrier| carrier.idle.as_ref())
        {
            probe
                .wakes
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
        self.settle_calls(Pump::Notice)
            .map_err(|error| error.message)
    }

    pub(super) fn adopt_calls(&mut self, pending: replay::PendingCalls) {
        if let Some(carrier) = &mut self.carrier {
            carrier.retire();
            for call in pending.into_values() {
                carrier.release(call);
            }
            carrier.arm();
        }
    }

    pub(super) fn call_exchange(
        &mut self,
        request: AppCallRequest,
    ) -> Result<AppCallExchange, Box<Diagnostic>> {
        if self.stream.is_none() {
            return Err(refused("iOS host is closed; launch a new host"));
        }
        if self
            .call_cursor
            .pending
            .as_ref()
            .is_some_and(|pending| pending != &request)
        {
            return Err(refused("retry the outstanding app-call exchange first"));
        }
        let seq = self.call_cursor.seq + 1;
        let mut wire = serde_json::to_vec(&AppCalls {
            seq,
            app_calls: request.clone(),
        })
        .map_err(refused)?;
        wire.push(b'\n');
        let deliver = matches!(request, AppCallRequest::Deliver { .. });
        let inspect = matches!(request, AppCallRequest::Inspect);
        let name = app_call_name(&request);
        self.call_cursor.pending = Some(request);
        let mut rejected = false;
        let mut attempt = |host: &mut Self| {
            rejected = false;
            match host.read_call(&wire, seq, name)? {
                CallResponse::Batch {
                    seq: received,
                    at,
                    batch,
                } if received == seq
                    && batch.verdict.is_some() == deliver
                    && batch.inspection.is_some() == inspect =>
                {
                    Ok((at, batch))
                }
                CallResponse::Rejected { error, .. } => {
                    rejected = true;
                    Err(refused(error))
                }
                CallResponse::Batch { .. } => Err(refused(format!(
                    "invalid app-call response for {name}: it does not answer the pending exchange",
                ))),
            }
        };
        let answer = attempt(self).or_else(|error| {
            if self.stream.is_some() {
                attempt(self)
            } else {
                Err(error)
            }
        });
        if rejected {
            self.call_cursor.pending = None;
        }
        let (at, batch) = answer?;
        self.at = at;
        self.call_cursor.seq = seq;
        self.call_cursor.pending = None;
        Ok(batch)
    }

    fn read_call(
        &mut self,
        wire: &[u8],
        seq: u64,
        name: &str,
    ) -> Result<CallResponse, Box<Diagnostic>> {
        use std::io::{self, ErrorKind};
        let stream = self
            .stream
            .as_mut()
            .ok_or_else(|| refused("iOS host is closed; launch a new host"))?;
        let result = (|| {
            stream.get_mut().write_all(wire)?;
            let mut line = Vec::new();
            loop {
                exact_session_host::read_reply(stream, &mut line)?;
                if line.last() != Some(&b'\n') {
                    return Err(io::Error::new(
                        ErrorKind::UnexpectedEof,
                        format!("app-call response for {name} was cut off"),
                    ));
                }
                let response = decode_call_response(name, &line)?;
                if !matches!(&response, CallResponse::Batch { seq: received, .. } if *received < seq)
                {
                    return Ok(response);
                }
                line.clear();
            }
        })();
        if let Err(error) = &result {
            if listener_disconnected(error.kind())
                || matches!(error.kind(), ErrorKind::TimedOut | ErrorKind::WouldBlock)
            {
                self.stream = None;
                let stream = UnixStream::connect(&self.socket).map_err(refused)?;
                stream
                    .set_read_timeout(Some(Duration::from_secs(15)))
                    .map_err(refused)?;
                stream
                    .set_write_timeout(Some(Duration::from_secs(15)))
                    .map_err(refused)?;
                self.stream = Some(BufReader::new(stream));
            }
        }
        result.map_err(refused)
    }

    fn settle_calls(&mut self, pump: Pump) -> Result<(), Box<Diagnostic>> {
        self.settle_calls_until(pump, |_| false)
    }

    #[cfg(test)]
    pub(super) fn settle_through_release(&mut self, source: &str) -> Result<(), Box<Diagnostic>> {
        let released =
            |carrier: &Carrier| carrier.waiting.values().any(|call| call.source == source);
        self.settle_calls_until(Pump::Record, released)?;
        if self.carrier.as_ref().is_some_and(released) {
            Ok(())
        } else {
            Err(refused(format!("the carrier did not release {source}")))
        }
    }

    fn settle_calls_until(
        &mut self,
        pump: Pump,
        reached: impl Fn(&Carrier) -> bool,
    ) -> Result<(), Box<Diagnostic>> {
        let Some(mut carrier) = self.carrier.take() else {
            return Ok(());
        };
        let result = if let Some(failure) = &carrier.failure {
            Err(refused(failure))
        } else {
            carrier.channel.begin_pump(matches!(pump, Pump::Notice));
            match self.pump_calls(&mut carrier, pump, reached) {
                Ok(()) => {
                    carrier.arm();
                    Ok(())
                }
                Err(error) => {
                    let outstanding = carrier.waiting.len();
                    carrier.retire();
                    // A lost acknowledgment can hide an accepted delivery. Retire the
                    // exchange instead of writing a different reply under the same sequence.
                    if outstanding == 0 {
                        Err(error)
                    } else {
                        let failure = format!(
                            "failed {outstanding} outstanding app call(s): {}; reopen a settled checkpoint or close the host",
                            error.message
                        );
                        carrier.failure = Some(failure.clone());
                        Err(refused(failure))
                    }
                }
            }
        };
        self.carrier = Some(carrier);
        result
    }

    fn pump_calls(
        &mut self,
        carrier: &mut Carrier,
        pump: Pump,
        reached: impl Fn(&Carrier) -> bool,
    ) -> Result<(), Box<Diagnostic>> {
        // The Mac session takes released calls after the listener answers the input.
        // Replies return in separate listener requests.
        let within = match pump {
            Pump::Record => Duration::from_secs(2),
            Pump::Read if !carrier.channel.is_pending() || !carrier.channel.session_owned() => {
                Duration::from_secs(2)
            }
            Pump::Read | Pump::Notice => Duration::ZERO,
        };
        let until = Instant::now() + within;
        if !matches!(pump, Pump::Notice)
            && !matches!(
                self.call_cursor.pending,
                Some(AppCallRequest::Deliver { .. })
            )
        {
            carrier.accept(self.call_exchange(AppCallRequest::Take)?);
        }
        while !reached(carrier) {
            if carrier.replies.is_empty()
                && (matches!(pump, Pump::Notice) || carrier.channel.is_pending())
            {
                carrier.replies.extend(
                    carrier
                        .channel
                        .receive(until.saturating_duration_since(Instant::now())),
                );
            }
            let Some((capability, reply)) = carrier.replies.front() else {
                return Ok(());
            };
            let Some(call) = carrier.waiting.get(&capability.ticket) else {
                carrier.replies.pop_front();
                continue;
            };
            let batch = self.call_exchange(AppCallRequest::Deliver {
                capability: capability.clone(),
                reply: reply.clone(),
            })?;
            let verdict = batch
                .verdict
                .ok_or_else(|| refused("the listener did not record a delivery verdict"))?;
            #[cfg(test)]
            if let (Verdict::Accepted, Some(probe)) = (verdict, &carrier.idle) {
                let _ = probe.presented.send(self.at);
            }
            if verdict.delivered() && !self.live {
                self.journal
                    .push(replay::Entry::AppCall(call.clone(), reply.clone(), verdict));
                carrier.next_answer += 1;
                carrier.answer = carrier.next_answer;
            }
            carrier.waiting.remove(&capability.ticket);
            carrier.replies.pop_front();
            carrier.accept(batch);
            if carrier.replies.is_empty() && Instant::now() >= until {
                return Ok(());
            }
        }
        Ok(())
    }

    pub(super) fn record_with_calls(
        &mut self,
        record: Record,
        disposition: &mut JournalDisposition,
    ) -> Result<Answered, Box<Diagnostic>> {
        let calls = self.carrier.is_some();
        if let Some(failure) = self
            .carrier
            .as_ref()
            .and_then(|carrier| carrier.failure.as_ref())
        {
            return Err(refused(failure));
        }
        let mutating = calls
            && matches!(
                record,
                Record::Open(_)
                    | Record::OpenLive(_)
                    | Record::Press(_)
                    | Record::Type { .. }
                    | Record::Back
                    | Record::Reply { .. }
                    | Record::Scroll { .. }
                    | Record::Clock { .. }
            );
        if calls && !mutating {
            self.settle_calls(Pump::Read)?;
        }
        let (answer, recorded) = self.record_event(record)?;
        *disposition = recorded;
        let accepted = match &answer {
            Answered::Input { verdict, .. } => *verdict == Verdict::Accepted,
            other => other.admits_event(),
        };
        if mutating && accepted {
            self.settle_calls(Pump::Record)?;
        }
        Ok(answer)
    }
}
