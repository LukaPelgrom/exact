use super::art::{color, Art, Caption, Face, Shape, Studio};
use super::damage::{Key, Page, Part, Region, Shown};
use super::*;
use crate::frame::Grid;
use cairo::{Context as Canvas, Format::Rgb24, ImageSurface};
use exact_core_plan::lists::program::Snapshot;
use exact_scene::ColourRole;
use pango::{shape_with_flags, ShapeFlags};
use pangocairo::functions::{create_layout, show_layout};
use raster::rgba;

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
fn layout(ctx: &Canvas) -> pango::Layout {
    let layout = create_layout(ctx);
    layout.set_font_description(Some(&pango::FontDescription::from_string("Sans 10")));
    layout.set_ellipsize(pango::EllipsizeMode::End);
    layout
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
        context: &pango::Context,
    ) -> Result<(), String> {
        let ink = c.ink.or_else(|| c.palette.role(ColourRole::FieldText));
        let ink = ink.unwrap_or(0x202020ff);
        let editor = self.editor.as_ref().filter(|e| e.target == c.target);
        let layout = pango::Layout::new(context);
        layout.set_attributes(Some(&text::attrs(c)));
        layout.set_single_paragraph_mode(true);
        let (cursor, anchor, visible) = match editor {
            Some(e) => e.layout_text(&layout),
            None => {
                layout.set_text(self.field_value(c));
                (0, 0, false)
            }
        };
        let r = field_box(c, r);
        ctx.save().map_err(|e| e.to_string())?;
        path(ctx, r);
        ctx.clip();
        let place = |layout: &pango::Layout| {
            let (_, logical) = layout.pixel_extents();
            let y = r.y + (r.h - logical.height()).div_euclid(2) - logical.y();
            (y, logical)
        };
        let hint = c.meta.placeholder.as_deref().filter(|h| !h.is_empty());
        if let Some(hint) = hint.filter(|_| layout.text().is_empty()) {
            let layout = layout.copy();
            layout.set_ellipsize(pango::EllipsizeMode::End);
            layout.set_width(r.w.saturating_mul(pango::SCALE));
            let pair = c.meta.preferences.as_ref();
            let tint = pair.and_then(|p| p.placeholder_colour);
            // An attribute would win over the color set for this text.
            let attrs = text::attrs(c);
            let ink = tint.map_or(crate::frame::faded(ink, 128), |p| c.palette.pick(p));
            text::Run::opening(0, ink).apply(&attrs, 0);
            layout.set_attributes(Some(&attrs));
            layout.set_text(hint);
            ctx.move_to(r.x.into(), place(&layout).0.into());
            show_layout(ctx, &layout);
        }
        let (y, logical) = place(&layout);
        let mut x = r.x;
        if let Some(e) = editor {
            let at = layout.cursor_pos(cursor as i32).0.x() / pango::SCALE;
            let width = (r.w - 2).max(0);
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
                            highlight(c.palette),
                        )?;
                    }
                }
            }
            let caret = Rect::new(x + at, y, 1, logical.height());
            e.caret.set(caret);
            if visible {
                fill(
                    ctx,
                    caret,
                    c.palette.caret.map_or(ink, |p| c.palette.pick(p)),
                )?;
            }
        }
        color(ctx, ink);
        ctx.move_to(x as f64, y as f64);
        show_layout(ctx, &layout);
        ctx.restore().map_err(|e| e.to_string())?;
        self.fields
            .borrow_mut()
            .insert(c.target, Field { layout, x, y });
        Ok(())
    }
}

fn highlight(palette: crate::paint::Palette) -> u32 {
    palette.role(ColourRole::Highlight).unwrap_or(0xb5d8ffff)
}

