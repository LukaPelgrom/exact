pub type Point = [f32; 2];
pub(crate) const DEVICE_LIMIT: f32 = 1_048_576.;
pub(crate) fn add(a: Point, b: Point) -> Point {
    [a[0] + b[0], a[1] + b[1]]
}
pub(crate) fn sub(a: Point, b: Point) -> Point {
    [a[0] - b[0], a[1] - b[1]]
}
pub(crate) fn times(p: Point, k: f32) -> Point {
    [p[0] * k, p[1] * k]
}
pub(crate) fn dot(a: Point, b: Point) -> f32 {
    a[0] * b[0] + a[1] * b[1]
}
pub(crate) fn cross(a: Point, b: Point) -> f32 {
    a[0] * b[1] - a[1] * b[0]
}
fn mid(a: Point, b: Point) -> Point {
    add(times(a, 0.5), times(b, 0.5))
}
// One sixteenth is the device-space ceiling. Reserve three quarters of it
// for stroke offsets and the final eight-bit edge-color comparison.
pub(crate) const TOL: f32 = 0.0625 / 4.;
/// Points a caller may still generate. Flattening and stroking take one
/// point from it before each point they append, and stop when it is spent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Allowance(pub usize);
/// The allowance was spent before the geometry was complete.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Exhausted;
impl Allowance {
    pub fn unlimited() -> Self {
        Self(usize::MAX)
    }
    pub fn take(&mut self, points: usize) -> Result<(), Exhausted> {
        self.0 = self.0.checked_sub(points).ok_or(Exhausted)?;
        Ok(())
    }
}
pub(crate) fn push(out: &mut Vec<Point>, p: Point, left: &mut Allowance) -> Result<(), Exhausted> {
    left.take(1)?;
    out.push(p);
    Ok(())
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transform(pub [f32; 6]);
impl Transform {
    pub const fn identity() -> Self {
        Self([1., 0., 0., 1., 0., 0.])
    }
    pub fn translate(x: f32, y: f32) -> Self {
        Self([1., 0., 0., 1., x, y])
    }
    pub fn scale(x: f32, y: f32) -> Self {
        Self([x, 0., 0., y, 0., 0.])
    }
    pub fn rotate(radians: f32) -> Self {
        let (s, c) = radians.sin_cos();
        Self([c, s, -s, c, 0., 0.])
    }
    pub fn multiply(self, rhs: Self) -> Self {
        let [a, b, c, d, e, f] = rhs.0;
        let [x, y] = self.vector([a, b]);
        let [z, w] = self.vector([c, d]);
        let [u, v] = self.map_point([e, f]);
        Self([x, y, z, w, u, v])
    }
    pub(crate) fn vector(self, [x, y]: Point) -> Point {
        let [a, b, c, d, _, _] = self.0;
        [a * x + c * y, b * x + d * y]
    }
    pub fn map_point(self, p: Point) -> Point {
        add(self.vector(p), [self.0[4], self.0[5]])
    }
    /// Map to device space, clipped to the ±2²⁰ coordinate box.
    pub fn clip_to_device(self, mut points: Vec<Point>) -> Vec<Point> {
        const LIMIT: f64 = DEVICE_LIMIT as f64;
        if points.iter().all(|&p| {
            let [x, y] = self.map_point(p);
            x.abs() <= DEVICE_LIMIT && y.abs() <= DEVICE_LIMIT
        }) {
            for p in &mut points {
                *p = self.map_point(*p);
            }
            return points;
        }
        let [a, b, c, d, e, f] = self.0.map(f64::from);
        let mut polygon: Vec<_> = points
            .into_iter()
            .map(|p| {
                let [x, y] = p.map(f64::from);
                [a * x + c * y + e, b * x + d * y + f]
            })
            .collect();
        if !polygon.iter().flatten().all(|v| v.is_finite()) {
            return vec![];
        }
        // Fill contours are implicitly closed. Connect the crossings along
        // each box edge so clipping preserves the enclosed winding.
        for (axis, bound, side) in [
            (0, -LIMIT, 1.),
            (0, LIMIT, -1.),
            (1, -LIMIT, 1.),
            (1, LIMIT, -1.),
        ] {
            let input = std::mem::take(&mut polygon);
            let Some(&last) = input.last() else { break };
            let other = 1 - axis;
            let distance = |p: [f64; 2]| (p[axis] - bound) * side;
            let mut prev = last;
            for p in input {
                let (u, v) = (distance(prev), distance(p));
                if (u < 0.) != (v < 0.) {
                    let mut cross = [bound; 2];
                    cross[other] = crossing(prev, p, axis, bound);
                    polygon.push(cross);
                }
                if v >= 0. {
                    polygon.push(p);
                }
                prev = p;
            }
        }
        polygon.into_iter().map(|p| p.map(|v| v as f32)).collect()
    }
}
// Error-free product and sum (IEEE `+`, `−`, `×` only), so a line between
// coordinates far outside the box keeps its crossing with the box.
fn two_sum(a: f64, b: f64) -> (f64, f64) {
    let s = a + b;
    let v = s - a;
    (s, (a - (s - v)) + (b - v))
}
fn split(a: f64) -> (f64, f64) {
    let c = 134_217_729. * a;
    let hi = c - (c - a);
    (hi, a - hi)
}
fn two_product(a: f64, b: f64) -> (f64, f64) {
    let p = a * b;
    let ((ah, al), (bh, bl)) = (split(a), split(b));
    (p, ((ah * bh - p) + ah * bl + al * bh) + al * bl)
}
/// The other coordinate where segment `a`–`b` meets `axis = bound`, from the
/// line equation `(x − x₀)·dy = (y − y₀)·dx` summed without cancellation.
fn crossing(a: [f64; 2], b: [f64; 2], axis: usize, bound: f64) -> f64 {
    let other = 1 - axis;
    let (dk, dt) = (b[axis] - a[axis], b[other] - a[other]);
    let mut sum = (0., 0.);
    for (x, y) in [(bound, dt), (-a[axis], dt), (a[other], dk)] {
        let (p, e) = two_product(x, y);
        let (s, f) = two_sum(sum.0, p);
        sum = (s, sum.1 + e + f);
    }
    (sum.0 + sum.1) / dk
}
#[derive(Debug, Clone)]
pub enum PathVerb {
    Move(Point),
    Line(Point),
    Quad(Point, Point),
    Cubic(Point, Point, Point),
    /// Center and the two perpendicular radius vectors of a rounded corner.
    QuarterArc(Point, Point, Point),
    Close,
}
#[derive(Clone, Debug, Default)]
pub struct Path(Vec<PathVerb>);
#[derive(Clone, Debug, Default)]
pub struct Contour {
    pub points: Vec<Point>,
    pub closed: bool,
}
impl Path {
    pub fn verbs(&self) -> &[PathVerb] {
        &self.0
    }
    pub fn new() -> Self {
        Self::default()
    }
    pub fn move_to(&mut self, x: f32, y: f32) -> &mut Self {
        if !x.is_finite() || !y.is_finite() {
            return self;
        }
        self.0.push(PathVerb::Move([x, y]));
        self
    }
    pub fn line_to(&mut self, x: f32, y: f32) -> &mut Self {
        if !x.is_finite() || !y.is_finite() {
            return self;
        }
        self.0.push(PathVerb::Line([x, y]));
        self
    }
    pub fn quad_to(&mut self, x: f32, y: f32, u: f32, v: f32) -> &mut Self {
        if ![x, y, u, v].into_iter().all(f32::is_finite) {
            return self;
        }
        self.0.push(PathVerb::Quad([x, y], [u, v]));
        self
    }
    pub fn cubic_to(&mut self, x: f32, y: f32, u: f32, v: f32, a: f32, b: f32) -> &mut Self {
        if ![x, y, u, v, a, b].into_iter().all(f32::is_finite) {
            return self;
        }
        self.0.push(PathVerb::Cubic([x, y], [u, v], [a, b]));
        self
    }
    pub fn close(&mut self) -> &mut Self {
        self.0.push(PathVerb::Close);
        self
    }
    pub fn rect(x: f32, y: f32, w: f32, h: f32) -> Self {
        let mut p = Self::new();
        p.move_to(x, y)
            .line_to(x + w, y)
            .line_to(x + w, y + h)
            .line_to(x, y + h)
            .close();
        p
    }
    pub fn round_rect(x: f32, y: f32, w: f32, h: f32, radii: [f32; 4]) -> Self {
        let mut p = Self::new();
        if radii.iter().any(|r| !r.is_finite() || *r < 0.) {
            return p;
        }
        let [a, b, c, d] = radii;
        let factor = [
            (w.abs(), a + b),
            (h.abs(), b + c),
            (w.abs(), c + d),
            (h.abs(), d + a),
        ]
        .into_iter()
        .filter(|&(_, sum)| sum > 0.)
        .fold(1f32, |f, (side, sum)| f.min(side / sum));
        let [a, b, c, d] = radii.map(|r| r * factor);
        let (sx, sy) = (w.signum(), h.signum());
        let (r, t) = (x + w, y + h);
        p.move_to(x + a * sx, y);
        for (center, from, to) in [
            ([r - b * sx, y + b * sy], [0., -b * sy], [b * sx, 0.]),
            ([r - c * sx, t - c * sy], [c * sx, 0.], [0., c * sy]),
            ([x + d * sx, t - d * sy], [0., d * sy], [-d * sx, 0.]),
            ([x + a * sx, y + a * sy], [-a * sx, 0.], [0., -a * sy]),
        ] {
            let [u, v] = add(center, from);
            p.line_to(u, v);
            if from != [0., 0.] && to != [0., 0.] {
                p.0.push(PathVerb::QuarterArc(center, from, to))
            }
        }
        p.close();
        p
    }
    pub(crate) fn linear(&self) -> bool {
        self.0.iter().all(|v| {
            !matches!(
                v,
                PathVerb::Quad(..) | PathVerb::Cubic(..) | PathVerb::QuarterArc(..)
            )
        })
    }
    pub fn flatten(&self, t: Transform) -> Vec<Contour> {
        self.flatten_within(t, &mut Allowance::unlimited())
            .expect("an unlimited allowance")
    }
    /// Flatten to device space, taking each generated point from `left`.
    pub fn flatten_within(
        &self,
        t: Transform,
        left: &mut Allowance,
    ) -> Result<Vec<Contour>, Exhausted> {
        let mut cs = Vec::new();
        self.flatten_into(t, left, &mut cs)?;
        Ok(cs)
    }
    /// Reuse the caller's contour buffer across shapes.
    pub(crate) fn flatten_into(
        &self,
        t: Transform,
        left: &mut Allowance,
        out: &mut Vec<Contour>,
    ) -> Result<(), Exhausted> {
        out.clear();
        self.user_contours_into(t, left, out)?;
        for c in out {
            let n = c.points.len();
            c.points = t.clip_to_device(std::mem::take(&mut c.points));
            // Box clipping adds at most two points per crossed edge.
            left.take(c.points.len().saturating_sub(n))?;
        }
        Ok(())
    }
    pub(crate) fn user_contours(&self, t: Transform) -> Vec<Contour> {
        self.user_contours_within(t, &mut Allowance::unlimited())
            .expect("an unlimited allowance")
    }
    /// Flatten in user space at the device tolerance of `t`.
    pub fn user_contours_within(
        &self,
        t: Transform,
        left: &mut Allowance,
    ) -> Result<Vec<Contour>, Exhausted> {
        let mut out = Vec::new();
        self.user_contours_into(t, left, &mut out)?;
        Ok(out)
    }
    fn user_contours_into(
        &self,
        t: Transform,
        left: &mut Allowance,
        out: &mut Vec<Contour>,
    ) -> Result<(), Exhausted> {
        if t.0.iter().any(|v| !v.is_finite()) {
            return Ok(());
        }
        let mut c = Contour::default();
        let mut current = None;
        for v in &self.0 {
            match *v {
                PathVerb::Move(p) => {
                    if !c.points.is_empty() {
                        out.push(std::mem::take(&mut c))
                    }
                    current = Some(p);
                    push(&mut c.points, p, left)?
                }
                PathVerb::Close => {
                    if let Some(&start) = c.points.first() {
                        current = Some(start);
                        c.closed = true;
                        out.push(std::mem::take(&mut c));
                    }
                }
                _ => {
                    let first = match *v {
                        PathVerb::Line(p) | PathVerb::Quad(p, _) | PathVerb::Cubic(p, _, _) => p,
                        PathVerb::QuarterArc(o, a, _) => add(o, a),
                        _ => unreachable!(),
                    };
                    let from = current.unwrap_or(first);
                    if c.points.is_empty() {
                        push(&mut c.points, from, left)?
                    }
                    let end = match *v {
                        PathVerb::Line(p) => {
                            push(&mut c.points, p, left)?;
                            p
                        }
                        PathVerb::Quad(b, p) => {
                            curve(
                                &mut c.points,
                                t,
                                [
                                    from,
                                    add(from, times(sub(b, from), 2. / 3.)),
                                    add(p, times(sub(b, p), 2. / 3.)),
                                    p,
                                ],
                                0,
                                left,
                            )?;
                            p
                        }
                        PathVerb::Cubic(b, d, p) => {
                            curve(&mut c.points, t, [from, b, d, p], 0, left)?;
                            p
                        }
                        PathVerb::QuarterArc(o, a, b) => {
                            arc(&mut c.points, o, a, b, t, 0, left)?;
                            add(o, b)
                        }
                        _ => unreachable!(),
                    };
                    current = Some(end)
                }
            }
        }
        if !c.points.is_empty() {
            out.push(c)
        }
        Ok(())
    }
}
// Bound the deviation from the chord parameterized as a cubic. Also catches collinear reversals.
fn curve(
    out: &mut Vec<Point>,
    t: Transform,
    [a, b, c, d]: [Point; 4],
    depth: u8,
    left: &mut Allowance,
) -> Result<(), Exhausted> {
    let chord = sub(d, a);
    let flat = [
        sub(sub(b, a), times(chord, 1. / 3.)),
        sub(sub(c, a), times(chord, 2. / 3.)),
    ]
    .into_iter()
    .all(|v| {
        let v = t.vector(v);
        dot(v, v) <= TOL * TOL
    });
    if flat || depth >= 18 {
        return push(out, d, left);
    }
    let (ab, bc, cd) = (mid(a, b), mid(b, c), mid(c, d));
    let (abc, bcd) = (mid(ab, bc), mid(bc, cd));
    let m = mid(abc, bcd);
    curve(out, t, [a, ab, abc, m], depth + 1, left)?;
    curve(out, t, [m, bcd, cd, d], depth + 1, left)
}

// Append the minor arc from a to b. At exactly half a turn use the positive side.
pub(crate) fn arc(
    out: &mut Vec<Point>,
    o: Point,
    a: Point,
    b: Point,
    t: Transform,
    depth: u8,
    left: &mut Allowance,
) -> Result<(), Exhausted> {
    let chord_mid = times(add(a, b), 0.5);
    let scale = chord_mid[0].abs().max(chord_mid[1].abs());
    let bisector = if scale == 0. {
        [-a[1], a[0]]
    } else {
        let dir = chord_mid.map(|v| v / scale);
        times(dir, (dot(a, a) / dot(dir, dir)).sqrt())
    };
    // The spectral norm is bounded by the Frobenius norm, for every arc direction.
    let [xx, xy, yx, yy, _, _] = t.0;
    let error = sub(bisector, chord_mid);
    if dot(error, error) * (xx * xx + xy * xy + yx * yx + yy * yy) > TOL * TOL && depth < 16 {
        arc(out, o, a, bisector, t, depth + 1, left)?;
        arc(out, o, bisector, b, t, depth + 1, left)
    } else {
        push(out, add(o, b), left)
    }
}

#[cfg(test)]
#[path = "path_tests.rs"]
mod tests;
