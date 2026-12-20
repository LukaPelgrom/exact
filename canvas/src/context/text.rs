//! The recorder's text members (LLP 1056 D8, §3 stage 2): the text
//! attributes, `fillText`, `strokeText` and `measureText`. Measurement is
//! the environment's engine, on this thread; alignment, baselines and
//! `maxWidth` are resolved here, so the list carries a run's left end on its
//! alphabetic baseline and its squeeze.

use super::{Context2d, DomException, Inner};
use crate::font::{self, Estimate, Font, RawMetrics, TextMetrics, TextRun};
use crate::list::Op;
use std::borrow::Cow;
use std::sync::Arc;

/// A `letterSpacing` or `wordSpacing`: the authored text, and its length as
/// `px` plus `em` of the font in force when text is measured or drawn, as
/// Chrome resolves a font-relative spacing again when the font changes.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Spacing {
    pub(crate) text: Cow<'static, str>,
    pub(crate) px: f64,
    pub(crate) em: f64,
}

impl Default for Spacing {
    fn default() -> Self {
        Spacing {
            text: Cow::Borrowed("0px"),
            px: 0.0,
            em: 0.0,
        }
    }
}

impl Spacing {
    /// Its length in px under a font of `size` px.
    pub(crate) fn used(&self, size: f64) -> f64 {
        self.px + self.em * size
    }
}

/// The text attributes (LLP 1056 D8): what shapes a run, and where it goes.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct TextState {
    pub(crate) font: Arc<Font>,
    /// `letterSpacing` and `wordSpacing`.
    pub(crate) letter_spacing: Spacing,
    pub(crate) word_spacing: Spacing,
    pub(crate) kerning: u8,
    pub(crate) rendering: u8,
    pub(crate) align: u8,
    pub(crate) baseline: u8,
    /// 0 ltr, 1 rtl, 2 inherit.
    pub(crate) direction: u8,
}

impl Default for TextState {
    fn default() -> Self {
        Self::with_font(Arc::new(Font::default()))
    }
}

impl TextState {
    fn with_font(font: Arc<Font>) -> Self {
        TextState {
            font,
            letter_spacing: Spacing::default(),
            word_spacing: Spacing::default(),
            kerning: 0,
            rendering: 0,
            align: 0,
            baseline: 3,
            direction: 2,
        }
    }
}

fn build_spacing(unit: &str, value: f64, px: f64, em: f64) -> Spacing {
    if value == 0.0 && unit.eq_ignore_ascii_case("px") {
        return Spacing::default();
    }
    let mut text = String::with_capacity(14 + unit.len());
    font::push_number(&mut text, value);
    for b in unit.bytes() {
        text.push(b.to_ascii_lowercase() as char);
    }
    Spacing {
        text: Cow::Owned(text),
        px,
        em,
    }
}

impl TextState {
    pub(crate) fn reset(&mut self) {
        *self = if self.font.is_default() {
            Self::with_font(Arc::clone(&self.font))
        } else {
            Self::default()
        };
    }
}

impl Inner {
    fn rtl(&self) -> bool {
        match self.state.text.direction {
            0 => false,
            1 => true,
            _ => self.env.rtl,
        }
    }

    fn measure_raw(&self, text: &str) -> RawMetrics {
        let t = &self.state.text;
        let run = TextRun {
            font: &t.font,
            text,
            rtl: self.rtl(),
            letter_spacing: t.letter_spacing.used(t.font.size),
            word_spacing: t.word_spacing.used(t.font.size),
            kerning: t.kerning,
        };
        match &self.env.text {
            Some(engine) => engine.measure(&run),
            None => font::TextEngine::measure(&Estimate, &run),
        }
    }

