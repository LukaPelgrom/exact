//! Defects built into the painter under test, one at a time. Each rewrites
//! what a defective painter would draw from: the records of every callback
//! (an adapter that ignores or misreads one), or the paint list built from
//! them (a painter that skips a step). The ledger must turn at least one
//! matched case to `differs` under each, or the controls have a hole.
use exact_canvas::{
    COMPOSITE,
    list::{Op, Writer, records},
};
use exact_gpu_painter::{FillRule, PaintList, PainterCommand, Path, PathVerb, Transform};
use std::collections::HashMap;

type Records = Vec<(Op, Vec<f64>)>;

#[derive(Clone, Copy, Debug)]
pub enum Defect {
    /// The blur draws no halo: every shadow is unblurred.
    NoHalo,
    /// The shadow offset is two pixels off in x.
    OffsetOff,
    /// The blur's deviation is the whole shadow blur, not half of it.
    DoubleBlur,
    DroppedImage,
    /// Images and patterns are sampled nearest where they are smoothed.
    NearestForBilinear,
    /// Uploaded pixels are stored opaque.
    OpaqueUpload,
    DroppedPatternDraw,
    PatternMatrixIgnored,
    /// The first operator is drawn as the second: source-over for a
    /// fixed-function one, its nearest neighbour for one that reads the
    /// destination.
    Instead(&'static str, &'static str),
    /// Each gradient loses the last stop added to it.
    LastStopDropped,
    /// An unbounded operator leaves what its shape does not cover.
    EraseSkipped,
    /// One alpha step more on each pixel a translucent unblurred shadow's
    /// edge leaves partial, only where it is composited in its colour: the
    /// isolated shadow, drawn opaque, is unchanged ([`step_shadow_edges`]).
    ShadowEdgeStep,
    /// The shadow offset is half a pixel off in x.
    ShadowHalfPixel,
    /// `drawImage` of `pair`, whose texels share an alpha, is sampled
    /// nearest where it is smoothed; patterns are not.
    PairNearest,
    /// `drawImage` draws one unit right of its destination.
    ImageOff,
    /// `putImageData` writes one column right of its position.
    PutColumnOff,
}

impl Defect {
    pub fn all() -> Vec<Defect> {
        use Defect::*;
        let mut all = vec![
            NoHalo,
            OffsetOff,
            DoubleBlur,
            DroppedImage,
            NearestForBilinear,
            OpaqueUpload,
            DroppedPatternDraw,
            PatternMatrixIgnored,
            LastStopDropped,
            EraseSkipped,
            ShadowEdgeStep,
            ShadowHalfPixel,
            PairNearest,
            ImageOff,
            PutColumnOff,
        ];
        for op in [
            "destination-out",
            "copy",
            "source-atop",
            "destination-over",
            "lighter",
            "xor",
            "screen",
            "source-in",
            "source-out",
            "destination-in",
            "destination-atop",
        ] {
            all.push(Instead(op, "source-over"));
        }
        for pair in [
            ("multiply", "darken"),
            ("overlay", "hard-light"),
            ("darken", "multiply"),
            ("lighten", "screen"),
            ("color-dodge", "lighten"),
            ("color-burn", "darken"),
            ("hard-light", "overlay"),
            ("soft-light", "overlay"),
            ("difference", "exclusion"),
            ("exclusion", "difference"),
            ("hue", "color"),
            ("saturation", "hue"),
            ("color", "hue"),
            ("luminosity", "color"),
        ] {
            all.push(Instead(pair.0, pair.1));
        }
        all
    }

    /// Whether the defect can change what a case draws.
    pub fn touches(self, batches: &[Vec<String>]) -> bool {
        match self {
            Defect::EraseSkipped => batches
                .iter()
                .flatten()
                .any(|hex| decode(hex).iter().any(|(op, _)| *op == Op::Composite)),
            Defect::ShadowEdgeStep => translucent_shadow(batches),
            _ => self.records(batches).is_some(),
        }
    }

