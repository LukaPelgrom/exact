use super::*;
use std::{cell::Cell, sync::mpsc};

fn call(ticket: Ticket) -> Call<CapabilityInfo> {
    let capability = serde_json::from_value(serde_json::json!({
        "session": 1, "generation": 1, "owner": 0, "ticket": ticket, "kind": "OneShot"
    }))
    .unwrap();
    Call {
        capability,
        target: "message".into(),
        source: format!("source{ticket}"),
        args: vec![],
    }
}

fn shell(script: &str) -> Command {
    let mut command = Command::new("/bin/sh");
    command.args(["-c", script]);
    command
}

#[test]
fn a_cancelled_answer_is_discarded_on_the_live_pipe() {
    let mut channel = CarrierChannel::new(Box::new(|| {
        shell(
            r#"read -r a; read -r b
printf '%s\n' 'exact-carrier {"key":1,"reply":{"Called":{"Ok":[1]}}}' \
              'exact-carrier {"key":2,"reply":{"Called":{"Ok":[2]}}}'"#,
        )
    }));
    assert!(channel.ask(call(1)).is_empty());
    channel.cancel(1);
    let next = call(2);
    let capability = next.capability.clone();
    assert!(channel.ask(next).is_empty());
    assert_eq!(
        channel.receive(Duration::from_secs(5)),
        [(capability, Reply::Called(Ok(vec![2])))]
    );
    assert!(!channel.is_pending());
}

#[test]
fn cancelling_queued_replies_preserves_order_and_releases_burst_capacity() {
    let inbox = Inbox::default();
    for key in 0..512 {
        inbox.lock().slots.insert(key, None);
        inbox.put(
            0,
            Heard::Answered(Answered {
                key,
                reply: Reply::Called(Ok(vec![])),
            }),
        );
    }
    for key in 128..384 {
        inbox.cancel(key);
    }
    for expected in (0..128).chain(384..512) {
        let Some(Heard::Answered(reply)) = inbox.next(Duration::ZERO) else {
            panic!("missing answer {expected}")
        };
        assert_eq!(reply.key, expected);
    }
    assert!(inbox.next(Duration::ZERO).is_none());
    assert!(inbox.lock().slots.capacity() <= 256);
}

#[test]
fn process_loss_fails_only_pending_calls_and_the_next_ask_restarts() {
    let started = Cell::new(false);
    let mut channel = CarrierChannel::new(Box::new(move || {
        if started.replace(true) {
            shell(
                r#"read -r a; printf '%s\n' 'exact-carrier {"key":2,"reply":{"Called":{"Ok":[2]}}}'"#,
            )
        } else {
            shell("read -r a; exit 17")
        }
    }));
    let first = call(1);
    let capability = first.capability.clone();
    assert!(channel.ask(first).is_empty());
    let replies = channel.receive(Duration::from_secs(5));
    assert!(
        matches!(replies.as_slice(), [(info, Reply::Called(Err(why)))]
        if info == &capability && why.message.starts_with("source1: the carrier ended")
        && why.kind == CallFailureKind::Unavailable)
    );
    assert!(!channel.is_pending());
    let second = call(2);
    let capability = second.capability.clone();
    assert!(channel.ask(second).is_empty());
    assert_eq!(
        channel.receive(Duration::from_secs(5)),
        [(capability, Reply::Called(Ok(vec![2])))]
    );
}

#[derive(Default, Debug)]
pub(super) struct Work {
    seed_scan: bool,
    keys: usize,
    visits: usize,
    writes: usize,
    starts: usize,
}

impl Work {
    pub fn lookup<C>(&mut self, sent: &BTreeMap<Ticket, C>) {
        self.keys += 1;
        if self.seed_scan {
            for entry in sent.values() {
                std::hint::black_box(entry);
                self.visits += 1;
            }
        }
    }
    pub fn change_and_send(&mut self) {
        self.keys += 1;
        self.writes += 1;
    }
    pub fn remove(&mut self) {
        self.keys += 1;
    }
    pub fn start(&mut self) {
        self.starts += 1;
    }
    pub fn visit(&mut self, entries: usize) {
        self.visits += entries;
    }
}

