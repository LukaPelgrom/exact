//! Draw one control on whole device pixels: its box, its picture and its text.
use super::*;
use cairo::{Context as Canvas, FillRule, ImageSurface};
use pangocairo::functions::show_layout_line;

const SCALE: f64 = pango::SCALE as f64;

pub(super) fn color(ctx: &Canvas, rgba: u32) {
    let [r, g, b, a] = rgba.to_be_bytes().map(|s| f64::from(s) / 255.);
    ctx.set_source_rgba(r, g, b, a);
}

/// Each corner's horizontal and vertical radius: top left, top right, bottom
/// right, bottom left.
type Corners = [(f64, f64); 4];

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Shape {
    pub rect: Rect,
    corners: Corners,
}

impl Shape {
    pub fn square(rect: Rect) -> Self {
        Self::round(rect, 0.)
    }

    pub fn round(rect: Rect, radius: f64) -> Self {
        Self::fitted(rect, [(radius, radius); 4])
    }

    pub fn of(rect: Rect, p: &exact_scene::Paint, scale: f64) -> Self {
        let corners = [
            (p.top_left_x, p.top_left_y),
            (p.top_right_x, p.top_right_y),
            (p.bottom_right_x, p.bottom_right_y),
            (p.bottom_left_x, p.bottom_left_y),
        ];
        let device = |n: f32| f64::from(n).max(0.) * scale;
        Self::fitted(rect, corners.map(|(x, y)| (device(x), device(y))))
    }

    // Overlapping corners shrink together (CSS Backgrounds 3, section 5.5).
    fn fitted(rect: Rect, corners: Corners) -> Self {
        let [tl, tr, br, bl] = corners;
        let (w, h) = (f64::from(rect.w), f64::from(rect.h));
        let ratio = [
            (w, tl.0 + tr.0),
            (h, tr.1 + br.1),
            (w, bl.0 + br.0),
            (h, tl.1 + bl.1),
        ]
        .into_iter()
        .filter(|(side, sum)| sum > side)
        .fold(1_f64, |least, (side, sum)| least.min(side / sum));
        Self {
            rect,
            corners: corners.map(|(x, y)| (x * ratio, y * ratio)),
        }
    }

    pub fn is_square(&self) -> bool {
        self.corners.iter().all(|&(x, y)| x <= 0. || y <= 0.)
    }

    pub fn inset(&self, widths: [i32; 4]) -> Self {
        let [top, right, bottom, left] = widths.map(f64::from);
        let less = |(x, y): (f64, f64), across: f64, down: f64| {
            if x > across && y > down {
                (x - across, y - down)
            } else {
                (0., 0.)
            }
        };
        let [tl, tr, br, bl] = self.corners;
        Self {
            rect: self.rect.inset(widths),
            corners: [
                less(tl, left, top),
                less(tr, right, top),
                less(br, right, bottom),
                less(bl, left, bottom),
            ],
        }
    }

    /// No corner cuts into `seen`.
    pub fn clears(&self, seen: Rect) -> bool {
        let r = self.rect;
        let corner = |x: i32, y: i32, (w, h): (f64, f64)| {
            let (w, h) = (w.ceil() as i32, h.ceil() as i32);
            let x = if x == 0 { r.x } else { r.x + r.w - w };
            let y = if y == 0 { r.y } else { r.y + r.h - h };
            Rect::new(x, y, w, h).intersect(seen).is_empty()
        };
        let [tl, tr, br, bl] = self.corners;
        r.intersect(seen) == seen
            && corner(0, 0, tl)
            && corner(1, 0, tr)
            && corner(1, 1, br)
            && corner(0, 1, bl)
    }

