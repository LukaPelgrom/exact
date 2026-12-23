use super::*;
use cairo::{Context as Canvas, Format::Rgb24, ImageSurface};
use exact_core_plan::lists::program::Snapshot;
use pango::{shape_with_flags, ShapeFlags};
use pangocairo::functions::{create_layout, show_layout};

fn color(ctx: &Canvas, rgba: u32) {
    let [r, g, b, a] = rgba.to_be_bytes().map(|s| f64::from(s) / 255.);
    ctx.set_source_rgba(r, g, b, a);
}
fn path(ctx: &Canvas, r: Rect) {
    ctx.rectangle(r.x as f64, r.y as f64, r.w as f64, r.h as f64);
}
fn fill(ctx: &Canvas, r: Rect, rgba: u32) -> Result<(), String> {
    color(ctx, rgba);
    path(ctx, r);
    ctx.fill().map_err(|e| e.to_string())
}
fn ring(ctx: &Canvas, r: Rect) -> Result<(), String> {
    color(ctx, 0x3182eaff);
    ctx.set_line_width(2.);
    path(ctx, Rect::new(r.x + 1, r.y + 1, r.w - 2, r.h - 2));
    ctx.stroke().map_err(|e| e.to_string())
}
// Balance the opposite inset when there is room to keep the title centered.
#[cfg(feature = "wayland-routes")]
fn header_title(bar: Rect, back: i32) -> Rect {
    let width = if bar.w >= 3 * back {
        bar.w - 2 * back
    } else {
        bar.w - back
    };
    Rect::new(back, 0, width, bar.h)
}

fn layout(ctx: &Canvas) -> pango::Layout {
    let layout = create_layout(ctx);
    layout.set_font_description(Some(&pango::FontDescription::from_string("Sans 10")));
    layout.set_ellipsize(pango::EllipsizeMode::End);
    layout
}
fn control_layout(ctx: &Canvas, template: &mut Option<pango::Layout>) -> pango::Layout {
    template.get_or_insert_with(|| layout(ctx)).copy()
}
fn caption(ctx: &Canvas, layout: &pango::Layout, r: Rect) {
    let (_, logical) = layout.pixel_extents();
    let x = r.x + (r.w - logical.width()).div_euclid(2) - logical.x();
    let y = r.y + (r.h - logical.height()).div_euclid(2) - logical.y();
    color(ctx, 0x202020ff);
    ctx.move_to(x as f64, y as f64);
    show_layout(ctx, layout);
}

pub(super) struct Field {
    pub(super) layout: pango::Layout,
    x: i32,
    y: i32,
}

// Pango identifies a cluster by its byte index and a trailing character count.
pub(super) fn cursor_byte(value: &str, index: i32, trailing: i32) -> Option<usize> {
    let mut tail = value.get(usize::try_from(index).ok()?..)?.chars();
    for _ in 0..usize::try_from(trailing).ok()? {
        tail.next()?;
    }
    Some(value.len() - tail.as_str().len())
}

// A provisional span replaces the original selection only on screen.
// Hits inside it collapse to the start. Its trailing edge maps to the end.
fn committed_hit(
    value: &str,
    displayed: &str,
    mark: Option<(&str, usize, usize)>,
    i: usize,
) -> Option<usize> {
    if !displayed.is_char_boundary(i) {
        return None;
    }
    let Some((text, left, right)) = mark else {
        return (displayed == value).then_some(i);
    };
    if displayed.strip_prefix(&value[..left])?.strip_prefix(text)? != &value[right..] {
        return None;
    }
    let end = left + text.len();
    Some(if i < end {
        i.min(left)
    } else {
        right + (i - end)
    })
}

