use crate::engine::Fault;
use crate::fixtures::Fixture;
use crate::search::{self, Law};
use crate::*;

fn setup(app: Fixture) -> Model<Fixture> {
    let mut model = app.model();
    for command in app.setup() {
        model.step(command);
    }
    model
}
fn deliver(ticket: Ticket, sequence: u64) -> Command {
    Command::Deliver {
        ticket,
        completion: Completion {
            sequence,
            answer: Answer::Value(1),
        },
    }
}
fn action(action: u16) -> Command {
    Command::Call {
        call: Call::Posted,
        owner: 3,
        action,
    }
}
fn law(app: Fixture, commands: Vec<Command>) {
    let schedule = Schedule {
        scenario: app as u16,
        seed: 7,
        commands: [app.setup(), commands].concat(),
    };
    assert_eq!(
        search::replay(&|press| Model::new(app, 100, press), &schedule),
        None
    );
}

#[test]
fn retired_owner_changes_nothing() {
    law(
        Fixture::RetiredReply,
        vec![Command::Retire(1), deliver(1, 0)],
    );
    let mut model = setup(Fixture::RetiredReply);
    model.step(Command::Retire(1));
    let before = model.observe();
    assert_eq!(model.step(deliver(1, 0)).verdict, Verdict::OwnerGone);
    assert_eq!(before.state, model.observe().state);
}

#[test]
fn one_shot_is_applied_at_most_once() {
    law(Fixture::RetiredReply, vec![deliver(1, 0), deliver(1, 0)]);
    let mut model = setup(Fixture::RetiredReply);
    assert_eq!(model.step(deliver(1, 0)).verdict, Verdict::Accepted);
    assert_eq!(model.step(deliver(1, 0)).verdict, Verdict::Consumed);
    assert_eq!(model.observe().state[&0], 1);
}

#[test]
fn subscription_applies_in_order_or_refuses() {
    law(
        Fixture::Subscription,
        vec![deliver(1, 2), deliver(1, 0), deliver(1, 0), deliver(1, 1)],
    );
    let mut model = setup(Fixture::Subscription);
    assert_eq!(model.step(deliver(1, 1)).verdict, Verdict::OutOfOrder);
    model.step(deliver(1, 0));
    model.step(deliver(1, 1));
    assert_eq!(model.observe().state[&1], 12);
}

#[test]
fn refused_commit_preserves_state_capabilities_and_outbox() {
    law(
        Fixture::RefusedCommit,
        vec![Command::RefuseNext, action(0), Command::Drain],
    );
    let mut model = setup(Fixture::RefusedCommit);
    model.step(action(0));
    model.step(Command::RefuseNext);
    let before = model.observe();
    assert_eq!(model.step(Command::Drain).verdict, Verdict::CommitRefused);
    let after = model.observe();
    assert_eq!(before.state, after.state);
    assert_eq!(before.capabilities, after.capabilities);
    assert_eq!(before.outbox, after.outbox);
}

fn deliver_value(ticket: Ticket, sequence: u64, value: i64) -> Command {
    Command::Deliver {
        ticket,
        completion: Completion {
            sequence,
            answer: Answer::Value(value),
        },
    }
}