    /// The `Font` record for the current text attributes, sent when the
    /// replayer's differs.
    fn send_font(&mut self) {
        if !self.state.font_dirty {
            return;
        }
        let t = &self.state.text;
        let f = &t.font;
        let head = [
            f.size,
            f.weight as f64,
            f.style as f64,
            f.stretch,
            f.caps as f64,
            t.kerning as f64,
            t.rendering as f64,
            t.letter_spacing.used(f.size),
            t.word_spacing.used(f.size),
        ];
        let family_chars = f
            .families
            .iter()
            .map(|s| {
                if s.is_ascii() {
                    s.len()
                } else {
                    s.chars().count()
                }
            })
            .sum::<usize>()
            + f.families.len().saturating_sub(1);
        let total = head.len() + family_chars;
        let mut stack = [0.0; 64];
        let mut heap;
        let rec = if total <= stack.len() {
            &mut stack[..total]
        } else {
            heap = vec![0.0; total];
            &mut heap[..]
        };
        rec[..head.len()].copy_from_slice(&head);
        let mut tail = rec[head.len()..].iter_mut();
        for (i, family) in f.families.iter().enumerate() {
            if i > 0 {
                *tail.next().unwrap() = f64::from(b',');
            }
            if family.is_ascii() {
                for &b in family.as_bytes() {
                    *tail.next().unwrap() = f64::from(b);
                }
            } else {
                for c in family.chars() {
                    *tail.next().unwrap() = c as u32 as f64;
                }
            }
        }
        let rec: &[f64] = rec;
        if self.state.font_sent.as_deref() != Some(rec) {
            let owned = if let Some(idx) = self.font_records.iter().rposition(|r| &**r == rec) {
                super::promote(&mut self.font_records, idx);
                Arc::clone(self.font_records.last().unwrap())
            } else {
                let owned: Arc<[f64]> = Arc::from(rec);
                if self.font_records.len() == super::FONT_CACHE {
                    self.font_records.remove(0);
                }
                self.font_records.push(Arc::clone(&owned));
                owned
            };
            self.op(Op::Font, &owned);
            self.state.font_sent = Some(owned);
        }
        self.state.font_dirty = false;
    }

    fn draw_text(&mut self, op: Op, text: &str, x: f64, y: f64, max_width: Option<f64>) {
        if !(x.is_finite() && y.is_finite()) || !self.paints() {
            return;
        }
        if let Some(m) = max_width {
            if !m.is_finite() || m <= 0.0 {
                return;
            }
        }
        let text = font::prepare_inline(text);
        let text = text.as_str();
        let raw = self.measure_raw(text);
        let squeeze = max_width.filter(|m| *m < raw.width);
        let (width, scale) = match squeeze {
            Some(m) => (m, if raw.width > 0.0 { m / raw.width } else { 0.0 }),
            None => (raw.width, 1.0),
        };
        let rtl = self.rtl();
        let t = &self.state.text;
        let ox = x - width * font::align_fraction(t.align, rtl);
        let oy = y + font::baseline_shift(&raw, t.baseline);
        self.send_font();
        let prefix = [ox, oy, scale, rtl as u8 as f64];
        if text.is_ascii() {
            self.op_iter(
                op,
                4 + text.len(),
                prefix.into_iter().chain(text.bytes().map(f64::from)),
            );
        } else {
            let char_count = text.chars().count();
            self.op_iter(
                op,
                4 + char_count,
                prefix
                    .into_iter()
                    .chain(text.chars().map(|c| c as u32 as f64)),
            );
        }
    }
}

impl Context2d {
    /// `font = v`: an unparseable value is ignored. It also sets
    /// `fontStretch` and `fontVariantCaps`, as the shorthand does.
    pub fn set_font(&self, v: &str) {
        let mut g = self.g();
        let Some(f) = g.font_parsed(v) else {
            return;
        };
        if !Arc::ptr_eq(&g.state.text.font, &f) && g.state.text.font != f {
            Arc::make_mut(&mut g.state.text).font = f;
            g.state.font_dirty = true;
        }
    }

    /// `font`, as Chrome serialises it.
    pub fn font(&self) -> String {
        self.g().state.text.font.serialize()
    }

    /// The current font, parsed.
    pub fn font_value(&self) -> Font {
        (*self.g().state.text.font).clone()
    }

    /// `textAlign = v`.
    pub fn set_text_align(&self, v: &str) {
        if let Some(k) = font::ALIGN.iter().position(|n| *n == v) {
            let mut g = self.g();
            if g.state.text.align != k as u8 {
                Arc::make_mut(&mut g.state.text).align = k as u8;
            }
        }
    }

    /// `textAlign`.
    pub fn text_align(&self) -> String {
        font::ALIGN[self.g().state.text.align as usize].into()
    }

    /// `textBaseline = v`.
    pub fn set_text_baseline(&self, v: &str) {
        if let Some(k) = font::BASELINE.iter().position(|n| *n == v) {
            let mut g = self.g();
            if g.state.text.baseline != k as u8 {
                Arc::make_mut(&mut g.state.text).baseline = k as u8;
            }
        }
    }