// Pango visits runs in visual order. Keep each run's direction and
// restore logical byte order before assigning accessible identities.
impl Field {
    pub(super) fn locate(&self, value: &str) -> Option<Vec<(usize, accesskit::Node)>> {
        use accesskit::TextDirection::{LeftToRight, RightToLeft};
        use accesskit::{Node, Rect, Role};
        let layout = &self.layout;
        if value.is_empty() || layout.line_count() != 1 || layout.text().as_str() != value {
            return None;
        }
        let mut iter = layout.iter();
        let (_, r) = layout.extents();
        let px = |i: i32| f64::from(i) / f64::from(pango::SCALE);
        let top = f64::from(self.y) + px(r.y());
        let bottom = top + px(r.height());
        let screen = |i| f64::from(self.x) + px(i);
        let mut runs = Vec::new();
        let mut boxes = Vec::new();
        for span in layout.line_readonly(0)?.runs() {
            let item = span.item();
            let rtl = item.analysis().level() % 2 == 1;
            let start = item.offset() as usize;
            let span = value.get(start..start + item.length() as usize)?;
            let mut bytes = span.char_indices();
            boxes.clear();
            for _ in 0..item.num_chars() {
                let at = if rtl { bytes.next_back() } else { bytes.next() }?.0 + start;
                (iter.index() as usize == at).then_some(())?;
                let b = iter.char_extents();
                boxes.push((at, b.x(), b.width()));
                iter.next_char();
            }
            if rtl {
                boxes.reverse();
            }
            for chars in boxes.chunks(access::RUN) {
                let last = chars.len() - 1;
                let (a, b) = if rtl { (last, 0) } else { (0, last) };
                let left = chars[a].1;
                let right = chars[b].1 + chars[b].2;
                let mut positions = Vec::with_capacity(chars.len());
                let mut widths = Vec::with_capacity(chars.len());
                for &(_, start, width) in chars {
                    let end = start + width;
                    let offset = if rtl { right - end } else { start - left };
                    positions.push(px(offset) as f32);
                    widths.push(px(width) as f32);
                }
                let mut run = Node::new(Role::TextRun);
                run.set_bounds(Rect::new(screen(left), top, screen(right), bottom));
                run.set_text_direction(if rtl { RightToLeft } else { LeftToRight });
                run.set_character_positions(positions);
                run.set_character_widths(widths);
                runs.push((chars[0].0, run));
            }
        }
        runs.sort_unstable_by_key(|r| r.0);
        (runs.first()?.0 == 0).then_some(runs)
    }

    fn hit(&self, editor: &Editor, x: f32) -> Option<usize> {
        let line = self.layout.line_readonly(0)?;
        let pos = line.x_to_index(((x - self.x as f32) * pango::SCALE as f32).round() as i32);
        let displayed = self.layout.text();
        let i = cursor_byte(&displayed, pos.index(), pos.trailing())?;
        let span = editor.mark.as_ref().map(|m| {
            (
                m.text.as_str(),
                editor.cursor.min(editor.anchor),
                editor.cursor.max(editor.anchor),
            )
        });
        committed_hit(&editor.value, &displayed, span, i)
    }
}

impl Model {
    pub fn point_field(&mut self, x: f32, extend: bool) {
        let Some(e) = self.editor.as_mut() else {
            return;
        };
        if self.held != Some(Hit::Control(e.target)) {
            return;
        }
        let hit = self
            .fields
            .borrow()
            .get(&e.target)
            .and_then(|field| field.hit(e, x));
        self.dirty |= e.cancel_mark();
        if let Some(i) = hit {
            self.dirty |= e.select(if extend { e.anchor } else { i }, i);
        }
    }

