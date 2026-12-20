// HTML §4.12.5.1.10: evaluate in paint space, interpolate before premultiplying.
use exact_canvas::geom::Matrix;
use exact_gpu_painter::{Allowance, Exhausted, Shade};
use std::{collections::BTreeMap, sync::Arc};

/// Points charged for one stop held in a snapshot: its offset and colour.
pub(crate) const STOP_POINTS: usize = 3;

pub(crate) type Rgba = [f32; 4];
type Stop = (f64, Rgba);

#[derive(Clone, Copy, Debug)]
pub(crate) enum Kind {
    Linear { from: [f64; 2], to: [f64; 2] },
    Radial { from: [f64; 3], to: [f64; 3] },
    Conic { angle: f64, center: [f64; 2] },
}

#[derive(Debug)]
pub(crate) struct Definition {
    kind: Kind,
    stops: BTreeMap<u64, Vec<Rgba>>,
    count: usize,
    snapshot: Option<Arc<[Stop]>>,
}

impl Definition {
    pub fn new(kind: Kind) -> Self {
        Self {
            kind,
            stops: BTreeMap::new(),
            count: 0,
            snapshot: None,
        }
    }
    /// Add a stop; the key it returns removes it again.
    pub fn add(&mut self, offset: f64, rgba: Rgba) -> u64 {
        // Valid nonnegative offsets have the same order as their bits.
        let key = (offset + 0.).to_bits();
        self.stops.entry(key).or_default().push(rgba);
        self.count += 1;
        self.snapshot = None;
        key
    }
    /// Remove the stop most recently added at `key`.
    pub fn remove(&mut self, key: u64) {
        if let Some(colors) = self.stops.get_mut(&key) {
            colors.pop();
            self.count -= 1;
            if colors.is_empty() {
                self.stops.remove(&key);
            }
        }
        self.snapshot = None;
    }
    #[cfg(test)]
    pub fn stops(&self) -> usize {
        self.count
    }
    /// Share the current stop revision with a draw, materializing it once,
    /// charged to `left` before it is allocated.
    pub fn paint(
        &mut self,
        inverse: Matrix,
        alpha: f32,
        left: &mut Allowance,
    ) -> Result<Gradient, Exhausted> {
        if self.snapshot.is_none() {
            left.take(self.count.checked_mul(STOP_POINTS).ok_or(Exhausted)?)?;
            let mut flat = Vec::with_capacity(self.count);
            for (&at, colors) in &self.stops {
                flat.extend(colors.iter().map(|&c| (f64::from_bits(at), c)));
            }
            self.snapshot = Some(Arc::from(flat));
        }
        Ok(Gradient {
            kind: PreparedKind::new(self.kind, inverse),
            stops: Arc::clone(self.snapshot.as_ref().expect("materialized above")),
            alpha,
            layer: false,
        })
    }
}

#[derive(Clone, Copy, Debug)]
enum PreparedKind {
    Linear([f32; 3]),
    Conic(Matrix, [f32; 4]),
    Radial(Matrix, [f64; 8]),
}

impl PreparedKind {
    fn new(kind: Kind, inverse: Matrix) -> Self {
        match kind {
            // A zero-length line paints nothing (HTML §4.12.5.1.10).
            Kind::Linear { from, to } if from == to => Self::Linear([f32::NAN; 3]),
            Kind::Linear {
                from: [a, b],
                to: [c, d],
            } => Self::Linear(unit_row([a, b, c, d].map(|v| v as f32), inverse)),
            Kind::Conic {
                angle,
                center: [x, y],
            } => {
                let ((s, c), x, y) = ((angle as f32).sin_cos(), x as f32, y as f32);
                Self::Conic(inverse, [s, c, -(c * x + s * y), s * x - c * y])
            }
            Kind::Radial {
                from: [x, y, r],
                to,
            } => {
                let (dx, dy, dr) = (to[0] - x, to[1] - y, to[2] - r);
                let a = dx * dx + dy * dy - dr * dr;
                Self::Radial(inverse, [x, y, r, dx, dy, dr, a, r * r])
            }
        }
    }