/// A completion the door admits and whose commit is refused is spent (LLP
/// 1172.005 E12): a second delivery is refused as a duplicate, the target is
/// failed with the cause, state and effects are as before the turn, and the
/// next input steps normally.
#[test]
fn refused_commit_spends_its_completion() {
    // A one-shot reply and a durable reply: consumed, reported, never reissued.
    for app in [Fixture::RetiredReply, Fixture::Durable] {
        law(
            app,
            vec![Command::RefuseNext, deliver(1, 0), deliver(1, 0), action(0)],
        );
        let mut model = setup(app);
        model.step(Command::RefuseNext);
        let before = model.observe();
        assert_eq!(model.step(deliver(1, 0)).verdict, Verdict::CommitRefused);
        let after = model.observe();
        assert_eq!(
            (&before.state, before.revision),
            (&after.state, after.revision)
        );
        assert_eq!((&before.outbox, &before.held), (&after.outbox, &after.held));
        let view = &after.capabilities[0];
        assert_eq!(
            (&view.status, view.transport_pending),
            (&Status::Consumed, false)
        );
        assert_eq!(
            after.requests[0].outcome,
            Outcome::Refused(Verdict::CommitRefused)
        );
        assert!(after.requests[0].accepted.is_empty());
        assert_eq!(model.step(deliver(1, 0)).verdict, Verdict::Consumed);
        assert_eq!(model.observe(), after);
        model.step(action(0));
        assert_eq!(model.step(Command::Drain).verdict, Verdict::Accepted);
        assert_eq!(model.observe().outbox.len(), 2);
    }
    let mut model = setup(Fixture::Durable);
    model.step(Command::RefuseNext);
    model.step(deliver(1, 0));
    model.step(Command::End);
    model.step(Command::Restore);
    assert_eq!(
        model.observe().outbox.len(),
        1,
        "a spent operation is not reissued"
    );

    // A subscription element ends its subscription: a later element would
    // land past the gap, so none is accepted until the app asks again.
    law(
        Fixture::Subscription,
        vec![Command::RefuseNext, deliver(1, 0), deliver(1, 1), action(0)],
    );
    let mut model = setup(Fixture::Subscription);
    model.step(Command::RefuseNext);
    assert_eq!(model.step(deliver(1, 0)).verdict, Verdict::CommitRefused);
    assert_eq!(model.step(deliver(1, 0)).verdict, Verdict::Consumed);
    assert_eq!(model.step(deliver(1, 1)).verdict, Verdict::Consumed);

    // A handler that traps is a refused commit too, with its own cause.
    let mut model = setup(Fixture::Subscription);
    model.step(deliver_value(1, 0, i64::MAX));
    let before = model.observe();
    assert_eq!(
        model.step(deliver_value(1, 1, 1)).verdict,
        Verdict::AppRefused
    );
    let after = model.observe();
    assert_eq!(after.state, before.state);
    assert_eq!(after.capabilities[0].status, Status::Consumed);
    assert_eq!(
        after.requests[0].outcome,
        Outcome::Refused(Verdict::AppRefused)
    );
    assert_eq!(after.requests[0].accepted, before.requests[0].accepted);

    // Work an earlier commit held behind the spent send is released; nothing
    // the refused turn proposed is.
    law(
        Fixture::MutationRefetch,
        vec![
            action(1),
            Command::Drain,
            Command::RefuseNext,
            deliver(1, 0),
        ],
    );
    let mut model = setup(Fixture::MutationRefetch);
    model.step(action(1));
    model.step(Command::Drain);
    assert_eq!(model.observe().held.len(), 1);
    model.step(Command::RefuseNext);
    let before = model.observe();
    assert_eq!(model.step(deliver(1, 0)).verdict, Verdict::CommitRefused);
    let after = model.observe();
    assert_eq!(after.state, before.state);
    assert!(after.held.is_empty());
    assert_eq!(after.outbox.len(), 2);
    assert_eq!(after.outbox[1].intent, before.held[0].intent);
}

/// A refusal at the door comes before any commit and consumes nothing: the
/// carrier keeps the completion and its next delivery is admitted (LLP
/// 1172.005 E11). Only a commit's refusal spends it.
#[test]
fn refusal_at_the_door_consumes_nothing() {
    let life = |life| Command::Life { owner: 3, life };
    let foreign = Command::ForeignDelivery {
        session: 7,
        ticket: 1,
        completion: Completion {
            sequence: 0,
            answer: Answer::Value(1),
        },
    };
    let cases = [
        (
            vec![Command::Suspend],
            Verdict::Suspended,
            vec![Command::Resume],
        ),
        (
            vec![life(Life::HiddenPaused)],
            Verdict::OwnerPaused,
            vec![life(Life::Active)],
        ),
        (vec![], Verdict::WrongSession, vec![]),
        (vec![], Verdict::UnknownCapability, vec![]),
        (vec![], Verdict::OutOfOrder, vec![]),
    ];
    for (before, refusal, after) in cases {
        let mut commands = before.clone();
        commands.push(match refusal {
            Verdict::WrongSession => foreign.clone(),
            Verdict::UnknownCapability => deliver(9, 0),
            Verdict::OutOfOrder => deliver(1, 1),
            _ => deliver(1, 0),
        });
        commands.extend(after.clone());
        commands.push(deliver(1, 0));
        law(Fixture::Subscription, commands.clone());
        let mut model = setup(Fixture::Subscription);
        for command in &before {
            model.step(command.clone());
        }
        let held = model.observe();
        let refused = commands[before.len()].clone();
        assert_eq!(model.step(refused).verdict, refusal);
        assert_eq!(model.observe(), held);
        for command in after {
            model.step(command);
        }
        assert_eq!(model.step(deliver(1, 0)).verdict, Verdict::Accepted);
    }
    // A duplicate is refused at the door too, and changes nothing.
    let mut model = setup(Fixture::RetiredReply);
    model.step(deliver(1, 0));
    let landed = model.observe();
    assert_eq!(model.step(deliver(1, 0)).verdict, Verdict::Consumed);
    assert_eq!(model.observe(), landed);
}