    fn draw_field(
        &self,
        ctx: &Canvas,
        c: &Control,
        r: Rect,
        layout: pango::Layout,
    ) -> Result<(), String> {
        let editor = self.editor.as_ref().filter(|e| e.target == c.target);
        layout.set_single_paragraph_mode(true);
        let (cursor, anchor, visible) = match editor {
            Some(e) => e.layout_text(&layout),
            None => {
                layout.set_text(self.field_value(c));
                (0, 0, false)
            }
        };
        let (_, logical) = layout.pixel_extents();
        let mut x = r.x + 8;
        let y = r.y + (r.h - logical.height()).div_euclid(2) - logical.y();
        if let Some(e) = editor {
            let at = layout.cursor_pos(cursor as i32).0.x() / pango::SCALE;
            let width = (r.w - 18).max(0);
            let end = (logical.width() - width).max(0);
            let scroll = e
                .scroll
                .get()
                .min(end)
                .clamp((at - width).max(0), at.max(0));
            e.scroll.set(scroll);
            x -= scroll;
            if anchor != cursor {
                if let Some(line) = layout.line_readonly(0) {
                    let a = anchor.min(cursor) as i32;
                    let b = anchor.max(cursor) as i32;
                    for range in line.x_ranges(a, b).chunks_exact(2) {
                        let left = range[0] / pango::SCALE;
                        let right = range[1] / pango::SCALE;
                        fill(
                            ctx,
                            Rect::new(x + left, y, right - left, logical.height()),
                            0xb5d8ffff,
                        )?;
                    }
                }
            }
            let caret = Rect::new(x + at, y, 1, logical.height());
            e.caret.set(caret);
            if visible {
                fill(ctx, caret, 0x202020ff)?;
            }
        }
        color(ctx, 0x202020ff);
        ctx.move_to(x as f64, y as f64);
        show_layout(ctx, &layout);
        self.fields
            .borrow_mut()
            .insert(c.target, Field { layout, x, y });
        Ok(())
    }
}

// Compiled row backgrounds and selection colors are opaque. At fractional
// scales a shared edge can still blend with the previous buffer contents.
fn covers(view: Rect, scale: u32, clip: Rect, top: i32, height: i32, count: usize) -> bool {
    scale % ONE == 0
        && clip == view
        && top >= 0
        && height > 0
        && (top as usize + view.h as usize) <= count.saturating_mul(height as usize)
}

// Keep Pango's font, shaping and baseline. One item must cover every byte
// the compiler allows in this class, with no font or direction change.
#[derive(Clone)]
struct Latin {
    item: pango::Item,
    glyphs: pango::GlyphString,
    ink: u32,
    height: i32,
    baseline: f64,
}
impl Latin {
    fn new(layout: &pango::Layout, run: text::Run) -> Option<Self> {
        let ink = run.plain_ink()?;
        let context = layout.context();
        if !context.is_round_glyph_positions() {
            return None;
        }
        layout.set_text("ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz 0123456789");
        let runs = layout.line_readonly(0)?.runs();
        let [part] = runs.as_slice() else {
            return None;
        };
        let item = part.item();
        if item.analysis().level() != 0 || layout.unknown_glyphs_count() != 0 {
            return None;
        }
        Some(Self {
            item,
            glyphs: pango::GlyphString::new(),
            ink,
            height: layout.pixel_size().1,
            baseline: f64::from(layout.baseline()) / f64::from(pango::SCALE),
        })
    }
    fn draw(&mut self, ctx: &Canvas, r: Rect, changed: bool, title: &str) -> bool {
        let analysis = self.item.analysis();
        if changed {
            let flags = ShapeFlags::ROUND_POSITIONS;
            shape_with_flags(title, Some(title), analysis, &mut self.glyphs, flags);
        }
        let width = self.glyphs.width();
        if width % pango::SCALE != 0 || width <= 0 || width / pango::SCALE > r.w {
            return false;
        }
        let x = r.x + (r.w - width / pango::SCALE).div_euclid(2);
        let y = r.y + (r.h - self.height).div_euclid(2);
        color(ctx, self.ink);
        ctx.move_to(x.into(), f64::from(y) + self.baseline);
        pangocairo::functions::show_glyph_string(ctx, &analysis.font(), &mut self.glyphs);
        true
    }
}
pub(super) struct Slot {
    latin: Option<Latin>,
    layout: pango::Layout,
    run: text::Run,
    serial: u32,
    bounded: Option<bool>,
}
fn row_slots(ctx: &Canvas, run: text::Run) -> impl FnMut() -> Slot + '_ {
    let mut template = None;
    move || {
        let (label, latin) = template.get_or_insert_with(|| {
            let label = layout(ctx);
            label.set_attributes(Some(&run.attributes()));
            let latin = Latin::new(&label, run);
            label.set_text("");
            (label, latin)
        });
        Slot {
            layout: label.copy(),
            run,
            latin: latin.clone(),
            serial: label.context().serial(),
            bounded: None,
        }
    }
}