    pub fn path(&self, ctx: &Canvas) {
        let r = self.rect;
        let (x, y) = (f64::from(r.x), f64::from(r.y));
        let (w, h) = (f64::from(r.w), f64::from(r.h));
        if self.is_square() {
            ctx.rectangle(x, y, w, h);
            return;
        }
        // The cubic that stays closest to a quarter of an ellipse.
        const K: f64 = 1. - 0.552_284_75;
        let [tl, tr, br, bl] = self.corners;
        let (right, bottom) = (x + w, y + h);
        ctx.new_sub_path();
        ctx.move_to(x + tl.0, y);
        ctx.line_to(right - tr.0, y);
        ctx.curve_to(right - tr.0 * K, y, right, y + tr.1 * K, right, y + tr.1);
        ctx.line_to(right, bottom - br.1);
        ctx.curve_to(
            right,
            bottom - br.1 * K,
            right - br.0 * K,
            bottom,
            right - br.0,
            bottom,
        );
        ctx.line_to(x + bl.0, bottom);
        ctx.curve_to(x + bl.0 * K, bottom, x, bottom - bl.1 * K, x, bottom - bl.1);
        ctx.line_to(x, y + tl.1);
        ctx.curve_to(x, y + tl.1 * K, x + tl.0 * K, y, x + tl.0, y);
        ctx.close_path();
    }

    pub fn fill(&self, ctx: &Canvas, rgba: u32) {
        if rgba & 255 != 0 && !self.rect.is_empty() {
            color(ctx, rgba);
            self.path(ctx);
            let _ = ctx.fill();
        }
    }
}

/// A box's fill and border on the device grid.
#[derive(Clone, Copy)]
pub(super) struct Face {
    pub shape: Shape,
    pub widths: [i32; 4],
    fill: u32,
    edges: [u32; 4],
}

impl Face {
    // The worker resolved both appearances into the light slots.
    pub fn new(rect: Rect, paint: Option<&exact_scene::Paint>, scale: f64) -> Self {
        let p = paint.copied().unwrap_or_default();
        let edges = [p.top_light, p.right_light, p.bottom_light, p.left_light];
        // A visible border is never thinner than one device pixel.
        let widths = [p.top, p.right, p.bottom, p.left].map(|w| {
            if w > 0. {
                ((f64::from(w) * scale + 1e-3) as i32).max(1)
            } else {
                0
            }
        });
        Self {
            shape: Shape::of(rect, &p, scale),
            widths,
            fill: p.background_light,
            edges,
        }
    }

    /// The face of a control the author left to the platform.
    pub fn platform(rect: Rect, c: &Control, scale: f64) -> Self {
        use exact_scene::ColourRole::{ButtonFace, CanvasText, Field};
        let role = if c.kind == Kind::Field {
            Field
        } else {
            ButtonFace
        };
        let edge = c.palette.role(CanvasText).unwrap_or(255);
        let width = (scale as i32).max(1);
        Self {
            shape: Shape::round(rect, 6. * scale),
            widths: [width; 4],
            fill: c.palette.role(role).unwrap_or(0xf2f2f2ff),
            edges: [crate::frame::faded(edge, 64); 4],
        }
    }

    pub fn is_empty(&self) -> bool {
        self.fill & 255 == 0 && (0..4).all(|i| self.widths[i] == 0 || self.edges[i] & 255 == 0)
    }

    pub fn draw(&self, ctx: &Canvas) {
        let ring = self.widths != [0; 4];
        let even = self.edges.iter().all(|&e| e == self.edges[0]);
        if ring && even && self.edges[0] & self.fill & 255 == 255 && !self.widths.contains(&0) {
            // Two opaque layers leave no seam between the border and the fill.
            self.shape.fill(ctx, self.edges[0]);
            self.shape.inset(self.widths).fill(ctx, self.fill);
            return;
        }
        self.shape.fill(ctx, self.fill);
        if !ring {
            return;
        }
        let inner = self.shape.inset(self.widths);
        ctx.set_fill_rule(FillRule::EvenOdd);
        if even {
            if self.edges[0] & 255 != 0 {
                color(ctx, self.edges[0]);
                self.shape.path(ctx);
                inner.path(ctx);
                let _ = ctx.fill();
            }
        } else {
            self.sides(ctx, &inner);
        }
        ctx.set_fill_rule(FillRule::Winding);
    }