#[test]
fn effects_release_once_after_acceptance() {
    let mut model = setup(Fixture::RefusedCommit);
    model.step(action(0));
    assert!(model.observe().outbox.is_empty());
    model.step(Command::Drain);
    let issued = model.observe().outbox;
    assert_eq!(issued.len(), 1);
    model.step(Command::Drain);
    assert_eq!(model.observe().outbox, issued);
    law(
        Fixture::RefusedCommit,
        vec![action(0), Command::Drain, Command::Drain],
    );
}

#[test]
fn later_never_completes_inside_issuing_turn() {
    let model = setup(Fixture::RetiredReply);
    assert_eq!(model.observe().state[&0], 0);
    assert_eq!(model.observe().outbox.len(), 1);
}

#[test]
fn durable_operation_lands_once_or_is_unknown() {
    law(
        Fixture::Durable,
        vec![
            Command::End,
            Command::Restore,
            deliver(1, 0),
            deliver(2, 0),
            deliver(2, 0),
        ],
    );
    law(
        Fixture::Durable,
        vec![deliver(1, 0), Command::End, Command::Restore],
    );
    let mut model = setup(Fixture::Durable);
    model.step(Command::End);
    model.step(Command::Restore);
    assert_eq!(model.observe().outbox[1].operation, 1);
    assert_eq!(model.step(deliver(1, 0)).verdict, Verdict::WrongSession);
    model.step(deliver(2, 0));
    model.step(Command::End);
    model.step(Command::Restore);
    assert_eq!(model.observe().state[&0], 1);
    assert_eq!(model.observe().requests[0].accepted.len(), 1);
    let mut unknown = setup(Fixture::Unrecoverable);
    unknown.step(Command::End);
    unknown.step(Command::Restore);
    assert_eq!(unknown.observe().requests[0].outcome, Outcome::Unknown);
}

#[test]
fn durable_operation_outlives_navigation_and_generation() {
    law(
        Fixture::Durable,
        vec![Command::Retire(1), Command::Reload, deliver(1, 0)],
    );
    let mut model = setup(Fixture::Durable);
    model.step(Command::Retire(1));
    model.step(Command::Reload);
    assert_eq!(model.step(deliver(1, 0)).verdict, Verdict::Accepted);
}

#[test]
fn only_the_declared_durable_world_survives_the_session_value() {
    let mut original = setup(Fixture::Durable);
    let old_capability = original.capability(1).expect("issued capability");
    original.step(Command::Suspend);
    let image = original.into_durable();
    let mut restored = Model::from_durable(Fixture::Durable, image, PressMode::Posted);
    assert_eq!(restored.observe().owners.len(), 1);
    assert!(!restored.observe().suspended);
    assert_eq!(
        restored.deliver(
            old_capability,
            Completion {
                sequence: 0,
                answer: Answer::Value(1)
            }
        ),
        Verdict::WrongSession
    );
    assert_eq!(restored.step(deliver(2, 0)).verdict, Verdict::Accepted);
    let image = restored.into_durable();
    let restored = Model::from_durable(Fixture::Durable, image, PressMode::Posted);
    assert_eq!(restored.observe().state[&0], 1);
    assert_eq!(restored.observe().requests[0].accepted.len(), 1);
    assert_eq!(restored.observe().outbox.len(), 2);
}

#[test]
fn press_posted_and_synchronous_have_same_settled_result() {
    for app in Fixture::ALL {
        let result = search::exhaustive(&|press| Model::new(app, 100, press), app, 0);
        assert_eq!(result.failure, None, "{app:?}");
    }
}

#[test]
fn stale_generation_is_refused() {
    law(Fixture::RetiredReply, vec![Command::Reload, deliver(1, 0)]);
    let mut model = setup(Fixture::RetiredReply);
    model.step(Command::Reload);
    assert_eq!(model.step(deliver(1, 0)).verdict, Verdict::StaleGeneration);
}

#[test]
fn sessions_are_isolated() {
    let first = setup(Fixture::RetiredReply);
    let mut second = Model::new(Fixture::RetiredReply, 200, PressMode::Posted);
    for c in Fixture::RetiredReply.setup() {
        second.step(c);
    }
    let before = second.observe();
    let cap = first.capability(1).expect("issued capability");
    assert_eq!(
        second.deliver(
            cap,
            Completion {
                sequence: 0,
                answer: Answer::Value(1)
            }
        ),
        Verdict::WrongSession
    );
    assert_eq!(before, second.observe());
    let trace = trace_text(&second.records());
    let mut replayed = Model::new(Fixture::RetiredReply, 200, PressMode::Posted);
    for record in parse_trace(&trace).expect("foreign delivery trace") {
        replayed.step(record.input);
    }
    assert_eq!(trace_text(&replayed.records()), trace);
    assert_eq!(replayed.observe(), second.observe());
}

