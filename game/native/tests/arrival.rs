#![cfg(debug_assertions)]

mod common;

use common::*;
use exact_game_asset::catalogue::{self, Cells, Entry, Place};
use exact_game_asset::record::{self, Cut, Sampling};
use exact_game_asset::{Kind, START};
use exact_game_core::data::Hasher;
use exact_game_native::{Display, Options, Shown, Start, World, VIEW};
use exact_gpu_device::Frame;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

const SIDE: u32 = 2;

fn pictures(n: u32) -> (Vec<u8>, Vec<(u64, Vec<u8>)>) {
    let mut records = vec![];
    let entries = (0..n)
        .map(|i| {
            let pixels = [i as u8, 0, 0, 255].repeat((SIDE * SIDE) as usize);
            let cut = Cut::Grid { cols: 1, rows: 1 };
            let bytes = record::write_picture([SIDE; 2], Sampling::Nearest, 0, cut, &pixels);
            let mut hash = Hasher::new();
            hash.bytes(&bytes);
            let digest = hash.finish();
            records.push((digest, bytes.clone()));
            Entry {
                handle: 1000 + u64::from(i),
                digest,
                group: START,
                bytes: bytes.len() as u32,
                kind: Kind::Picture,
                place: Place::Nearest,
                sampling: Sampling::Nearest,
                border: 0,
                layer: i,
                origin: [0, 0],
                size: [SIDE; 2],
                cells: Cells::Grid([1, 1]),
                keepers: 0,
            }
        })
        .collect::<Vec<_>>();
    (catalogue::write(SIDE, [n, 0], &entries, &[]), records)
}

fn sprites(renderer: &mut exact_game_native::Renderer, shelf: &exact_game_asset::Shelf) {
    let atlas = exact_game_2d::Atlas::flat(1, 1, &[[255; 4]]);
    renderer.add(exact_game_2d::Sprites::new(atlas).pictures(shelf));
}

struct Losing {
    attempts: Arc<AtomicU32>,
}

impl Display for Losing {
    fn compiles_source(&self) -> bool {
        true
    }
    fn show(&mut self, _: Frame, _: bool) -> Result<Shown, String> {
        let attempt = self.attempts.fetch_add(1, Ordering::SeqCst) + 1;
        if attempt >= 6 {
            return Err("the boundary allowed six consecutive recoveries".into());
        }
        Ok(Shown::Lost(attempt + 1))
    }

    fn resize(&mut self, _: [u32; 2]) -> Result<(), String> {
        Ok(())
    }

    fn paced(&self) -> bool {
        false
    }

    fn describe(&self) -> String {
        "a device lost during arrival".into()
    }
}

fn arriving(n: u32, display: impl Display + 'static) -> Result<World, String> {
    let options = Options {
        title: "arrival",
        start: Start::<Drift>::new(exact_game_web_fixture::IDENTITY, DriftArgs::default()),
        bindings: Some(exact_game_drift::bindings()),
        size: [64.0; 2],
    };
    let mut session = options.start.session(None)?;
    let (catalogue, records) = pictures(n);
    session.shelve(catalogue, sprites, exact_game_2d::arrive)?;
    for (digest, record) in records {
        session.record(digest, record)?;
    }
    session.attach(VIEW, [64.0; 2], 1.0)?;
    session.layer_bound(SIDE * 4)?;
    World::new(session, options.bindings, Box::new(display))
}

fn repeated_loss(n: u32) -> Result<(String, u32), String> {
    let attempts = Arc::new(AtomicU32::new(0));
    let display = Losing {
        attempts: attempts.clone(),
    };
    let mut world = arriving(n, display)?;
    let error = world.arrive().expect_err("repeated loss was not refused");
    Ok((error, attempts.load(Ordering::SeqCst)))
}

#[test]
fn seeded_repeated_device_loss_during_arrival_is_refused_in_five_attempts() {
    for pictures in [1, 8] {
        let (error, attempts) = repeated_loss(pictures).unwrap();
        assert!(
            error.contains("lost five times") && error.contains("fix:"),
            "{error}"
        );
        assert_eq!(attempts, 5, "{pictures} pictures took {attempts} attempts");
    }
}

#[test]
fn a_timing_run_counts_turns_while_loading_the_start() -> Result<(), String> {
    let mut world = arriving(64, Count::default())?;
    world.timing = true;
    let tick = std::time::Duration::from_nanos(16_666_667);
    for turn in 1..=3 {
        world.turn(tick * turn)?;
        assert!(
            !world.session.arrived(),
            "the start arrived in {turn} turns"
        );
    }
    let (events, rx) = std::sync::mpsc::channel();
    events.send(exact_game_native::Event::Close).unwrap();
    let exact_game_native::Note::Closed(summary) = world.run(rx) else {
        panic!("the world did not close");
    };
    assert_eq!((summary.frames, summary.turns), (0, 3));
    assert_eq!(summary.skipped, [("start arriving", 3)].into());
    Ok(())
}
