//! Deterministic monospace text measurement and [`StyleProps`]-to-[`TextStyle`]/[`Paragraph`]
//! projection (`exact-kernel`-free, LLP 1053 G5).

use crate::generated::{OverflowWrap, StyleId, StyleMask, StyleProps, TextBoxTrim, WhiteSpace};
pub use exact_schema::text::{
    FontEdges, InlineBox, InlineEdges, Markup, MarkupAtoms, Paragraph, SymbolRequest, TextEdges,
    TextMetrics, TextRun, TextStyle,
};
pub use exact_schema::AxisOffer;
use std::sync::LazyLock;

/// Extract [`TextStyle`] and [`Paragraph`] values from [`StyleProps`] rows.
pub trait FromStyleRows: Sized {
    /// Extract from a single resolved [`StyleProps`].
    fn from_style(s: &StyleProps) -> Self;

    /// Extract row-by-row from `own` and ancestor rows supplied by `inherit`.
    fn from_rows(
        own: &StyleProps,
        inherit: impl FnOnce(StyleMask, &mut dyn FnMut(&StyleProps, StyleMask)),
    ) -> Self;
}

#[derive(Clone, Copy)]
struct TextRows {
    font_size: f32,
    font_weight: u16,
    font_style: crate::FontStyle,
    font_stretch: f32,
    font_variations: crate::style::FontVariations,
    font_optical_sizing: crate::FontOpticalSizing,
    font_family: u16,
    line_height: crate::LineHeight,
    letter_spacing: f32,
    font_variant_numeric: u8,
    font_variant_ligatures: u8,
    font_features: crate::style::FontFeatures,
}

impl TextRows {
    fn of(s: &StyleProps) -> Self {
        Self {
            font_size: s.font_size,
            font_weight: s.font_weight,
            font_style: s.font_style,
            font_stretch: s.font_stretch,
            font_variations: s.font_variation_settings,
            font_optical_sizing: s.font_optical_sizing,
            font_family: s.font_family,
            line_height: s.line_height,
            letter_spacing: s.letter_spacing,
            font_variant_numeric: s.font_variant_numeric,
            font_variant_ligatures: s.font_variant_ligatures,
            font_features: s.font_feature_settings,
        }
    }

    fn take(&mut self, s: &StyleProps, mask: StyleMask) {
        if mask.has(StyleId::FontSize) {
            self.font_size = s.font_size;
        }
        if mask.has(StyleId::FontWeight) {
            self.font_weight = s.font_weight;
        }
        if mask.has(StyleId::FontStyle) {
            self.font_style = s.font_style;
        }
        if mask.has(StyleId::FontStretch) {
            self.font_stretch = s.font_stretch;
        }
        if mask.has(StyleId::FontVariationSettings) {
            self.font_variations = s.font_variation_settings;
        }
        if mask.has(StyleId::FontOpticalSizing) {
            self.font_optical_sizing = s.font_optical_sizing;
        }
        if mask.has(StyleId::FontFamily) {
            self.font_family = s.font_family;
        }
        if mask.has(StyleId::LineHeight) {
            self.line_height = s.line_height;
        }
        if mask.has(StyleId::LetterSpacing) {
            self.letter_spacing = s.letter_spacing;
        }
        if mask.has(StyleId::FontVariantNumeric) {
            self.font_variant_numeric = s.font_variant_numeric;
        }
        if mask.has(StyleId::FontVariantLigatures) {
            self.font_variant_ligatures = s.font_variant_ligatures;
        }
        if mask.has(StyleId::FontFeatureSettings) {
            self.font_features = s.font_feature_settings;
        }
    }

    fn style(&self) -> TextStyle {
        TextStyle {
            font_size: self.font_size,
            font_weight: self.font_weight,
            font_style: self.font_style,
            font_stretch: self.font_stretch,
            font_variations: self.font_variations,
            font_optical_sizing: self.font_optical_sizing,
            font_family: self.font_family,
            line_height: self.line_height.resolve(self.font_size),
            letter_spacing: self.letter_spacing,
            font_variant_numeric: self.font_variant_numeric,
            font_variant_ligatures: self.font_variant_ligatures,
            font_features: self.font_features,
            bold_text: false,
        }
    }
}

