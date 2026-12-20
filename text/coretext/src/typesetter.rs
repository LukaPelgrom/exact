//! Core Text's typesetter as the breaker (LLP 1186 §5.7): it ends each line,
//! and the adapter returns the engine's line record. What Core Text cannot be
//! told is done around it or refused by name (the table of §5.7).
use crate::{
    ffi::*,
    shaper::{attributed, monotone, run_pen},
    FastHashMap, Fonts,
};
use exact_layout::{
    Direction, FontId, Glyph, LayoutPoint, LayoutUnit, LineBreak, LineTextRange, Rounding,
    TextAlign, TextStyle, TextWrap, UnicodeBidi, WhiteSpace, WordBreak, Writing,
};
use exact_text::{
    items::{Flow, Items},
    lines::{following, Exclusions, Line, PlacedGlyph, PlacedTextRange, Settings},
    shaping::hidden,
    whitespace::{self, Trailing},
};
use exact_text_typeset::{ParagraphLines, Refusal, Typesetter};
use std::{
    cell::{RefCell, RefMut},
    rc::Rc,
};

#[derive(Default)]
struct LineScratch {
    glyphs: Vec<CGGlyph>,
    positions: Vec<CGPoint>,
    advances: Vec<CGSize>,
    indices: Vec<CFIndex>,
    clusters: Vec<u32>,
    starts: Vec<usize>,
    placed: Vec<(f64, f64, bool)>,
}

impl LineScratch {
    fn copy(&mut self, run: &CtRun) {
        run.copy_into(
            &mut self.glyphs,
            &mut self.positions,
            &mut self.advances,
            &mut self.indices,
        );
    }

    fn visit(&mut self, runs: &[Borrowed<'_, CtRun>], mut f: impl FnMut(&CtRun, &Self)) {
        for run in runs {
            if run.font().is_some() {
                self.copy(run);
                f(run, self);
            }
        }
    }
}

/// The platform's breaker over a session's font catalogue, which the
/// paragraphs it makes share.
#[derive(Default)]
pub struct CoreTextTypesetter {
    fonts: Rc<RefCell<Fonts>>,
    scratch: Rc<RefCell<LineScratch>>,
    space_advances: RefCell<FastHashMap<FontId, f64>>,
    default_opts: Option<CfDictionary>,
    paragraph_styles: Vec<(bool, u64, CtParagraphStyle)>,
}

#[derive(Clone, Copy, PartialEq)]
enum Wrap {
    /// `CTTypesetterSuggestLineBreak`: the platform's word wrapping, which
    /// breaks a word wider than the line at a cluster.
    Word,
    /// `CTTypesetterSuggestClusterBreak`.
    Cluster,
    /// A line ends only at a forced break.
    Never,
}

/// A paragraph as Core Text reads it.
struct Text {
    wrap: Wrap,
    flow: Flow,
    utf16: Utf16,
    string: CfAttributedString,
    /// By style: the face's ascent and descent, each rounded to a whole
    /// pixel, and its leading, which is how the platform's text stack
    /// measures a line of that face.
    metrics: Vec<[f64; 3]>,
    /// The paragraph's styles, which decide where a soft hyphen shows.
    styles: Vec<TextStyle>,
}

struct Paragraph {
    fonts: Rc<RefCell<Fonts>>,
    scratch: Rc<RefCell<LineScratch>>,
    text: Text,
    typesetter: CtTypesetter,
    trailing: Trailing,
    /// Whether a space that begins a line is removed (CSS Text 3 §4.1.2).
    collapses: bool,
    align: TextAlign,
    direction: Direction,
    width: f64,
    indent: f64,
    line_height: Option<f64>,
    start: CFIndex,
    block: LayoutUnit,
}

/// The platform's own fit allowance: TextKit 2 lays a line that passes its
/// container by up to this much, in pixels, and no further (LLP 1186 §5.7).
const ALLOWANCE: f64 = 0.001;

fn unit(px: f64, rounding: Rounding) -> LayoutUnit {
    LayoutUnit::saturating_from_f64(px, rounding).unwrap_or(LayoutUnit::MAX)
}

/// How the paragraph wraps, or the property the typesetter cannot honour.
fn wrap(styles: &[TextStyle], direction: Direction) -> Result<Wrap, Refusal> {
    let mut wrap = None;
    let writing = Writing {
        direction,
        ..Default::default()
    };
    for style in styles {
        if let Some(name) = style
            .properties
            .as_ref()
            .and_then(|p| p.unsupported_measurement(style, writing))
        {
            return Err(Refusal(name));
        }
        let this = match (style.line_break, style.word_break) {
            (LineBreak::Loose | LineBreak::Normal | LineBreak::Strict, _) => {
                return Err(Refusal("line-break"))
            }
            (_, WordBreak::KeepAll) => return Err(Refusal("word-break: keep-all")),
            _ if style.text_wrap == TextWrap::Balance => return Err(Refusal("text-wrap: balance")),
            _ if style.white_space == WhiteSpace::BreakSpaces => {
                return Err(Refusal("white-space: break-spaces"))
            }
            _ if !whitespace::wraps(style.white_space) || style.text_wrap == TextWrap::Nowrap => {
                Wrap::Never
            }
            (LineBreak::Anywhere, _) | (_, WordBreak::BreakAll) => Wrap::Cluster,
            _ => Wrap::Word,
        };
        if style.letter_spacing != LayoutUnit::ZERO || style.word_spacing != LayoutUnit::ZERO {
            return Err(Refusal("letter-spacing"));
        }
        if wrap.is_some_and(|wrap| wrap != this)
            || style.white_space != styles[0].white_space
            || style.line_height != styles[0].line_height
        {
            return Err(Refusal("mixed wrapping in one paragraph"));
        }
        wrap = Some(this);
    }
    match styles[0].unicode_bidi {
        UnicodeBidi::Normal | UnicodeBidi::Embed | UnicodeBidi::Isolate => (),
        _ => return Err(Refusal("unicode-bidi")),
    }
    if styles[0].text_align == TextAlign::Justify {
        return Err(Refusal("text-align: justify"));
    }
    Ok(wrap.unwrap_or(Wrap::Word))
}

fn whole(length: usize) -> CFRange {
    CFRange {
        location: 0,
        length: length as CFIndex,
    }
}

impl CoreTextTypesetter {
    /// The session's catalogue: its faces by name, its languages by tag.
    pub fn fonts(&self) -> RefMut<'_, Fonts> {
        // A caller can replace the catalogue or change a custom font stack.
        self.space_advances.borrow_mut().clear();
        self.fonts.borrow_mut()
    }