#[test]
fn one_suspension_gate_holds_every_protocol() {
    for app in [
        Fixture::RetiredReply,
        Fixture::Timer,
        Fixture::Subscription,
        Fixture::Durable,
    ] {
        law(
            app,
            vec![
                Command::Suspend,
                deliver(1, 0),
                Command::Resume,
                deliver(1, 0),
            ],
        );
        let mut model = setup(app);
        model.step(Command::Suspend);
        assert_eq!(model.step(deliver(1, 0)).verdict, Verdict::Suspended);
        model.step(Command::Resume);
        assert_eq!(model.step(deliver(1, 0)).verdict, Verdict::Accepted);
    }
}

#[test]
fn owner_retirement_is_final_and_cancels_descendants() {
    let mut model = setup(Fixture::Timer);
    model.step(Command::Retire(1));
    assert!(
        model
            .observe()
            .owners
            .iter()
            .filter(|o| o.id > 0)
            .all(|o| o.life == Life::Retired)
    );
    assert_eq!(model.observe().capabilities[0].status, Status::Cancelled);
    assert_eq!(
        model
            .step(Command::Life {
                owner: 1,
                life: Life::Active
            })
            .verdict,
        Verdict::OwnerGone
    );
    let command = Command::Create {
        parent: 0,
        kind: OwnerKind::Visit,
        key: 1,
    };
    assert_eq!(model.step(command.clone()).verdict, Verdict::Accepted);
    let id = model.observe().owners.last().unwrap().id;
    assert_ne!(id, 1);
    assert_eq!(model.step(command).verdict, Verdict::Accepted);
    assert_eq!(model.observe().owners.last().unwrap().id, id);
}

#[test]
fn hidden_paused_inactive_and_destroyed_are_distinct() {
    let mut model = setup(Fixture::Timer);
    model.step(Command::Life {
        owner: 3,
        life: Life::HiddenPaused,
    });
    assert_eq!(model.step(deliver(1, 0)).verdict, Verdict::OwnerPaused);
    model.step(Command::Life {
        owner: 3,
        life: Life::HiddenKept,
    });
    assert_eq!(model.step(deliver(1, 0)).verdict, Verdict::Accepted);
    let mut model = setup(Fixture::Timer);
    model.step(Command::Life {
        owner: 3,
        life: Life::Inactive,
    });
    assert_eq!(model.step(deliver(1, 0)).verdict, Verdict::OwnerInactive);
    model.step(Command::Life {
        owner: 3,
        life: Life::Active,
    });
    assert_eq!(model.step(deliver(1, 0)).verdict, Verdict::Cancelled);
}

#[test]
fn sends_order_refetch_and_overlapping_reads_can_reorder() {
    law(
        Fixture::MutationRefetch,
        vec![
            action(1),
            Command::Drain,
            deliver(2, 0),
            deliver(1, 0),
            deliver(2, 0),
        ],
    );
    let mut model = setup(Fixture::MutationRefetch);
    model.step(action(1));
    model.step(Command::Drain);
    assert_eq!(
        model.step(deliver(2, 0)).verdict,
        Verdict::UnknownCapability
    );
    model.step(deliver(1, 0));
    assert_eq!(model.observe().outbox.len(), 3);
    assert_eq!(model.step(deliver(2, 0)).verdict, Verdict::Accepted);
    law(Fixture::Overlap, vec![deliver(2, 0), deliver(1, 0)]);
}

#[test]
fn failed_and_dropped_requests_are_explicit() {
    let mut model = setup(Fixture::Overlap);
    model.step(Command::Deliver {
        ticket: 1,
        completion: Completion {
            sequence: 0,
            answer: Answer::Failed(503),
        },
    });
    model.step(Command::Drop(2));
    assert_eq!(model.observe().state[&2], 1);
    assert_eq!(model.observe().requests[1].outcome, Outcome::Unknown);
    assert_eq!(
        model.step(deliver(999, 0)).verdict,
        Verdict::UnknownCapability
    );
}

#[test]
fn evaluation_from_scratch_equals_incremental_result() {
    for app in Fixture::ALL {
        law(
            app,
            vec![
                action(0),
                Command::Drain,
                action(2),
                Command::Drain,
                deliver(1, 0),
            ],
        );
    }
}

