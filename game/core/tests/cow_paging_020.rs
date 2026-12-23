//! Acceptance checks for LLP 1183.020: per-column CoW copy & 64-row subpage
//! attribution, CopyAudit advisories, and PagedMap/EntityMap ergonomics.

use exact_game_core::{
    components, CopyFinding, Data, EntityMap, Game, Identity, Input, PagedMap, Registration, Sim,
    World,
};

mod cow_game {
    use super::*;

    #[derive(Clone, Copy, Data)]
    #[data(name = "llp1183_020.Hot")]
    pub struct Hot {
        pub vals: [f32; 10], // 40 bytes
    }

    #[derive(Clone, Copy, Data)]
    #[data(name = "llp1183_020.Cold")]
    pub struct Cold {
        pub vals: [u64; 8], // 64 bytes
    }

    #[derive(Clone, Copy, Data)]
    #[data(name = "llp1183_020.Rare")]
    pub struct Rare {
        pub vals: [u64; 8], // 64 bytes
    }

    #[derive(Clone, Copy, Data)]
    #[data(name = "llp1183_020.Mover")]
    pub struct Mover;

    components! { saved: [Hot, Cold, Rare, Mover] }

    pub struct G<const ROWS: usize>;
    impl<const ROWS: usize> Game for G<ROWS> {
        type Args = u32;
        fn registration() -> Registration {
            Registration::new().list(list()).page_rows(ROWS)
        }
        fn setup(w: &mut World, &n: &u32) {
            for i in 0..n {
                let e = w.spawn((
                    Hot {
                        vals: [i as f32; 10],
                    },
                    Cold {
                        vals: [u64::from(i); 8],
                    },
                ));
                // 16 sparse movers spread ~1 per 512 rows (0.2% of 8,000 entities).
                if i % 512 == 7 {
                    w.insert(e, Mover);
                    w.insert(e, Rare { vals: [1; 8] });
                }
            }
        }
        fn tick(w: &mut World, _: &Input, _: &u32) {
            for (_, mut h) in w.query::<&mut Hot>().with::<Mover>().iter() {
                h.vals[0] += 1.0;
            }
        }
    }
}

// The per-column counters exist only in development builds (LLP 1183.020 P1).
#[cfg(debug_assertions)]
#[test]
fn column_copy_stats_and_audit() {
    use cow_game::*;

    // 1. Without a held checkpoint: 0 pages copied, HighCopyAmplification does NOT fire.
    let mut sim_no_cp = Sim::new::<G<512>>(8_192, 1, Identity::default()).unwrap();
    sim_no_cp.reset_counters();
    sim_no_cp.step(1);
    let audit_no_cp = sim_no_cp.copy_audit();
    assert!(
        !audit_no_cp
            .findings
            .iter()
            .any(|f| matches!(f, CopyFinding::HighCopyAmplification { .. })),
        "no checkpoint held -> no CoW copy amplification finding"
    );

    // 2. With a held checkpoint at 512 rows: 100% of copies attributed to `Hot`, 0 to `Cold`.
    let mut sim_512 = Sim::new::<G<512>>(8_192, 1, Identity::default()).unwrap();
    let _cp512 = sim_512.checkpoint();
    sim_512.reset_counters();
    sim_512.step(1);

    let audit_512 = sim_512.copy_audit();
    let hot_512 = audit_512
        .columns
        .iter()
        .find(|c| c.name == "llp1183_020.Hot")
        .expect("Hot column stats");
    let cold_512 = audit_512
        .columns
        .iter()
        .find(|c| c.name == "llp1183_020.Cold")
        .expect("Cold column stats");
    assert_eq!(hot_512.pages_copied, 16);
    assert_eq!(hot_512.rows_written, 16);
    assert_eq!(hot_512.copied_subpages_64, 16);
    assert_eq!(cold_512.pages_copied, 0);
    assert_eq!(cold_512.bytes_copied, 0);
    assert_eq!(
        hot_512.projected_64_row_bytes(),
        Some(16 * 64 * 40),
        "projected 64-row bytes match exact subpage count"
    );

    // HighCopyAmplification fires for Hot, and SparseColumn fires for Rare.
    assert!(audit_512.findings.iter().any(|f| matches!(
        f,
        CopyFinding::HighCopyAmplification {
            component: "llp1183_020.Hot",
            ..
        }
    )));
    assert!(audit_512.findings.iter().any(|f| matches!(
        f,
        CopyFinding::SparseColumn {
            component: "llp1183_020.Rare",
            ..
        }
    )));

    // 3. Same workload at 64 rows copies 8x fewer bytes!
    let mut sim_64 = Sim::new::<G<64>>(8_192, 1, Identity::default()).unwrap();
    let _cp64 = sim_64.checkpoint();
    sim_64.reset_counters();
    sim_64.step(1);
    let hot_64 = sim_64
        .column_stats()
        .into_iter()
        .find(|c| c.name == "llp1183_020.Hot")
        .unwrap();
    assert_eq!(hot_64.pages_copied, 16);
    assert_eq!(
        hot_64.bytes_copied,
        hot_512.projected_64_row_bytes().unwrap()
    );
    assert!(
        hot_512.bytes_copied >= hot_64.bytes_copied * 4,
        "64-row pages must copy >=4x fewer bytes on sparse 0.2% movers (512={} vs 64={})",
        hot_512.bytes_copied,
        hot_64.bytes_copied
    );

    // reset_counters clears per-column counters.
    sim_512.reset_counters();
    let after_reset = sim_512
        .column_stats()
        .into_iter()
        .find(|c| c.name == "llp1183_020.Hot")
        .unwrap();
    assert_eq!(after_reset.pages_copied, 0);
    assert_eq!(after_reset.bytes_copied, 0);
    assert_eq!(after_reset.rows_written, 0);
}

