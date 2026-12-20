#![cfg(not(target_arch = "wasm32"))]

#[allow(dead_code)]
#[path = "model/fixture.rs"]
mod fixture;

use exact_collection::Engine;
use exact_collection_api::*;
use exact_store_api::{Store, StoreDirectory};
use exact_store_memory::Directories;
use exact_store_sqlite::SqliteDirectory;
use fixture::*;
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::hint::black_box;
use std::path::Path;
use std::time::Instant;

struct Counting;

#[derive(Clone, Copy, Default)]
struct AllocationCounts {
    calls: usize,
    largest: usize,
    bytes: usize,
    freed: usize,
}

thread_local! {
    static ALLOCATIONS: Cell<Option<AllocationCounts>> = const { Cell::new(None) };
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count(layout.size());
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        count(layout.size());
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, old: Layout, size: usize) -> *mut u8 {
        count(size);
        unsafe { System.realloc(ptr, old, size) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        let _ = ALLOCATIONS.try_with(|count| {
            if let Some(mut counts) = count.get() {
                counts.freed += layout.size();
                count.set(Some(counts));
            }
        });
        unsafe { System.dealloc(ptr, layout) }
    }
}

fn count(size: usize) {
    let _ = ALLOCATIONS.try_with(|count| {
        if let Some(mut counts) = count.get() {
            counts.calls += 1;
            counts.largest = counts.largest.max(size);
            counts.bytes += size;
            count.set(Some(counts));
        }
    });
}

#[test]
fn road_port_rejects_oversize_remove_keys_before_allocating_for_encoding() {
    let local_schema = Descriptor {
        sources: &[],
        collections: &[Collection {
            holding: Holding::Resident,
            ..SCHEMA.collections[0]
        }],
    };
    let dirs = Directories::default();
    let store = dirs.open(Path::new("remove-bound"), 1).unwrap();
    let mut engine = Engine::new_with_local_collections(&local_schema, store).unwrap();
    for zeros in [1 << 20, 508] {
        let delta = delta(DeltaEdit::Remove(key(&"\0".repeat(zeros))));
        ALLOCATIONS.set(Some(AllocationCounts::default()));
        let reply = engine.apply_local(&[delta]);
        let largest = ALLOCATIONS.take().unwrap().largest;
        assert_eq!(reply, Err(Refusal::WrongKey));
        assert_eq!(
            largest, 0,
            "largest allocation for a {zeros}-byte component"
        );
    }

    let at_limit = "\0".repeat(507) + "a";
    let delta = delta(DeltaEdit::Remove(key(&at_limit)));
    assert_eq!(engine.apply_local(&[delta]), Ok(()));
}

#[test]
fn compound_remove_refuses_before_allocating_key_components() {
    let collection = |holding| Collection {
        holding,
        primary: &[10, 20, 40],
        ..SCHEMA.collections[0]
    };
    let local_schema = Descriptor {
        sources: &[],
        collections: &[collection(Holding::Resident)],
    };
    let source_schema = Descriptor {
        sources: &[Source {
            id: CHAT,
            collections: &[MESSAGES],
        }],
        collections: &[collection(Holding::Windowed)],
    };
    let mut local = Engine::new_with_local_collections(&local_schema, memory()).unwrap();
    let mut sourced = Engine::new(&source_schema, memory()).unwrap();
    let mut input = batch(
        1,
        [delta(DeltaEdit::Remove(vec![
            Value::Text("a".repeat(798)),
            Value::Text("b".repeat(198)),
            Value::Text("c".repeat(16)),
        ]))],
    );

    ALLOCATIONS.set(Some(AllocationCounts::default()));
    let local_reply = local.apply_local(&input.deltas);
    let local_cost = ALLOCATIONS.take().unwrap();
    ALLOCATIONS.set(Some(AllocationCounts::default()));
    let source_reply = sourced.source_grant_for(CHAT, 1).apply(&input);
    let source_cost = ALLOCATIONS.take().unwrap();

    // A wrong type in the first slot refuses without building a component.
    // The bound source still reads and stages its head before testing either key.
    let DeltaEdit::Remove(key) = &mut input.deltas[0].edit else {
        unreachable!();
    };
    key[0] = Value::Unsigned(0);
    ALLOCATIONS.set(Some(AllocationCounts::default()));
    let control = sourced.source_grant_for(CHAT, 1).apply(&input);
    let source_base = ALLOCATIONS.take().unwrap();

    assert_eq!(local_reply, Err(Refusal::WrongKey));
    assert_eq!(source_reply, ApplyReply::Refused(Refusal::WrongKey));
    assert_eq!(control, source_reply);
    assert_eq!(sourced.resume(CHAT).unwrap().head, 0);
    println!(
        "local: {} calls, {} bytes; bound source: {} calls, {} bytes; head alone: {} calls, {} bytes",
        local_cost.calls, local_cost.bytes, source_cost.calls, source_cost.bytes,
        source_base.calls, source_base.bytes
    );
    assert_eq!(
        [
            (local_cost.calls, local_cost.bytes),
            (source_cost.calls, source_cost.bytes)
        ],
        [(0, 0), (source_base.calls, source_base.bytes)],
        "allocation counts and bytes via local and bound source"
    );
}