#[test]
fn unread_state_is_not_evaluated_and_noop_has_no_revision() {
    let mut model = setup(Fixture::Counter);
    model.step(action(2));
    let response = model.step(Command::Drain);
    assert!(response.records[0].reads.is_empty());
    assert_eq!(response.observation.revision, 0);
    model.step(action(0));
    let response = model.step(Command::Drain);
    assert_eq!(response.records[0].reads, State::from([(0, 0)]));
    assert_eq!(response.observation.revision, 1);
}

#[test]
fn records_roundtrip_and_replay_byte_for_byte() {
    let app = Fixture::MutationRefetch;
    let commands = [app.setup(), vec![deliver(1, 0), deliver(2, 0)]].concat();
    let mut model = app.model();
    for command in &commands {
        model.step(command.clone());
    }
    let text = trace_text(&model.records());
    assert_eq!(parse_trace(&text).expect("trace"), model.records());
    assert_eq!(text, include_str!("../golden/mutation.trace"));
    let requests = request_text(&model.observe().requests);
    assert_eq!(
        parse_requests(&requests).expect("requests"),
        model.observe().requests
    );
    assert_eq!(requests, include_str!("../golden/mutation.requests"));
    let schedule = Schedule {
        scenario: app as u16,
        seed: 7,
        commands,
    };
    assert_eq!(
        schedule.to_text(),
        include_str!("../golden/mutation.schedule")
    );
    assert_eq!(
        Schedule::from_text(&schedule.to_text()),
        Ok(schedule.clone())
    );
    assert_eq!(
        search::replay(&|press| Model::new(app, 100, press), &schedule),
        None
    );
}

#[test]
fn codecs_refuse_malformed_records_with_a_fix() {
    // Unsupported versions and malformed bodies are separate cases.
    for text in ["", "exact-trace 1\n", "exact-trace 3\n"] {
        assert!(parse_trace(text).is_err());
    }
    for (body, diagnostic) in [
        ("0\tx", "eight tab-separated"),
        ("0\tdrain\t1\t0 0\tIdle\t0\t-\t0", "Truncated"),
        ("1\tdrain\t\t0 0\tIdle\t0\t-\t0", "contiguous"),
        ("0\tdrain extra\t\t0 0\tIdle\t0\t-\t0", "Trailing"),
        ("0\tdrain\t0 1 0 2\t0 0\tIdle\t0\t-\t0", "Duplicate read"),
        ("0\tdrain\t\t0 0\tIdle\t1\t-\t0", "Release count"),
        ("0\tdrain\t\t0 0\tIdle\t\t-\t0", "Missing release"),
        ("0\tdrain\t\t0 0\tIdle\t0\t-\t1", "Cancellation count"),
        ("0\tdrain\t\t0 0\tIdle\t0\t-\t", "Missing cancellation"),
        ("0\tdrain\t\t0 0\tOther\t0\t-\t0", "Unknown tag"),
        (
            "0\tdrain\t\t1 0 1 1 2 1 0\tIdle\t0\t-\t0",
            "Invalid source range",
        ),
        (
            "0\tdrain\t\t0 1 3 one 0 independent 1 1 0 1\tIdle\t0\t-\t0",
            "Invalid ordering",
        ),
        ("0\tdrain\t\t0 0 extra\tIdle\t0\t-\t0", "Trailing"),
        ("0\tdrain\t\t0 0\tIdle\t0\tx\t0", "Invalid checkpoint"),
    ] {
        let error = parse_trace(&format!("exact-trace 2\n{body}\n")).expect_err(body);
        assert!(error.contains(diagnostic), "{body}: {error}");
    }
    assert!(parse_trace("exact-trace 2\n0\tdrain\t\t0 0\tIdle\t0\t-\t0\n").is_ok());
    for text in [
        "exact-schedule 1 0 0\n",
        "exact-schedule 2 0 0\ndrain extra\n",
        "exact-schedule 2 0 0 extra\n",
    ] {
        assert!(Schedule::from_text(text).is_err());
    }
    for text in [
        "exact-requests 1\n",
        "exact-requests 2\n1 0 1 0 1 0 0 other\n",
        "exact-requests 2\n1 0 1 0 1 0 0 pending extra\n",
    ] {
        assert!(parse_requests(text).is_err());
    }
    for verdict in Verdict::ALL {
        assert!(!verdict.fix().is_empty());
    }
}