    /// `textBaseline`.
    pub fn text_baseline(&self) -> String {
        font::BASELINE[self.g().state.text.baseline as usize].into()
    }

    /// `direction = v`.
    pub fn set_direction(&self, v: &str) {
        if let Some(k) = font::DIRECTION.iter().position(|n| *n == v) {
            let mut g = self.g();
            if g.state.text.direction != k as u8 {
                Arc::make_mut(&mut g.state.text).direction = k as u8;
            }
        }
    }

    /// `direction`, as set: `inherit` resolves to the canvas node's only
    /// where text is laid out (HTML, "text preparation algorithm").
    pub fn direction(&self) -> String {
        font::DIRECTION[self.g().state.text.direction as usize].into()
    }

    /// `fontKerning = v`.
    pub fn set_font_kerning(&self, v: &str) {
        if let Some(k) = font::KERNING.iter().position(|n| *n == v) {
            let mut g = self.g();
            if g.state.text.kerning != k as u8 {
                Arc::make_mut(&mut g.state.text).kerning = k as u8;
                g.state.font_dirty = true;
            }
        }
    }

    /// `fontKerning`.
    pub fn font_kerning(&self) -> String {
        font::KERNING[self.g().state.text.kerning as usize].into()
    }

    /// `textRendering = v`.
    pub fn set_text_rendering(&self, v: &str) {
        if let Some(k) = font::RENDERING.iter().position(|n| *n == v) {
            let mut g = self.g();
            if g.state.text.rendering != k as u8 {
                Arc::make_mut(&mut g.state.text).rendering = k as u8;
                g.state.font_dirty = true;
            }
        }
    }

    /// `textRendering`.
    pub fn text_rendering(&self) -> String {
        font::RENDERING[self.g().state.text.rendering as usize].into()
    }

    /// `fontVariantCaps = v`.
    pub fn set_font_variant_caps(&self, v: &str) {
        if let Some(k) = font::CAPS.iter().position(|n| *n == v) {
            let mut g = self.g();
            if g.state.text.font.caps != k as u8 {
                Arc::make_mut(&mut Arc::make_mut(&mut g.state.text).font).caps = k as u8;
                g.state.font_dirty = true;
            }
        }
    }

    /// `fontVariantCaps`.
    pub fn font_variant_caps(&self) -> String {
        font::CAPS[self.g().state.text.font.caps as usize].into()
    }

    /// `fontStretch = v`: a keyword; anything else ignored.
    pub fn set_font_stretch(&self, v: &str) {
        if let Some((_, pct)) = font::STRETCH.iter().find(|(k, _)| *k == v) {
            let mut g = self.g();
            if g.state.text.font.stretch != *pct {
                Arc::make_mut(&mut Arc::make_mut(&mut g.state.text).font).stretch = *pct;
                g.state.font_dirty = true;
            }
        }
    }

    /// `fontStretch`.
    pub fn font_stretch(&self) -> String {
        let s = self.g().state.text.font.stretch;
        font::STRETCH
            .iter()
            .find(|(_, p)| *p == s)
            .map_or("normal", |(k, _)| k)
            .into()
    }

    fn set_spacing(&self, letter: bool, v: &str) {
        let t = v.trim();
        let Some((unit, value, scale)) = font::length_parts(t) else {
            return;
        };
        let (px, em) = match scale {
            font::Unit::Px(per) => (value * per, 0.),
            font::Unit::Em(per) => (0., value * per),
        };
        let mut g = self.g();
        let cur = if letter {
            &g.state.text.letter_spacing
        } else {
            &g.state.text.word_spacing
        };
        if cur.px == px && cur.em == em && cur.text.eq_ignore_ascii_case(t) {
            return;
        }
        let s = build_spacing(unit, value, px, em);
        if *cur != s {
            let text = Arc::make_mut(&mut g.state.text);
            if letter {
                text.letter_spacing = s;
            } else {
                text.word_spacing = s;
            }
            g.state.font_dirty = true;
        }
    }

    /// `letterSpacing = v`: a CSS length; anything else ignored.
    pub fn set_letter_spacing(&self, v: &str) {
        self.set_spacing(true, v);
    }