#[test]
fn road_port_bounds_oversize_put_prefix_allocations() {
    let local_schema = Descriptor {
        sources: &[],
        collections: &[Collection {
            holding: Holding::Resident,
            ..SCHEMA.collections[0]
        }],
    };
    let mut local = Engine::new_with_local_collections(&local_schema, memory()).unwrap();
    let mut sourced = Engine::new(&SCHEMA, memory()).unwrap();
    let mut bytes = [[0; 2]; 2];
    for (length, bytes) in [1, 128 * 1024].into_iter().zip(&mut bytes) {
        let mut row = message("a", 0.0);
        row.fields[1] = Value::Text("\0".repeat(length));
        // This remove supplies a refusal after the short-prefix put stages.
        let input = batch(
            1,
            [
                delta(DeltaEdit::Put(row)),
                delta(DeltaEdit::Remove(key(&"\0".repeat(508)))),
            ],
        );
        ALLOCATIONS.set(Some(AllocationCounts::default()));
        let local_reply = local.apply_local(&input.deltas);
        bytes[0] = ALLOCATIONS.take().unwrap().bytes;
        ALLOCATIONS.set(Some(AllocationCounts::default()));
        let source_reply = sourced.source_grant_for(CHAT, 1).apply(&input);
        bytes[1] = ALLOCATIONS.take().unwrap().bytes;
        assert_eq!(local_reply, Err(Refusal::WrongKey));
        assert_eq!(source_reply, ApplyReply::Refused(Refusal::WrongKey));
        assert_eq!(local.lookup(MESSAGES, &key("a")), Ok(None));
        assert_eq!(sourced.lookup(MESSAGES, &key("a")), Ok(None));
        assert_eq!(sourced.resume(CHAT).unwrap().head, 0);
    }
    let [short, long] = bytes;
    println!("allocated bytes [local, sourced], short {short:?}, long {long:?}");
    assert!(
        (0..2).all(|port| long[port].saturating_sub(short[port]) < 4096),
        "oversize prefix added at least 4096 bytes"
    );
}

fn measure(work: impl FnOnce()) -> usize {
    ALLOCATIONS.set(Some(AllocationCounts::default()));
    let start = Instant::now();
    work();
    let elapsed = start.elapsed();
    let allocations = ALLOCATIONS.take().unwrap().calls;
    println!(
        "{allocations} allocations {:.3} ms",
        elapsed.as_secs_f64() * 1000.0
    );
    allocations
}

fn row(index: usize) -> Row {
    // The fixed permutation gives the primary and order indexes different insertion orders.
    let id = (index * 40_503) % 65_536;
    let mut row = message(&format!("{id:05}"), index as f64);
    row.fields[4] = Value::Text("x".repeat(500));
    row
}

fn put(index: usize) -> Delta {
    delta(DeltaEdit::Put(row(index)))
}

fn mark(span: Span) -> Delta {
    delta(DeltaEdit::Mark(Mark {
        span,
        coverage: Coverage::Loaded,
    }))
}

fn accepted(engine: &mut Engine<'_, impl Store>, input: &Batch) -> Counts {
    let mut reply = engine.source_grant(1).apply(input);
    if reply == ApplyReply::Refused(Refusal::Busy) {
        // Give the worker its maintenance turns before retrying the same batch.
        while engine.maintain().unwrap() {}
        reply = engine.source_grant(1).apply(input);
    }
    match reply {
        ApplyReply::Accepted(ack) => ack.counts,
        reply => panic!("batch {} did not commit: {reply:?}", input.seq),
    }
}

fn sync(rows: usize) -> Vec<Batch> {
    (0..rows.div_ceil(1_000))
        .map(|index| {
            let mut input = batch(
                index as u64 + 1,
                (index * 1_000..rows.min((index + 1) * 1_000)).map(put),
            );
            if (index + 1) % 10 != 0 && index + 1 != rows.div_ceil(1_000) {
                input.durability = Durability::Relaxed;
            }
            input
        })
        .collect()
}