#[test]
fn posted_queue_is_bounded_and_synchronous_calls_do_not_overtake() {
    let mut model = setup(Fixture::Counter);
    for _ in 0..8 {
        assert_eq!(model.step(action(4)).verdict, Verdict::Queued);
    }
    assert_eq!(model.step(action(0)).verdict, Verdict::QueueFull);
    let response = model.step(Command::Call {
        call: Call::Sync(SyncCall::Resize),
        owner: 3,
        action: 0,
    });
    assert_eq!(response.verdict, Verdict::Accepted);
    let writes: Vec<_> = response.records[0]
        .waited
        .iter()
        .map(|r| (r.input.clone(), r.proposal.writes[0].value))
        .collect();
    let values = [2, 22, 222, 2222, 22222, 222222, 2222222, 22222222];
    assert_eq!(
        writes,
        values
            .into_iter()
            .map(|v| (Command::Drain, v))
            .collect::<Vec<_>>()
    );
    assert_eq!(
        response.records[0].input,
        Command::Call {
            call: Call::Sync(SyncCall::Resize),
            owner: 3,
            action: 0
        }
    );
    assert_eq!(response.records[0].proposal.writes[0].value, 22_222_223);
    assert!(model.observe().queued.is_empty());
    assert_eq!(model.observe().state[&0], 22_222_223);
}

#[test]
fn exhaustive_gate_checks_every_fixture() {
    let mut states = 0;
    let mut transitions = 0;
    for app in Fixture::ALL {
        let result = search::exhaustive(&|press| Model::new(app, 100, press), app, 3);
        assert_eq!(result.failure, None, "{app:?}");
        assert_eq!(result.bound, 3);
        states += result.states;
        transitions += result.transitions;
    }
    println!("GATE_STATES {states} TRANSITIONS {transitions} BOUND 3");
}

#[test]
fn seeded_random_is_machine_independent_and_replays() {
    for app in Fixture::ALL {
        let factory = |press| Model::new(app, 100, press);
        let first = search::random(&factory, app, 0x1234, 80);
        assert_eq!(first.failure, None, "{app:?}");
        assert_eq!(first, search::random(&factory, app, 0x1234, 80));
    }
}