    /// The paint list a painter with this defect draws.
    pub fn list(self, list: PaintList) -> PaintList {
        let Defect::EraseSkipped = self else {
            return list;
        };
        // Clipped to the integer box around its shape, an unbounded draw
        // erases nothing outside that box.
        let mut out = PaintList::default();
        for cmd in list.0 {
            match &cmd {
                PainterCommand::Draw { path, op, .. } if op.unbounded() => {
                    let (mut lo, mut hi) = ([f32::INFINITY; 2], [f32::NEG_INFINITY; 2]);
                    for v in path.verbs() {
                        if let PathVerb::Move(p) | PathVerb::Line(p) = v {
                            for k in 0..2 {
                                lo[k] = lo[k].min(p[k].floor());
                                hi[k] = hi[k].max(p[k].ceil());
                            }
                        }
                    }
                    if !(lo[0] < hi[0] && lo[1] < hi[1]) {
                        (lo, hi) = ([0.; 2], [1.; 2]);
                    }
                    out.save();
                    let [x, y] = lo;
                    out.clip(
                        Path::rect(x, y, hi[0] - x, hi[1] - y),
                        FillRule::NonZero,
                        Transform::identity(),
                    );
                    out.0.push(cmd);
                    out.restore();
                }
                _ => out.0.push(cmd),
            }
        }
        out
    }

    /// Every callback's lists as this defect reads them, or `None` when it
    /// changes nothing in them.
    pub fn records(self, batches: &[Vec<String>]) -> Option<Vec<Vec<String>>> {
        let mut decoded: Vec<Vec<Records>> = batches
            .iter()
            .map(|lists| lists.iter().map(|hex| decode(hex)).collect())
            .collect();
        let before = decoded.clone();
        let composite = |name: &str| COMPOSITE.iter().position(|n| *n == name).unwrap() as f64;
        // Records of every list of the case, in order, for defects that
        // need to see the whole case.
        let mut last_stop = HashMap::new();
        let mut at = 0usize;
        for lists in &decoded {
            for list in lists {
                for (op, operands) in list {
                    if *op == Op::ColorStop {
                        last_stop.insert(operands[0] as u32, at);
                    }
                    at += 1;
                }
            }
        }
        let (mut at, mut patterned, mut stack) = (0usize, [false; 2], vec![]);
        let mut pairs = vec![];
        for lists in &mut decoded {
            for list in lists {
                let mut out = vec![];
                for (op, mut operands) in std::mem::take(list) {
                    let index = at;
                    at += 1;
                    use Defect::*;
                    let keep = match (self, op) {
                        (NoHalo, Op::ShadowBlur) => {
                            operands[0] = 0.;
                            true
                        }
                        (OffsetOff, Op::ShadowOffset) => {
                            operands[0] += 2.;
                            true
                        }
                        (DoubleBlur, Op::ShadowBlur) => {
                            operands[0] *= 2.;
                            true
                        }
                        (DroppedImage, Op::DrawImage) => false,
                        (NearestForBilinear, Op::ImageSmoothing) => {
                            operands[0] = 0.;
                            true
                        }
                        (
                            NearestForBilinear,
                            Op::DrawImage | Op::FillPattern | Op::StrokePattern,
                        ) => {
                            out.push((Op::ImageSmoothing, vec![0., 0.]));
                            true
                        }
                        (OpaqueUpload, Op::PutImageData) => {
                            for v in &mut operands[4..] {
                                *v = f64::from(*v as u32 | 255);
                            }
                            true
                        }
                        (DroppedPatternDraw, _) => {
                            match op {
                                Op::Save => stack.push(patterned),
                                Op::Restore => patterned = stack.pop().unwrap_or(patterned),
                                Op::Reset => (patterned, stack) = ([false; 2], vec![]),
                                Op::FillPattern => patterned[0] = true,
                                Op::FillColor | Op::FillGradient => patterned[0] = false,
                                Op::StrokePattern => patterned[1] = true,
                                Op::StrokeColor | Op::StrokeGradient => patterned[1] = false,
                                _ => {}
                            }
                            match op {
                                Op::Fill | Op::FillPath | Op::FillRect => !patterned[0],
                                Op::Stroke | Op::StrokePath | Op::StrokeRect => !patterned[1],
                                _ => true,
                            }
                        }
                        (PatternMatrixIgnored, Op::PatternTransform) => false,
                        (ShadowHalfPixel, Op::ShadowOffset) => {
                            operands[0] += 0.5;
                            true
                        }
                        (PairNearest, Op::Image) => {
                            if source(&operands) == "pair" {
                                pairs.push(operands[0]);
                            }
                            true
                        }
                        (PairNearest, Op::DrawImage) => {
                            if pairs.contains(&operands[0]) {
                                out.push((Op::ImageSmoothing, vec![0., 0.]));
                            }
                            true
                        }
                        (ImageOff, Op::DrawImage) => {
                            operands[5] += 1.;
                            true
                        }
                        (PutColumnOff, Op::PutImageData) => {
                            operands[0] += 1.;
                            true
                        }
                        (Instead(name, other), Op::Composite) => {
                            if operands[0] == composite(name) {
                                operands[0] = composite(other);
                            }
                            true
                        }
                        (LastStopDropped, Op::ColorStop) => {
                            last_stop.get(&(operands[0] as u32)) != Some(&index)
                        }
                        _ => true,
                    };
                    if keep {
                        out.push((op, operands));
                    }
                }
                *list = out;
            }
        }
        (decoded != before).then(|| {
            decoded
                .iter()
                .map(|lists| lists.iter().map(encode).collect())
                .collect()
        })
    }
}