fn cost(pending: usize, seed_scan: bool) -> Result<(), String> {
    let script = format!(
        "left={}; until [ \"$left\" -eq 0 ]; do read -r line || exit 1; left=$((left-1)); done; exit 17",
        pending + 1
    );
    #[cfg(debug_assertions)]
    let started = CarrierStarts::counting();
    #[cfg(not(debug_assertions))]
    let started = CarrierStarts::default();
    let mut channel =
        CarrierChannel::with_starts(Box::new(move || shell(&script)), started.clone());
    channel.carried.work.seed_scan = seed_scan;
    let start = Instant::now();
    for ticket in 1..=pending as u64 {
        assert!(channel.ask(call(ticket)).is_empty());
    }
    let work = &mut channel.carried.work;
    let first_starts = work.starts;
    #[cfg(debug_assertions)]
    assert_eq!(started.count(), 1);
    *work = Work {
        seed_scan,
        ..Work::default()
    };
    channel.cancel(1);
    let ask = pending as u64 + 1;
    assert!(channel.ask(call(ask)).is_empty());
    let settled = channel.receive(Duration::from_secs(5));
    assert_eq!(settled.len(), pending);
    assert!(settled
        .iter()
        .enumerate()
        .all(|(i, (info, reply))| info.ticket == (i + 2) as u64
            && matches!(reply, Reply::Called(Err(_)))));
    let work = &channel.carried.work;
    eprintln!(
        "{pending} retained calls: {work:?}, elapsed {:?}",
        start.elapsed()
    );
    #[cfg(debug_assertions)]
    assert_eq!(started.count(), 1);
    if (
        first_starts,
        work.starts,
        work.keys,
        work.writes,
        work.visits,
    ) != (1, 0, 3, 1, pending)
    {
        return Err(format!(
            "one cancellation, one ask and one loss at {pending}: {work:?}"
        ));
    }
    Ok(())
}

#[test]
fn carried_work_visits_only_the_touched_keys_and_fails_each_pending_call_once() {
    for pending in [2, 16, 128] {
        cost(pending, false).unwrap();
        assert!(cost(pending, true)
            .unwrap_err()
            .contains("one cancellation, one ask and one loss"));
    }
}

#[test]
fn a_broken_input_keeps_the_answer_already_written() {
    let mut channel = CarrierChannel::new(Box::new(|| {
        shell(
            r#"read -r a
printf '%s\n' 'exact-carrier {"key":1,"reply":{"Called":{"Ok":[1]}}}'
exit 17"#,
        )
    }));
    let first = call(1);
    let first_info = first.capability.clone();
    assert!(channel.ask(first).is_empty());
    // Let the reader observe the exit before the actor applies either notice.
    let answer = channel.carried.inbox.next(Duration::from_secs(2)).unwrap();
    let end = channel.carried.inbox.next(Duration::from_secs(2)).unwrap();
    assert!(matches!(end, Heard::Ended(_)));

    let second = call(2);
    let second_info = second.capability.clone();
    assert!(
        channel.ask(second).is_empty(),
        "the write discarded a queued answer"
    );
    assert_eq!(
        channel.carried.heard(answer),
        [(first_info, Reply::Called(Ok(vec![1])))]
    );
    let failed = channel.carried.heard(end);
    assert!(matches!(
        failed.as_slice(), [(info, Reply::Called(Err(failure)))]
        if info == &second_info && failure.message.starts_with("source2: the carrier ended")
    ));
    assert!(!channel.is_pending());
}

#[test]
fn retired_notices_cannot_answer_a_ticket_reused_by_the_next_process() {
    let starts = Cell::new(0);
    let mut channel = CarrierChannel::waking(
        Box::new(move || {
            let run = starts.get() + 1;
            starts.set(run);
            shell(&format!(
                r#"read -r line; printf '%s\n' 'exact-carrier {{"key":1,"reply":{{"Called":{{"Ok":[{run}]}}}}}}'; read -r line"#
            ))
        }),
        CarrierStarts::default(),
    );
    let (wake, woke) = mpsc::channel();
    channel.set_wake(Some(Arc::new(move || {
        let _ = wake.send(());
    })));
    channel.ask(call(1));
    channel.arm(false);
    woke.recv_timeout(Duration::from_secs(2)).unwrap();
    channel.begin_pump(true);
    channel.retire();
    assert!(channel.receive(Duration::ZERO).is_empty());
    assert!(woke.try_recv().is_err());

    let fresh = call(1);
    channel.ask(fresh.clone());
    channel.arm(false);
    woke.recv_timeout(Duration::from_secs(2)).unwrap();
    channel.begin_pump(true);
    assert_eq!(
        channel.receive(Duration::ZERO),
        [(fresh.capability, Reply::Called(Ok(vec![2])))]
    );
    channel.arm(false);
    assert!(woke.try_recv().is_err());
}

