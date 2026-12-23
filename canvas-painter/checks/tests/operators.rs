//! Every operator that reads the destination, and source-over's alpha, drawn
//! on the device through the adapter and judged against Compositing and
//! Blending Level 1's arithmetic (`support/blending.rs`), for source and
//! backdrop colours that reach each of its branches, at full and fractional
//! coverage. Each operator is held to a bound in steps: rounding, not
//! another colour.
#![cfg(any(target_os = "macos", target_env = "sim"))]
#[path = "support/blending.rs"]
mod blending;
#[allow(dead_code)]
#[path = "../../../gpu/painter/tests/support/device.rs"]
mod device;
use blending::*;
use device::*;
use exact_canvas::list::{Op, Writer};
use exact_gpu_device::*;
use exact_gpu_painter::*;

/// Channels at 0, 1, 127, 128, 254 and 255, near greys whose channels differ
/// by one, and saturated primaries.
const COLOURS: [[u8; 3]; 12] = [
    [0, 0, 0],
    [255, 255, 255],
    [255, 0, 0],
    [0, 255, 0],
    [0, 0, 255],
    [103, 102, 102],
    [127, 128, 128],
    [1, 0, 1],
    [254, 255, 254],
    [128, 1, 254],
    [127, 254, 1],
    [200, 100, 50],
];
const ALPHAS: [u8; 8] = [0, 1, 2, 127, 128, 204, 254, 255];
/// The fractional coverage the second half of a grid is drawn at, in bytes.
const PARTIAL: u8 = 100;
/// The most an operator's stored byte may differ from the arithmetic: a
/// step, the rounding of the source to the browser's 8 bits and of the
/// result to the store.
const BOUND: u8 = 1;

fn colours() -> Vec<([u8; 3], u8)> {
    COLOURS
        .iter()
        .flat_map(|c| ALPHAS.iter().map(move |a| (*c, *a)))
        .collect()
}

/// A canvas the painter draws `lists` into in turn, read back after each, as
/// premultiplied RGBA.
struct Canvas {
    device: exact_gpu_metal::MetalDevice,
    painter: Painter,
    size: [u32; 2],
    bgra: bool,
}
impl Canvas {
    fn new(size: [u32; 2]) -> Self {
        let mut device = native();
        run(&mut device, SubmissionId(1), &canvas(0, size[0], size[1]));
        let painter = Painter::new(shader().key, 100, SubmissionId(100))
            .with_destination(destination_shader().key);
        let mut c = Self {
            device,
            painter,
            size,
            bgra: false,
        };
        // Which way the readback orders red and blue: one opaque red pixel.
        let mut w = Writer::new();
        w.op(Op::FillColor, &[255., 0., 0., 1.]);
        w.op(Op::FillRect, &[0., 0., 1., 1.]);
        let first = c.draw(&w.finish())[0];
        c.bgra = first == [0, 0, 255, 255];
        assert!(c.bgra || first == [255, 0, 0, 255], "{first:?}");
        c
    }
    fn draw(&mut self, list: &[u8]) -> Vec<[u8; 4]> {
        let list = exact_canvas_painter::canvas_list(&[list], self.size).expect("a grid list");
        let [w, h] = self.size;
        let d = &mut self.device;
        self.painter
            .replay(d, Handle::new(0, 1), Handle::new(0, 1), w, h, &list)
            .expect("the grid draws");
        run(d, SubmissionId(2), &read(0))
            .as_chunks::<4>()
            .0
            .iter()
            .map(|p| match self.bgra {
                true => [p[2], p[1], p[0], p[3]],
                false => [p[0], p[1], p[2], p[3]],
            })
            .collect()
    }
}

/// Where a difference was seen: the source colour and alpha, the backdrop,
/// the coverage byte, and the stored and the expected bytes.
type Place = (([u8; 3], u8), [u8; 4], u8, [u8; 4], [u8; 4]);
/// The worst difference an operator's grid makes, and where.
#[derive(Debug, Default, Clone, Copy)]
struct Worst {
    steps: u8,
    at: Option<Place>,
}
impl Worst {
    fn see(
        &mut self,
        got: [u8; 4],
        want: [u8; 4],
        at: impl FnOnce() -> (([u8; 3], u8), [u8; 4], u8),
    ) {
        let d = (0..4).map(|i| got[i].abs_diff(want[i])).max().unwrap();
        if d > self.steps || self.at.is_none() {
            let (source, backdrop, coverage) = at();
            self.steps = self.steps.max(d);
            self.at = Some((source, backdrop, coverage, got, want));
        }
    }
}