fn fill(engine: &mut Engine<'_, impl Store>, inputs: &[Batch]) -> u64 {
    for input in inputs {
        assert_eq!(
            accepted(engine, input).inserted as usize,
            input.deltas.len()
        );
    }
    inputs.last().unwrap().seq + 1
}

fn at(index: usize) -> Located {
    let collection = SCHEMA.collection(MESSAGES).unwrap();
    let position = collection.position(&row(index)).unwrap();
    Located {
        identity: Identity {
            collection: MESSAGES,
            key: position.key.clone(),
        },
        position,
    }
}

fn point_cost(
    engine: &mut Engine<'_, impl Store>,
    retained: usize,
    edits: usize,
    seed: bool,
) -> usize {
    let seq = fill(engine, &sync(retained));
    let mut input = batch(seq, [put(0)]);
    input.durability = Durability::Relaxed;
    let mut next = input.deltas[0].clone();
    let DeltaEdit::Put(body) = &mut input.deltas[0].edit else {
        unreachable!()
    };
    body.fields[4] = Value::Text("y".repeat(500));
    print!("point {retained}/{edits}: ");
    measure(|| {
        for index in 0..edits {
            input.seq = seq + index as u64;
            if index + 1 == edits {
                input.durability = Durability::Strict;
            }
            if seed {
                black_box(vec![0_u8; 64]);
            }
            let counts = accepted(engine, &input);
            assert_eq!(counts.edited, 1);
            std::mem::swap(&mut input.deltas[0], &mut next);
        }
    })
}

fn window_cost(engine: &mut Engine<'_, impl Store>, retained: usize, refills: usize) -> usize {
    let seq = fill(engine, &sync(retained));
    accepted(engine, &batch(seq, [mark(all())]));
    let demands: Vec<_> = (1..=refills)
        .map(|step| step * 65)
        .chain([retained - 1])
        .map(|index| {
            let mut demand = demand(Anchor::At(at(index)));
            demand.after = 32;
            demand.velocity_rows_per_second = 500.0;
            demand
        })
        .collect();
    print!("window {retained}/{refills}: ");
    measure(|| {
        let mut start = demand(Anchor::Start);
        start.after = 32;
        start.velocity_rows_per_second = 500.0;
        let first = engine.open(start).unwrap();
        let lease = first.lease;
        assert!(engine.return_credit(lease, first.next).unwrap().is_none());
        for demand in demands {
            let Anchor::At(expected) = &demand.anchor else {
                unreachable!()
            };
            let expected = expected.identity.clone();
            let receipt = engine.move_to(lease, demand).unwrap().unwrap();
            assert_eq!(receipt.anchor.as_ref().unwrap().identity, expected);
            assert!(matches!(receipt.changes, Changes::Edit(ref edits) if !edits.is_empty()));
            assert!(engine.return_credit(lease, receipt.next).unwrap().is_none());
        }
        engine.close(lease).unwrap();
    })
}

fn memory() -> exact_store_memory::Memory {
    Directories::default()
        .open(Path::new("container cost"), 1)
        .unwrap()
}

fn sqlite(run: impl FnOnce(exact_store_sqlite::Sqlite)) {
    let directory = tempfile::tempdir().unwrap();
    run(SqliteDirectory::open_exclusive(directory.path(), 1).unwrap());
}

fn reading(store: impl Store, workload: &str) {
    let mut engine = Engine::new(&SCHEMA, store).unwrap();
    match workload {
        "point" => {
            point_cost(&mut engine, 1_000, 10_000, false);
        }
        "page" => {
            let seq = fill(&mut engine, &sync(1_000));
            let ticket = engine.source_grant(1).begin_page(MESSAGES, all()).unwrap();
            let input = batch(
                seq,
                [delta(DeltaEdit::Replace(Page {
                    ticket,
                    served_position: None,
                    rows: (1_000..2_000).map(row).collect(),
                }))],
            );
            print!("page: ");
            measure(|| {
                let counts = accepted(&mut engine, &input);
                assert_eq!((counts.inserted, counts.removed), (1_000, 1_000));
            });
        }
        "sync" => {
            let inputs = sync(64_000);
            print!("sync: ");
            measure(|| {
                fill(&mut engine, &inputs);
            });
        }
        "window" => {
            window_cost(&mut engine, 24_000, 200);
        }
        "mark" => {
            let past = Span {
                hi: Cut::Before(at(0).position),
                ..all()
            };
            let tickets: Vec<_> = (0..64)
                .map(|_| {
                    engine
                        .source_grant(1)
                        .begin_page(MESSAGES, past.clone())
                        .unwrap()
                })
                .collect();
            let span = Span {
                lo: Cut::After(at(0).position),
                ..all()
            };
            let mut input = batch(1, [mark(span)]);
            input.durability = Durability::Relaxed;
            print!("marks: ");
            measure(|| {
                for seq in 1..=1_000 {
                    input.seq = seq;
                    if seq == 1_000 {
                        input.durability = Durability::Strict;
                    }
                    accepted(&mut engine, &input);
                }
            });
            for ticket in tickets {
                engine.source_grant(1).cancel_page(&ticket).unwrap();
            }
        }
        _ => unreachable!(),
    }
}