const PARAGRAPH_ROWS: [StyleId; 11] = [
    StyleId::Direction,
    StyleId::TextAlign,
    StyleId::LineClamp,
    StyleId::TextOverflow,
    StyleId::OverflowWrap,
    StyleId::WhiteSpace,
    StyleId::TextWrapStyle,
    StyleId::TextIndent,
    StyleId::Hyphens,
    StyleId::TextBoxTrim,
    StyleId::TextBoxEdge,
];

struct ParagraphRows {
    direction: crate::Direction,
    text_align: crate::TextAlign,
    line_clamp: u32,
    text_overflow: crate::TextOverflow,
    overflow_wrap: OverflowWrap,
    white_space: WhiteSpace,
    text_wrap_style: crate::TextWrapStyle,
    text_indent: f32,
    hyphens: crate::Hyphens,
    text_box_trim: TextBoxTrim,
    text_box_edge: crate::TextBoxEdge,
}

impl ParagraphRows {
    fn of(s: &StyleProps) -> Self {
        Self {
            direction: s.direction,
            text_align: s.text_align,
            line_clamp: s.line_clamp,
            text_overflow: s.text_overflow,
            overflow_wrap: s.overflow_wrap,
            white_space: s.white_space,
            text_wrap_style: s.text_wrap_style,
            text_indent: s.text_indent,
            hyphens: s.hyphens,
            text_box_trim: s.text_box_trim,
            text_box_edge: s.text_box_edge,
        }
    }

    fn take(&mut self, s: &StyleProps, mask: StyleMask) {
        if mask.has(StyleId::Direction) {
            self.direction = s.direction;
        }
        if mask.has(StyleId::TextAlign) {
            self.text_align = s.text_align;
        }
        if mask.has(StyleId::LineClamp) {
            self.line_clamp = s.line_clamp;
        }
        if mask.has(StyleId::TextOverflow) {
            self.text_overflow = s.text_overflow;
        }
        if mask.has(StyleId::OverflowWrap) {
            self.overflow_wrap = s.overflow_wrap;
        }
        if mask.has(StyleId::WhiteSpace) {
            self.white_space = s.white_space;
        }
        if mask.has(StyleId::TextWrapStyle) {
            self.text_wrap_style = s.text_wrap_style;
        }
        if mask.has(StyleId::TextIndent) {
            self.text_indent = s.text_indent;
        }
        if mask.has(StyleId::Hyphens) {
            self.hyphens = s.hyphens;
        }
        if mask.has(StyleId::TextBoxTrim) {
            self.text_box_trim = s.text_box_trim;
        }
        if mask.has(StyleId::TextBoxEdge) {
            self.text_box_edge = s.text_box_edge;
        }
    }
}

static TEXT_ROWS_MASK: LazyLock<StyleMask> = LazyLock::new(|| {
    let mut rows = StyleMask::EMPTY;
    for id in TextStyle::ROWS {
        rows.set(id);
    }
    rows
});

static PARAGRAPH_ROWS_MASK: LazyLock<StyleMask> = LazyLock::new(|| {
    let mut rows = *TEXT_ROWS_MASK;
    for id in PARAGRAPH_ROWS {
        rows.set(id);
    }
    rows
});

impl FromStyleRows for TextStyle {
    fn from_rows(
        own: &StyleProps,
        inherit: impl FnOnce(StyleMask, &mut dyn FnMut(&StyleProps, StyleMask)),
    ) -> Self {
        let mut s = TextRows::of(own);
        inherit(*TEXT_ROWS_MASK, &mut |from, mask| s.take(from, mask));
        s.style()
    }

    fn from_style(s: &StyleProps) -> Self {
        TextRows::of(s).style()
    }
}