    #[inline]
    fn offset(self, x: u32, y: u32) -> Option<f64> {
        let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
        let t = match self {
            Self::Linear([u, v, w]) => f64::from(px.mul_add(u, py.mul_add(v, w))),
            Self::Conic(inverse, [sin, cos, tx, ty]) => {
                let (x, y) = inverse.apply(f64::from(px), f64::from(py));
                let (x, y) = (x as f32, y as f32);
                f64::from(unit_angle(cos * x + sin * y + tx, cos * y - sin * x + ty))
            }
            Self::Radial(inverse, [x0, y0, r0, dx, dy, dr, a, r0_sq]) => {
                let (x, y) = inverse.apply(f64::from(px), f64::from(py));
                let (x, y) = (x - x0, y - y0);
                let b = -2. * (x * dx + y * dy + r0 * dr);
                let c = x * x + y * y - r0_sq;
                let roots = if a == 0. {
                    [-c / b, f64::NAN]
                } else {
                    let q = -0.5 * (b + (b * b - 4. * a * c).sqrt().copysign(b));
                    if q == 0. { [0., 0.] } else { [q / a, c / q] }
                };
                // The latest circle covers earlier ones, including at radius zero.
                roots
                    .into_iter()
                    .filter(|t| t.is_finite() && r0 + dr * t >= 0.)
                    .max_by(f64::total_cmp)?
            }
        };
        t.is_finite().then_some(t)
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Gradient {
    kind: PreparedKind,
    stops: Arc<[Stop]>,
    alpha: f32,
    /// Drawn first into an 8-bit layer, as the browser draws an operator
    /// that clears outside the shape: each channel rounded to a step.
    pub layer: bool,
}

impl Shade for Gradient {
    /// The browser dithers a gradient into its 8-bit store: one offset of
    /// under half a step, from an 8 × 8 ordered matrix, added to each colour
    /// channel and clamped to the premultiplied range.
    fn sample(&self, x: u32, y: u32) -> Rgba {
        let [r, g, b, a] = self.color(x, y);
        let d = dither(x, y) / 255.;
        let [r, g, b] = [r, g, b].map(|c| (c + d).clamp(0., a));
        let rgba = [r, g, b, a];
        if self.layer {
            rgba.map(|c| (c * 255.).round() / 255.)
        } else {
            rgba
        }
    }
}

impl Gradient {
    /// The premultiplied colour at the pixel's centre, before dithering.
    #[inline]
    fn color(&self, x: u32, y: u32) -> Rgba {
        let (Some(t), Some(&first)) = (self.kind.offset(x, y), self.stops.first()) else {
            return [0.; 4];
        };
        let upper = self.stops.partition_point(|&(at, _)| at <= t);
        let rgba = match (self.stops.get(upper.wrapping_sub(1)), self.stops.get(upper)) {
            (None, _) => first.1,
            (Some(&(_, a)), None) => a,
            (Some(&(a_at, a)), Some(&(b_at, b))) => {
                let frac = ((t - a_at) / (b_at - a_at)) as f32;
                let inv = 1. - frac;
                [0, 1, 2, 3].map(|i| a[i] * inv + b[i] * frac)
            }
        };
        let [r, g, b, a] = rgba;
        let a = a * self.alpha;
        [r * a, g * a, b * a, a]
    }
}

/// The first row of the map from device pixels to the gradient's unit line,
/// as the browser builds it in single precision: normalise by the length,
/// rotate about the start, translate and scale, then compose with the
/// inverse paint matrix in double precision rounded to single. A line whose
/// squared length overflows single precision is built in double.
fn unit_row([x0, y0, x1, y1]: [f32; 4], inverse: Matrix) -> [f32; 3] {
    let (dx, dy) = (x1 - x0, y1 - y0);
    let [sx, kx, tx] = if !(dx * dx + dy * dy).is_finite() {
        let [x0, y0, x1, y1] = [x0, y0, x1, y1].map(f64::from);
        let (dx, dy) = (x1 - x0, y1 - y0);
        let inv = 1. / dx.hypot(dy);
        let (cos, sin) = (dx * inv, -(dy * inv));
        let tx = sin * y0 + (1. - cos) * x0 - x0;
        [cos * inv, -sin * inv, tx * inv]
    } else {
        let mag = (dx * dx + dy * dy).sqrt();
        let inv = if mag == 0. { 0. } else { 1. / mag };
        let (cos, sin) = (dx * inv, -(dy * inv));
        let tx = sin * y0 + (1. - cos) * x0 - x0;
        [cos * inv, -sin * inv, tx * inv].map(f64::from)
    };
    let [a, b, c, d, e, f] = inverse.operands();
    [sx * a + kx * b, sx * c + kx * d, sx * e + kx * f + tx].map(|v| v as f32)
}

/// The angle of `(x, y)` in turns, from 0 to 1, as the pinned browser
/// approximates it: a seventh-degree odd polynomial of the smaller slope.
fn unit_angle(x: f32, y: f32) -> f32 {
    let (ax, ay) = (x.abs(), y.abs());
    let slope = ax.min(ay) / ax.max(ay);
    let s = slope * slope;
    let mut phi =
        slope * (0.159_121_17 + s * (-5.185_397e-2 + s * (2.476_102e-2 + s * (-7.054_738_2e-3))));
    if ax < ay {
        phi = 0.25 - phi;
    }
    if x < 0. {
        phi = 0.5 - phi;
    }
    if y < 0. {
        phi = 1. - phi;
    }
    if phi.is_nan() { 0. } else { phi }
}

/// The ordered-dither offset at a pixel, in (−0.5, 0.5) steps.
fn dither(x: u32, y: u32) -> f32 {
    let y = y ^ x;
    let m = (y & 1) << 5 | (x & 1) << 4 | (y & 2) << 2 | (x & 2) << 1 | (y & 4) >> 1 | (x & 4) >> 2;
    m as f32 * (2. / 128.) - 63. / 128.
}

#[cfg(test)]
#[path = "gradient_tests.rs"]
mod tests;
