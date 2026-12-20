use super::*;
use std::{
    collections::{BTreeMap, HashSet},
    env,
    process::Command,
    time::Instant,
};

fn construction_generation() -> u64 {
    let generation = ReplyEpoch::default().issue_for_owner(7, 1, 1).0.generation;
    assert!(((1 << 52)..(1 << 53)).contains(&generation));
    assert_eq!(generation as f64 as u64, generation);
    generation
}

fn pairwise_distinct(generations: impl IntoIterator<Item = u64>) -> bool {
    let mut seen = HashSet::new();
    generations
        .into_iter()
        .all(|generation| seen.insert(generation))
}

#[test]
fn construction_generations_differ_across_processes() {
    const CHILD: &str = "EXACT_REPLY_GENERATION_CHILD";
    const OUTPUT: &str = "reply-generation=";
    if env::var_os(CHILD).is_some() {
        println!("\n{OUTPUT}{}", construction_generation());
        return;
    }

    let start = Instant::now();
    let child_generation = || {
        let output = Command::new(env::current_exe().unwrap())
            .args([
                "--exact",
                "reply_authority::tests::construction_generations_differ_across_processes",
                "--nocapture",
            ])
            .env(CHILD, "1")
            .output()
            .unwrap();
        let stdout = String::from_utf8(output.stdout).unwrap();
        assert!(output.status.success(), "{stdout}\n{:?}", output.stderr);
        stdout
            .lines()
            .find_map(|line| line.strip_prefix(OUTPUT))
            .expect("the child must issue one generation")
            .parse::<u64>()
            .unwrap()
    };
    let local = [construction_generation(), construction_generation()];
    let children = [child_generation(), child_generation()];
    assert!(
        pairwise_distinct(local),
        "two local constructions reused a generation"
    );
    assert!(
        pairwise_distinct(local.into_iter().chain(children)),
        "two processes reused a generation"
    );
    assert!(!pairwise_distinct(
        local.into_iter().chain([children[0]; 2])
    ));
    println!(
        "four constructions across three processes: {:?}",
        start.elapsed()
    );
}

#[test]
fn ten_thousand_construction_generations_are_distinct() {
    let start = Instant::now();
    let generations = (0..10_000).map(|_| construction_generation());
    assert!(
        pairwise_distinct(generations),
        "a construction reused a generation"
    );
    assert!(!pairwise_distinct([construction_generation(); 10_000]));
    println!("10,000 constructions in one process: {:?}", start.elapsed());
}

#[test]
fn admission_looks_up_only_the_addressed_owner() {
    for retained in [8, 64] {
        let mut epoch = ReplyEpoch::default();
        let issued: BTreeMap<_, _> = (1..=retained)
            .map(|ticket| (ticket, epoch.issue_for_owner(7, ticket, ticket)))
            .collect();
        let (current, stamp) = &issued[&retained];
        let check = |info: &CapabilityInfo, seed_scan| {
            let mut accesses = 0;
            let start = Instant::now();
            let verdict = epoch.admit(7, info, stamp, |ticket| {
                if seed_scan {
                    for entry in &issued {
                        std::hint::black_box(entry);
                        accesses += 1;
                    }
                }
                accesses += 1;
                issued
                    .get(&ticket)
                    .map(|(info, _)| (info.owner, Verdict::Queued))
            });
            println!(
                "{retained} leases: {verdict:?}, {accesses} accesses, {:?}",
                start.elapsed()
            );
            (verdict, accesses)
        };
        let mut wrong = current.clone();
        wrong.session += 1;
        assert_eq!(check(&wrong, false), (Verdict::WrongSession, 0));
        wrong.session = current.session;
        wrong.generation += 1;
        assert_eq!(check(&wrong, false), (Verdict::StaleGeneration, 0));
        wrong.generation = current.generation;
        wrong.owner += 1;
        assert_eq!(check(&wrong, false), (Verdict::OwnerGone, 1));
        assert_eq!(check(current, false), (Verdict::Queued, 1));
        let within_bound = |(_, accesses)| accesses <= 1;
        assert!(within_bound(check(current, false)));
        assert!(!within_bound(check(current, true)));
    }
}