impl FromStyleRows for Paragraph {
    fn from_rows(
        own: &StyleProps,
        inherit: impl FnOnce(StyleMask, &mut dyn FnMut(&StyleProps, StyleMask)),
    ) -> Self {
        let mut t = TextRows::of(own);
        let mut p = ParagraphRows::of(own);
        inherit(*PARAGRAPH_ROWS_MASK, &mut |from, mask| {
            t.take(from, mask);
            p.take(from, mask);
        });
        Paragraph {
            markup: Markup::None,
            strut: t.style(),
            direction: p.direction,
            text_align: p.text_align.physical(p.direction),
            line_clamp: p.line_clamp,
            text_overflow: p.text_overflow,
            overflow_wrap: p.overflow_wrap,
            white_space: p.white_space,
            text_wrap_style: p.text_wrap_style,
            text_indent: p.text_indent,
            hyphens: p.hyphens,
            text_box_trim: p.text_box_trim,
            text_box_edge: p.text_box_edge,
        }
    }

    fn from_style(s: &StyleProps) -> Self {
        Paragraph {
            markup: Markup::None,
            strut: TextStyle::from_style(s),
            direction: s.direction,
            text_align: s.text_align.physical(s.direction),
            line_clamp: s.line_clamp,
            text_overflow: s.text_overflow,
            overflow_wrap: s.overflow_wrap,
            white_space: s.white_space,
            text_wrap_style: s.text_wrap_style,
            text_indent: s.text_indent,
            hyphens: s.hyphens,
            text_box_trim: s.text_box_trim,
            text_box_edge: s.text_box_edge,
        }
    }
}

/// Deterministic monospace reference text measurer (0.6 em advance, 1.2 em line height, 0.8 baseline).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Monospace {
    /// Glyph advance as a fraction of font size.
    pub advance_em: f32,
    /// Natural line height as a fraction of font size.
    pub line_height_em: f32,
    /// Baseline position as a fraction of line height.
    pub baseline_frac: f32,
}