    /// `letterSpacing`.
    pub fn letter_spacing(&self) -> String {
        self.g().state.text.letter_spacing.text.as_ref().to_owned()
    }

    /// `wordSpacing = v`: a CSS length; anything else ignored.
    pub fn set_word_spacing(&self, v: &str) {
        self.set_spacing(false, v);
    }

    /// `wordSpacing`.
    pub fn word_spacing(&self) -> String {
        self.g().state.text.word_spacing.text.as_ref().to_owned()
    }

    /// `fillText(text, x, y)`.
    pub fn fill_text(&self, text: &str, x: f64, y: f64) -> Result<(), DomException> {
        self.g().draw_text(Op::FillText, text, x, y, None);
        Ok(())
    }

    /// `fillText(text, x, y, maxWidth)`.
    pub fn fill_text_with_max_width(
        &self,
        text: &str,
        x: f64,
        y: f64,
        max_width: f64,
    ) -> Result<(), DomException> {
        self.g()
            .draw_text(Op::FillText, text, x, y, Some(max_width));
        Ok(())
    }

    /// `strokeText(text, x, y)`.
    pub fn stroke_text(&self, text: &str, x: f64, y: f64) -> Result<(), DomException> {
        self.g().draw_text(Op::StrokeText, text, x, y, None);
        Ok(())
    }

    /// `strokeText(text, x, y, maxWidth)`.
    pub fn stroke_text_with_max_width(
        &self,
        text: &str,
        x: f64,
        y: f64,
        max_width: f64,
    ) -> Result<(), DomException> {
        self.g()
            .draw_text(Op::StrokeText, text, x, y, Some(max_width));
        Ok(())
    }

    /// `measureText(text)`: measured by the host's engine on this thread, in
    /// CSS px, relative to the alignment point and baseline, never
    /// multiplied by the drawing matrix (LLP 1056 D8).
    pub fn measure_text(&self, text: &str) -> Result<TextMetrics, DomException> {
        let g = self.g();
        let text = font::prepare_inline(text);
        let raw = g.measure_raw(text.as_str());
        let t = &g.state.text;
        Ok(font::metrics(&raw, t.align, t.baseline, g.rtl()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::list::{records, text_at};

    #[test]
    fn cached_font_records_follow_saved_text_state() {
        let ctx = Context2d::new();
        let family = "字".repeat(60);
        ctx.set_font(&format!("12px {family}, serif"));
        ctx.fill_text("a", 0., 0.).unwrap();
        ctx.save();
        ctx.set_font_variant_caps("small-caps");
        ctx.fill_text("b", 0., 0.).unwrap();
        ctx.restore();
        ctx.fill_text("c", 0., 0.).unwrap();
        let lists = ctx.take_lists();
        let fonts: Vec<_> = records(&lists[0])
            .unwrap()
            .into_iter()
            .filter(|r| r.op == Op::Font)
            .collect();
        assert_eq!(fonts.len(), 2);
        assert_eq!([fonts[0].at(4), fonts[1].at(4)], [0., 1.]);
        assert_eq!(text_at(&fonts[0], 9), format!("{family},serif"));
        assert_eq!(ctx.font_variant_caps(), "normal");
    }

    #[test]
    fn a_hot_font_and_dash_survive_palette_churn() {
        let c = Context2d::new();
        c.set_font("11px serif");
        c.set_line_dash(&[3., 4.]).unwrap();
        c.fill_text("a", 0., 0.).unwrap();
        let first = c.g().state.clone();
        c.set_line_dash(&[]).unwrap();
        for size in 12..28 {
            if size == 27 {
                c.set_font("11px serif");
                c.fill_text("a", 0., 0.).unwrap();
            }
            c.set_font(&format!("{size}px serif"));
            c.fill_text("b", 0., 0.).unwrap();
        }
        c.set_font("11px serif");
        c.fill_text("a", 0., 0.).unwrap();
        c.set_line_dash(&[3., 4.]).unwrap();
        let last = &c.g().state;
        assert!(Arc::ptr_eq(&first.text.font, &last.text.font));
        assert!(Arc::ptr_eq(
            first.font_sent.as_ref().unwrap(),
            last.font_sent.as_ref().unwrap()
        ));
        assert!(Arc::ptr_eq(
            first.dash.as_ref().unwrap(),
            last.dash.as_ref().unwrap()
        ));
    }
}
