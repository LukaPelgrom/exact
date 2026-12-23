use super::*;
use exact_plan::builder::PlanBuilder;

/// Checking one declared refresh reads one count, independent of the number
/// of retained writers. The seed searches all counts before the same check.
#[test]
fn failed_reply_reads_only_its_refresh_targets() {
    for n in [8, 64] {
        let mut builder = PlanBuilder::default();
        let ids: Vec<_> = (0..n)
            .map(|i| builder.resource(&format!("r{i}"), "read", &[], TypesId(0), None))
            .collect();
        let mutation = builder.mutation("save", SlotsId(0), TypesId(0));
        builder.mutation_refreshes(mutation, &ids[..1]);
        let data: Data = Data {
            refresh_writers: vec![1; n],
            ..Data::default()
        };
        for seed in [false, true] {
            data.refresh_reads.set(0);
            let mut changes = MutationChanges::default();
            let start = std::time::Instant::now();
            if seed {
                for id in &ids[1..] {
                    assert_eq!(data.refresh_count(id.0 as usize), 1);
                }
            }
            changes
                .adjust_refreshes(&data, builder.plan(), 0, -1, Some(false))
                .unwrap();
            let elapsed = start.elapsed();
            let reads = data.refresh_reads.get();
            let bound = |reads| (reads == 1).then_some(()).ok_or(reads);
            assert_eq!(changes.refresh, [0]);
            assert_eq!(bound(reads), if seed { Err(n) } else { Ok(()) });
            println!("{n} retained writers, seed={seed}: {reads} refresh reads in {elapsed:?}");
        }
    }
}

/// Five repeated refreshes and five sends all install into the same two outboxes.
#[test]
fn prepare_reserves_the_entire_release_and_cancellation_batch() {
    check_release_and_retirement::<true>();
    check_release_and_retirement::<false>();
    assert_eq!(Failure::option(Some(&Failure::retired())), Value::NONE);
}

fn check_release_and_retirement<const CALLS: bool>() {
    let mut builder = PlanBuilder::default();
    let feed = builder.resource("feed", "read", &[], TypesId(0), None);
    let m = builder.mutation("save", SlotsId(0), TypesId(0));
    builder.mutation_refreshes(m, &[feed]);
    let plan = builder.plan();
    let call = || host_call("save", "read", vec![]);
    let mut data: Data<true, CALLS> = Data {
        resources: vec![Resource {
            name: "feed".into(),
            source: "read".into(),
            ty: TypesId(0),
            context: 0,
            placeholder: Value::NONE,
            baked: None,
            args: Box::default(),
            gate: None,
            mount: None,
            held: Default::default(),
            family: None,
            binding: 0,
            sample: SampleKind::None,
            fetch: None,
        }],
        mutations: vec![Mutation::default()],
        refresh_writers: vec![0],
        next: 1,
        ..Data::default()
    };
    let mut changes = MutationChanges::<0> {
        refresh: vec![0; 5],
        refresh_writers: [(0, 1)].into(),
        ..MutationChanges::default()
    };
    changes.rows.insert(0, Mutation::default());
    changes.opening.insert(0, 5);
    for seq in 1..=5 {
        changes.opens.push((
            0,
            Pending {
                source: exact_plan::StrId(0),
                fetch: None,
                work: Ok(call()),
                seq,
            },
        ));
    }
    let mut core = exact_core::CoreSession::new(7);
    let questions = [(
        0,
        Question::Ask {
            args: Items::default(),
            work: call(),
        },
    )]
    .into();
    let book: &mut dyn Book = &mut data;
    let effects: MutationEffects = changes.into();
    assert_eq!(effects.refresh, [0; 5]);
    let prepared = core
        .turn(|t| book.prepare(plan, t, questions, Some(effects), &|_| unreachable!()))
        .unwrap();
    assert!(data.issued.capacity() >= 10);
    assert!(data.events.released.capacity() >= 10);
    assert!(data.cancelled.capacity() >= 8);
    assert!(data.events.cancelled.capacity() >= 8);
    Book::install(&mut data, prepared, 0.);
    // Four requests and four newest sends give way to their successors.
    assert_eq!(data.cancelled, [1, 2, 3, 4, 6, 7, 8, 9]);
    assert_eq!(data.issued.len(), 10);

    // Retiring the surviving send must reconcile the last writer without a reply.
    let last = data.issued.last().unwrap().capability;
    let retired = data
        .mutations(
            plan,
            vec![],
            vec![],
            &mut vec![],
            None,
            Some((last, Err(Failure::retired()))),
        )
        .unwrap();
    assert_eq!(retired.refresh, [0]);
    assert_eq!(retired.refresh_writers[&0], 0);
    let row = &retired.rows[&0];
    assert_eq!(Failure::option(row.failure.as_ref()), Value::NONE);
    assert!(retired.value.is_none() && row.failure.is_none() && !row.follow);
}
