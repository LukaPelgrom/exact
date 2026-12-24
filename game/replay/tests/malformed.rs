//! A capsule from a network may be damaged or wrong: each malformed one is refused with its
//! code, none panics, and none allocates more than its bytes justify. This binary's
//! allocator counts what each thread holds, so a refusal's peak is read where it is made.
#![allow(unsafe_code)]

#[path = "malformed/cases.rs"]
mod cases;

use cases::{across_limit, cases, outcome, over_limit_start, Case, Growth};
use exact_game_replay::MAX_CAPSULE_BYTES;
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

const MALFORMED_CASES: usize = 11;

thread_local! {
    /// Bytes this thread holds, and the most it has held since the last reset.
    static HELD: Cell<(usize, usize)> = const { Cell::new((0, 0)) };
}

struct Counting;

fn held(grow: usize, shrink: usize) {
    // A thread being torn down has no counter left; its allocations are not read.
    let _ = HELD.try_with(|cell| {
        let (now, peak) = cell.get();
        let now = now.saturating_add(grow).saturating_sub(shrink);
        cell.set((now, peak.max(now)));
    });
}

// SAFETY: every call is passed to the system allocator unchanged; the counter beside it
// allocates nothing.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        held(layout.size(), 0);
        // SAFETY: the caller's contract for `alloc` is the system allocator's.
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        held(0, layout.size());
        // SAFETY: `ptr` came from the system allocator, with this layout.
        unsafe { System.dealloc(ptr, layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        held(size, layout.size());
        // SAFETY: `ptr` came from the system allocator, with this layout.
        unsafe { System.realloc(ptr, layout, size) }
    }
}

#[global_allocator]
static COUNTING: Counting = Counting;

/// The most this thread held while `read` ran, above what it held before.
fn peak<T>(read: impl FnOnce() -> T) -> (T, usize) {
    let before = HELD.with(|cell| {
        let (now, _) = cell.get();
        cell.set((now, now));
        now
    });
    let out = read();
    (out, HELD.with(|cell| cell.get().1) - before)
}

/// Stated before the run: reading and opening a malformed capsule holds at most 16 bytes for
/// each of its bytes, and 64 KiB besides.
fn bound(case: &Case) -> usize {
    16 * case.bytes.len() + (64 << 10)
}

#[test]
fn each_malformed_capsule_is_refused_with_its_code_in_bounded_memory() {
    let cases = cases();
    assert_eq!(
        cases.len(),
        MALFORMED_CASES,
        "malformed capsule case count: found {}, expected {}; update MALFORMED_CASES in game/replay/tests/malformed.rs when adding a case",
        cases.len(),
        MALFORMED_CASES
    );
    let mut refused = vec![];
    for case in cases {
        let read = std::panic::catch_unwind(|| peak(|| outcome(&case)));
        match read {
            Ok((code, held)) if code == Some(case.code) && held <= bound(&case) => {}
            Ok((code, held)) => refused.push(format!("{}: {code:?}, held {held}", case.name)),
            Err(_) => refused.push(format!("{}: panicked", case.name)),
        }
    }
    assert!(refused.is_empty(), "{refused:#?}");
}

/// The seed: a reader that trusts a count, so allocates for every value it claims.
#[cfg(debug_assertions)]
#[test]
fn seeded_reader_that_trusts_a_count_is_refused() {
    let case = cases().into_iter().find(|c| c.code == "E0929").unwrap();
    let (read, held) = peak(|| exact_game_replay::Capsule::decode_trusting_counts(&case.bytes));
    let code = read.err().map(|e| e.code());
    assert!(
        code != Some(case.code) && held > bound(&case),
        "{code:?}, held {held}"
    );
}

/// Stated before the run: a recording carried across the byte limit from 600 bytes under
/// it is refused at the tick that would cross it, with E0957, and what it holds up to the
/// tick before round-trips: by boundaries of 60 bytes a tick, after 10 ticks; by frames of
/// four presses (117 bytes a tick), after 5; by a saved checkpoint each tick, as large as
/// the start, at the first. The wasm example reads the same (`scripts/wasm.mjs`). A starting
/// save over the limit is refused before anything is recorded, with E0958.
#[test]
fn a_recording_carried_across_the_limit_round_trips_to_its_last_accepted_tick() {
    for (growth, end) in [
        (Growth::Boundaries, 10),
        (Growth::Frames, 5),
        (Growth::Saves, 0),
    ] {
        let read = across_limit(growth, false);
        assert_eq!(read, Ok(("E0957", end)), "{growth:?}");
    }
    assert_eq!(over_limit_start(), Some("E0958"));
}

/// A text capsule of these lines after its version line.
fn text(lines: &[String]) -> String {
    let mut out = String::from("exact3-capsule-4\n");
    lines
        .iter()
        .for_each(|line| out.extend([line.as_str(), "\n"]));
    out
}

/// A saved checkpoint's line whose payload is `len` bytes.
fn checkpoint(len: usize) -> String {
    format!("checkpoint {}", "00".repeat(len))
}

/// A valid capsule's text with one frame more at its tick: a message whose payload is `len`
/// bytes.
fn message(len: usize) -> String {
    let text = cases::valid().to_text().unwrap_or_default();
    let frame = format!("0 messages #9 @0:0 messages t 0x{}", "00".repeat(len));
    text.replacen("0 tick\n", &format!("0 tick\n{frame}\n"), 1)
}

/// Stated before the run: a text capsule is refused by its length before any of it is
/// parsed when it is over four times the binary limit (E0959), holding nothing; and a part
/// whose payload would carry the capsule over the binary limit is refused (E0900) before
/// the part is decoded: holding at most 64 KiB where it is the first part or a frame's one
/// event, and where parts before it reach the limit, at most twice the limit, which their
/// writer's growth bounds.
#[test]
fn a_text_capsule_is_bounded_before_it_is_parsed() {
    let over = text(&[checkpoint(2 * MAX_CAPSULE_BYTES)]);
    let one = text(&[checkpoint(MAX_CAPSULE_BYTES + 1)]);
    let many = text(&vec![checkpoint(MAX_CAPSULE_BYTES / 6); 11]);
    let cases = [
        ("over the text limit", over, "E0959", 64 << 10),
        ("one part over the binary limit", one, "E0900", 64 << 10),
        (
            "a frame's payload over the binary limit",
            message(MAX_CAPSULE_BYTES + 1),
            "E0900",
            64 << 10,
        ),
        (
            "parts that reach it",
            many,
            "E0900",
            2 * MAX_CAPSULE_BYTES + (64 << 10),
        ),
    ];
    let mut refused = vec![];
    for (name, text, expected, bound) in cases {
        let (read, held) = peak(|| exact_game_replay::Capsule::from_text(&text).err());
        let code = read.map(|e| e.code());
        if code != Some(expected) || held > bound {
            refused.push(format!("{name}: {code:?}, held {held}, bound {bound}"));
        }
    }
    assert!(refused.is_empty(), "{refused:#?}");
}

/// The seed: a recorder that keeps each tick unmeasured writes a capsule over the limit,
/// which its reader refuses, and whose text form is refused rather than written.
#[cfg(debug_assertions)]
#[test]
fn seeded_recording_that_keeps_growth_unaccounted_is_refused() {
    for growth in [Growth::Boundaries, Growth::Frames, Growth::Saves] {
        let read = across_limit(growth, true);
        let refused = read
            .as_ref()
            .is_err_and(|e| e.ends_with("refused with Some(\"E0900\")"));
        assert!(refused, "{growth:?}: {read:?}");
    }
}