/// An `Image` record's source, from its Unicode scalar values.
fn source(operands: &[f64]) -> String {
    operands[1..]
        .iter()
        .filter_map(|&c| char::from_u32(c as u32))
        .collect()
}

/// Whether a case casts an unblurred shadow that is composited translucent:
/// a shadow colour or global alpha below one.
fn translucent_shadow(batches: &[Vec<String>]) -> bool {
    let records: Vec<_> = batches.iter().flatten().flat_map(|h| decode(h)).collect();
    let shadowed = records
        .iter()
        .any(|(op, v)| *op == Op::ShadowColor && v[3] > 0.);
    let translucent = records.iter().any(|(op, v)| {
        (*op == Op::ShadowColor && v[3] > 0. && v[3] < 1.) || (*op == Op::GlobalAlpha && v[0] < 1.)
    });
    shadowed && translucent
}

/// [`Defect::ShadowEdgeStep`] on the painter's final BGRA bitmap: one alpha
/// step more where the painter's own isolated shadow (`own`, BGRA) is
/// partial and the browser's shape alone (`shape`) leaves it uncovered.
pub fn step_shadow_edges(bitmap: &mut [u8], own: &[u8], shape: &[u8]) {
    for (i, p) in bitmap.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let a = own[i * 4 + 3];
        if a > 0 && a < 255 && shape[i] == 0 {
            p[3] = p[3].saturating_add(1);
        }
    }
}

fn decode(hex: &str) -> Records {
    let bytes = super::unhex(hex);
    let decoded: Records = records(&bytes)
        .expect("a recorded list")
        .into_iter()
        .map(|r| (r.op, r.operands().collect()))
        .collect();
    // The instrument rewrites exactly what it read: unchanged records
    // encode to the same bytes.
    assert_eq!(super::unhex(&encode(&decoded)), bytes, "list re-encoding");
    decoded
}

fn encode(list: &Records) -> String {
    let mut w = Writer::new();
    for (op, operands) in list {
        w.op(*op, operands);
    }
    w.finish().iter().map(|b| format!("{b:02x}")).collect()
}
