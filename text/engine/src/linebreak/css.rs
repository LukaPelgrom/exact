use super::*;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use crate::{
    grapheme,
    items::Flow,
    whitespace::{wrapping_mode, wraps},
};
use exact_layout::{
    Lang, LineBreak, OverflowWrap, Segmentation, Shaper, TextStyle, WhiteSpace, WordBreak,
};
#[derive(Clone, Copy, Debug, Default)]
pub struct CssLineBreakConfig {
    pub white_space: WhiteSpace,
    pub line_break: LineBreak,
    pub word_break: WordBreak,
    pub overflow_wrap: OverflowWrap,
    pub lang: Lang,
}
impl CssLineBreakConfig {
    fn at(flow: &Flow, i: usize, styles: &[TextStyle]) -> Self {
        let mut config = Self::from(&styles[flow.style(i)]);
        if flow.cells[i].collapsed_wrap() {
            config.white_space = WhiteSpace::Normal;
        }
        config
    }

    pub(crate) fn emergency(self) -> bool {
        wraps(self.white_space)
            && (self.word_break == WordBreak::BreakWord
                || self.overflow_wrap != OverflowWrap::Normal)
    }
}
impl From<&TextStyle> for CssLineBreakConfig {
    fn from(s: &TextStyle) -> Self {
        Self {
            white_space: wrapping_mode(s),
            line_break: s.line_break,
            word_break: s.word_break,
            overflow_wrap: s.overflow_wrap,
            lang: s.lang,
        }
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BreakKind {
    Soft,
    Forced,
    Emergency,
    End,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CssBreak {
    pub byte: usize,
    pub kind: BreakKind,
    pub after_lookahead: BreakState,
    pub state: BreakState,
}
pub fn css_breaks(
    text: &str,
    config: CssLineBreakConfig,
    shaper: &mut dyn Shaper,
) -> Vec<CssBreak> {
    let words = if !text.is_ascii() && text.chars().any(|c| line_break_class(c) == SA) {
        shaper.word_boundaries(text, config.lang)
    } else {
        None
    };
    tailored(text, config, words.as_ref().map_or(&[], |w| &w.boundaries))
}
pub(crate) async fn for_flow(
    (flow, clusters): (&Flow, &grapheme::GraphemeBounds),
    styles: &[TextStyle],
    shaper: &mut dyn Shaper,
    state: BreakState,
    [places, end_stays, newline, break_spaces, separated]: [bool; 5],
    work: &mut crate::work::Work,
    emit: &mut dyn FnMut(CssBreak),
) -> Vec<Segmentation> {
    if !flow.has_paint_positions {
        return breaks_in_flow((flow, None), styles, shaper, clusters, state, work, emit).await;
    }

    let input = project_break_input(flow, styles, newline, work).await;
    let visible = &input.visible;
    let vis_ascii = Some(visible.is_ascii());
    let clusters =
        grapheme::boundary_steps_compact(&visible.text, visible.cells.len(), vis_ascii, work).await;
    // Restore the original offsets before publishing any projected breaks.
    let mut found = crate::work::Parts::default();
    let emit_found = &mut |b| found.push(b);
    let mut words = breaks_in_flow(
        (flow, Some(&input)),
        styles,
        shaper,
        &clusters,
        state,
        work,
        emit_found,
    )
    .await;
    let flags = [places, end_stays, break_spaces, separated];
    let mut breaks = restore_breaks(found.gather(work).await, &input, flow, styles, flags, work)
        .await
        .breaks;
    for segmentation in &mut words {
        charge!(work);
        for byte in &mut segmentation.boundaries {
            charge!(work);
            *byte = input.original[visible.index(*byte)];
        }
    }
    if breaks.last().is_none_or(|b| b.byte < flow.text.len()) {
        let s = breaks.last().map_or(state, |b| b.after_lookahead);
        breaks.push(CssBreak {
            byte: flow.text.len(),
            kind: BreakKind::End,
            after_lookahead: s,
            state: s,
        });
    }
    for b in breaks {
        charge!(work);
        emit(b);
    }
    words
}

/// The breaks of the projected text at their bytes in the flow.
struct Restored {
    breaks: Vec<CssBreak>,
    /// Left-out cells read to find the places among them.
    #[cfg(test)]
    cells_read: usize,
}

/// Each break of the projected text takes its byte in `flow`. The cells
/// left out before a break are read once, to find the places among them.
/// Merge breaks at the omitted cells in source order.
#[inline(always)]
async fn restore_breaks(
    found: Vec<CssBreak>,
    input: &BreakInput,
    flow: &Flow,
    styles: &[TextStyle],
    [both, end_stays, break_spaces, separated]: [bool; 4],
    work: &mut crate::work::Work,
) -> Restored {
    let visible = &input.visible;
    let original = &input.original;
    let extra = if both { &input.extra[..] } else { &[] };
    let mut restored = Restored {
        breaks: Vec::with_capacity(found.len() + 1 + extra.len()),
        #[cfg(test)]
        cells_read: 0,
    };
    let mut extra = extra.iter().copied().peekable();
    let mut visited = 0;
    let (mut follows_text, mut decorated) = (false, false);
    for mut b in found {
        charge!(work);
        let at = visible.index(b.byte);
        for (cell, &byte) in visible.cells[visited..at]
            .iter()
            .zip(&original[visited..at])
        {
            charge!(work);
            if cell.is_forced_break() {
                (follows_text, decorated) = (false, false);
            } else if cell.ch() != ' ' {
                follows_text = true;
            } else if break_spaces && !follows_text && !decorated {
                decorated = flow.opening_decorations_at(byte).any(|edge| edge);
            }
        }
        visited = at;
        // Where the cells left out before this break begin: the end of the
        // visible cell before it.
        let before = match at.checked_sub(1) {
            Some(previous) => original[previous] + visible.cells[previous].ch().len_utf8(),
            None => 0,
        };
        let mut both_sides = None;
        let mut before_last = None;
        if b.kind == BreakKind::Forced {
            b.byte = before;
        } else {
            b.byte = original[at];
            // A place can stay on the line if its preceding text fits.
            // Otherwise the break before it takes the place to the next line.
            let mut start = flow.index(before);
            if flow.cells.get(start).is_some_and(|c| c.is_closing_edge()) {
                start += 1;
            }
            let before = flow.byte(start);
            let places = &flow.cells[start..flow.index(b.byte)];
            #[cfg(test)]
            {
                restored.cells_read += places.len();
            }
            let previous_wraps = |previous: usize| {
                wraps(CssLineBreakConfig::at(visible, previous, styles).white_space)
            };
            // An empty inline keeps the break after itself. A place
            // opening a new inline wraps with that inline.
            let (mut place, mut empty, mut boundary) = (false, false, None);
            let mut split_group = false;
            let mut last = before;
            for c in places {
                charge!(work);
                if !c.is_place() {
                    empty = true;
                } else if boundary.is_none()
                    && (!place || separated && b.kind == BreakKind::Soft)
                    && (empty || b.kind == BreakKind::Soft && flow.opens_inline_at(c.byte()))
                {
                    boundary = Some(c.byte());
                    split_group = place;
                }
                if place && c.is_place() {
                    last = c.byte();
                }
                place |= c.is_place();
            }
            let resumes = boundary.is_some_and(|byte| !flow.opens_inline_at(byte))
                && b.kind == BreakKind::Soft;
            if both && place && at > 0 && (resumes || previous_wraps(at - 1)) {
                let kind = match b.kind {
                    BreakKind::End => BreakKind::Soft,
                    kind => kind,
                };
                // The last place can carry its inline's closing edge onto a
                // new line even if the preceding places still fit.
                if !empty
                    && last > before
                    && visible.cells[at - 1].ch() == ' '
                    && flow.resumes_outer_text(before, b.byte)
                {
                    before_last = Some(CssBreak {
                        byte: last,
                        kind: BreakKind::Soft,
                        ..b
                    });
                }
                // The paragraph's last break stays its end: the opportunity
                // after the empty inline is a break of its own before it.
                // A place that starts an inline wraps with the following
                // separator unless that separator resumes the outer text.
                let between_spaces = break_spaces
                    && (follows_text || decorated && !empty || !previous_wraps(at - 1))
                    && boundary.is_none_or(|byte| {
                        !flow.opens_inline_at(byte) || flow.resumes_outer_text(byte, b.byte)
                    })
                    && visible.cells.get(at).is_some_and(|cell| cell.ch() == ' ')
                    && visible.cells[at - 1].ch() == ' '
                    && matches!(
                        styles[visible.style(at - 1)].white_space,
                        WhiteSpace::BreakSpaces | WhiteSpace::Pre
                    );
                match boundary {
                    Some(byte) if (b.kind == BreakKind::Soft || !end_stays) && !between_spaces => {
                        if split_group {
                            both_sides = Some(CssBreak { byte: before, ..b });
                        }
                        b.byte = byte;
                    }
                    boundary => {
                        let at_byte = boundary
                            .filter(|_| kind == BreakKind::Soft && !split_group)
                            .unwrap_or(before);
                        both_sides = Some(CssBreak {
                            byte: at_byte,
                            kind,
                            ..b
                        });
                    }
                }
            }
        }
        // A closing edge can split a group between two emergency breaks.
        let inner = before_last.filter(|split| split.byte < b.byte);
        for mut next in [both_sides, inner, Some(b)].into_iter().flatten() {
            while let Some((byte, kind)) = extra.next_if(|&(byte, _)| byte <= next.byte) {
                charge!(work);
                if byte < next.byte {
                    restored.breaks.push(CssBreak { byte, kind, ..b });
                } else if next.kind == BreakKind::Emergency {
                    next.kind = kind;
                }
            }
            restored.breaks.push(next);
        }
    }
    restored
}

struct BreakInput {
    visible: Flow,
    original: Vec<usize>,
    /// Opportunities hidden when a place or empty inline is projected out.
    extra: Vec<(usize, BreakKind)>,
    #[cfg(test)]
    cells_visited: usize,
}

async fn project_break_input(
    flow: &Flow,
    styles: &[TextStyle],
    newline: bool,
    work: &mut crate::work::Work,
) -> BreakInput {
    // Empty inline boxes and out-of-flow places need a paint position and
    // occupy no character in line breaking. Keep the original byte for each
    // retained scalar.
    let mut input = BreakInput {
        visible: Flow::with_capacity(flow.text.len(), flow.cells.len()),
        original: Vec::with_capacity(flow.cells.len() + 1),
        extra: Vec::new(),
        #[cfg(test)]
        cells_visited: 0,
    };
    let space = |cell: &crate::items::Cell| matches!(cell.ch(), ' ' | '\t');
    // The first place and the first that resumes the outer text can
    // stand on different lines when the preceding word overflows.
    let mut place = None;
    let mut outer = None;
    let mut leading = true;
    for (ci, cell) in flow.cells.iter().enumerate() {
        charge!(work);
        #[cfg(test)]
        {
            input.cells_visited += 1;
        }
        if !cell.is_outside_line_breaking() {
            let resume = outer.take();
            if let (Some(byte), Some(previous)) = (place.take(), input.visible.cells.last()) {
                let left = &styles[input.visible.style(input.visible.cells.len() - 1)];
                let right = &styles[flow.style(ci)];
                let forced = newline && cell.is_forced_break();
                let after_space = space(previous)
                    && (space(cell) || forced)
                    && match wrapping_mode(left) {
                        WhiteSpace::Normal | WhiteSpace::PreLine => {
                            !crate::whitespace::collapses(right.white_space)
                        }
                        WhiteSpace::PreWrap => true,
                        WhiteSpace::BreakSpaces => forced,
                        _ => false,
                    };
                // A closing edge cannot create a break inside one collapsed run.
                let mode = wrapping_mode(right);
                let before_space = !space(previous)
                    && cell.ch() == ' '
                    && matches!(mode, WhiteSpace::Normal | WhiteSpace::PreLine);
                // The newline suppresses the projected break before it.
                // A place can still leave the preceding word at an emergency break.
                if cell.is_forced_break()
                    && !space(previous)
                    && CssLineBreakConfig::from(left).emergency()
                {
                    input.extra.push((byte, BreakKind::Emergency));
                }
                if after_space && resume != Some(byte) {
                    input.extra.push((byte, BreakKind::Soft));
                }
                if after_space || before_space {
                    input.extra.extend(resume.map(|at| (at, BreakKind::Soft)));
                }
                // A new inline can leave the empty box on the preceding line.
                if after_space
                    && resume.is_some()
                    && cell.ch() == ' '
                    && flow.cells[ci - 1].is_empty_inline()
                    && flow.opens_inline_at(cell.byte())
                {
                    input.extra.push((cell.byte(), BreakKind::Soft));
                }
            }
            if cell.ch() != ' ' {
                leading = cell.is_forced_break();
            }
            input.visible.push_copied_cell(flow, ci);
            input.original.push(cell.byte());
        } else if leading
            && ci > 0
            && cell.is_empty_inline()
            && flow.cells[ci - 1].ch() == ' '
            && wrapping_mode(&styles[flow.style(ci - 1)]) == WhiteSpace::BreakSpaces
        {
            input.extra.push((cell.byte(), BreakKind::Emergency));
        } else if cell.is_place() {
            place.get_or_insert(cell.byte());
            if outer.is_none() && flow.resumes_outer_text(cell.byte(), cell.byte()) {
                outer = Some(cell.byte());
            }
        }
    }
    input.visible.finish_indices(work).await;
    input.original.push(flow.text.len());
    input
}

#[cfg(test)]
mod tests;

async fn breaks_in_flow(
    (source, projected): (&Flow, Option<&BreakInput>),
    styles: &[TextStyle],
    shaper: &mut dyn Shaper,
    clusters: &grapheme::GraphemeBounds,
    state: BreakState,
    work: &mut crate::work::Work,
    emit: &mut dyn FnMut(CssBreak),
) -> Vec<Segmentation> {
    let flow = projected.map_or(source, |p| &p.visible);
    let mut recorded = vec![];
    let mut words = vec![];
    let mut start = 0;
    if !flow.is_ascii() {
        while start < flow.cells.len() {
            charge!(work);
            let lang = styles[flow.style(start)].lang;
            let mut end = start;
            let mut sa = false;
            while end < flow.cells.len() && styles[flow.style(end)].lang == lang {
                charge!(work);
                let ch = flow.cells[end].ch();
                if !ch.is_ascii() {
                    sa |= line_break_class(ch) == SA;
                }
                end += 1;
            }
            let byte = flow.byte(start);
            let ok_seg = sa.then(|| shaper.word_boundaries(&flow.text[byte..flow.byte(end)], lang));
            if let Some(mut seg) = ok_seg.flatten() {
                for b in &mut seg.boundaries {
                    charge!(work);
                    *b += byte
                }
                words.extend_from_slice(&seg.boundaries);
                recorded.push(seg)
            }
            start = end;
        }
    }
    let single_config = (styles.len() == 1).then(|| CssLineBreakConfig::from(&styles[0]));
    let config = |byte| {
        single_config.unwrap_or_else(|| CssLineBreakConfig::at(flow, flow.index(byte), styles))
    };
    let before_space = |byte, before, left: CssLineBreakConfig| {
        let prior_space = matches!(before, ' ' | '\t');
        if source.edges.is_empty() && before != '\u{fffc}'
            || flow.text.as_bytes()[byte] != b' '
            || prior_space && left.white_space == WhiteSpace::BreakSpaces
            || left.line_break == LineBreak::Anywhere && wraps(left.white_space)
        {
            return None;
        }
        let right = config(byte);
        let i = flow.index(byte);
        let original = projected.map_or(byte, |p| p.original[i]);
        let previous = source.cells[source.index(original) - 1];
        let place = previous.is_place().then_some(previous.byte());
        let from_pre_wrap = left.white_space == WhiteSpace::PreWrap && place.is_none();
        match right.white_space {
            WhiteSpace::Normal | WhiteSpace::PreLine if prior_space && from_pre_wrap => {
                return (i + 1 < flow.cells.len()).then_some(BreakKind::Soft);
            }
            WhiteSpace::BreakSpaces
                if previous.is_atomic() && place.is_none() && wraps(left.white_space) =>
            {
                return Some(BreakKind::Soft)
            }
            WhiteSpace::BreakSpaces if !prior_space => {
                return right.emergency().then_some(BreakKind::Emergency);
            }
            WhiteSpace::Pre | WhiteSpace::BreakSpaces => {}
            // A place already carries this opportunity before itself.
            WhiteSpace::Nowrap if from_pre_wrap => {}
            _ => return None,
        }
        // A closing edge before the place can also break after it.
        let from = projected.map_or(byte, |p| p.original[i - 1] + before.len_utf8());
        let closing = source.closing_style(from, place.unwrap_or(original));
        if closing.is_some_and(|s| wraps(wrapping_mode(&styles[s]))) {
            Some(BreakKind::Soft)
        } else if prior_space && place.is_some() {
            None
        } else {
            (prior_space && wraps(left.white_space) || left.emergency())
                .then_some(BreakKind::Emergency)
        }
    };
    let opts = (config, before_space);
    tailored_from(&flow.text, opts, clusters, &words, state, work, emit).await;
    recorded
}
pub fn tailored(text: &str, config: CssLineBreakConfig, words: &[usize]) -> Vec<CssBreak> {
    let mut breaks = Vec::with_capacity(text.len() / 6 + 2);
    crate::work::finish(async {
        let mut work = crate::work::Work::default();
        let clusters = grapheme::boundary_steps_compact(text, 0, None, &mut work).await;
        let opts = (|_| config, |_, _, _| None);
        let init = BreakState::default();
        tailored_from(text, opts, &clusters, words, init, &mut work, &mut |b| {
            breaks.push(b)
        })
        .await;
    });
    breaks
}
async fn tailored_from(
    text: &str,
    (at, before_space): (
        impl Fn(usize) -> CssLineBreakConfig,
        impl Fn(usize, char, CssLineBreakConfig) -> Option<BreakKind>,
    ),
    clusters: &grapheme::GraphemeBounds,
    words: &[usize],
    mut state: BreakState,
    work: &mut crate::work::Work,
    emit: &mut dyn FnMut(CssBreak),
) {
    let mut emit_at = |byte: usize,
                       before: char,
                       a: C,
                       state: BreakState,
                       next: [Option<Token>; 3],
                       ascii: bool| {
        let config = at(byte - before.len_utf8());
        let right = next[0];
        let kind = if mandatory(a) {
            BreakKind::Forced
        } else if byte == text.len() {
            BreakKind::End
        } else if let Some(kind) = before_space(byte, before, config) {
            kind
        } else if !wraps(config.white_space) {
            return;
        } else {
            let (after, b) = if ascii {
                let nb = text.as_bytes()[byte];
                (nb as char, ASCII_LINE_BREAK[nb as usize])
            } else {
                let ch = text[byte..].chars().next().unwrap();
                (ch, raw_class(ch))
            };
            let word = |c| matches!(c, AL | AI | HL | NU | ID | CJ | JL | JV | JT | H2 | H3 | SA);
            let soft = if mandatory(b) {
                false
            } else if config.line_break == LineBreak::Anywhere
                || config.white_space == WhiteSpace::BreakSpaces && matches!(before, ' ' | '\t')
            {
                true
            } else if matches!(after, ' ' | '\t') || before == '\u{ad}' && after == '\u{ad}' {
                false
            } else if matches!(before, ' ' | '\t' | '\u{ad}') {
                true
            } else if a == SA && b == SA && config.word_break != WordBreak::BreakAll {
                words.binary_search(&byte).is_ok()
            } else if matches!(config.word_break, WordBreak::KeepAll | WordBreak::BreakAll)
                && word(state.last.unwrap().class)
                && word(b)
            {
                config.word_break == WordBreak::BreakAll
            } else if matches!(state.last.map(|t| t.class), Some(HY | HH))
                && state.before.is_some_and(|t| t.ch == '\t')
                && right.is_some_and(|t| matches!(t.class, AL | HL))
            {
                false
            } else if let Some(allow) = (!ascii)
                .then(|| css_line_break_override(config, before, after, a, b, word))
                .flatten()
            {
                allow
            } else if before == '/' && after.is_ascii_alphanumeric()
                || before.is_ascii_punctuation() && after == '>'
                || before.is_ascii_alphanumeric() && after.is_ascii_alphanumeric()
            {
                false
            } else if before == '-' && after.is_ascii_digit() {
                byte >= 2 && text.as_bytes()[byte - 2].is_ascii_alphanumeric()
            } else if ascii {
                let tok = |idx: usize| text.as_bytes().get(idx).copied().map(ascii_token);
                right.is_some_and(|t| state.allows(t, tok(byte + 1), tok(byte + 2)))
            } else {
                right.is_some_and(|t| state.allows(t, next[1], next[2]))
            };
            if soft {
                BreakKind::Soft
            } else if config.emergency() && !mandatory(b) {
                BreakKind::Emergency
            } else {
                return;
            }
        };
        let mut after_lookahead = state;
        if let Some(t) = right {
            after_lookahead.push(t);
        }
        emit(CssBreak {
            byte,
            kind,
            state,
            after_lookahead,
        });
    };
    let can_skip = |c: CssLineBreakConfig| {
        c.line_break != LineBreak::Anywhere && c.word_break != WordBreak::BreakAll && !c.emergency()
    };
    let bytes = text.as_bytes();
    if matches!(clusters, grapheme::GraphemeBounds::EveryByte(n) if *n == bytes.len())
        && is_plain_ascii_tokens(bytes, work).await
    {
        let mut byte = 1usize;
        while byte <= bytes.len() {
            let chunk_end = (byte + 255).min(bytes.len());
            charge_chunk!(work, chunk_end - byte + 1);
            while byte <= chunk_end {
                let prev_b = bytes[byte - 1];
                let prev = ascii_token(prev_b);
                state.push_kind::<true>(prev);
                let skip = byte < bytes.len()
                    && prev_b.is_ascii_alphanumeric()
                    && bytes[byte].is_ascii_alphanumeric()
                    && can_skip(at(byte - 1));
                if !skip {
                    let right = bytes.get(byte).copied().map(ascii_token);
                    emit_at(byte, prev.ch, prev.class, state, [right, None, None], true);
                }
                byte += 1;
            }
        }
        return;
    }
    let mut stream = TokenStream::new(text, |i| {
        matches!(at(i).line_break, LineBreak::Strict | LineBreak::Normal)
    });
    stream.fill(work).await;
    for byte in clusters.iter().skip(1) {
        charge!(work);
        while stream.get(0).is_some_and(|p| p.0 < byte) {
            charge!(work);
            state.push(stream.pop().1);
            stream.fill(work).await;
        }
        let before = text[..byte].chars().next_back().unwrap();
        let next = [
            stream.get(0).filter(|&(pos, _)| pos == byte).map(|p| p.1),
            stream.get(1).map(|p| p.1),
            stream.get(2).map(|p| p.1),
        ];
        emit_at(byte, before, raw_class(before), state, next, false);
    }
}

fn css_line_break_override(
    config: CssLineBreakConfig,
    before: char,
    after: char,
    a: C,
    b: C,
    word: impl Fn(C) -> bool,
) -> Option<bool> {
    if config.line_break == LineBreak::Auto {
        return None;
    }
    use exact_text_tables::Script::{Han, Hiragana, Katakana};
    let cjk = !before.is_ascii()
        && matches!(exact_text_tables::script(before), Han | Hiragana | Katakana);
    let loose = config.line_break == LineBreak::Loose;
    match after {
        '〜' | '゠' => Some(cjk && config.line_break != LineBreak::Strict),
        '‐' | '–' => {
            Some(loose && (a == ID || config.word_break == WordBreak::BreakAll && word(a)))
        }
        '々' | '〻' | 'ゝ' | 'ゞ' | 'ヽ' | 'ヾ' => Some(loose),
        '・' | '：' | '；' | '･' | '‼' | '⁇' | '⁈' | '⁉' | '！' | '？' => {
            Some(loose && cjk)
        }
        _ if a == IN && b == IN => Some(loose),
        _ if b == PO
            && !after.is_ascii()
            && matches!(east_asian_width(after), Width::A | Width::W | Width::F) =>
        {
            Some(loose && cjk)
        }
        _ => None,
    }
}