    /// The attributed string a paragraph's lines are broken from, for a
    /// reader that lays the same string out another way.
    pub fn attributed_string(
        &mut self,
        items: &Items,
        styles: &[TextStyle],
        settings: &Settings,
    ) -> Result<CfAttributedString, Refusal> {
        Ok(self.text(items, styles, settings)?.string)
    }

    fn text(
        &mut self,
        items: &Items,
        styles: &[TextStyle],
        settings: &Settings,
    ) -> Result<Text, Refusal> {
        let wrap = wrap(styles, settings.direction)?;
        // White-space collapsing is CSS's, done once by the engine's rule.
        let flow = whitespace::phase_one(items, styles);
        if !flow.edges.is_empty() {
            return Err(Refusal("inline box"));
        }
        let mut utf16 = Utf16::new(&flow.text);
        for cell in &flow.cells {
            if cell.is_atomic() || cell.is_empty_inline() {
                return Err(Refusal("inline box"));
            }
            // Core Text ends a line and a bidi paragraph at a line feed.
            if cell.is_forced_break() {
                let unit = utf16.unit(cell.byte()) as usize;
                utf16.units[unit] = 0x0a;
            }
        }
        let face = |style: &TextStyle| style.font.font.at_size(style.font.size);
        let mut string = CfMutableAttributedString::new(&utf16.units);
        let units = |range: std::ops::Range<usize>| {
            let location = utf16.unit(range.start);
            CFRange {
                location,
                length: utf16.unit(range.end) - location,
            }
        };
        let mut fonts = self.fonts.borrow_mut();
        let mut start = 0;
        while start < flow.cells.len() {
            let style = flow.style(start);
            let same = (start..flow.cells.len()).take_while(|&i| flow.style(i) == style);
            let end = if styles.len() == 1 {
                flow.cells.len()
            } else {
                start + same.count()
            };
            let range = units(flow.byte(start)..flow.byte(end));
            let (font, tag) = fonts.font_and_lang(face(&styles[style]), styles[style].lang);
            string.set_font(range, font);
            if let Some(tag) = tag {
                string.set_language(range, tag);
            }
            start = end;
        }
        let metrics = styles
            .iter()
            .map(|style| {
                let f = fonts.metrics(face(style));
                let whole = |v: f32| (f64::from(v) + 0.5).floor();
                [whole(f.ascent), whole(f.descent), f.line_gap.into()]
            })
            .collect();
        drop(fonts);
        // CSS tab stops are multiples of `tab-size` spaces of the container's
        // face, with no authored stops (CSS Text 3 §4.2).
        let interval = settings.tab_size * self.space_advance(face(&styles[0]));
        let (rtl, key) = (settings.direction == Direction::Rtl, interval.to_bits());
        let styles_cache = &mut self.paragraph_styles;
        let pos = styles_cache
            .iter()
            .position(|&(r, k, _)| r == rtl && k == key)
            .unwrap_or_else(|| {
                if styles_cache.len() >= 8 {
                    styles_cache.clear();
                }
                styles_cache.push((rtl, key, CtParagraphStyle::new(rtl, interval)));
                styles_cache.len() - 1
            });
        string.set_paragraph_style(units(0..flow.text.len()), &styles_cache[pos].2);
        let string = string.freeze();
        Ok(Text {
            wrap,
            flow,
            utf16,
            string,
            metrics,
            styles: styles.to_vec(),
        })
    }