impl Default for Monospace {
    fn default() -> Self {
        Self {
            advance_em: 0.6,
            line_height_em: 1.2,
            baseline_frac: 0.8,
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct MonoLine {
    width: f32,
    above: f32,
    below: f32,
}

fn runs_need_collapse(runs: &[TextRun<'_>]) -> bool {
    let mut seen_non_ws = false;
    let mut prev_space = false;
    for run in runs {
        for ch in run.text.chars() {
            match ch {
                '\t' | '\r' | '\n' => return true,
                ' ' => {
                    if !seen_non_ws || prev_space {
                        return true;
                    }
                    prev_space = true;
                }
                _ => {
                    seen_non_ws = true;
                    prev_space = false;
                }
            }
        }
    }
    prev_space
}

fn collapse_runs(runs: &[TextRun<'_>], white_space: WhiteSpace) -> Option<Vec<String>> {
    if matches!(white_space, WhiteSpace::Pre | WhiteSpace::PreWrap) {
        return None;
    }
    let keep_breaks = matches!(white_space, WhiteSpace::PreLine);
    if !runs_need_collapse(runs) {
        return None;
    }
    let mut out: Vec<String> = runs
        .iter()
        .map(|r| String::with_capacity(r.text.len()))
        .collect();
    let mut pending = None;
    let mut has_break = false;
    let mut previous = None;
    for (index, run) in runs.iter().enumerate() {
        for ch in run.text.chars() {
            if keep_breaks && ch == '\n' {
                out[index].push(ch);
                previous = None;
                pending = None;
                continue;
            }
            if matches!(ch, ' ' | '\t' | '\n' | '\r') {
                pending.get_or_insert(index);
                has_break |= ch == '\n';
                continue;
            }
            if let Some(first_run) = pending.take() {
                let beside_zwsp = has_break && (previous == Some('\u{200b}') || ch == '\u{200b}');
                if previous.is_some() && !beside_zwsp {
                    out[first_run].push(' ');
                }
                has_break = false;
            }
            out[index].push(ch);
            previous = Some(ch);
        }
    }
    Some(out)
}

struct PendingWord {
    width: f32,
    count: usize,
    inline: [f32; 64],
    overflow: Vec<f32>,
    track_glyphs: bool,
}

impl PendingWord {
    fn new(track_glyphs: bool) -> Self {
        Self {
            width: 0.0,
            count: 0,
            inline: [0.0; 64],
            overflow: Vec::new(),
            track_glyphs,
        }
    }

    #[inline]
    fn is_empty(&self) -> bool {
        self.count == 0
    }

    #[inline]
    fn push(&mut self, advance: f32) {
        self.width += advance;
        if self.track_glyphs {
            if self.count < self.inline.len() {
                self.inline[self.count] = advance;
            } else {
                self.overflow.push(advance);
            }
        }
        self.count += 1;
    }

    #[inline]
    fn clear(&mut self) {
        self.width = 0.0;
        self.count = 0;
        self.overflow.clear();
    }
}

struct LineAccum {
    empty: MonoLine,
    current: MonoLine,
    committed: usize,
    max_lines: usize,
    max_width: f32,
    grown: f32,
    first_baseline: Option<f32>,
    trailing_space: f32,
    limit: Option<f32>,
    breaks_words: bool,
}

impl LineAccum {
    fn new(empty: MonoLine, max_lines: usize, limit: Option<f32>, breaks_words: bool) -> Self {
        Self {
            empty,
            current: empty,
            committed: 0,
            max_lines,
            max_width: 0.0,
            grown: 0.0,
            first_baseline: None,
            trailing_space: 0.0,
            limit,
            breaks_words,
        }
    }

    #[inline]
    fn commit_current(&mut self) {
        if self.max_lines == 0 || self.committed < self.max_lines {
            if self.committed == 0 {
                self.first_baseline = Some(self.current.above);
            }
            self.max_width = self.max_width.max(self.current.width);
            self.grown +=
                (self.current.above - self.empty.above) + (self.current.below - self.empty.below);
            self.committed += 1;
        }
    }

    #[inline]
    fn push_line(&mut self, next: MonoLine) {
        self.commit_current();
        self.current = next;
    }

    #[inline]
    fn emit_break(&mut self) {
        self.push_line(self.empty);
        self.trailing_space = 0.0;
    }

    #[inline]
    fn emit_space(&mut self, width: f32) {
        if self.current.width > 0.0 {
            self.current.width += width;
            self.trailing_space += width;
        }
    }

    #[inline]
    fn emit_box(&mut self, width: f32, above: f32, below: f32) {
        if self
            .limit
            .is_some_and(|max| self.current.width > 0.0 && self.current.width + width > max)
        {
            self.current.width -= self.trailing_space;
            self.push_line(self.empty);
        }
        self.trailing_space = 0.0;
        self.current.width += width;
        self.current.above = self.current.above.max(above);
        self.current.below = self.current.below.max(below);
    }

    #[inline]
    fn flush_word(&mut self, word: &mut PendingWord) {
        if word.is_empty() {
            return;
        }
        let word_w = word.width;
        if self
            .limit
            .is_some_and(|max| self.current.width > 0.0 && self.current.width + word_w > max)
        {
            self.current.width -= self.trailing_space;
            self.push_line(self.empty);
        }
        self.trailing_space = 0.0;
        if self.breaks_words && self.limit.is_some_and(|max| word_w > max) {
            let max = self.limit.expect("checked");
            let inline_len = word.count.min(word.inline.len());
            for &advance in word.inline[..inline_len].iter().chain(word.overflow.iter()) {
                if self.current.width > 0.0 && self.current.width + advance > max {
                    self.push_line(MonoLine {
                        width: advance,
                        ..self.empty
                    });
                } else {
                    self.current.width += advance;
                }
            }
        } else {
            self.current.width += word_w;
        }
        word.clear();
    }

    fn finish(mut self, line_height: f32) -> TextMetrics {
        self.current.width -= self.trailing_space;
        self.commit_current();
        let height = line_height * self.committed as f32 + self.grown;
        TextMetrics {
            width: self.max_width,
            height,
            pending: false,
            first_baseline: self.first_baseline,
        }
    }
}

impl Monospace {
    fn line_height(&self, style: &TextStyle) -> f32 {
        style
            .line_height
            .unwrap_or(style.font_size * self.line_height_em)
    }

    fn advance(&self, style: &TextStyle) -> f32 {
        style.font_size * self.advance_em + style.letter_spacing
    }

    fn edges(&self, style: &TextStyle) -> FontEdges {
        let line = self.line_height(style);
        FontEdges {
            ascent: line * self.baseline_frac,
            descent: line * (1.0 - self.baseline_frac),
            x_height: style.font_size * 0.5,
        }
    }

    /// Measure a paragraph of styled text runs under a width offer.
    pub fn measure(
        &self,
        runs: &[TextRun<'_>],
        paragraph: &Paragraph,
        width: AxisOffer,
    ) -> TextMetrics {
        let metrics = self.measure_lines(runs, paragraph, width);
        self.trim(runs, paragraph, metrics)
    }

    fn trim(&self, runs: &[TextRun<'_>], p: &Paragraph, metrics: TextMetrics) -> TextMetrics {
        let Some(baseline) = metrics.first_baseline else {
            return metrics;
        };
        if p.text_box_trim == TextBoxTrim::None {
            return metrics;
        }
        let mut line = self.line_height(&p.strut);
        let size = p.strut.font_size;
        for run in runs {
            line = line.max(self.line_height(&run.style));
        }
        let last = metrics.height - line + line * self.baseline_frac;
        let edges = TextEdges {
            text_over: 0.0,
            cap_over: baseline - 0.7 * size,
            ex_over: baseline - 0.5 * size,
            alphabetic_under: last,
            text_under: metrics.height,
        };
        p.trimmed(metrics, edges).1
    }

    fn measure_lines(
        &self,
        runs: &[TextRun<'_>],
        paragraph: &Paragraph,
        width: AxisOffer,
    ) -> TextMetrics {
        let collapsed = collapse_runs(runs, paragraph.white_space);
        let mut line_height = self.line_height(&paragraph.strut);
        for run in runs {
            if run.inline.is_none() {
                line_height = line_height.max(self.line_height(&run.style));
            }
        }
        let wraps = !matches!(paragraph.white_space, WhiteSpace::Nowrap | WhiteSpace::Pre);
        let limit = match width {
            _ if !wraps => None,
            AxisOffer::Definite(w) => Some(w.max(0.0)),
            AxisOffer::MaxContent => None,
            AxisOffer::MinContent => Some(0.0),
        };
        let breaks_words = paragraph.overflow_wrap != OverflowWrap::Normal
            && (!matches!(width, AxisOffer::MinContent)
                || paragraph.overflow_wrap == OverflowWrap::Anywhere);
        let empty = MonoLine {
            width: 0.0,
            above: line_height * self.baseline_frac,
            below: line_height * (1.0 - self.baseline_frac),
        };
        let mut accum = LineAccum::new(empty, paragraph.line_clamp as usize, limit, breaks_words);
        let mut pending_word = PendingWord::new(breaks_words && limit.is_some());
        let mut any_text = false;
        for (index, run) in runs.iter().enumerate() {
            if let Some(b) = run.inline {
                any_text = true;
                accum.flush_word(&mut pending_word);
                let above = b.ascent(self.edges(&run.style));
                accum.emit_box(b.width, above, b.height - above);
                continue;
            }
            let text = collapsed.as_ref().map_or(&*run.text, |c| c[index].as_str());
            if text.is_empty() {
                continue;
            }
            any_text = true;
            let base_advance = self.advance(&run.style);
            for (i, ch) in text.char_indices() {
                let mut advance = base_advance;
                if i == 0 {
                    advance += run.edges.start;
                }
                if i + ch.len_utf8() == text.len() {
                    advance += run.edges.end;
                }
                if ch == '\n' {
                    accum.flush_word(&mut pending_word);
                    accum.emit_break();
                } else if ch.is_whitespace() {
                    accum.flush_word(&mut pending_word);
                    accum.emit_space(advance);
                } else {
                    pending_word.push(advance);
                }
            }
        }
        accum.flush_word(&mut pending_word);
        if !any_text {
            return TextMetrics::default();
        }
        accum.finish(line_height)
    }
}
