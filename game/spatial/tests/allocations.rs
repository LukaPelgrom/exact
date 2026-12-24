//! Queries allocate nothing in a steady tick: after a warm-up, 3,000 mixed
//! queries (each kind, one at a time into kept lists and in batches into kept
//! lists) at 1,000 and at 64,000 entities make no allocation. A query works in
//! scratch the index keeps between queries, and answers into the caller's lists.
//!
//! A binary of its own, for its allocator: it counts the allocations of the
//! thread that runs the check, so tests on other threads do not move the count.

use exact_game_core::math::{Pose, Quat, Vec3};
use exact_game_core::*;
use exact_game_spatial::{
    self as spatial, Aabb, Extent, Filter, Grid, Hit, InBox, Layers, Near, Nearest, RayRequest,
    StaticGrid, Within,
};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

struct Counting;

thread_local! {
    static MADE: Cell<u64> = const { Cell::new(0) };
    static REQUESTED: Cell<u64> = const { Cell::new(0) };
    static RELEASED: Cell<u64> = const { Cell::new(0) };
}

fn made() -> u64 {
    MADE.get()
}

fn request(bytes: usize) {
    MADE.set(made() + 1);
    REQUESTED.set(REQUESTED.get() + bytes as u64);
}

// SAFETY: each call forwards its arguments unchanged to the system allocator,
// which upholds `GlobalAlloc`'s contract. The thread-local counters have
// constant initializers and no destructors, so updating them allocates
// nothing and cannot reenter the allocator.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        request(layout.size());
        // SAFETY: the caller's layout, passed on.
        unsafe { System.alloc(layout) }
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        request(layout.size());
        // SAFETY: the caller's layout, passed on.
        unsafe { System.alloc_zeroed(layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        request(size);
        RELEASED.set(RELEASED.get() + layout.size() as u64);
        // SAFETY: a block this allocator gave, with its layout, passed on.
        unsafe { System.realloc(ptr, layout, size) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        RELEASED.set(RELEASED.get() + layout.size() as u64);
        // SAFETY: a block this allocator gave, with its layout, passed on.
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static COUNTING: Counting = Counting;

struct Two;
impl Grid for Two {
    const CELL: f32 = 2.0;
    const COARSE: u32 = 8;
}

/// A plane of boxes, one about each cell, some turned, some on layers, and a
/// few large enough for the coarse list.
struct Plane;

fn side(n: u32) -> u32 {
    (n as f64).sqrt().ceil() as u32
}

fn spot(i: u32, width: u32) -> Vec3 {
    let wiggle = 0.3 + 0.2 * (i % 7) as f32;
    let (x, y) = ((i % width) as f32, (i / width) as f32);
    Vec3::new(x * 2.0 + wiggle, y * 2.0 + wiggle, 0.5 * (i % 3) as f32)
}

impl Game for Plane {
    type Args = u32;
    fn registration() -> Registration {
        spatial::register::<Two>(Registration::new())
    }
    fn setup(w: &mut World, n: &u32) {
        let width = side(*n);
        for i in 0..*n {
            let pose = Pose {
                translation: spot(i, width),
                rotation: Quat::from_axis_angle(Vec3::new(0.0, 0.6, 0.8), i as f32 * 0.3),
                ..Pose::IDENTITY
            };
            let half = match i % 97 {
                0 => Vec3::splat(9.0),
                _ => Vec3::new(0.4, 0.3, 0.5),
            };
            let e = w.spawn((Transform(pose), Extent { half }));
            if i % 4 == 0 {
                w.insert(e, Layers(1 << (i % 3)));
            }
        }
    }
    fn tick(_: &mut World, _: &Input, _: &u32) {}
}

/// The lists a caller keeps between queries.
#[derive(Default)]
struct Kept {
    entities: Vec<Entity>,
    near: Vec<Near>,
    hits: Vec<Hit>,
    batch: Vec<Vec<Entity>>,
    near_batch: Vec<Vec<Near>>,
    hit_batch: Vec<Vec<Hit>>,
    firsts: Vec<Option<Hit>>,
}

const KINDS: u32 = 12;

/// `rounds` of each of the twelve kinds of query about places of the plane,
/// counted; the singles into kept lists, the batches of four into kept lists.
fn queries(w: &mut World, n: u32, rounds: u32, kept: &mut Kept) -> u64 {
    let width = side(n);
    let view = spatial::of(w);
    let k = kept;
    k.batch.resize_with(4, Vec::new);
    k.near_batch.resize_with(4, Vec::new);
    k.hit_batch.resize_with(4, Vec::new);
    k.firsts.resize(4, None);
    let before = made();
    for round in 0..rounds {
        let at = |j: u32| spot((round * 7_919 + j * 131) % n, width) + Vec3::new(0.7, -0.4, 0.2);
        let p = at(0);
        let filter = match round % 3 {
            0 => Filter::ALL,
            1 => Filter::layers(0b11),
            _ => Filter::ALL.except(view.reader().query::<&Extent>().iter().next().unwrap().0),
        };
        let within = |j| Within {
            center: at(j),
            radius: 3.5,
            filter,
        };
        let boxed = |j| InBox {
            min: at(j) - Vec3::splat(2.0),
            max: at(j) + Vec3::splat(1.5),
            filter,
        };
        let ray = |j| RayRequest {
            origin: at(j),
            direction: Vec3::new(1.0, 0.3 * (j as f32 - 1.5), 0.1),
            max: Some(14.0),
            filter,
        };
        let nearest = |j| Nearest {
            point: at(j),
            max: if j % 2 == 0 { None } else { Some(6.0) },
            k: 5,
            filter,
        };
        let (wi, bo, ra, ne) = (
            [0, 1, 2, 3].map(within),
            [0, 1, 2, 3].map(boxed),
            [0, 1, 2, 3].map(ray),
            [0, 1, 2, 3].map(nearest),
        );
        k.entities.clear();
        view.candidates_into(&wi[0], &mut k.entities);
        view.candidates_into(&ne[0], &mut k.entities);
        view.within_into(p, 3.5, filter, &mut k.entities);
        view.in_box_into(bo[0].min, bo[0].max, filter, &mut k.entities);
        k.near.clear();
        view.nearest_into(p, ne[1].max, 5, filter, &mut k.near);
        k.hits.clear();
        view.ray_into(p, ra[0].direction, ra[0].max, filter, &mut k.hits);
        std::hint::black_box(view.ray_first(p, ra[1].direction, None, filter));
        view.within_each(&wi, &mut k.batch);
        view.in_box_each(&bo, &mut k.batch);
        view.nearest_each(&ne, &mut k.near_batch);
        view.ray_each(&ra, &mut k.hit_batch);
        view.ray_first_each(&ra, &mut k.firsts);
        std::hint::black_box(&k);
    }
    made() - before
}

/// The allocations of 3,000 queries after a warm-up of the same, at `n`
/// entities.
fn counted(n: u32, seeds: &[spatial::Seed]) -> u64 {
    let mut sim = Sim::new::<Plane>(n, 1, Identity::default()).unwrap();
    sim.edit(|w| {
        #[cfg(debug_assertions)]
        seeds.iter().for_each(|s| spatial::inject(w, *s));
        #[cfg(not(debug_assertions))]
        let _ = seeds;
        let mut kept = Kept::default();
        queries(w, n, 3_000 / KINDS, &mut kept);
        let all = queries(w, n, 3_000 / KINDS, &mut kept);
        eprintln!("3,000 queries at {n} entities after a warm-up: {all} allocations");
        all
    })
}

#[test]
fn queries_allocate_nothing_after_a_warm_up() {
    for n in [1_000, 64_000] {
        let all = counted(n, &[]);
        assert_eq!(
            all, 0,
            "3,000 queries at {n} entities allocated {all} times"
        );
    }
}

#[cfg(debug_assertions)]
#[test]
fn seeded_queries_that_work_in_fresh_scratch_are_refused() {
    for n in [1_000, 64_000] {
        let all = counted(n, &[spatial::Seed::FreshScratch]);
        assert!(all > 0, "a query in fresh scratch allocated nothing at {n}");
    }
}

#[cfg(debug_assertions)]
fn refresh_allocations(n: u32, seeded: bool) -> u64 {
    let mut sim = Sim::new::<Plane>(n, 1, Identity::default()).unwrap();
    let movers: Vec<_> = sim
        .world()
        .query::<&Extent>()
        .iter()
        .step_by(100)
        .map(|r| r.0)
        .collect();
    let mut maximum = 0;
    for tick in 0..12 {
        sim.edit(|w| {
            for e in &movers {
                w.require_mut::<Transform>(*e).0.translation.x +=
                    if tick % 2 == 0 { 4.0 } else { -4.0 };
            }
            w.propagate();
            if seeded {
                spatial::inject(w, spatial::Seed::RebuildEveryRefresh);
            }
            let before = made();
            spatial::of(w);
            if tick >= 4 {
                maximum = maximum.max(made() - before);
            }
        });
    }
    eprintln!("refresh {n}, 1% moved, fresh={seeded}: {maximum} allocations");
    maximum
}
#[test]
#[cfg(debug_assertions)]
fn warmed_refresh_allocates_nothing_at_two_sizes() {
    for n in [1_000, 64_000] {
        let count = refresh_allocations(n, false);
        assert_eq!(count, 0, "warm refresh at {n} allocated {count} times");
    }
}
#[test]
#[cfg(debug_assertions)]
fn seeded_refresh_discards_capacity_and_is_refused() {
    for n in [1_000, 64_000] {
        let count = refresh_allocations(n, true);
        assert!(
            count > n as u64 / 100,
            "fresh refresh seed at {n}: {count} allocations"
        );
    }
}

#[test]
fn static_grid_storage_and_warm_queries() {
    for n in [1024, 8192] {
        let point = Aabb {
            min: Vec3::ZERO,
            max: Vec3::ZERO,
        };
        let mut boxes = vec![point; n];
        for mixed in [false, true] {
            if mixed {
                let width = side(n as u32);
                for (i, b) in boxes.iter_mut().enumerate() {
                    let p = spot(i as u32, width);
                    let half = match i % 16 {
                        0 => Vec3::new(10., 0.1, 0.),
                        1..=4 => Vec3::new(0.4, 0.8, 0.),
                        _ => Vec3::ZERO,
                    };
                    *b = Aabb {
                        min: p - half,
                        max: p + half,
                    };
                }
            }
            let area = Aabb {
                min: Vec3::splat(-16.),
                max: Vec3::splat(4096.),
            };
            let (start, freed) = (REQUESTED.get(), RELEASED.get());
            let grid = StaticGrid::<Two>::new(&boxes);
            let held = || REQUESTED.get() - start - (RELEASED.get() - freed);
            let built = held();
            let query = || {
                let mut next = 0;
                grid.query(area, |i| {
                    assert_eq!(i, next);
                    next += 1;
                });
                assert_eq!(next, n);
            };
            query();
            let requested = REQUESTED.get() - start;
            eprintln!("{n} boxes, mixed={mixed}: {built} bytes built, {} with scratch, {requested} requested", held());
            // Count all growth, including old buffers. Coincident points need
            // two doubling offset buffers and a one-cell directory.
            let per_box = if mixed { 256 } else { 32 };
            assert!(requested <= per_box * n as u64 + 1024);
            let before = made();
            query();
            assert_eq!(made(), before);
        }
    }
}