    fn default_opts(&mut self) -> &CfDictionary {
        self.default_opts
            .get_or_insert_with(|| CtTypesetter::options(None))
    }

    /// The advance of a space in `font`, the unit of a tab stop.
    fn space_advance(&mut self, font: FontId) -> f64 {
        if let Some(&width) = self.space_advances.get_mut().get(&font) {
            return width;
        }
        let string = attributed(&[0x20], self.fonts.borrow_mut().font(font), None);
        let width = CtTypesetter::with_options(&string, self.default_opts())
            .line(whole(1), 0.)
            .expect("a line")
            .width();
        self.space_advances.get_mut().insert(font, width);
        width
    }
}

impl Typesetter for CoreTextTypesetter {
    fn paragraph(
        &mut self,
        items: &Items,
        styles: &[TextStyle],
        settings: &Settings,
    ) -> Result<Box<dyn ParagraphLines>, Refusal> {
        let text = self.text(items, styles, settings)?;
        Ok(Box::new(Paragraph {
            typesetter: CtTypesetter::with_options(&text.string, self.default_opts()),
            fonts: self.fonts.clone(),
            scratch: self.scratch.clone(),
            text,
            trailing: whitespace::phase_two(styles[0].white_space),
            collapses: whitespace::collapses(styles[0].white_space),
            align: styles[0].text_align,
            direction: settings.direction,
            width: settings.width.to_f64(),
            indent: settings.indent.to_f64(),
            line_height: styles[0].line_height.map(LayoutUnit::to_f64),
            start: 0,
            block: LayoutUnit::ZERO,
        }))
    }
}

impl Paragraph {
    /// The soft hyphen whose glyph a line of `cells` that ends a soft wrap
    /// shows: its last cell, or one that only spaces follow on the line
    /// where the engine's rule shows it, given the line's advance through
    /// those spaces and its offer. The paragraph has no inline boxes and no
    /// places, so no cell stands outside line breaking.
    fn discretionary(
        &self,
        cells: std::ops::Range<usize>,
        through: f64,
        available: f64,
    ) -> Option<usize> {
        let (flow, utf16, styles) = (&self.text.flow, &self.text.utf16, &self.text.styles);
        let soft = |cell: usize| flow.cells[cell].is_soft_hyphen();
        if cells.end > cells.start && soft(cells.end - 1) {
            return Some(cells.end - 1);
        }
        let spaces = flow.cells[cells.clone()].iter().rev();
        let last = cells.end - spaces.take_while(|c| c.ch() == ' ').count();
        let cell = last
            .checked_sub(1)
            .filter(|c| *c >= cells.start && soft(*c))?;
        // The direction Core Text resolves for the spaces and the word after
        // them, which the rule reads as their levels.
        let more = flow.cells[cells.end..].iter().take_while(|c| c.ch() == ' ');
        let after = (cells.end + more.count() + 1).min(flow.cells.len());
        let mut levels = vec![None; flow.cells.len()];
        let start = utf16.unit(flow.byte(cell));
        let range = CFRange {
            location: start,
            length: utf16.unit(flow.byte(after)) - start,
        };
        if let Some(line) = self.typesetter.line(range, 0.) {
            self.scratch
                .borrow_mut()
                .visit(&line.glyph_runs(), |run, s| {
                    let rtl = u8::from(run.rtl());
                    for &index in &s.indices {
                        levels[flow.index(utf16.byte(index))] = Some(rtl);
                    }
                });
        }
        let (end, why) = following(flow, styles, &levels, cell)?;
        (end >= cells.end && why.shows(through, available)).then_some(cell)
    }

