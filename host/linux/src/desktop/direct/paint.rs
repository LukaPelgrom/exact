use super::*;
use cairo::Context as Canvas;
use exact_core_plan::lists::program::Snapshot;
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
fn layout(ctx: &Canvas) -> pango::Layout {
    let layout = create_layout(ctx);
    layout.set_font_description(Some(&pango::FontDescription::from_string("Sans 10")));
    layout.set_ellipsize(pango::EllipsizeMode::End);
    layout
}
fn caption(
    ctx: &Canvas,
    layout: &pango::Layout,
    r: Rect,
    field: Option<&Editor>,
) -> Result<(), String> {
    let (_, logical) = layout.pixel_extents();
    let mut x = r.x + (r.w - logical.width()).div_euclid(2) - logical.x();
    let y = r.y + (r.h - logical.height()).div_euclid(2) - logical.y();
    if let Some(e) = field {
        let cursor = |i: usize| layout.cursor_pos(i as i32).0.x() / pango::SCALE;
        let at = cursor(e.cursor);
        x = r.x + 8 - (at - r.w + 18).max(0);
        if e.anchor != e.cursor {
            let other = cursor(e.anchor);
            fill(
                ctx,
                Rect::new(x + at.min(other), y, (at - other).abs(), logical.height()),
                0xb5d8ffff,
            )?;
        }
        fill(ctx, Rect::new(x + at, y, 1, logical.height()), 0x202020ff)?;
    }
    color(ctx, 0x202020ff);
    ctx.move_to(x as f64, y as f64);
    show_layout(ctx, layout);
    Ok(())
}
pub(super) struct Slot {
    layout: pango::Layout,
    run: text::Run,
    title: String,
}
impl Model {
    fn rows(&self, ctx: &Canvas, c: &Control, r: Rect, data: &Snapshot) -> Result<(), String> {
        let Some(run) = self
            .frame
            .controls
            .iter()
            .find(|c| c.kind == Kind::Pressable)
            .and_then(|c| c.runs.first())
            .map(|r| r.whole())
        else {
            return Err("no label for the row template".into());
        };
        let h = data.height;
        let top = self.top(c.target);
        let mut slots = self.labels.borrow_mut();
        let count = ((r.h + h - 1) / h + 1) as usize;
        slots.resize_with(count, || None);
        let first = (top / h) as usize;
        let last = (((top + r.h + h - 1) / h) as usize).min(data.rows.len());
        for i in first..last {
            let row = Rect::new(r.x, r.y + i as i32 * h - top, r.w, h);
            fill(ctx, row, data.fill(i))?;
            let item = &data.rows[i];
            let slot = slots[i % count].get_or_insert_with(|| {
                let layout = layout(ctx);
                layout.set_attributes(Some(&run.attributes()));
                Slot {
                    layout,
                    run,
                    title: String::new(),
                }
            });
            if slot.run != run {
                slot.layout.set_attributes(Some(&run.attributes()));
                slot.run = run;
            }
            if slot.title != item.caption {
                slot.layout.set_text(&item.caption);
                slot.title.clone_from(&item.caption);
            }
            slot.layout.set_width(r.w.saturating_mul(pango::SCALE));
            caption(ctx, &slot.layout, row, None)?;
            if self.keyboard_focus && self.focused == Some(Hit::Row(c.target, i)) {
                ring(ctx, row)?;
            }
        }
        Ok(())
    }
    fn base(&self, ctx: &Canvas) -> Result<(), String> {
        let (w, h) = self.frame.size;
        let data = match &self.ground {
            Some(Background::Pixels(p)) if p.len() == 4 => {
                let rgb = u32::from_ne_bytes(p[..].try_into().unwrap());
                color(ctx, rgb << 8 | 255);
                return ctx.paint().map_err(|e| e.to_string());
            }
            Some(Background::Pixels(p)) => p.clone(),
            Some(Background::Fills(f)) => {
                let mut dest = crate::Frame::new(w, h, 0xffffffff);
                for q in f {
                    q.rasterize(&mut dest);
                }
                dest.pixels.iter().flat_map(|p| p.to_ne_bytes()).collect()
            }
            None => {
                color(ctx, 0xffffffff);
                return ctx.paint().map_err(|e| e.to_string());
            }
        };
        if data.len() != (w as usize) * (h as usize) * 4 {
            return Err("ground size mismatch".into());
        }
        let image = cairo::ImageSurface::create_for_data(
            data,
            cairo::Format::Rgb24,
            w as i32,
            h as i32,
            w as i32 * 4,
        )
        .map_err(|e| e.to_string())?;
        ctx.set_source_surface(image, 0., 0.)
            .map_err(|e| e.to_string())?;
        ctx.paint().map_err(|e| e.to_string())
    }
    fn draw(&self, ctx: &Canvas) -> Result<(), String> {
        if let Some(first) = &self.first {
            color(ctx, 0xffffffff);
            ctx.paint().map_err(|e| e.to_string())?;
            let w = self.viewport.0 as i32;
            let h = first.table.height;
            let label = layout(ctx);
            let attrs = pango::AttrList::new();
            attrs.insert(pango::AttrSize::new_size_absolute(
                first.size as i32 * pango::SCALE,
            ));
            attrs.insert(pango::AttrColor::new_foreground(65535, 65535, 65535));
            label.set_width(w.saturating_mul(pango::SCALE));
            label.set_attributes(Some(&attrs));
            for (i, item) in first.table.rows.iter().enumerate() {
                let y = i as i32 * h;
                if y >= self.viewport.1 as i32 {
                    break;
                }
                let r = Rect::new(0, y, w, h);
                fill(ctx, r, first.table.fill(i))?;
                label.set_text(&item.caption);
                caption(ctx, &label, r, None)?;
            }
            let h = self.viewport.1 as i32;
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
        self.base(ctx)?;
        for p in &self.placed {
            if p.clip.w <= 0 || p.clip.h <= 0 {
                continue;
            }
            let c = &self.frame.controls[p.index];
            let r = p.rect;
            ctx.save().map_err(|e| e.to_string())?;
            path(ctx, p.clip);
            ctx.clip();
            if let Some(bg) = c.background {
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
                self.rows(ctx, c, r, program)?;
            } else if !c.title.is_empty() || c.kind == Kind::Field {
                let editing = self.editor.as_ref().filter(|e| e.target == c.target);
                let label = layout(ctx);
                label.set_width(if editing.is_some() {
                    -1
                } else {
                    r.w.saturating_mul(pango::SCALE)
                });
                label.set_text(editing.map_or(&c.title, |e| &e.value));
                label.set_attributes(Some(&text::attrs(c)));
                caption(ctx, &label, r, editing)?;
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
    pub fn write(&self, page: &mut [u8]) -> Result<(), String> {
        let (w, h) = self.physical()?;
        if page.len() != (w as usize) * (h as usize) * 4 {
            return Err("buffer size mismatch".into());
        }
        // SAFETY: the image and canvas stay local and drop before commit. Cached
        // Pango layouts retain text and font data only.
        let surface = unsafe {
            cairo::ImageSurface::create_for_data_unsafe(
                page.as_mut_ptr(),
                cairo::Format::Rgb24,
                w as i32,
                h as i32,
                w as i32 * 4,
            )
        }
        .map_err(|e| e.to_string())?;
        let ctx = Canvas::new(&surface).map_err(|e| e.to_string())?;
        ctx.scale(
            w as f64 / self.viewport.0 as f64,
            h as f64 / self.viewport.1 as f64,
        );
        self.draw(&ctx)?;
        surface.flush();
        Ok(())
    }
}