    // Each side meets its neighbors along the line between the outer and
    // inner corners.
    fn sides(&self, ctx: &Canvas, inner: &Shape) {
        let (o, i) = (self.shape.rect, inner.rect);
        let corners = |r: Rect| {
            let (x, y) = (f64::from(r.x), f64::from(r.y));
            let (w, h) = (f64::from(r.w), f64::from(r.h));
            [(x, y), (x + w, y), (x + w, y + h), (x, y + h)]
        };
        let (outer, within) = (corners(o), corners(i));
        for side in 0..4 {
            if self.widths[side] == 0 || self.edges[side] & 255 == 0 || ctx.save().is_err() {
                continue;
            }
            let next = (side + 1) % 4;
            if self.shape.is_square() && self.widths[(side + 3) % 4] + self.widths[next] == 0 {
                // One straight edge stays on the pixel grid.
                color(ctx, self.edges[side]);
                let r = match side {
                    0 => Rect::new(o.x, o.y, o.w, self.widths[0]),
                    1 => Rect::new(o.x + o.w - self.widths[1], o.y, self.widths[1], o.h),
                    2 => Rect::new(o.x, o.y + o.h - self.widths[2], o.w, self.widths[2]),
                    _ => Rect::new(o.x, o.y, self.widths[3], o.h),
                };
                Shape::square(r).path(ctx);
                let _ = ctx.fill();
            } else {
                for (n, (x, y)) in [outer[side], outer[next], within[next], within[side]]
                    .into_iter()
                    .enumerate()
                {
                    if n == 0 {
                        ctx.move_to(x, y);
                    } else {
                        ctx.line_to(x, y);
                    }
                }
                ctx.close_path();
                ctx.clip();
                color(ctx, self.edges[side]);
                self.shape.path(ctx);
                inner.path(ctx);
                let _ = ctx.fill();
            }
            let _ = ctx.restore();
        }
    }
}

/// Text broken into lines at the width the worker measured it with.
pub(super) struct Caption {
    pub layout: pango::Layout,
    lines: Vec<(pango::LayoutLine, f64, f64)>,
    /// Where the lines begin within the control, in layout pixels.
    pub origin: (i32, i32),
    /// Everything the glyphs can touch, from the control's corner.
    pub ink: Rect,
}

fn px(units: i32) -> f64 {
    f64::from(units) / SCALE
}

impl Caption {
    pub fn new(context: &pango::Context, c: &Control, row: f32) -> Self {
        let layout = pango::Layout::new(context);
        layout.set_attributes(Some(&text::attrs(c)));
        layout.set_text(&c.title);
        let edges = c.inner.as_ref().map_or([0.; 4], |i| i.text);
        let span = (c.span - edges[1] - edges[3]).max(1.);
        let (align, face) = text::fit(&layout, c, span);
        let span = f64::from(span);
        let height = layout.pixel_size().1;
        // A single line without its own height sits in the middle of the
        // row the worker gave it.
        let slack = if face.line_height.is_none() && layout.line_count() <= 1 {
            let least = (1.5 * face.size).ceil().min(row) as i32;
            let room = c.rect.h - (edges[0] + edges[2]).round() as i32;
            (least.min(room) - height).max(0) / 2
        } else {
            0
        };
        let origin = (edges[3].round() as i32, edges[0].round() as i32 + slack);
        let mut lines = Vec::with_capacity(layout.line_count() as usize);
        let mut bounds: Option<Rect> = None;
        let mut iter = layout.iter();
        loop {
            if let Some(line) = iter.line_readonly() {
                let (ink, logical) = line.extents();
                let free = span - px(logical.width());
                let x = (free * f64::from(align)).round() - px(logical.x());
                let y = px(iter.baseline());
                let (left, top) = (x + px(ink.x()), y + px(ink.y()));
                let (right, bottom) = (left + px(ink.width()), top + px(ink.height()));
                let (l, t) = (left.floor() as i32, top.floor() as i32);
                let ink = Rect::new(l, t, right.ceil() as i32 - l, bottom.ceil() as i32 - t);
                bounds = Some(bounds.map_or(ink, |b| damage::span(b, ink)));
                lines.push((line, x, y));
            }
            if !iter.next_line() {
                break;
            }
        }
        let mut ink = bounds.unwrap_or_default();
        ink.x += origin.0;
        ink.y += origin.1;
        Self {
            layout,
            lines,
            origin,
            ink,
        }
    }