impl Slot {
    // A clipped redraw cannot add or remove ink in an adjacent row.
    // Check the shaped glyphs only when a buffer can actually be reused.
    fn fits(&mut self, height: i32) -> bool {
        self.serial == self.layout.context().serial()
            && *self.bounded.get_or_insert_with(|| {
                self.latin.as_mut().is_some_and(|latin| {
                    let (ink, _) = latin.glyphs.extents(&latin.item.analysis().font());
                    let baseline = (height - latin.height).div_euclid(2) as f64 + latin.baseline;
                    let y = baseline + f64::from(ink.y()) / f64::from(pango::SCALE);
                    let end = y + f64::from(ink.height()) / f64::from(pango::SCALE);
                    y >= 1. && end <= f64::from(height - 1)
                })
            })
    }
}

fn shift(
    page: &mut [u8],
    w: u32,
    h: u32,
    delta: i32,
    fits: impl FnOnce() -> bool,
) -> Option<(i32, i32)> {
    if delta == 0 || delta.unsigned_abs() >= h.div_ceil(2) || !fits() {
        return None;
    }
    let n = delta.unsigned_abs() as usize * w as usize * 4;
    if delta > 0 {
        page.copy_within(n.., 0);
        Some((0, h as i32 - delta))
    } else {
        page.copy_within(..page.len() - n, n);
        Some((-delta, h as i32))
    }
}

// A glyph cut by a surface edge can rasterize differently when fully visible.
fn retained(overlap: Option<(i32, i32)>, row: Rect) -> bool {
    overlap.is_some_and(|(start, end)| row.y >= start && row.y + row.h <= end)
}

pub(super) enum Ground {
    Solid([u8; 4]),
    Image(ImageSurface),
}

impl Ground {
    pub(super) fn new(background: Background, (w, h): (u32, u32)) -> Result<Self, String> {
        let data = match background {
            Background::Pixels(p) => match p.as_slice().try_into() {
                Ok(pixel) => return Ok(Self::Solid(pixel)),
                Err(_) => p,
            },
            Background::Fills(fills) => {
                let mut dest = crate::Frame::new(w, h, 0xffffffff);
                for q in fills.iter() {
                    q.rasterize(&mut dest);
                }
                bytemuck::cast_slice(&dest.pixels).to_vec()
            }
        };
        if data.len() != (w as usize) * (h as usize) * 4 {
            return Err("ground size mismatch".into());
        }
        ImageSurface::create_for_data(data, Rgb24, w as i32, h as i32, w as i32 * 4)
            .map(Self::Image)
            .map_err(|e| e.to_string())
    }
    fn paint(&self, ctx: &Canvas, top: i32) -> Result<(), String> {
        match self {
            Ground::Solid(pixel) => color(ctx, u32::from_ne_bytes(*pixel) << 8 | 255),
            Ground::Image(image) => {
                ctx.set_source_surface(image, 0., f64::from(top))
                    .map_err(|e| e.to_string())?;
                // The filter can sample beyond the image. Keep the edge opaque
                // so the result never depends on the previous buffer contents.
                ctx.source().set_extend(cairo::Extend::Pad);
            }
        }
        ctx.paint().map_err(|e| e.to_string())
    }
}