    // Set a soft hyphen with its preceding letter in the last run's face.
    // If the face lacks a hyphen, use the authored face for the hyphen alone.
    fn hyphen(
        &mut self,
        runs: &[Borrowed<'_, CtRun>],
        before: char,
        authored: FontId,
    ) -> (u32, FontId, f64) {
        let mut guard = self.scratch.borrow_mut();
        let s = &mut *guard;
        let Some(last_font) = runs.iter().rev().find_map(|run| {
            let ct = run.font()?;
            s.copy(run);
            (!s.glyphs.is_empty()).then_some(ct)
        }) else {
            return (0, FontId(0), 0.);
        };
        drop(guard);
        let font = self.fonts.borrow_mut().intern(&last_font);
        let mut buf = [0u16; 3];
        let alone = before.encode_utf16(&mut buf).len();
        let set = |font: &CtFont, units: &[u16]| {
            let string = attributed(units, font, None);
            let line = CtTypesetter::new(&string, None).line(whole(units.len()), 0.)?;
            let runs = line.runs();
            let own = runs.iter().all(|r| r.font.same(font));
            // In a right-to-left run the hyphen can precede its letter visually.
            let unit = units.len() as CFIndex - 1;
            let glyph = runs.iter().find_map(|r| {
                r.glyphs
                    .get(r.indices.iter().position(|&i| i == unit)?)
                    .copied()
            });
            Some((glyph.filter(|_| own), line.width()))
        };
        if let Some((_, width)) = set(&last_font, &buf[..alone]) {
            for h in [0x2010, 0x2d] {
                buf[alone] = h;
                if let Some((Some(glyph), both)) = set(&last_font, &buf[..alone + 1]) {
                    return (glyph.into(), font, both - width);
                }
            }
        }
        let fonts = &mut *self.fonts.borrow_mut();
        let face = fonts.font(authored);
        for h in [0x2010, 0x2d] {
            if let Some((Some(glyph), width)) = set(face, &[h]) {
                return (glyph.into(), authored, width);
            }
        }
        (0, font, 0.)
    }

    /// The line from `self.start` in a segment `available` wide starting at
    /// `left`, and whether it fits the segment. The typesetter is offered
    /// the segment, or `ask` after `tries` lines that did not fit it, and
    /// the line ends at `limit` at the latest.
    fn line(
        &mut self,
        left: f64,
        available: f64,
        ask: Option<f64>,
        tries: u8,
        limit: Option<CFIndex>,
    ) -> (Line, bool) {
        let (flow, utf16) = (&self.text.flow, &self.text.utf16);
        let rtl = self.direction == Direction::Rtl;
        let indent = if self.start == 0 { self.indent } else { 0. };
        let width = (available - indent).max(0.);
        // Tab stops are measured from the container's start edge.
        let offset = if rtl { indent } else { left + indent };
        let (length, typesetter, from) =
            (utf16.units.len() as CFIndex, &self.typesetter, self.start);
        // Remove leading collapsible spaces unless the line is entirely spaces.
        let spaces = utf16.units[from as usize..]
            .iter()
            .take_while(|&&u| self.collapses && u == 0x20)
            .count() as CFIndex;
        let start = if from + spaces < length {
            from + spaces
        } else {
            from
        };
        let ask = ask.unwrap_or(width + ALLOWANCE);
        let count = match self.text.wrap {
            Wrap::Word => typesetter.suggest_line_break(start, ask, offset),
            Wrap::Cluster => typesetter.suggest_cluster_break(start, ask, offset),
            Wrap::Never => utf16.units[start as usize..]
                .iter()
                .position(|&unit| unit == 0x0a)
                .map_or(length - start, |i| i as CFIndex + 1),
        };
        let mut end = start + count.clamp(1, length - start);
        let hard = |end: CFIndex| flow.cells[flow.index(utf16.byte(end - 1))].is_forced_break();
        // Spaces belong to this line unless a forced break precedes them.
        while self.text.wrap != Wrap::Never
            && self.trailing != Trailing::Keep
            && utf16.units.get(end as usize) == Some(&0x20)
            && !hard(end)
        {
            end += 1;
        }
        let end = end.min(limit.unwrap_or(end));
        let range = CFRange {
            location: start,
            length: end - start,
        };
        let line = typesetter.line(range, offset).expect("a line");
        let advance = line.width();
        let glyph_runs = line.glyph_runs();
        let bytes = utf16.byte(from)..utf16.byte(end);
        let cells = flow.index(bytes.start)..flow.index(bytes.end);
        let forced = flow.cells[cells.end - 1].is_forced_break();
        let blank = flow.cells[cells.clone()]
            .iter()
            .rev()
            .take_while(|c| c.ch() == ' ' || c.is_tab())
            .count();
        let tabbed = flow.cells[cells.end - blank..cells.end]
            .iter()
            .any(|c| c.is_tab());
        // A trailing tab whose stop lies past the offer starts the next line.
        if limit.is_none() && self.text.wrap != Wrap::Never && tabbed {
            let first = utf16.unit(flow.byte(cells.end - blank));
            let mut past: Option<CFIndex> = None;
            self.scratch.borrow_mut().visit(&glyph_runs, |_, s| {
                for i in 0..s.indices.len() {
                    let index = s.indices[i];
                    if index >= first
                        && utf16.units[index as usize] == 0x09
                        && s.positions[i].x + s.advances[i].width > width + ALLOWANCE
                    {
                        past = Some(past.map_or(index, |p| p.min(index)));
                    }
                }
            });
            if let Some(tab) = past.filter(|tab| *tab > start) {
                return self.line(left, available, Some(ask), tries, Some(tab));
            }
        }
        // White space that ends a line takes no part in its fit. It is
        // removed or hangs. On the last line of the paragraph and on a line
        // a forced break ends, preserved spaces hang only as far as they do
        // not fit (CSS Text 3 §4.1.3): the part that fits is `retained`, and
        // takes part in the line's alignment and not in its used width.
        let last = forced || end == length;
        let space = line.trailing_whitespace_width();
        let ink = advance - space;
        let (mut used, trailing, retained, held) = match self.trailing {
            Trailing::Keep => (advance, 0., 0., 0.),
            Trailing::Hang if last => (ink, space, space.min((width - ink).max(0.)), space),
            _ => (ink, space, 0., 0.),
        };
        // The first byte of the removed white space, which has no glyph.
        let spaces = flow.cells[cells.clone()]
            .iter()
            .rev()
            .take_while(|c| c.ch() == ' ' || c.is_forced_break())
            .count();
        let visible = if self.trailing == Trailing::Remove {
            flow.byte(cells.end - spaces)
        } else {
            bytes.end
        };
        // Core Text ends a line at a soft hyphen and draws nothing for it;
        // the line shows its face's hyphen where the engine's rule takes a
        // discretionary break at the end Core Text chose: at the soft hyphen,
        // or after the spaces that follow it where the word goes on in the
        // same text item, or where a separate hanging item would overflow.
        let hangs = self.trailing == Trailing::Hang && trailing > 0.;
        let soft = (!forced && bytes.end < flow.text.len())
            .then(|| {
                let through = unit(ink, Rounding::Ceil).to_f64()
                    + if hangs {
                        unit(trailing, Rounding::Trunc).to_f64()
                    } else {
                        0.
                    };
                self.discretionary(cells.clone(), through, width)
            })
            .flatten();
        let hyphen = soft.map(|cell| {
            let before = self.text.flow.cells[cell.max(cells.start + 1) - 1].ch();
            let style = &self.text.styles[self.text.flow.style(cell)];
            let authored = style.font.font.at_size(style.font.size);
            self.hyphen(&glyph_runs, before, authored)
        });
        let hyphen_advance = hyphen.map_or(0., |hyphen| hyphen.2);
        used += hyphen_advance;
        // The typesetter suggests a break from the paragraph's advances, and
        // the line it then makes can be wider: punctuation at a line's edge
        // is set differently, and a hyphen is added. The platform's text
        // stack lays the longest line that fits, so the typesetter is asked
        // for the break before this one: at this line's advances less half
        // its last cluster's.
        let over = ink + hyphen_advance - (width + ALLOWANCE);
        let Text { flow, utf16, .. } = &self.text;
        if over > 0. && tries < 8 && self.text.wrap != Wrap::Never && end - start > 1 {
            let trim = flow.byte(cells.end - spaces);
            let (mut sum, mut last) = (0., (0, 0.));
            self.scratch.borrow_mut().visit(&glyph_runs, |_, s| {
                for (&index, adv) in s.indices.iter().zip(&s.advances) {
                    if utf16.byte(index) < trim {
                        sum += adv.width;
                        if index > last.0 {
                            last = (index, 0.);
                        }
                        if index == last.0 {
                            last.1 += adv.width;
                        }
                    }
                }
            });
            let shorter = (sum - last.1 / 2.).min(ask - over);
            if shorter > 0. {
                return self.line(left, available, Some(shorter), tries + 1, limit);
            }
        }
        let fits = over <= 0.;
        let (flow, utf16, metrics) = (&self.text.flow, &self.text.utf16, &self.text.metrics);
        // The line's box is the tallest of its authored faces, as the
        // platform's text stack measures them; a face Core Text substitutes
        // does not grow it.
        let mut face = metrics[0];
        if metrics.len() > 1 {
            for idx in cells.clone() {
                for (line, style) in face.iter_mut().zip(metrics[flow.style(idx)]) {
                    *line = line.max(style);
                }
            }
        }
        let [ascent, descent, leading] = face;
        // An authored line height splits its leading above and below (CSS 2
        // §10.8.1); the platform's own puts a face's leading below the line.
        let (height, baseline) = match self.line_height {
            Some(height) => (height, (height - ascent - descent) / 2. + ascent),
            None => (ascent + descent + leading, ascent),
        };
        let free = (width - used - retained).max(0.);
        let factor = match (self.align, rtl) {
            (TextAlign::Left, _) | (TextAlign::Start, false) | (TextAlign::End, true) => 0.,
            (TextAlign::Center, _) => 0.5,
            _ => 1.,
        };
        let origin = left + if rtl { 0. } else { indent } + free * factor;
        let mut scratch_guard = self.scratch.borrow_mut();
        let scratch = &mut *scratch_guard;
        // Core Text places the white space that ends a right-to-left line at
        // either end of it; `lead` is where its text begins there.
        let lead = if rtl {
            let trim = flow.byte(cells.end - spaces);
            let mut min_x: Option<f64> = None;
            scratch.visit(&glyph_runs, |_, s| {
                for (&index, pos) in s.indices.iter().zip(&s.positions) {
                    if utf16.byte(index) < trim {
                        min_x = Some(min_x.map_or(pos.x, |m| m.min(pos.x)));
                    }
                }
            });
            min_x.unwrap_or(0.)
        } else {
            0.
        };
        let before = if hyphen.is_some() { 0. } else { retained };
        let shift = origin - lead + if rtl { before } else { 0. };
        let baseline = unit(baseline, Rounding::Trunc);
        let shown = soft.map(|cell| flow.byte(cell));
        let (mut glyphs, mut glyphless, mut next_pen) = (Vec::new(), Vec::new(), None);
        scratch.placed.clear();
        let mut fonts = self.fonts.borrow_mut();
        let last_run = glyph_runs.len().saturating_sub(1);
        for (r_idx, run) in glyph_runs.iter().enumerate() {
            let Some(ct_font) = run.font() else { continue };
            scratch.copy(run);
            let font = fonts.intern(&ct_font);
            let run_rtl = run.rtl();
            let (mut pen, run_lead) = run_pen(
                run.width(),
                &scratch.advances,
                &scratch.positions,
                &mut next_pen,
            );
            scratch.clusters.clear();
            scratch
                .clusters
                .extend(scratch.indices.iter().map(|&i| utf16.byte(i) as u32));
            monotone(&mut scratch.clusters, run_rtl, |c| c);
            if r_idx == last_run {
                glyphs.reserve_exact(scratch.glyphs.len());
            } else {
                glyphs.reserve(scratch.glyphs.len());
            }
            for i in 0..scratch.glyphs.len() {
                let advance = scratch.advances[i].width + if i == 0 { run_lead } else { 0. };
                let own = utf16.byte(scratch.indices[i]);
                let cell = flow.cells[flow.index(own)];
                if cell.is_glyphless_interval() {
                    glyphless.push((own, shift + pen, advance));
                }
                if own < visible && cell.is_text() && !hidden(cell.ch()) {
                    let inline = if hyphen.is_some() {
                        scratch.placed.push((shift + pen, advance, run_rtl));
                        LayoutUnit::ZERO
                    } else {
                        unit(shift + pen, Rounding::Trunc)
                    };
                    glyphs.push(PlacedGlyph {
                        glyph: Glyph {
                            id: scratch.glyphs[i].into(),
                            advance: advance as f32,
                            x_offset: (scratch.positions[i].x - pen) as f32,
                            y_offset: scratch.positions[i].y as f32,
                            cluster: scratch.clusters[i],
                        },
                        source: 0..0,
                        font,
                        inline,
                        baseline,
                    });
                }
                pen += advance;
            }
        }
        drop(fonts);
        // A cluster ends at the next cluster, glyphless interval, visible
        // hyphen or start of the trimmed whitespace, whichever comes first.
        scratch.starts.clear();
        let mut has_glyphless = !glyphless.is_empty();
        let mut push_start = |v: usize| {
            if scratch.starts.last() != Some(&v) {
                scratch.starts.push(v);
            }
        };
        for g in &glyphs {
            push_start(g.glyph.cluster as usize);
        }
        for cell in &flow.cells[cells.clone()] {
            if cell.is_glyphless_interval() {
                has_glyphless = true;
                push_start(cell.byte());
            }
        }
        if let Some(s) = shown {
            push_start(s);
        }
        if !scratch.starts.is_sorted() {
            scratch.starts.sort_unstable();
            scratch.starts.dedup();
        }
        let mut s_idx = 0;
        for glyph in &mut glyphs {
            let cluster = glyph.glyph.cluster as usize;
            if scratch.starts.get(s_idx) != Some(&cluster) {
                s_idx = if scratch.starts.get(s_idx + 1) == Some(&cluster) {
                    s_idx + 1
                } else {
                    scratch.starts.partition_point(|&s| s < cluster)
                };
            }
            let end = scratch
                .starts
                .get(s_idx + 1)
                .map_or(visible, |&s| visible.min(s));
            let first = flow.index(cluster);
            let last = flow.index(end).max(first + 1) - 1;
            glyph.source = flow.source(first).start..flow.source(last).end;
        }
        // Insert the hyphen beside its letter in visual order. In a
        // right-to-left run the letter itself must move to make room.
        if let Some(((id, font, advance), idx)) = hyphen.zip(soft) {
            let letter = shown.and_then(|at| {
                glyphs
                    .iter()
                    .map(|g| g.glyph.cluster as usize)
                    .filter(|&c| c < at)
                    .max()
            });
            let (mut backward, mut at) = (None, if rtl { origin } else { origin + used - advance });
            for (g, &(x, a, g_rtl)) in glyphs.iter().zip(&scratch.placed) {
                if Some(g.glyph.cluster as usize) == letter {
                    at = match backward {
                        None => {
                            backward = Some(g_rtl);
                            if g_rtl {
                                x
                            } else {
                                x + a
                            }
                        }
                        Some(true) => at.min(x),
                        Some(false) => at.max(x + a),
                    };
                }
            }
            let past = |x: f64, of_letter: bool| {
                x + if x >= at - 1e-6 && (!of_letter || backward == Some(true)) {
                    advance
                } else {
                    0.
                }
            };
            for (g, &(x, ..)) in glyphs.iter_mut().zip(&scratch.placed) {
                let of_letter = Some(g.glyph.cluster as usize) == letter;
                g.inline = unit(past(x, of_letter), Rounding::Trunc);
            }
            for item in &mut glyphless {
                item.1 = past(item.1, false);
            }
            let cell = flow.cells[idx];
            let hyphen = PlacedGlyph {
                glyph: Glyph {
                    id,
                    advance: advance as f32,
                    x_offset: 0.,
                    y_offset: 0.,
                    cluster: cell.byte() as u32,
                },
                source: flow.source(idx),
                font,
                inline: unit(at, Rounding::Trunc),
                baseline,
            };
            glyphs.insert(
                glyphs.partition_point(|g| g.inline <= hyphen.inline),
                hyphen,
            );
        }
        // Starts span the whole line even when every individual run is short.
        if scratch.glyphs.capacity() > 256
            || scratch.starts.capacity() > 256
            || scratch.placed.capacity() > 64
        {
            *scratch = LineScratch::default();
        }
        drop(scratch_guard);
        let mut intervals = Vec::new();
        if has_glyphless {
            let (mut text_ranges, mut end) = (Vec::new(), if rtl { origin + used } else { origin });
            for idx in cells.clone() {
                let (cell, cell_source) = (flow.cells[idx], flow.source(idx));
                let cell_byte = cell.byte();
                let mk = |x, width| LineTextRange {
                    character: cell.ch(),
                    source: cell_source.clone(),
                    position: LayoutPoint { x, y: baseline },
                    width,
                };
                if let Some(&(_, pen, advance)) = glyphless.iter().find(|g| g.0 == cell_byte) {
                    end = pen + advance;
                    if !cell_source.is_empty() {
                        let left = unit(pen, Rounding::Trunc);
                        let width = if cell.is_tab() {
                            unit(pen + advance, Rounding::Trunc) - left
                        } else {
                            LayoutUnit::ZERO
                        };
                        text_ranges.push((cell_byte, mk(left, width)));
                    }
                } else if cell.is_glyphless_interval() && !cell_source.is_empty() {
                    text_ranges.push((cell_byte, mk(unit(end, Rounding::Trunc), LayoutUnit::ZERO)));
                } else if let Some(g) = glyphs
                    .iter()
                    .find(|g| g.glyph.cluster as usize == cell_byte)
                {
                    end = g.inline.to_f64() + f64::from(g.glyph.advance);
                }
            }
            // Intervals are anchored to the previous glyph or interval in visual order.
            text_ranges.sort_by_key(|(byte, range)| (range.position.x, *byte));
            let (mut pen, mut previous) = (unit(origin, Rounding::Trunc), 0);
            for (byte, range) in text_ranges {
                let count = glyphs.partition_point(|g| g.inline < range.position.x);
                if count > previous {
                    let g = &glyphs[count - 1];
                    pen = g.inline + unit(f64::from(g.glyph.advance), Rounding::NearestAway);
                }
                previous = count;
                intervals.push(PlacedTextRange {
                    byte,
                    glyphs_before: count,
                    gap: range.position.x - pen,
                    advance: range.width,
                    range: range.clone(),
                });
                pen = range.position.x + range.width;
            }
        }
        let hanging = hangs.then(|| {
            let (s, e) = if rtl {
                (origin + retained - trailing, origin + retained)
            } else {
                (origin + used, origin + used + trailing)
            };
            [unit(s, Rounding::Trunc), unit(e, Rounding::Trunc)]
        });
        let record = Line {
            source: flow.source(cells.start).start..flow.source(cells.end - 1).end,
            bytes,
            block: self.block,
            origin: unit(origin, Rounding::Trunc),
            height: unit(height, Rounding::Ceil),
            baseline,
            used: unit(used, Rounding::Ceil),
            available: unit(width, Rounding::NearestAway),
            scrollable_width: unit(used, Rounding::Ceil),
            discretionary: hyphen.and(shown),
            forced,
            empty_inline_line: false,
            hanging,
            max_content_used: unit(used + held, Rounding::Ceil),
            shifted_baselines: false,
            selection_extension: None,
            text_ranges: intervals,
            glyphs,
            atomics: vec![],
            pieces: vec![],
            shape_failure: None,
        };
        (record, fits)
    }
}

impl ParagraphLines for Paragraph {
    fn next_line(&mut self, exclusions: Option<&Exclusions<'_>>) -> Result<Option<Line>, Refusal> {
        if self.start >= self.text.utf16.units.len() as CFIndex {
            return Ok(None);
        }
        let [ascent, descent, leading] = self.text.metrics[0];
        let strut = self.line_height.unwrap_or(ascent + descent + leading);
        let mut probe = unit(strut, Rounding::Ceil).max(LayoutUnit::from_raw(1));
        // A band offers its free segments. The line takes the first it fits,
        // or one as wide as the paragraph; otherwise it moves below the band.
        let mut moves = 0;
        let line = loop {
            let Some(bands) = exclusions else {
                break self.line(0., self.width, None, 0, None).0;
            };
            let found = bands(self.block, self.block.add(probe))
                .into_iter()
                .find_map(|(left, right)| {
                    let available = right.to_f64() - left.to_f64();
                    let (line, fits) = self.line(left.to_f64(), available, None, 0, None);
                    (fits || available >= self.width).then_some(line)
                });
            match found {
                Some(line) if line.height > probe => probe = line.height,
                Some(line) => break line,
                None if moves == 4096 => return Err(Refusal("exclusions that never end")),
                None => {
                    self.block = self.block.add(probe);
                    moves += 1;
                }
            }
        };
        self.start = self.text.utf16.unit(line.bytes.end);
        self.block = self.block.add(line.height);
        Ok(Some(line))
    }
    fn rewind(&mut self, settings: &Settings) {
        self.width = settings.width.to_f64();
        self.indent = settings.indent.to_f64();
        (self.start, self.block) = (0, LayoutUnit::ZERO);
    }
}

#[test]
fn space_advance_is_cached_until_the_catalogue_can_change() {
    let mut typesetter = CoreTextTypesetter::default();
    let id = FontId(0).at_size(16.);
    let measured = typesetter.space_advance(id);
    assert!(measured > 0.);
    assert_eq!(
        typesetter.space_advances.get_mut().insert(id, -1.),
        Some(measured)
    );
    assert_eq!(typesetter.space_advance(id), -1.);
    assert!(typesetter.space_advance(id.at_size(18.)) > 0.);
    typesetter.fonts().clear_environment_caches();
    assert!(typesetter.space_advances.get_mut().is_empty());
    assert_eq!(typesetter.space_advance(id), measured);
}

#[test]
fn a_long_line_of_short_runs_releases_its_cluster_starts() {
    let mut typesetter = CoreTextTypesetter::default();
    let style = TextStyle {
        white_space: WhiteSpace::Pre,
        ..Default::default()
    };
    let items = Items::plain(&"a文".repeat(256));
    let mut paragraph = typesetter
        .paragraph(&items, &[style], &Settings::default())
        .unwrap();
    let line = paragraph.next_line(None).unwrap().unwrap();
    assert_eq!(line.glyphs.len(), 512);
    let capacity = typesetter.scratch.borrow().starts.capacity();
    assert!(capacity <= 256, "kept {capacity} cluster slots");
}
