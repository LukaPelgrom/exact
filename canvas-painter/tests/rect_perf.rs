//! Parity, allocation, and wall-time benchmarks for `exact-canvas-painter`.
use exact_canvas::list::{Op, Writer, text_operands};
use exact_canvas_painter::{Context, Image};

#[path = "../../layout/api/tests/support/allocations.rs"]
mod allocations;
use allocations::measure;

fn fill_rects_list(count: usize) -> Vec<u8> {
    let mut w = Writer::new();
    w.op(Op::FillColor, &[30.0, 120.0, 240.0, 1.0]);
    for i in 0..count {
        let x = (i % 32) as f64 * 12.0;
        let y = (i / 32) as f64 * 10.0;
        w.op(Op::FillRect, &[x, y, 10.0, 8.0]);
    }
    w.finish()
}

fn draw_image_list(count: usize) -> Vec<u8> {
    let mut w = Writer::new();
    for i in 0..count {
        let x = (i % 16) as f64 * 16.0;
        let y = (i / 16) as f64 * 16.0;
        w.op(Op::DrawImage, &[1.0, 0.0, 0.0, 8.0, 8.0, x, y, 16.0, 16.0]);
    }
    w.finish()
}

fn put_image_data_list(width: usize, height: usize) -> Vec<u8> {
    let mut w = Writer::new();
    let mut ops = Vec::with_capacity(4 + width * height);
    ops.extend_from_slice(&[0.0, 0.0, width as f64, height as f64]);
    for i in 0..(width * height) {
        let v = ((i as u32 & 0xff) << 24) | 0x0080_40ff;
        ops.push(f64::from(v));
    }
    w.op(Op::PutImageData, &ops);
    w.finish()
}

#[test]
fn fill_rect_extreme_and_transformed_matches_exact_commands() {
    let mut cx = Context::new([512, 512]).unwrap();
    let mut w = Writer::new();
    w.op(Op::FillColor, &[255.0, 0.0, 0.0, 1.0]);
    w.op(Op::SetTransform, &[1.0, 0.5, -0.5, 1.0, 10.0, 20.0]);
    w.op(Op::FillRect, &[5.0, 6.0, 40.0, 30.0]);
    // Out-of-bounds rectangle requiring Sutherland-Hodgman device clipping.
    w.op(Op::SetTransform, &[1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
    w.op(
        Op::FillRect,
        &[-2_000_000.0, -2_000_000.0, 4_000_000.0, 4_000_000.0],
    );
    let list = cx.translate(&[&w.finish()]).unwrap();
    use exact_gpu_painter::{PainterCommand, Path, Transform};
    let [
        PainterCommand::Save,
        PainterCommand::Draw { path: first, .. },
        PainterCommand::Draw { path: second, .. },
    ] = list.0.as_slice()
    else {
        panic!("expected two rectangle draws");
    };
    for (actual, rect, transform) in [
        (
            first,
            Path::rect(5., 6., 40., 30.),
            Transform([1., 0.5, -0.5, 1., 10., 20.]),
        ),
        (
            second,
            Path::rect(-2e6, -2e6, 4e6, 4e6),
            Transform::identity(),
        ),
    ] {
        let actual = actual.flatten(Transform::identity());
        let expected = rect.flatten(transform);
        assert_eq!(actual.len(), expected.len());
        for (a, b) in actual.iter().zip(expected) {
            assert_eq!(a.points, b.points);
            assert_eq!(a.closed, b.closed);
        }
    }
}

#[test]
#[ignore = "release measurement"]
fn bench_canvas_painter_rects_and_put_image_data() {
    let rects = fill_rects_list(1000);
    let mut cx = Context::new([512, 512]).unwrap();
    let _ = cx.translate(&[&rects]).unwrap();

    let iters = 100usize;
    let (_, allocs, bytes, ns) = measure(|| {
        let mut draws = 0usize;
        for _ in 0..iters {
            draws += cx.translate(&[&rects]).unwrap().0.len();
        }
        draws
    });
    println!(
        "BENCH canvas_fill_rect_1000: iters={iters} us/iter={:.1} allocs/iter={:.1} bytes/iter={:.1}",
        ns as f64 / iters as f64 / 1000.0,
        allocs as f64 / iters as f64,
        bytes as f64 / iters as f64,
    );

    let mut img_cx = Context::new([512, 512]).unwrap();
    img_cx
        .add_image(
            "tile",
            Image {
                width: 8,
                height: 8,
                pixels: vec![[255, 128, 64, 255]; 64],
            },
        )
        .unwrap();
    let mut def = Writer::new();
    let mut ops = vec![1.0];
    text_operands("tile", &mut ops);
    def.op(Op::Image, &ops);
    img_cx.translate(&[&def.finish()]).unwrap();
    let imgs = draw_image_list(200);
    let _ = img_cx.translate(&[&imgs]).unwrap();

    let (_, i_allocs, i_bytes, i_ns) = measure(|| {
        let mut draws = 0usize;
        for _ in 0..iters {
            draws += img_cx.translate(&[&imgs]).unwrap().0.len();
        }
        draws
    });
    println!(
        "BENCH canvas_draw_image_200: iters={iters} us/iter={:.1} allocs/iter={:.1} bytes/iter={:.1}",
        i_ns as f64 / iters as f64 / 1000.0,
        i_allocs as f64 / iters as f64,
        i_bytes as f64 / iters as f64,
    );

    let put = put_image_data_list(128, 128);
    let mut put_cx = Context::new([256, 256]).unwrap();
    let _ = put_cx.translate(&[&put]).unwrap();
    let (_, p_allocs, p_bytes, p_ns) = measure(|| {
        let mut draws = 0usize;
        for _ in 0..50 {
            draws += put_cx.translate(&[&put]).unwrap().0.len();
        }
        draws
    });
    println!(
        "BENCH canvas_put_image_128x128: iters=50 us/iter={:.1} allocs/iter={:.1} bytes/iter={:.1}",
        p_ns as f64 / 50.0 / 1000.0,
        p_allocs as f64 / 50.0,
        p_bytes as f64 / 50.0,
    );
    assert!(allocs <= 4_000 * iters, "{allocs} allocations for fills");
    assert!(
        i_allocs <= 1_000 * iters,
        "{i_allocs} allocations for images"
    );
    assert!(p_allocs <= 10 * 50, "{p_allocs} allocations for pixels");
}

#[test]
fn upload_pixels_do_not_reserve_extra_draw_commands() {
    let mut cx = Context::new([256, 256]).unwrap();
    let small = cx.translate(&[&put_image_data_list(1, 1)]).unwrap();
    let large = cx.translate(&[&put_image_data_list(128, 128)]).unwrap();
    assert_eq!(large.0.len(), small.0.len());
    assert_eq!(large.0.capacity(), small.0.capacity());
}