#[cfg(not(debug_assertions))]
#[test]
fn release_column_stats_count_no_copies() {
    use cow_game::*;

    let mut sim = Sim::new::<G<512>>(8_192, 1, Identity::default()).unwrap();
    let _cp = sim.checkpoint();
    sim.reset_counters();
    sim.step(1);

    // The store still counts its copies; no column attributes them.
    assert_eq!(sim.pages_copied(), 16);
    let audit = sim.copy_audit();
    assert!(audit.columns.iter().any(|c| c.name == "llp1183_020.Hot"));
    for stat in &audit.columns {
        assert_eq!(
            (
                stat.pages_copied,
                stat.bytes_copied,
                stat.rows_written,
                stat.copied_subpages_64
            ),
            (0, 0, 0, 0),
            "{}",
            stat.name
        );
    }
    // Occupancy needs no counter, so a sparse column is still reported.
    assert!(!audit
        .findings
        .iter()
        .any(|f| matches!(f, CopyFinding::HighCopyAmplification { .. })));
    assert!(audit.findings.iter().any(|f| matches!(
        f,
        CopyFinding::SparseColumn {
            component: "llp1183_020.Rare",
            ..
        }
    )));
}

#[test]
fn paged_map_ergonomics_and_poisoning() {
    // 1. CoW isolation, zero index spine churn, digest parity, and changes() on 2,000 entries.
    let mut map: PagedMap<u32, u64> = PagedMap::new();
    for k in 0..2_000u32 {
        map.insert(k, u64::from(k) * 10);
    }
    assert!(map.contains_key(&1234));
    assert!(!map.contains_key(&9999));

    let before = map.clone();
    #[cfg(debug_assertions)]
    map.directory_work().reset();

    assert!(map.update(&1234, |v| *v += 7));
    assert!(!map.update(&9999, |v| *v += 1));

    // Cloned map is untouched; live map updated in place with zero index spine copies.
    assert_eq!(before.get(&1234), Some(&12_340));
    assert_eq!(map.get(&1234), Some(&12_347));
    #[cfg(debug_assertions)]
    assert_eq!(map.directory_work().counters().pages_copied(), 0);
    assert_eq!(map.digest(true), map.digest(false));

    let mut changed = Vec::new();
    map.changes(&before, |k| changed.push(k));
    assert_eq!(changed, vec![1234]);

    // 2. upsert (existing vs new) and retain (preserving dense compaction).
    assert!(map.upsert(1234, || 0, |v| *v += 3));
    assert_eq!(map.get(&1234), Some(&12_350));
    assert!(!map.upsert(5000, || 50_000, |v| *v += 1));
    assert_eq!(map.get(&5000), Some(&50_000));

    map.retain(|k, _| *k % 2 == 0 && *k < 20);
    assert_eq!(map.len(), 10);
    for k in (0..20u32).step_by(2) {
        assert_eq!(map.get(&k), Some(&(u64::from(k) * 10)));
    }
    assert_eq!(map.digest(true), map.digest(false));

    // 3. Zero-sized set PagedMap<u32, ()>.
    let mut set: PagedMap<u32, ()> = PagedMap::new();
    assert!(!set.upsert(1, || (), |_| {}));
    assert!(set.contains_key(&1));
    let mut ran = false;
    assert!(set.update(&1, |_| ran = true));
    assert!(ran);
    assert!(!set.update(&2, |_| {}));
    set.insert(2, ());
    set.insert(3, ());
    set.retain(|k, _| *k != 2);
    assert!(set.contains_key(&1) && !set.contains_key(&2) && set.contains_key(&3));

    // 4. Unwind poisoning inside `update` closure poisons map (and `contains_key` refuses).
    let mut poison_map: PagedMap<u32, u32> = PagedMap::new();
    poison_map.insert(1, 10);
    let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        poison_map.update(&1, |_| panic!("boom inside update"));
    }));
    assert!(res.is_err());
    let check_contains = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ = poison_map.contains_key(&1);
    }));
    assert!(
        check_contains.is_err(),
        "contains_key must refuse poisoned map"
    );

    // 5. Panic inside `upsert`'s `initial` or `retain`'s `pred` leaves map unpoisoned & intact.
    let mut clean: PagedMap<u32, u32> = PagedMap::new();
    clean.insert(1, 10);
    clean.insert(2, 20);
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        clean.upsert(3, || panic!("boom in initial"), |_| {});
    }));
    assert_eq!(clean.len(), 2);
    assert_eq!(clean.get(&1), Some(&10));

    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        clean.retain(|k, _| {
            if *k == 2 {
                panic!("boom in pred");
            }
            false
        });
    }));
    assert_eq!(clean.len(), 2);
    assert_eq!(clean.get(&1), Some(&10));
    assert_eq!(clean.get(&2), Some(&20));

    // 6. EntityMap round-trip & generation-aware prune_dead.
    #[derive(Clone, Default, Data)]
    #[data(name = "llp1183_020.Notes")]
    struct Notes {
        map: EntityMap<u32>,
    }
    #[derive(Clone, Copy, Data)]
    #[data(name = "llp1183_020.Tag")]
    struct Tag;
    components! { saved: [Tag], resources: [Notes] }
    struct EntityMapGame;
    impl Game for EntityMapGame {
        type Args = ();
        fn registration() -> Registration {
            Registration::new().list(list())
        }
        fn setup(w: &mut World, _: &()) {
            let e0 = w.spawn(Tag);
            let e1 = w.spawn(Tag);
            let mut notes = Notes::default();
            notes.map.insert(e0, 100);
            notes.map.insert(e1, 200);
            w.insert_resource(notes);
            // Despawn e0 and respawn at index 0 (higher generation!): old e0 handle is dead!
            w.despawn(e0);
            let _e0_reused = w.spawn(Tag);
        }
        fn tick(_: &mut World, _: &Input, _: &()) {}
    }

    let mut sim = Sim::new::<EntityMapGame>((), 1, Identity::default()).unwrap();
    let saved = sim.save();
    let reloaded = Sim::load::<EntityMapGame>(&saved).unwrap();
    assert_eq!(reloaded.hash(), sim.hash());

    let mut pruned_count = 0usize;
    let mut remaining = 0usize;
    sim.edit(|w| {
        let mut notes = w.resource::<Notes>().clone();
        // Check full generation liveness via world.alive(e)!
        pruned_count = exact_game_core::prune_dead_entities(&mut notes.map, |e| w.alive(e));
        remaining = notes.map.len();
        w.insert_resource(notes);
    });
    assert_eq!(
        pruned_count, 1,
        "reused index with stale generation must be pruned"
    );
    assert_eq!(remaining, 1);
}