/// Faults exist only in this test compilation. The CLI executes this test and
/// captures its verdict; ordinary model consumers cannot enable a fault.
#[test]
fn mutants_are_found_with_minimal_schedules() {
    let cases = [
        (Fault::Owner, Fixture::RetiredReply, Law::RetiredOwner),
        (
            Fault::Generation,
            Fixture::RetiredReply,
            Law::StaleGeneration,
        ),
        (
            Fault::EarlyEffect,
            Fixture::RefusedCommit,
            Law::RefusedCheckpoint,
        ),
        (
            Fault::RefusedCapability,
            Fixture::RefusedCommit,
            Law::RefusedCheckpoint,
        ),
        (Fault::OneShot, Fixture::RetiredReply, Law::OneShot),
        (
            Fault::Subscription,
            Fixture::Subscription,
            Law::SubscriptionOrder,
        ),
        (
            Fault::OutboxCheckpoint,
            Fixture::RefusedCommit,
            Law::RefusedCheckpoint,
        ),
        (Fault::Suspension, Fixture::Timer, Law::Suspension),
        (Fault::Session, Fixture::Durable, Law::SessionIsolation),
        (
            Fault::LostDurable,
            Fixture::Durable,
            Law::DurableOnceOrUnknown,
        ),
        (
            Fault::DoubleDurable,
            Fixture::Durable,
            Law::DurableOnceOrUnknown,
        ),
        (Fault::InlineAnswer, Fixture::RefusedCommit, Law::Later),
        (Fault::Evaluation, Fixture::Counter, Law::Later),
        (Fault::NoopRevision, Fixture::Counter, Law::NoopRevision),
        (Fault::Cancellation, Fixture::Timer, Law::Cancellation),
        (
            Fault::NetworkOrder,
            Fixture::MutationRefetch,
            Law::NetworkOrder,
        ),
        (Fault::ReadLedger, Fixture::Counter, Law::FreshEvaluation),
        (Fault::Record, Fixture::Counter, Law::RecordReplay),
        (
            Fault::LostEffect,
            Fixture::RefusedCommit,
            Law::AcceptedEffects,
        ),
        (Fault::LostAck, Fixture::Durable, Law::DurableOnceOrUnknown),
        (Fault::Press, Fixture::Counter, Law::PressEquivalence),
        (Fault::Revive, Fixture::Timer, Law::RetiredOwner),
        (
            Fault::PauseDropsQueue,
            Fixture::Counter,
            Law::QueuedLifetime,
        ),
        (
            Fault::KeepCancelledQueue,
            Fixture::Counter,
            Law::QueuedLifetime,
        ),
        (Fault::RefuseAll, Fixture::Counter, Law::CommitVerdict),
        (
            Fault::SupersededAttempt,
            Fixture::Durable,
            Law::TransportLiveness,
        ),
        (
            Fault::StaleBarrier,
            Fixture::MutationRefetch,
            Law::NetworkOrder,
        ),
        (
            Fault::TerminalOutcome,
            Fixture::Durable,
            Law::DurableOnceOrUnknown,
        ),
        (Fault::SyncOvertake, Fixture::Counter, Law::PressEquivalence),
        (
            Fault::LostHeld,
            Fixture::MutationRefetch,
            Law::AcceptedEffects,
        ),
        (Fault::RestoreRecord, Fixture::Durable, Law::RecordReplay),
        (
            Fault::ReloadHeld,
            Fixture::MutationRefetch,
            Law::StaleGeneration,
        ),
        (
            Fault::LostHeldRecovery,
            Fixture::DurableOrdered,
            Law::AcceptedEffects,
        ),
        (
            Fault::PausedHeld,
            Fixture::MutationRefetch,
            Law::QueuedLifetime,
        ),
        (
            Fault::PrematureRecovery,
            Fixture::DurableOrdered,
            Law::NetworkOrder,
        ),
        (
            Fault::EndBarrier,
            Fixture::MutationRefetch,
            Law::TransportLiveness,
        ),
        (
            Fault::SuspendedPress,
            Fixture::Counter,
            Law::PressEquivalence,
        ),
        (
            Fault::FullQueuePress,
            Fixture::Counter,
            Law::PressEquivalence,
        ),
        (Fault::UnrecordedCreate, Fixture::Counter, Law::RecordReplay),
        (Fault::HistoryRecord, Fixture::Counter, Law::RecordReplay),
        (Fault::NetRevision, Fixture::Counter, Law::NoopRevision),
        (
            Fault::HeldIssueTurn,
            Fixture::MutationRefetch,
            Law::RequestIssue,
        ),
        (Fault::RestoreIssueTurn, Fixture::Durable, Law::RequestIssue),
        (Fault::DropVerdict, Fixture::Durable, Law::TicketVerdict),
        (
            Fault::ReloadCancellationRecord,
            Fixture::MutationRefetch,
            Law::ReloadCancellation,
        ),
        // A refused commit that leaves its completion deliverable; one that
        // spends it and reports nothing; one that spends at the door.
        (
            Fault::RefusedKeeps,
            Fixture::RetiredReply,
            Law::RefusedCheckpoint,
        ),
        (
            Fault::SilentSpend,
            Fixture::RetiredReply,
            Law::RefusedCheckpoint,
        ),
        (
            Fault::DoorSpends,
            Fixture::RetiredReply,
            Law::RefusedCheckpoint,
        ),
    ];
    let count = cases.len();
    for (fault, app, expected) in cases {
        let factory = |press| {
            let mut model = Model::new(app, 100, press);
            model.fault = Some(fault);
            model
        };
        let result = search::exhaustive(&factory, app, 3);
        let failure = result
            .failure
            .unwrap_or_else(|| panic!("Explorer missed {fault:?}"));
        assert_eq!(failure.law, expected, "{fault:?}: {failure:?}");
        assert!(
            search::replay(&factory, &failure.schedule).is_some(),
            "{fault:?}"
        );
        for i in 0..failure.schedule.commands.len() {
            let mut candidate = failure.schedule.clone();
            candidate.commands.remove(i);
            assert!(
                !search::replay(&factory, &candidate).is_some_and(|f| f.law == failure.law),
                "Schedule for {fault:?} is not minimal"
            );
        }
        println!(
            "MUTANT {fault:?} {:?}\n{}",
            failure.law,
            failure.schedule.to_text()
        );
    }
    println!("MUTANTS_FOUND {count}");
}

