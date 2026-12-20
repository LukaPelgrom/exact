//! Allocation and wall-time benchmarks for cold simple CSS Grids.
use exact_layout::*;
use exact_layout_grid::register_grid;

#[path = "../../api/tests/support/allocations.rs"]
mod allocations;
use allocations::measure;

fn px(n: i32) -> LayoutUnit {
    LayoutUnit::from_raw(n * 64)
}

fn build_grid(cols: usize, rows: usize) -> (SimpleTree, NodeKey) {
    let mut tree = SimpleTree::default();
    let mut grid = BoxStyle::default();
    grid.display = Display::Grid;
    grid.grid.columns = (0..cols)
        .map(|_| {
            GridTrackSize::MinMax(Box::new((
                GridTrackSize::Length(LengthValue::Px(0.0)),
                GridTrackSize::Fr(1.0),
            )))
        })
        .collect();
    grid.gap = [LengthValue::Px(6.0), LengthValue::Px(6.0)];
    grid.padding = [LengthValue::Px(8.0); 4];
    let root = tree.insert(None, grid);
    for i in 0..(cols * rows) {
        let mut cell = BoxStyle::default();
        cell.display = Display::Grid;
        cell.size[1] = LengthValue::Px(20.0 + (i % 4) as f32 * 4.0);
        cell.padding = [LengthValue::Px(4.0); 4];
        tree.insert(Some(root), cell);
    }
    (tree, root)
}

fn make_registry() -> SolverRegistry {
    let mut reg = SolverRegistry::new(|_, _| Err(LayoutRefusal::UnlinkedSolver("block")));
    register_grid(&mut reg);
    reg
}

fn run_grid(tree: SimpleTree, root: NodeKey, budget: u32) -> CanonicalTree {
    let mut job = LayoutReleases::default().into_job(1, 1, tree, make_registry());
    let sp = ConstraintSpace {
        available: [Available::Definite(px(640)), Available::MaxContent],
        ..Default::default()
    };
    job.start(root, sp, Solver::Grid).unwrap();
    loop {
        match job.step(&mut Budget::new(budget)) {
            Poll::Done(res) => return canonicalize_fragment_tree(job.arena(), res.root),
            Poll::Yielded => {}
            other => panic!("unexpected poll {other:?}"),
        }
    }
}

fn run_cold_grid_many(cols: usize, rows: usize, iters: usize) -> (usize, usize, u128) {
    let (tree, root) = build_grid(cols, rows);
    let mut job = LayoutReleases::default().into_job(1, 1, tree, make_registry());
    // Warm one layout so internal pools/arena backing are allocated.
    let sp0 = ConstraintSpace {
        available: [Available::Definite(px(640)), Available::MaxContent],
        ..Default::default()
    };
    job.start(root, sp0, Solver::Grid).unwrap();
    let _ = job.step(&mut Budget::new(u32::MAX));

    let (_, allocs, bytes, ns) = measure(|| {
        let mut acc = 0i32;
        for i in 0..iters {
            let w = 600 + ((i % 16) as i32) * 8;
            let sp = ConstraintSpace {
                available: [Available::Definite(px(w)), Available::MaxContent],
                ..Default::default()
            };
            job.start(root, sp, Solver::Grid).unwrap();
            let id = match job.step(&mut Budget::new(u32::MAX)) {
                Poll::Done(res) => res.root,
                other => panic!("unexpected poll {other:?}"),
            };
            acc = acc.wrapping_add(job.arena().get(id).size.height.raw());
        }
        acc
    });
    (allocs, bytes, ns)
}

#[test]
fn simple_grid_small_and_large_parity() {
    for (cols, rows) in [(2, 2), (4, 2), (4, 4), (4, 6), (4, 32), (4, 33)] {
        let (t1, r1) = build_grid(cols, rows);
        let fast = run_grid(t1, r1, u32::MAX);
        // One step cannot pay for cold inline dispatch.
        let (t2, r2) = build_grid(cols, rows);
        let general = run_grid(t2, r2, 1);
        assert_eq!(fast, general, "parity mismatch for {cols}x{rows}");
    }
}

#[test]
#[ignore = "release measurement"]
fn bench_simple_grid_cold_allocs() {
    for (label, cols, rows, iters) in [
        ("grid_2x2_4items", 2, 2, 500),
        ("grid_4x2_8items", 4, 2, 500),
        ("grid_4x4_16items", 4, 4, 500),
        ("grid_4x32_128items", 4, 32, 200),
    ] {
        let (allocs, bytes, ns) = run_cold_grid_many(cols, rows, iters);
        println!(
            "BENCH {label}: iters={iters} total_us={:.1} per_iter_us={:.2} allocs/iter={:.2} bytes/iter={:.1}",
            ns as f64 / 1000.0,
            ns as f64 / iters as f64 / 1000.0,
            allocs as f64 / iters as f64,
            bytes as f64 / iters as f64,
        );
        let limit = match cols * rows {
            4 => 6,
            8 => 9,
            16 => 10,
            _ => 23,
        };
        assert!(allocs <= iters * limit, "{label} used {allocs} allocations");
    }
}

#[test]
fn late_definite_item_does_not_copy_the_auto_placement_queue() {
    let (mut tree, root) = build_grid(16, 8);
    let last = tree.children(root)[127];
    let mut cell = tree.style(last).clone();
    cell.grid_item.placement = [[GridLine::Line(1), GridLine::Auto]; 2];
    tree.set_style(last, cell);
    let mut placement =
        exact_layout_grid::GridPlacement::new(&tree, root, [16, 8], BoxChildren::measured).unwrap();
    let (_, allocs, bytes, _) = measure(|| while !placement.step(&tree).unwrap() {});
    let mut areas = placement.areas().unwrap();
    assert_eq!(areas.next().unwrap().1, [[1, 2], [0, 1]]);
    assert_eq!(areas.last(), Some((last, [[0, 1], [0, 1]])));
    assert_eq!(allocs, 0, "{bytes} bytes allocated during placement");
}