/// Draws every backdrop as a column and every source as a row composited by
/// `op` over them, at full coverage in the top half and at [`PARTIAL`] in the
/// bottom, and returns the worst difference from the arithmetic.
fn grid(c: &mut Canvas, op: &str) -> Worst {
    let all = colours();
    let n = all.len() as u32;
    let mut ground = Writer::new();
    ground.op(Op::ClearRect, &[0., 0., f64::from(n), f64::from(2 * n)]);
    for (x, (rgb, a)) in all.iter().enumerate() {
        let [r, g, b] = rgb.map(f64::from);
        ground.op(Op::FillColor, &[r, g, b, f64::from(*a) / 255.]);
        ground.op(Op::FillRect, &[x as f64, 0., 1., f64::from(2 * n)]);
    }
    let backdrop = c.draw(&ground.finish());
    let index = exact_canvas::COMPOSITE
        .iter()
        .position(|o| *o == op)
        .unwrap();
    let mut sources = Writer::new();
    sources.op(Op::Composite, &[index as f64]);
    for (y, (rgb, a)) in all.iter().enumerate() {
        let [r, g, b] = rgb.map(f64::from);
        sources.op(Op::FillColor, &[r, g, b, f64::from(*a) / 255.]);
        sources.op(Op::FillRect, &[0., y as f64, f64::from(n), 1.]);
        let partial = f64::from(PARTIAL) / 255.;
        sources.op(
            Op::FillRect,
            &[0., (n + y as u32) as f64, f64::from(n), partial],
        );
    }
    let result = c.draw(&sources.finish());
    let mut worst = Worst::default();
    for y in 0..2 * n {
        let (rgb, a) = all[(y % n) as usize];
        let coverage = if y < n { 255 } else { PARTIAL };
        for x in 0..n {
            let at = (y * c.size[0] + x) as usize;
            let d = backdrop[at];
            let (cb, ab) = unpremultiply(d);
            let cs = rgb.map(|v| f64::from(v) / 255.);
            let want = stored(composite(
                op,
                cs,
                f64::from(a) / 255.,
                cb,
                ab,
                f64::from(coverage) / 255.,
            ));
            worst.see(result[at], want, || ((rgb, a), d, coverage));
        }
    }
    worst
}

/// Prints each operator's worst difference from the arithmetic, then holds
/// each to [`BOUND`].
#[test]
fn every_operator_answers_to_arithmetic() {
    let n = colours().len() as u32;
    let mut c = Canvas::new([n, 2 * n]);
    let mut over = vec![];
    for op in OPERATORS {
        let worst = grid(&mut c, op);
        eprintln!("{op}: worst {} at {:?}", worst.steps, worst.at);
        if worst.steps > BOUND {
            over.push((op, worst));
        }
    }
    assert!(over.is_empty(), "operators past {BOUND} steps: {over:?}");
}

/// The seed: an operator drawn as its neighbour is another colour, refused
/// by the same grid and bound.
#[test]
fn seeded_a_neighbour_operator_fails_the_arithmetic() {
    let n = colours().len() as u32;
    let mut c = Canvas::new([n, 2 * n]);
    for (drawn, judged) in [
        ("hue", "color"),
        ("multiply", "darken"),
        ("soft-light", "overlay"),
    ] {
        let worst = grid_as(&mut c, drawn, judged);
        assert!(worst.steps > BOUND, "{drawn} judged as {judged}: {worst:?}");
    }
}