#[test]
fn counter_arithmetic_overflow_returns_app_refused() {
    let mut model = setup(Fixture::Counter);
    let mut commands = Vec::new();
    for _ in 0..19 {
        model.step(action(4));
        assert_eq!(model.step(Command::Drain).verdict, Verdict::Accepted);
        commands.push(action(4));
        commands.push(Command::Drain);
    }
    let before = model.observe();
    assert_eq!(before.state[&0], 2_222_222_222_222_222_222);
    model.step(action(4));
    let refused = model.step(Command::Drain);
    assert_eq!(refused.verdict, Verdict::AppRefused);
    assert_eq!(refused.observation.state, before.state);
    assert_eq!(refused.observation.revision, before.revision);
    commands.push(action(4));
    commands.push(Command::Drain);
    law(Fixture::Counter, commands);

    let checkpoint = DurableState {
        session: 100,
        state: State::from([(0, i64::MAX)]),
        capabilities: vec![],
        requests: vec![],
        held: vec![],
        next_ticket: 1,
        next_operation: 1,
    };
    let mut max_model = Fixture::Counter.model();
    max_model.step(Command::End);
    assert_eq!(
        max_model
            .step(Command::RestoreFrom(Box::new(checkpoint)))
            .verdict,
        Verdict::Accepted
    );
    for command in Fixture::Counter.setup() {
        max_model.step(command);
    }
    let before = max_model.observe();
    assert_eq!(before.state[&0], i64::MAX);
    max_model.step(action(3));
    let refused = max_model.step(Command::Drain);
    assert_eq!(refused.verdict, Verdict::AppRefused);
    assert_eq!(refused.observation.state, before.state);
    assert_eq!(refused.observation.revision, before.revision);
}

#[test]
fn checkpoint_and_trace_text_roundtrip_all_variants() {
    let intent = Intent {
        owner: 0,
        kind: Kind::Durable(Recovery::Idempotent),
        handler: 7,
        ordering: Ordering::Send(3),
        source: Source {
            file: 1,
            start: 2,
            end: 9,
        },
    };
    let checkpoint = DurableState {
        session: 5,
        state: State::from([(1, 10), (2, -20)]),
        capabilities: vec![
            CapabilityView {
                work: Work {
                    identity: CapabilityInfo {
                        ticket: 1,
                        session: 4,
                        generation: 1,
                        owner: 0,
                        kind: Kind::Durable(Recovery::Idempotent),
                    },
                    intent: intent.clone(),
                    operation: 1,
                },
                status: Status::Pending { next: 2 },
                transport_pending: true,
            },
            CapabilityView {
                work: Work {
                    identity: CapabilityInfo {
                        ticket: 2,
                        session: 5,
                        generation: 1,
                        owner: 0,
                        kind: Kind::Durable(Recovery::Idempotent),
                    },
                    intent: intent.clone(),
                    operation: 2,
                },
                status: Status::Consumed,
                transport_pending: false,
            },
        ],
        requests: vec![
            RequestRecord {
                operation: 1,
                issued_turn: 1,
                tickets: vec![1],
                accepted: vec![],
                outcome: Outcome::Pending,
                source: intent.source,
            },
            RequestRecord {
                operation: 2,
                issued_turn: 2,
                tickets: vec![2],
                accepted: vec![Completion {
                    sequence: 1,
                    answer: Answer::Value(42),
                }],
                outcome: Outcome::Landed(Answer::Value(42)),
                source: intent.source,
            },
            RequestRecord {
                operation: 3,
                issued_turn: 3,
                tickets: vec![],
                accepted: vec![],
                outcome: Outcome::Refused(Verdict::AppRefused),
                source: intent.source,
            },
        ],
        held: vec![HeldWork {
            operation: 1,
            intent,
        }],
        next_ticket: 3,
        next_operation: 4,
    };
    let encoded = checkpoint.to_text();
    let decoded = DurableState::from_text(&encoded).expect("checkpoint decodes");
    assert_eq!(decoded, checkpoint);
    assert_eq!(decoded.to_text(), encoded);

    let child = Record {
        index: 0,
        input: Command::Drain,
        reads: State::from([(1, 10)]),
        proposal: Proposal::default(),
        verdict: Verdict::Idle,
        released: vec![],
        waited: vec![],
        cancelled: vec![],
    };
    let trace = vec![Record {
        index: 0,
        input: Command::ForeignDelivery {
            session: 9,
            ticket: 4,
            completion: Completion {
                sequence: 2,
                answer: Answer::Failed(503),
            },
        },
        reads: State::from([(1, 10), (2, -20)]),
        proposal: Proposal {
            writes: vec![Write {
                key: 1,
                value: 11,
                source: Source {
                    file: 0,
                    start: 1,
                    end: 4,
                },
            }],
            effects: vec![],
        },
        verdict: Verdict::Accepted,
        released: vec![1, 2],
        waited: vec![child],
        cancelled: vec![3],
    }];
    let text = trace_text(&trace);
    assert_eq!(parse_trace(&text).expect("trace decodes"), trace);
}

#[test]
fn truncated_proposals_refuse_impossible_write_and_effect_counts() {
    for proposal in [usize::MAX.to_string(), format!("0 {}", usize::MAX)] {
        let trace = format!("exact-trace 2\n0\tdrain\t\t{proposal}\tIdle\t0\t-\t0\n");
        assert!(parse_trace(&trace).is_err());
    }
}