const WORKLOADS: [&str; 5] = ["point", "page", "sync", "window", "mark"];

#[test]
#[ignore = "five alternating baseline and candidate release readings"]
fn readings_map() {
    for workload in WORKLOADS {
        reading(memory(), workload);
    }
}

#[test]
#[ignore = "five alternating baseline and candidate release readings"]
fn readings_sqlite() {
    for workload in WORKLOADS {
        sqlite(|store| reading(store, workload));
    }
}

const MAP_EDIT_ALLOCATIONS: usize = 48;

fn allocation_bound(allocations: usize, limit: usize) -> Result<(), usize> {
    if allocations > limit {
        println!("refused {allocations} allocations against a bound of {limit}");
        Err(allocations)
    } else {
        println!("{allocations} allocations against a bound of {limit}");
        Ok(())
    }
}

#[test]
#[ignore = "run by collection-container-cost"]
fn allocation_bounds() {
    const EDITS: usize = 128;
    const REFILLS: usize = 8;
    for retained in [1_000, 8_000] {
        println!("map, {retained} retained");
        let mut map = Engine::new(&SCHEMA, memory()).unwrap();
        let count = point_cost(&mut map, retained, EDITS, false);
        assert_eq!(
            allocation_bound(count, MAP_EDIT_ALLOCATIONS * EDITS),
            Ok(())
        );
        let mut map = Engine::new(&SCHEMA, memory()).unwrap();
        let count = window_cost(&mut map, retained, REFILLS);
        assert_eq!(allocation_bound(count, 2_650 * (REFILLS + 2)), Ok(()));
        println!("SQLite, {retained} retained");
        sqlite(|store| {
            let mut engine = Engine::new(&SCHEMA, store).unwrap();
            let count = point_cost(&mut engine, retained, EDITS, false);
            assert_eq!(allocation_bound(count, 54 * EDITS + 20), Ok(()));
        });
        sqlite(|store| {
            let mut engine = Engine::new(&SCHEMA, store).unwrap();
            let count = window_cost(&mut engine, retained, REFILLS);
            assert_eq!(allocation_bound(count, 2_670 * (REFILLS + 2)), Ok(()));
        });
    }
}

#[test]
#[ignore = "run by collection-container-cost"]
fn allocation_bounds_refuse_an_extra_allocation_per_edit() {
    const EDITS: usize = 128;
    for retained in [1_000, 8_000] {
        let mut map = Engine::new(&SCHEMA, memory()).unwrap();
        let count = point_cost(&mut map, retained, EDITS, true);
        assert_eq!(
            allocation_bound(count, MAP_EDIT_ALLOCATIONS * EDITS),
            Err(count)
        );
    }
}

#[test]
fn retired_tickets_and_jobs_release_their_storage() {
    let mut engine = Engine::new(&SCHEMA, memory()).unwrap();
    let tickets: Vec<_> = (0..64)
        .map(|_| engine.source_grant(1).begin_page(MESSAGES, all()).unwrap())
        .collect();
    for ticket in tickets {
        engine.source_grant(1).cancel_page(&ticket).unwrap();
    }
    engine.mark_hole(MESSAGES, &all()).unwrap();
    assert!(!engine.reclaim().unwrap());

    // Keep the store alive so dropping the engine measures only its own buffers.
    ALLOCATIONS.set(Some(AllocationCounts::default()));
    let _store = engine.into_store();
    let bytes = ALLOCATIONS.take().unwrap().freed;
    println!("engine retained {bytes} bytes");
    assert!(
        bytes <= 1024,
        "retired tickets and jobs retained {bytes} bytes"
    );
}