impl Model {
    fn rows(
        &self,
        ctx: &Canvas,
        r: Rect,
        data: &Snapshot,
        run: text::Run,
        owner: Option<Target>,
        overlap: Option<(i32, i32)>,
    ) -> Result<(), String> {
        let h = data.height;
        let top = owner.map_or(0, |t| self.top(t));
        let mut slots = self.labels.borrow_mut();
        let count = ((r.h + h - 1) / h + 1) as usize;
        slots.resize_with(count, || None);
        let mut next = row_slots(ctx, run);
        for i in data.visible(top, r.h) {
            let row = Rect::new(r.x, r.y + i as i32 * h - top, r.w, h);
            if retained(overlap, row) {
                continue;
            }
            fill(ctx, row, data.fill(i))?;
            let item = data.rows.at(i);
            let place = &mut slots[i % count];
            place.take_if(|s| s.run != run || s.serial != s.layout.context().serial());
            let slot = place.get_or_insert_with(&mut next);
            let title = item.caption;
            let changed = slot.layout.text().as_str() != title;
            if changed {
                slot.layout.set_text(title);
            }
            let fast = slot.latin.as_mut().filter(|_| item.basic_latin);
            let drawn = fast.is_some_and(|l| l.draw(ctx, row, changed, title));
            slot.bounded = (!drawn).then_some(false);
            if !drawn {
                slot.layout.set_width(r.w.saturating_mul(pango::SCALE));
                caption(ctx, &slot.layout, row);
            }
            if self.keyboard_focus && owner.is_some_and(|t| self.focused == Some(Hit::Row(t, i))) {
                ring(ctx, row)?;
            }
        }
        Ok(())
    }
    fn cover(&self) -> Option<(i32, i32)> {
        let [p] = self.placed.as_slice() else {
            return None;
        };
        let c = &self.frame.controls[p.index];
        let data = c.port.as_ref()?.program.as_ref()?;
        let (w, h) = self.viewport;
        let top = self.top(c.target);
        (p.rect == p.clip
            && covers(
                Rect::new(0, 0, w as i32, h as i32),
                self.scale,
                p.clip,
                top,
                data.height,
                data.rows.len(),
            ))
        .then_some((top, data.height))
    }
    #[cfg(feature = "wayland-routes")]
    fn draw_header(&self, ctx: &Canvas) -> Result<(), String> {
        let w = self.viewport.0 as i32;
        let h = self.bar_height();
        let bar = Rect::new(0, 0, w, h);
        fill(ctx, bar, 0xf1f2f4ff)?;
        let label = layout(ctx);
        let draw = |text: &str, r: Rect| {
            ctx.save().map_err(|e| e.to_string())?;
            path(ctx, r);
            ctx.clip();
            label.set_width(r.w.saturating_mul(pango::SCALE));
            label.set_text(text);
            caption(ctx, &label, r);
            ctx.restore().map_err(|e| e.to_string())
        };
        let mut title = bar;
        if let Some((hit, rect)) = self.back_button() {
            fill(ctx, rect, 0xe0e6efff)?;
            draw("Back", rect)?;
            if self.focused == Some(hit) {
                ring(ctx, rect)?;
            }
            title = header_title(bar, rect.w);
        }
        if !title.is_empty() {
            draw(self.frame.title.as_deref().unwrap_or(&self.name), title)?;
        }
        Ok(())
    }