// The text of a field starts after its own border and padding.
fn field_box(c: &Control, r: Rect) -> Rect {
    match &c.inner {
        Some(inner) => r.inset(inner.text.map(|n| n.round() as i32)),
        None => r.inset([0, 8, 0, 8]),
    }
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
        }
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
    ) -> Result<(), String> {
        let h = data.height;
        let top = owner.map_or(0, |t| self.top(t));
        let mut slots = self.labels.borrow_mut();
        let count = ((r.h + h - 1) / h + 1) as usize;
        slots.resize_with(count, || None);
        let mut next = row_slots(ctx, run);
        for i in data.visible(top, r.h) {
            let row = Rect::new(r.x, r.y + i as i32 * h - top, r.w, h);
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
    // The first frame of a compiled list needs no answer from the worker.
    fn draw_first(&self, ctx: &Canvas, first: &First) -> Result<(), String> {
        color(ctx, 0xffffffff);
        ctx.paint().map_err(|e| e.to_string())?;
        let (w, h) = (self.viewport.0 as i32, self.viewport.1 as i32);
        let run = text::Run::opening(first.size, first.ink);
        self.rows(ctx, Rect::new(0, 0, w, h), &first.table, run, None)
    }

    fn row_run(&self) -> Result<text::Run, String> {
        // Admission validated the root, row and button template.
        let caption = self.frame.controls.get(2).and_then(|c| c.runs.first());
        Ok(caption.ok_or("no label for the row template")?.whole())
    }

    /// Everything the page shows, in paint order. Text is shaped once it can be seen.
    fn list(&self, context: &pango::Context, studio: &mut Studio, grid: Grid) -> Vec<Shown> {
        let mut shown = Vec::with_capacity(self.placed.len());
        let scale = grid.scale().0.into();
        for p in &self.placed {
            if p.within.is_empty() {
                continue;
            }
            let c = &self.frame.controls[p.index];
            let clip = grid.rect(p.within);
            let mut rect = grid.rect(p.rect);
            let art = studio.kept.entry(c.target).or_insert_with(|| Art {
                version: self.frame.receipt.id,
                ..Art::default()
            });
            let version = art.version;
            let program = c.port.as_ref().and_then(|port| port.program.as_ref());
            // Long glyphs and tight lines can reach outside the box.
            let reach = c.runs.iter().fold(16, |n, r| n.max(r.reach()));
            let near = !p.rect.inset([-reach; 4]).intersect(p.within).is_empty();
            if !c.title.is_empty() && c.kind != Kind::Field && near {
                let caption = art
                    .caption
                    .get_or_insert_with(|| Caption::new(context, c, LINE_HEIGHT as f32));
                let ink = caption.ink;
                let ink = Rect::new(p.rect.x + ink.x, p.rect.y + ink.y, ink.w, ink.h);
                rect = damage::span(rect, grid.rect(ink).inset([-1; 4]));
            }
            let state = self.state(c);
            let draws = c.background.is_some()
                || c.photo.is_some()
                || !c.title.is_empty()
                || program.is_some()
                || matches!(c.kind, Kind::Field | Kind::Button)
                || state != 0;
            let seen = rect.intersect(clip);
            if draws && !seen.is_empty() {
                shown.push(Shown {
                    target: c.target,
                    part: Part::Whole,
                    look: (version, state),
                    rect,
                    seen,
                    round: self.rounds(p, grid, scale),
                    opacity: self.opacity(p),
                });
            }
        }
        for p in &self.placed {
            if let Some(bar) = self.shown_bar(p) {
                let bar = grid.rect(bar);
                shown.push(Shown {
                    target: self.frame.controls[p.index].target,
                    part: Part::Bar,
                    look: (0, 0),
                    rect: bar,
                    seen: bar.intersect(grid.rect(p.clip)),
                    round: self.rounds(p, grid, scale),
                    opacity: self.opacity(p),
                });
            }
        }
        shown
    }

    // What the presenter adds to a control the worker described.
    fn state(&self, c: &Control) -> u64 {
        use std::hash::{Hash, Hasher};
        let ring = self.rings(c);
        let top = c
            .port
            .as_ref()
            .and_then(|port| port.program.as_ref())
            .map(|data| {
                let top = self.top(c.target);
                let ringed = |h: &Hit| self.keyboard_focus && matches!(h, Hit::Row(..));
                let focused = self.focused.filter(ringed);
                let fills = data.visible(top, c.rect.h).map(|i| data.fill(i));
                (top, focused, fills.collect::<Vec<_>>())
            });
        let selected = self.selection.filter(|s| s.target == c.target);
        let editing = c.kind == Kind::Field
            && (self.editor.as_ref().is_some_and(|e| e.target == c.target)
                || self.drafts.contains_key(&c.target));
        if !ring && top.is_none() && selected.is_none() && !editing {
            return 0;
        }
        let mut hash = std::hash::DefaultHasher::new();
        (ring, top, selected.map(|s| s.range)).hash(&mut hash);
        if editing {
            self.field_value(c).hash(&mut hash);
        }
        if let Some(e) = self.editor.as_ref().filter(|e| e.target == c.target) {
            (e.cursor, e.anchor).hash(&mut hash);
            e.mark.as_ref().map(|m| m.key()).hash(&mut hash);
        }
        hash.finish() | 1
    }

    // Pointer focus is visible only where typing goes next.
    fn rings(&self, c: &Control) -> bool {
        self.focused == Some(Hit::Control(c.target))
            && (self.keyboard_focus || c.kind == Kind::Field)
    }

    fn opacity(&self, p: &Placed) -> f32 {
        self.lineage(p)
            .map(|p| self.frame.controls[p.index].meta.opacity)
            .product()
    }

    /// The rounded boxes that clip a control, from the inside out.
    fn rounds(&self, p: &Placed, grid: Grid, scale: f64) -> Vec<Shape> {
        let around = std::iter::successors(p.round, |&i| self.placed[i].round);
        let interior = |i: usize| {
            let p = &self.placed[i];
            let c = &self.frame.controls[p.index];
            let face = Face::new(grid.rect(p.rect), c.background.as_ref(), scale);
            face.shape.inset(face.widths)
        };
        around.map(interior).collect()
    }

    fn draw_control(
        &self,
        ctx: &Canvas,
        p: &Placed,
        context: &pango::Context,
        studio: &mut Studio,
        grid: Grid,
    ) -> Result<(), String> {
        let c = &self.frame.controls[p.index];
        let failed = |e: cairo::Error| e.to_string();
        let (sx, sy) = grid.scale();
        let scale = f64::from(sx);
        let device = grid.rect(p.rect);
        let mut face = Face::new(device, c.background.as_ref(), scale);
        if face.is_empty() && matches!(c.kind, Kind::Field | Kind::Button) {
            face = Face::platform(device, c, scale);
        }
        face.draw(ctx);
        let art = studio
            .kept
            .get_mut(&c.target)
            .ok_or("no art for a control")?;
        let inner = face.shape.inset(face.widths);
        let size = {
            let edges = c
                .background
                .map_or([0.; 4], |p| [p.top, p.right, p.bottom, p.left]);
            let r = p.rect.inset(edges.map(|n| n.round() as i32));
            (r.w, r.h)
        };
        let drawn = !inner.rect.is_empty() && size.0 > 0 && size.1 > 0;
        if let Some(photo) = c.photo.as_ref().filter(|_| drawn) {
            let device = (inner.rect.w, inner.rect.h);
            let ink = c.ink.or_else(|| c.palette.role(ColourRole::CanvasText));
            let ink = ink.unwrap_or(255);
            art.picture = art
                .picture
                .take()
                .filter(|p| (p.width(), p.height()) == device)
                .or_else(|| {
                    let sources = &mut studio.sources;
                    photo.compose(size, device, sources, c.palette.dark, rgba(ink))
                });
            let (x, y) = (inner.rect.x.into(), inner.rect.y.into());
            if let Some(picture) = &art.picture {
                ctx.set_source_surface(picture, x, y).map_err(failed)?;
                inner.path(ctx);
                ctx.fill().map_err(failed)?;
            } else if photo.failed {
                ctx.save().map_err(failed)?;
                ctx.translate(x, y);
                ctx.scale(scale, sy.into());
                color(ctx, ink);
                ctx.set_line_width(2.);
                raster::broken(ctx);
                ctx.restore().map_err(failed)?;
            }
        }
        // Text keeps layout pixels, starting from the control's own corner.
        ctx.save().map_err(failed)?;
        ctx.translate(device.x.into(), device.y.into());
        ctx.scale(scale, sy.into());
        ctx.translate((-p.rect.x).into(), (-p.rect.y).into());
        if let Some(program) = c.port.as_ref().and_then(|port| port.program.as_ref()) {
            let owner = Some(c.target);
            self.rows(ctx, p.rect, program, self.row_run()?, owner)?;
        } else if c.kind == Kind::Field {
            self.draw_field(ctx, c, p.rect, context)?;
        } else if let Some(caption) = &art.caption {
            let role = if c.kind == Kind::Button {
                ColourRole::ButtonText
            } else {
                ColourRole::CanvasText
            };
            let mut ink = c.ink.or_else(|| c.palette.role(role)).unwrap_or(0x202020ff);
            if !c.enabled && c.kind == Kind::Button {
                ink = crate::frame::faded(ink, 128);
            }
            let (mut x, mut y) = (p.rect.x, p.rect.y);
            if c.kind != Kind::Text {
                // A platform button centers its caption.
                let text = caption.ink;
                x += (p.rect.w - text.w) / 2 - text.x;
                y += (p.rect.h - caption.layout.pixel_size().1) / 2 - caption.origin.1;
            }
            if let Some(s) = self.selection.filter(|s| s.target == c.target) {
                caption.highlight(ctx, x, y, s.ordered(), highlight(c.palette));
            }
            caption.draw(ctx, x, y, ink);
        }
        ctx.restore().map_err(failed)?;
        if self.rings(c) {
            let accent = c.palette.role(ColourRole::AccentColor);
            color(ctx, accent.unwrap_or(0x3182eaff));
            let width = (2. * scale).round().max(1.);
            face.shape.path(ctx);
            // Half of the stroke falls outside the clipped shape.
            ctx.save().map_err(failed)?;
            ctx.clip_preserve();
            ctx.set_line_width(2. * width);
            ctx.stroke().map_err(failed)?;
            ctx.restore().map_err(failed)?;
        }
        Ok(())
    }

    // Each partly transparent subtree is drawn as one layer.
    fn draw_page(
        &self,
        ctx: &Canvas,
        shown: &[Shown],
        region: Option<&Region>,
        context: &pango::Context,
        studio: &mut Studio,
        grid: Grid,
    ) -> Result<(), String> {
        let failed = |e: cairo::Error| e.to_string();
        let index: HashMap<_, _> = self
            .placed
            .iter()
            .enumerate()
            .map(|(i, p)| (self.frame.controls[p.index].target, i))
            .collect();
        let mut open: Vec<(usize, f32)> = Vec::new();
        let close = |open: &mut Vec<(usize, f32)>, keep: usize| -> Result<(), String> {
            while open.len() > keep {
                let (_, alpha) = open.pop().unwrap();
                ctx.pop_group_to_source().map_err(failed)?;
                ctx.paint_with_alpha(alpha.into()).map_err(failed)?;
            }
            Ok(())
        };
        for item in shown {
            if region.is_some_and(|r| !r.touches(item.seen)) {
                continue;
            }
            let i = index[&item.target];
            let p = &self.placed[i];
            let mut layers = Vec::new();
            if item.opacity < 1. {
                let mut at = Some(i);
                while let Some(n) = at {
                    let alpha = self.frame.controls[self.placed[n].index].meta.opacity;
                    if alpha < 1. {
                        layers.push((n, alpha));
                    }
                    at = self.placed[n].under;
                }
                layers.reverse();
            }
            let same = open.iter().zip(&layers).take_while(|(a, b)| a == b).count();
            close(&mut open, same)?;
            for &layer in &layers[same..] {
                ctx.push_group();
                open.push(layer);
            }
            ctx.save().map_err(failed)?;
            path(ctx, item.seen);
            ctx.clip();
            for round in item.round.iter().filter(|r| !r.clears(item.seen)) {
                round.path(ctx);
                ctx.clip();
            }
            match item.part {
                Part::Whole => self.draw_control(ctx, p, context, studio, grid)?,
                Part::Bar => Shape::round(item.rect, 3. * f64::from(grid.scale().0)).fill(ctx, BAR),
            }
            ctx.restore().map_err(failed)?;
        }
        close(&mut open, 0)?;
        ctx.status().map_err(|e| e.to_string())
    }

    /// Paint into page `free` of `pages`, where `last` is the page on display.
    /// Return the pixels that changed, or `None` for all of them.
    pub fn write(
        &mut self,
        pages: &mut [u8],
        free: usize,
        last: Option<usize>,
    ) -> Result<Option<Region>, String> {
        self.settle();
        let (w, h) = self.physical()?;
        let bytes = (w as usize) * (h as usize) * 4;
        if pages.len() < (free + 1) * bytes {
            return Err("buffer size mismatch".into());
        }
        let pixels = |page: &mut [u8]| {
            // SAFETY: the image and canvas stay local and drop before commit. Cached
            // Pango layouts retain text and font data only.
            unsafe {
                ImageSurface::create_for_data_unsafe(
                    page.as_mut_ptr(),
                    Rgb24,
                    w as i32,
                    h as i32,
                    w as i32 * 4,
                )
            }
            .map_err(|e| e.to_string())
        };
        let (sx, sy) = (
            w as f64 / self.viewport.0 as f64,
            h as f64 / self.viewport.1 as f64,
        );
        let page = free * bytes..(free + 1) * bytes;
        if let Some(first) = &self.first {
            self.page = None;
            let surface = pixels(&mut pages[page])?;
            let ctx = Canvas::new(&surface).map_err(|e| e.to_string())?;
            ctx.scale(sx, sy);
            self.draw_first(&ctx, first)?;
            surface.flush();
            return Ok(None);
        }
        let grid = Grid::new(self.viewport, (w, h));
        let mut studio = self.studio.borrow_mut();
        let context = studio.context(sx, sy, &self.desk.face)?;
        let next = Page {
            key: Key {
                pixels: (w, h),
                scale: self.scale,
                ground: self.ground_revision,
            },
            shown: self.list(&context, &mut studio, grid),
        };
        let region = self
            .page
            .as_ref()
            .zip(last)
            .and_then(|(old, _)| damage::changes(old, &next));
        if let (Some(region), Some(shown)) = (&region, last) {
            if region.0.is_empty() {
                self.page = Some(next);
                return Ok(Some(Region::default()));
            }
            if shown != free {
                pages.copy_within(shown * bytes..(shown + 1) * bytes, page.start);
            }
        }
        let surface = pixels(&mut pages[page])?;
        let ctx = Canvas::new(&surface).map_err(|e| e.to_string())?;
        if let Some(region) = &region {
            for &r in &region.0 {
                path(&ctx, r);
            }
            ctx.clip();
        }
        color(&ctx, self.ground << 8 | 255);
        ctx.paint().map_err(|e| e.to_string())?;
        self.draw_page(
            &ctx,
            &next.shown,
            region.as_ref(),
            &context,
            &mut studio,
            grid,
        )?;
        surface.flush();
        self.page = Some(next);
        Ok(region)
    }
}

/// Legible on light and dark content alike.
const BAR: u32 = 0x80808099;

#[cfg(test)]
#[path = "paint_tests.rs"]
mod tests;