fn repeated_answers(pending: u64, seed: bool) -> Result<(), String> {
    let mut channel = CarrierChannel::waking(
        Box::new(move || {
            shell(&format!(
                r#"left={pending}
while [ "$left" -gt 0 ]; do read -r line || exit 1; left=$((left-1)); done
i=0
while [ "$i" -lt 10000 ]; do
  printf '%s\n' 'exact-carrier {{"key":1,"reply":{{"Called":{{"Ok":[1]}}}}}}' \
                 'exact-carrier {{"key":999,"reply":{{"Called":{{"Ok":[9]}}}}}}'
  i=$((i+1))
done
exit 17"#
            ))
        }),
        CarrierStarts::default(),
    );
    let (post, posted) = mpsc::channel();
    channel.set_wake(Some(Arc::new(move || {
        let _ = post.send(());
    })));
    channel.arm(false);
    channel.carried.inbox.lock().admit_unmatched = seed;
    let start = Instant::now();
    for ticket in 1..=pending {
        assert!(channel.ask(call(ticket)).is_empty());
    }
    let inbox = &channel.carried.inbox;
    let (wake, _) = inbox
        .available
        .wait_timeout_while(inbox.lock(), Duration::from_secs(5), |wake| !wake.ended)
        .unwrap();
    assert!(wake.ended, "the real carrier finished writing");
    let queued = wake.notices.len() - 1;
    drop(wake);

    let mut turns = 0;
    let mut delivered = Vec::new();
    while posted.try_recv().is_ok() {
        turns += 1;
        channel.begin_pump(true);
        delivered.push(channel.receive(Duration::ZERO));
        channel.arm(false);
    }
    eprintln!(
        "{pending} outstanding: {queued} queued answers, {turns} turns, {:?}",
        start.elapsed()
    );
    if queued != 1 || turns != 2 {
        return Err(format!(
            "one answer and one end need two turns, got {queued} answers in {turns} turns"
        ));
    }
    let [answer, failed] = delivered.as_slice() else {
        unreachable!("two owner turns")
    };
    assert_eq!(answer, &[(call(1).capability, Reply::Called(Ok(vec![1])))]);
    assert_eq!(
        failed.len() as u64,
        pending - 1,
        "one end fails every remaining call"
    );
    assert!(failed
        .iter()
        .all(|(_, reply)| matches!(reply, Reply::Called(Err(_)))));
    assert!(!channel.is_pending());
    Ok(())
}

#[test]
fn repeated_and_unsolicited_carrier_answers_take_no_queue_space_or_turns() {
    for pending in [2, 16] {
        repeated_answers(pending, false).unwrap();
        assert!(repeated_answers(pending, true)
            .unwrap_err()
            .contains("got 20000 answers in 20001 turns"));
    }
}

#[test]
fn the_wake_callback_can_lock_the_mailbox() {
    let mut channel = CarrierChannel::new(Box::new(|| {
        shell(
            r#"read -r a
printf '%s\n' 'exact-carrier {"key":1,"reply":{"Called":{"Ok":[1]}}}'
read -r b"#,
        )
    }));
    let inbox = channel.carried.inbox.clone();
    let check = inbox.clone();
    let (tell, told) = mpsc::channel();
    channel.set_wake(Some(Arc::new(move || {
        let _ = tell.send(check.wake.try_lock().is_ok());
    })));
    channel.ask(call(1));
    let (ready, _) = inbox
        .available
        .wait_timeout_while(inbox.lock(), Duration::from_secs(3), |wake| {
            wake.notices.is_empty()
        })
        .unwrap();
    assert_eq!(ready.notices.len(), 1);
    drop(ready);
    channel.arm(false);
    assert_eq!(told.recv_timeout(Duration::from_secs(1)), Ok(true));
    channel.begin_pump(true);
    assert_eq!(
        channel.receive(Duration::ZERO),
        [(call(1).capability, Reply::Called(Ok(vec![1])))]
    );
}