    fn draw(&self, ctx: &Canvas, covered: bool, overlap: Option<(i32, i32)>) -> Result<(), String> {
        if let Some(first) = &self.first {
            color(ctx, 0xffffffff);
            ctx.paint().map_err(|e| e.to_string())?;
            let (w, h) = (self.viewport.0 as i32, self.viewport.1 as i32);
            let run = text::Run::opening(first.size, first.ink);
            self.rows(ctx, Rect::new(0, 0, w, h), &first.table, run, None, None)?;
            let total = first.table.rows.len() as i32 * first.table.height;
            if total > h && h > 1 && w >= 5 {
                let thumb = (i64::from(h) * i64::from(h) / i64::from(total))
                    .max(40)
                    .min(i64::from(h - 1)) as i32;
                fill(ctx, Rect::new(w - 5, 0, 5, h), 0x202734ff)?;
                fill(ctx, Rect::new(w - 5, 0, 5, thumb), 0x787d86ff)?;
            }
            return ctx.status().map_err(|e| e.to_string());
        }
        if !covered {
            self.ground.paint(ctx, self.bar_height())?;
        }
        #[cfg(feature = "wayland-routes")]
        if self.routed {
            self.draw_header(ctx)?;
        }
        self.fields.borrow_mut().clear();
        let mut template = None;
        for p in &self.placed {
            if p.clip.w <= 0 || p.clip.h <= 0 {
                continue;
            }
            let c = &self.frame.controls[p.index];
            let r = p.rect;
            ctx.save().map_err(|e| e.to_string())?;
            path(ctx, p.clip);
            ctx.clip();
            if let Some(bg) = c.background.filter(|_| !covered) {
                fill(
                    ctx,
                    r,
                    c.palette.pick([bg.background_light, bg.background_dark]),
                )?;
            } else if c.kind == Kind::Field || c.kind == Kind::Button {
                fill(ctx, r, 0xb2b2b2ff)?;
                fill(
                    ctx,
                    Rect::new(r.x + 1, r.y + 1, r.w - 2, r.h - 2),
                    if c.kind == Kind::Field {
                        0xffffffff
                    } else {
                        0xf2f2f2ff
                    },
                )?;
            }
            if let Some(program) = c.port.as_ref().and_then(|port| port.program.as_ref()) {
                // Admission validated the root, row and button template.
                let Some(run) = self.frame.controls.get(2).and_then(|c| c.runs.first()) else {
                    return Err("no label for the row template".into());
                };
                self.rows(ctx, r, program, run.whole(), Some(c.target), overlap)?;
            } else if !c.title.is_empty() || c.kind == Kind::Field {
                let label = control_layout(ctx, &mut template);
                label.set_attributes(Some(&text::attrs(c)));
                if c.kind == Kind::Field {
                    self.draw_field(ctx, c, r, label)?;
                } else {
                    label.set_width(r.w.saturating_mul(pango::SCALE));
                    label.set_text(&c.title);
                    caption(ctx, &label, r);
                }
            }
            if self.focused == Some(Hit::Control(c.target)) {
                ring(ctx, r)?;
            }
            ctx.restore().map_err(|e| e.to_string())?;
        }
        for p in &self.placed {
            if let Some(thumb) = self.thumb_rect(p) {
                let track = Rect::new(thumb.x, p.rect.y, thumb.w, p.rect.h);
                fill(ctx, track.intersect(p.clip), 0x202734ff)?;
                fill(ctx, thumb.intersect(p.clip), 0x787d86ff)?;
            }
        }
        ctx.status().map_err(|e| e.to_string())
    }
    pub fn write(
        &self,
        page: &mut [u8],
        previous: Option<i32>,
        damage: Option<Rect>,
    ) -> Result<Option<i32>, String> {
        let (w, h) = self.physical()?;
        if page.len() != (w as usize) * (h as usize) * 4 {
            return Err("buffer size mismatch".into());
        }
        let (top, height) = self.cover().unzip();
        let origin = top.filter(|_| self.scale == ONE && !self.keyboard_focus);
        let fits = || {
            let mut slots = self.labels.borrow_mut();
            !slots.is_empty()
                && slots
                    .iter_mut()
                    .flatten()
                    .all(|slot| slot.fits(height.unwrap_or(0)))
        };
        let overlap = origin
            .zip(previous)
            .and_then(|(top, old)| shift(page, w, h, top - old, fits));
        // SAFETY: the image and canvas stay local and drop before commit. Cached
        // Pango layouts retain text and font data only.
        let surface = unsafe {
            ImageSurface::create_for_data_unsafe(
                page.as_mut_ptr(),
                Rgb24,
                w as i32,
                h as i32,
                w as i32 * 4,
            )
        }
        .map_err(|e| e.to_string())?;
        let ctx = Canvas::new(&surface).map_err(|e| e.to_string())?;
        if let Some(area) = damage {
            path(&ctx, area);
            ctx.clip();
        }
        ctx.scale(
            w as f64 / self.viewport.0 as f64,
            h as f64 / self.viewport.1 as f64,
        );
        self.draw(&ctx, top.is_some(), overlap)?;
        if overlap.is_some() && !fits() {
            // Incoming text can also cross the overlap boundary.
            self.draw(&ctx, true, None)?;
        }
        surface.flush();
        Ok(origin)
    }
}

#[cfg(test)]
#[path = "paint_tests.rs"]
mod tests;
