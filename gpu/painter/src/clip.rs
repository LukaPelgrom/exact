use crate::*;
use exact_gpu_device::Rect;
use std::rc::Rc;
#[derive(Clone, Debug)]
pub enum ClipState {
    Unclipped,
    ScissorRect(Rect),
    Mask(Rc<SparseStripMask>),
}
pub struct ClipStack {
    pub current: ClipState,
    stack: Vec<ClipState>,
    width: u32,
    height: u32,
}
fn rect(x: u32, y: u32, r: u32, b: u32) -> Rect {
    Rect {
        x,
        y,
        width: r.saturating_sub(x),
        height: b.saturating_sub(y),
    }
}
pub(crate) fn intersect(a: &Rect, b: &Rect) -> Rect {
    rect(
        a.x.max(b.x),
        a.y.max(b.y),
        (a.x + a.width).min(b.x + b.width),
        (a.y + a.height).min(b.y + b.height),
    )
}
pub(crate) fn axis_bounds([a, b, c, d]: [Point; 4]) -> Option<[f32; 4]> {
    if !(a[0] == b[0] && b[1] == c[1] && c[0] == d[0] && d[1] == a[1]
        || a[1] == b[1] && b[0] == c[0] && c[1] == d[1] && d[0] == a[0])
    {
        return None;
    }
    Some([
        a[0].min(c[0]),
        a[1].min(c[1]),
        a[0].max(c[0]),
        a[1].max(c[1]),
    ])
}

pub(crate) fn clipped_integer_rect(bounds: [f32; 4], scissor: &Rect) -> Option<Rect> {
    if bounds.iter().any(|v| v.fract() != 0.) {
        return None;
    }
    let [x, y, r, b] = bounds.map(|v| v as u32);
    Some(intersect(&rect(x, y, r, b), scissor))
}

fn integer_rect(path: &Path, t: Transform, w: u32, h: u32) -> Option<Rect> {
    if !path.linear() {
        return None;
    }
    let mut cs = path.flatten(t);
    let [c] = cs.as_mut_slice() else { return None };
    let ps = &mut c.points;
    ps.dedup();
    if ps.first() == ps.last() {
        ps.pop();
    }
    let bounds = axis_bounds(ps.as_slice().try_into().ok()?)?;
    clipped_integer_rect(bounds, &rect(0, 0, w, h))
}
impl ClipStack {
    pub fn new(width: u32, height: u32) -> Self {
        Self {
            current: ClipState::Unclipped,
            stack: vec![],
            width,
            height,
        }
    }
    pub fn save(&mut self) {
        self.stack.push(self.current.clone())
    }
    pub fn restore(&mut self) {
        if let Some(c) = self.stack.pop() {
            self.current = c
        }
    }
    pub fn clip(&mut self, path: &Path, rule: FillRule, t: Transform) {
        let new = if let Some(r) = integer_rect(path, t, self.width, self.height) {
            match &self.current {
                ClipState::Unclipped => ClipState::ScissorRect(r),
                ClipState::ScissorRect(old) => ClipState::ScissorRect(intersect(old, &r)),
                ClipState::Mask(m) => ClipState::Mask(Rc::new(crop(m, &r))),
            }
        } else {
            ClipState::Mask(Rc::new(self.apply(rasterize(
                path,
                rule,
                t,
                self.width,
                self.height,
            ))))
        };
        self.current = new
    }
    pub(crate) fn extent(&self) -> SparseStripMask {
        match &self.current {
            ClipState::Mask(m) => (**m).clone(),
            other => {
                let canvas = rect(0, 0, self.width, self.height);
                let r = if let ClipState::ScissorRect(r) = other {
                    r
                } else {
                    &canvas
                };
                let mut m = SparseStripMask::default();
                for y in r.y..r.y + r.height {
                    m.run(r.x, y, r.width, 255)
                }
                m
            }
        }
    }
    pub fn apply(&self, shape: SparseStripMask) -> SparseStripMask {
        match &self.current {
            ClipState::Unclipped => shape,
            ClipState::ScissorRect(r) => crop(&shape, r),
            ClipState::Mask(clip) => {
                let mut out = SparseStripMask::default();
                let mut skips = 0;
                for s in &shape.spans {
                    while skips < clip.spans.len()
                        && (clip.spans[skips].y, clip.spans[skips].end()) <= (s.y, s.x)
                    {
                        skips += 1
                    }
                    for c in &clip.spans[skips..] {
                        if c.y != s.y || c.x >= s.end() {
                            break;
                        }
                        let (a, b) = (s.x.max(c.x), s.end().min(c.end()));
                        if s.bytes.is_empty() && c.bytes.is_empty() {
                            out.run(a, s.y, b - a, 255)
                        } else {
                            for x in a..b {
                                out.run(
                                    x,
                                    s.y,
                                    1,
                                    ((u32::from(s.at(x)) * u32::from(c.at(x)) + 127) / 255) as u8,
                                )
                            }
                        }
                    }
                }
                out
            }
        }
    }
}
fn crop(m: &SparseStripMask, r: &Rect) -> SparseStripMask {
    let mut out = SparseStripMask::default();
    for s in &m.spans {
        if s.y < r.y || s.y >= r.y + r.height {
            continue;
        }
        let (a, b) = (s.x.max(r.x), s.end().min(r.x + r.width));
        if a >= b {
            continue;
        }
        if s.bytes.is_empty() {
            out.run(a, s.y, b - a, 255)
        } else {
            for x in a..b {
                out.run(x, s.y, 1, s.at(x))
            }
        }
    }
    out
}
/// The extent's coverage where the shape covers no pixel.
pub(crate) fn outside(extent: &SparseStripMask, shape: &SparseStripMask) -> SparseStripMask {
    let mut out = SparseStripMask::default();
    let mut gap = |e: &RowSpan, a: u32, b: u32| {
        if e.bytes.is_empty() {
            out.run(a, e.y, b.saturating_sub(a), 255)
        } else {
            for x in a..b.max(a) {
                out.run(x, e.y, 1, e.at(x))
            }
        }
    };
    let mut skips = 0;
    for e in &extent.spans {
        let spans = &shape.spans;
        while skips < spans.len() && (spans[skips].y, spans[skips].end()) <= (e.y, e.x) {
            skips += 1
        }
        let mut x = e.x;
        for s in spans[skips..]
            .iter()
            .take_while(|s| s.y == e.y && s.x < e.end())
        {
            gap(e, x, s.x);
            x = x.max(s.end());
        }
        gap(e, x, e.end());
    }
    out
}
