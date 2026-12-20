//! Allocation and wall-time benchmarks for block inline line publishing (`Pending`).
use exact_layout::*;
use exact_layout_block::register_block;

#[path = "../../api/tests/support/allocations.rs"]
mod allocations;
use allocations::measure;

fn px(n: i32) -> LayoutUnit {
    LayoutUnit::from_raw(n * 64)
}

fn build_text_list(lines: usize, text: &str) -> (SimpleTree, NodeKey) {
    let mut tree = SimpleTree::default();
    let mut root_s = BoxStyle::default();
    root_s.display = Display::Block;
    let root = tree.insert(None, root_s);
    for _ in 0..lines {
        let mut s = BoxStyle::default();
        s.display = Display::Block;
        let n = tree.insert(Some(root), s);
        tree.set_text(n, text.to_owned());
    }
    (tree, root)
}

fn drive(job: &mut LayoutJob<SimpleTree>, root: NodeKey, width: i32) -> LayoutSize {
    let mut shaper = DeterministicShaper::default();
    let sp = ConstraintSpace {
        available: [Available::Definite(px(width)), Available::MaxContent],
        ..Default::default()
    };
    job.start(root, sp, Solver::Block).unwrap();
    loop {
        match job.step(&mut Budget::new(u32::MAX)) {
            Poll::Done(res) => return job.arena().get(res.root).size,
            Poll::Yielded => {}
            Poll::NeedsShaping(batch) => {
                for (ticket, input) in batch.requests {
                    let shaped = shaper.shape(&input.request());
                    job.deliver_shaping(ticket, Ok(shaped)).unwrap();
                }
            }
            other => panic!("unexpected poll {other:?}"),
        }
    }
}

#[test]
fn block_inline_single_and_multiline_layout_succeeds() {
    let long_para = "word ".repeat(600);
    for (rows, text, width) in [
        (8, "const value = compute(node);", 400),
        (
            4,
            "one two three four five six seven eight nine ten eleven twelve thirteen fourteen",
            120,
        ),
        (1, long_para.as_str(), 40),
    ] {
        let (tree, root) = build_text_list(rows, text);
        let mut reg = SolverRegistry::new(exact_layout_block::block_factory);
        register_block(&mut reg);
        let mut job = LayoutReleases::default().into_job(1, 1, tree, reg);
        let sz = drive(&mut job, root, width);
        assert!(sz.height > LayoutUnit::ZERO);
    }
}

#[test]
#[ignore = "release measurement"]
fn bench_block_inline_pending_lines() {
    for (label, rows, text, width, iters) in [
        ("block_64_single_line", 64, "fn render(node: NodeKey) -> LayoutUnit", 480, 40),
        (
            "block_16_wrapped_lines",
            16,
            "alpha beta gamma delta epsilon zeta eta theta iota kappa lambda mu nu xi omicron pi rho sigma tau upsilon phi chi psi omega",
            140,
            40,
        ),
    ] {
        let (tree, root) = build_text_list(rows, text);
        let mut reg = SolverRegistry::new(exact_layout_block::block_factory);
        register_block(&mut reg);
        let mut job = LayoutReleases::default().into_job(1, 1, tree, reg);
        let _ = drive(&mut job, root, width);

        let (_, allocs, bytes, ns) = measure(|| {
            let mut acc = 0i32;
            for i in 0..iters {
                let sz = drive(&mut job, root, width + ((i % 8) as i32) * 4);
                acc = acc.wrapping_add(sz.height.raw());
            }
            acc
        });
        println!(
            "BENCH {label}: iters={iters} total_us={:.1} per_iter_us={:.2} allocs/iter={:.2} bytes/iter={:.1}",
            ns as f64 / 1000.0,
            ns as f64 / iters as f64 / 1000.0,
            allocs as f64 / iters as f64,
            bytes as f64 / iters as f64,
        );
        let limit = if rows == 64 { 740 } else { 710 };
        assert!(allocs <= iters * limit, "{label} used {allocs} allocations");
    }
}