    /// `ctx` draws in layout pixels with the control's corner at `(x, y)`.
    pub fn draw(&self, ctx: &Canvas, x: i32, y: i32, ink: u32) {
        color(ctx, ink);
        let (x, y) = (f64::from(x + self.origin.0), f64::from(y + self.origin.1));
        for (line, dx, baseline) in &self.lines {
            ctx.move_to(x + dx, y + baseline);
            show_layout_line(ctx, line);
        }
    }

    /// The byte nearest to a point, measured from the control's corner.
    pub fn hit(&self, x: f64, y: f64) -> usize {
        let y = y - f64::from(self.origin.1);
        let mut row = 0;
        for index in 0..self.lines.len() {
            let (line, _, baseline) = &self.lines[index];
            row = index;
            let (_, logical) = line.extents();
            if y < baseline + px(logical.y() + logical.height()) {
                break;
            }
        }
        let Some((line, dx, _)) = self.lines.get(row) else {
            return 0;
        };
        let x = x - f64::from(self.origin.0) - dx;
        let at = line.x_to_index((x * SCALE) as i32);
        paint::cursor_byte(&self.layout.text(), at.index(), at.trailing())
            .unwrap_or_else(|| self.layout.text().len())
    }

    /// Fill behind the bytes from `a` to `b`.
    pub fn highlight(&self, ctx: &Canvas, x: i32, y: i32, (a, b): (usize, usize), rgba: u32) {
        let (x, y) = (f64::from(x + self.origin.0), f64::from(y + self.origin.1));
        color(ctx, rgba);
        for (line, dx, baseline) in &self.lines {
            let start = line.start_index() as usize;
            let end = start + line.length() as usize;
            if b <= start && start != end || a > end {
                continue;
            }
            let (_, logical) = line.extents();
            let range = |i: usize| i.clamp(start, end) as i32;
            for part in line.x_ranges(range(a), range(b)).chunks_exact(2) {
                ctx.rectangle(
                    x + dx + px(part[0]),
                    y + baseline + px(logical.y()),
                    px(part[1] - part[0]),
                    px(logical.height()),
                );
            }
        }
        let _ = ctx.fill();
    }
}

/// What one control costs to shape or scale, kept while it looks the same.
#[derive(Default)]
pub(super) struct Art {
    /// The frame this look first showed in. A control that keeps it paints equal pixels.
    pub version: u64,
    pub caption: Option<Caption>,
    pub picture: Option<ImageSurface>,
}

/// Shaped text and scaled pictures for the mounted controls.
#[derive(Default)]
pub(super) struct Studio {
    /// Shaping can precede the page it is for.
    probe: Option<(pango::Context, Canvas)>,
    pub sources: raster::Sources,
    pub kept: HashMap<Target, Art>,
}

impl Studio {
    /// Text is shaped for one device scale and font.
    pub fn context(
        &mut self,
        sx: f64,
        sy: f64,
        face: &pango::FontDescription,
    ) -> Result<pango::Context, String> {
        if self.probe.is_none() {
            let failed = |e: cairo::Error| e.to_string();
            let page = ImageSurface::create(cairo::Format::Rgb24, 1, 1).map_err(failed)?;
            let canvas = Canvas::new(&page).map_err(failed)?;
            let context = pangocairo::functions::create_context(&canvas);
            context.set_font_description(Some(face));
            context.set_round_glyph_positions(true);
            self.probe = Some((context, canvas));
        }
        let (context, canvas) = self.probe.as_ref().unwrap();
        canvas.identity_matrix();
        canvas.scale(sx, sy);
        let before = context.serial();
        pangocairo::functions::update_context(canvas, context);
        if context.serial() != before {
            for art in self.kept.values_mut() {
                art.caption = None;
            }
        }
        Ok(context.clone())
    }
}