fn grid_as(c: &mut Canvas, drawn: &str, judged: &str) -> Worst {
    // The grid draws `drawn` and judges it by `judged`'s arithmetic.
    let all = colours();
    let n = all.len() as u32;
    let mut ground = Writer::new();
    ground.op(Op::ClearRect, &[0., 0., f64::from(n), f64::from(2 * n)]);
    for (x, (rgb, a)) in all.iter().enumerate() {
        let [r, g, b] = rgb.map(f64::from);
        ground.op(Op::FillColor, &[r, g, b, f64::from(*a) / 255.]);
        ground.op(Op::FillRect, &[x as f64, 0., 1., f64::from(n)]);
    }
    let backdrop = c.draw(&ground.finish());
    let index = exact_canvas::COMPOSITE
        .iter()
        .position(|o| *o == drawn)
        .unwrap();
    let mut sources = Writer::new();
    sources.op(Op::Composite, &[index as f64]);
    for (y, (rgb, a)) in all.iter().enumerate() {
        let [r, g, b] = rgb.map(f64::from);
        sources.op(Op::FillColor, &[r, g, b, f64::from(*a) / 255.]);
        sources.op(Op::FillRect, &[0., y as f64, f64::from(n), 1.]);
    }
    let result = c.draw(&sources.finish());
    let mut worst = Worst::default();
    for y in 0..n {
        let (rgb, a) = all[y as usize];
        for x in 0..n {
            let at = (y * c.size[0] + x) as usize;
            let (cb, ab) = unpremultiply(backdrop[at]);
            let cs = rgb.map(|v| f64::from(v) / 255.);
            let want = stored(composite(judged, cs, f64::from(a) / 255., cb, ab, 1.));
            worst.see(result[at], want, || ((rgb, a), backdrop[at], 255));
        }
    }
    worst
}

/// Source-over at every alpha byte and at coverage bytes 255, 1, 100, 128
/// and 254, over opaque and translucent grounds: an opaque ground stays
/// opaque everywhere, and every pixel is within a step of the arithmetic.
#[test]
fn alpha_at_every_coverage() {
    const COVERAGES: [u8; 5] = [255, 1, 100, 128, 254];
    const GROUNDS: [([u8; 3], u8); 6] = [
        ([0, 0, 0], 255),
        ([255, 255, 255], 255),
        ([200, 100, 50], 255),
        ([100, 200, 50], 128),
        ([0, 0, 255], 40),
        ([255, 0, 0], 1),
    ];
    let g = GROUNDS.len() as u32;
    let size = [g * COVERAGES.len() as u32, 254];
    let mut c = Canvas::new(size);
    let mut ground = Writer::new();
    ground.op(
        Op::ClearRect,
        &[0., 0., f64::from(size[0]), f64::from(size[1])],
    );
    for x in 0..size[0] {
        let (rgb, a) = GROUNDS[(x % g) as usize];
        let [r, gr, b] = rgb.map(f64::from);
        ground.op(Op::FillColor, &[r, gr, b, f64::from(a) / 255.]);
        ground.op(Op::FillRect, &[f64::from(x), 0., 1., f64::from(size[1])]);
    }
    let backdrop = c.draw(&ground.finish());
    let colour = [60u8, 130, 220];
    let mut sources = Writer::new();
    for a in 1..=254u32 {
        let [r, gr, b] = colour.map(f64::from);
        sources.op(Op::FillColor, &[r, gr, b, f64::from(a) / 255.]);
        for (k, coverage) in COVERAGES.iter().enumerate() {
            let x = f64::from(k as u32 * g);
            let h = f64::from(*coverage) / 255.;
            sources.op(Op::FillRect, &[x, f64::from(a - 1), f64::from(g), h]);
        }
    }
    let result = c.draw(&sources.finish());
    let mut lowered = vec![];
    let mut worst = [Worst::default(); 5];
    for y in 0..size[1] {
        let a = (y + 1) as u8;
        for x in 0..size[0] {
            let k = (x / g) as usize;
            let at = (y * size[0] + x) as usize;
            let (d, got) = (backdrop[at], result[at]);
            if d[3] == 255 && got[3] != 255 {
                lowered.push((a, COVERAGES[k], d, got));
            }
            let (cb, ab) = unpremultiply(d);
            let cs = colour.map(|v| f64::from(v) / 255.);
            let cov = f64::from(COVERAGES[k]) / 255.;
            let a_s = f64::from(a) / 255. * cov;
            let want = stored(std::array::from_fn(|i| match i {
                3 => a_s + ab * (1. - a_s),
                _ => cs[i] * a_s + cb[i] * ab * (1. - a_s),
            }));
            worst[k].see(got, want, || ((colour, a), d, COVERAGES[k]));
        }
    }
    for (k, w) in worst.iter().enumerate() {
        eprintln!(
            "source-over at coverage {}: worst {} at {:?}",
            COVERAGES[k], w.steps, w.at
        );
    }
    eprintln!(
        "opaque grounds lowered: {} pixels, first {:?}",
        lowered.len(),
        lowered.first()
    );
    assert!(
        lowered.is_empty(),
        "an opaque ground lost alpha: {:?}",
        &lowered[..lowered.len().min(8)]
    );
    assert!(worst.iter().all(|w| w.steps <= 1), "{worst:?}");
}
