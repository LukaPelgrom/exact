#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use crate::{
    bidi::Paragraph,
    grapheme::{boundary_steps_compact, GraphemeBounds},
    items::{Cell, Flow, ItemKind},
};
use alloc::borrow::Cow;
use core::ops::Range;
use exact_layout::{
    BidiLevel, Direction, FontId, LayoutUnit, NodeKey, Shaper, TextStyle, VerticalAlign,
};
#[cfg(test)]
use exact_text_tables::bidi_bracket;
use exact_text_tables::{script, script_extensions, BidiBracketType, Script};

#[derive(Clone, Debug, PartialEq)]
pub struct Run {
    pub bytes: Range<usize>,
    pub level: BidiLevel,
    pub script: Script,
    pub font: FontId,
    pub style: usize,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Itemization {
    pub runs: Vec<Run>,
    pub committed_through: usize,
    pub edges: Vec<Edge>,
    pub boxes: Vec<InlineBox>,
    /// Innermost box containing each scalar. Empty when `boxes` is empty.
    pub contexts: Vec<Option<usize>>,
}
impl Itemization {
    /// Returns the innermost inline box containing `cell`, or `None` when the
    /// paragraph has no inline boxes (`contexts` omitted).
    #[inline]
    pub fn context(&self, cell: usize) -> Option<usize> {
        self.contexts.get(cell).copied().flatten()
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct InlineBox {
    pub parent: Option<usize>,
    pub node: NodeKey,
    pub align: VerticalAlign,
    pub style: usize,
    pub direction: Direction,
    pub cells: Range<usize>,
    pub boundaries: [bool; 2],
    /// Advance of the inline-axis edges, before and after the box's contents.
    pub edges: [InlineEdge; 2],
    /// The box generates no rectangle of its own (`paint_only`).
    pub culled: bool,
}
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct InlineEdge {
    pub decoration: LayoutUnit,
    pub margin: LayoutUnit,
}
impl InlineEdge {
    pub fn advance(self) -> f64 {
        self.decoration.to_f64() + self.margin.to_f64()
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Edge {
    pub byte: usize,
    pub start: bool,
    pub width: f64,
    pub split: bool,
}

fn specific(s: Script) -> bool {
    !matches!(s, Script::Common | Script::Inherited | Script::Unknown)
}
/// The open brackets of a flow, innermost last. A closing bracket finds the innermost
/// bracket it closes without a search: `innermost` holds that bracket's place for each
/// closing bracket, and an open bracket holds the place of the one below it that the
/// same bracket closes, which is the innermost again once it has gone. The stack is
/// written in parts, so a bracket pushed moves none before it (LLP 1186 §3.3).
#[derive(Default)]
struct Open {
    /// Each open bracket: its closing bracket, its cell, and that place below it.
    stack: crate::work::Parts<(char, usize, Option<usize>)>,
    innermost: alloc::collections::BTreeMap<char, usize>,
}
impl Open {
    fn push(&mut self, closing: char, cell: usize) {
        let below = self.innermost.insert(closing, self.stack.len());
        self.stack.push((closing, cell, below));
    }
    /// The place and the cell of the innermost open bracket that `closing` closes.
    fn closed_by(&mut self, closing: char) -> Option<(usize, usize)> {
        let at = *self.innermost.get(&closing)?;
        Some((at, self.stack.get_mut(at).1))
    }
    /// Takes the innermost open bracket off.
    fn pop(&mut self) {
        let Some((closing, _, below)) = self.stack.pop() else {
            return;
        };
        match below {
            Some(below) => self.innermost.insert(closing, below),
            None => self.innermost.remove(&closing),
        };
    }
}
enum ScriptSet {
    Empty,
    One(Script),
    Many(Vec<Script>),
}

impl ScriptSet {
    #[inline]
    fn first(&self) -> Option<Script> {
        match self {
            Self::Empty => None,
            Self::One(s) => Some(*s),
            Self::Many(v) => v.first().copied(),
        }
    }

    // Return the completed run's script only when this cell starts a new run.
    fn apply_one(&mut self, s: Script) -> Option<Script> {
        let previous = match self {
            Self::One(cur) if *cur != s => Some(*cur),
            Self::Many(v) if !v.contains(&s) => Some(v[0]),
            _ => None,
        };
        *self = Self::One(s);
        previous
    }

    fn apply_extensions(&mut self, exts: &[Script]) -> Option<Script> {
        let mut scripts = exts.iter().copied().filter(|&s| specific(s));
        let one = scripts.next()?;
        if scripts.next().is_none() {
            return self.apply_one(one);
        }
        let previous = self.first();
        match self {
            Self::One(cur) if exts.contains(cur) => return None,
            Self::Many(cur) => {
                cur.retain(|s| exts.contains(s));
                if cur.len() == 1 {
                    *self = Self::One(cur[0]);
                    return None;
                }
                if !cur.is_empty() {
                    return None;
                }
            }
            _ => {}
        }
        *self = Self::Many(exts.iter().copied().filter(|&s| specific(s)).collect());
        previous
    }
}

enum Scripts {
    Uniform(Script),
    PerCell(Vec<Script>),
}
impl Scripts {
    #[inline]
    fn get(&self, i: usize) -> Script {
        match self {
            Self::Uniform(s) => *s,
            Self::PerCell(v) => v[i],
        }
    }
}

async fn scripts(flow: &Flow, work: &mut crate::work::Work) -> (Scripts, usize) {
    if flow.is_ascii() {
        let bytes = flow.text.as_bytes();
        let mut end = bytes.len();
        while end > 0 {
            let start = end.saturating_sub(256);
            let chunk = &bytes[start..end];
            charge_chunk!(work, chunk.len());
            if let Some(pos) = chunk.iter().rposition(u8::is_ascii_alphabetic) {
                return (Scripts::Uniform(Script::Latin), start + pos + 1);
            }
            end = start;
        }
        return (Scripts::Uniform(Script::Common), 0);
    }
    let total = flow.cells.len();
    let mut out: Vec<Script> = Vec::new();
    let mut open = Open::default();
    let mut choices = ScriptSet::Empty;
    let mut committed = 0;
    for (i, c) in flow.cells.iter().enumerate() {
        charge!(work);
        let ch = c.ch();
        let completed = if ch.is_ascii_alphabetic() {
            choices.apply_one(Script::Latin)
        } else {
            let mut paired_script = None;
            if let Some((partner, kind)) = crate::bidi::char_bidi_bracket(ch) {
                match kind {
                    BidiBracketType::Open => open.push(partner, i),
                    BidiBracketType::Close => {
                        if let Some((j, k)) = open.closed_by(ch) {
                            open.pop();
                            while open.stack.len() > j {
                                charge!(work);
                                open.pop();
                            }
                            paired_script = out.get(k).copied().filter(|&s| specific(s));
                        }
                    }
                }
            }
            if let Some(s) = paired_script {
                choices.apply_one(s)
            } else if ch.is_ascii() {
                continue;
            } else {
                choices.apply_extensions(script_extensions(ch))
            }
        };
        if let Some(previous) = completed {
            if out.is_empty() {
                out.reserve_exact(total);
            }
            crate::work::grow(work, &mut out, previous, i).await;
        }
        if ch.is_ascii_alphabetic() || !ch.is_ascii() && specific(script(ch)) {
            committed = flow.byte(i + 1);
        }
    }
    open.stack.discard(work).await;
    let tail = choices.first().unwrap_or(Script::Common);
    if out.is_empty() {
        (Scripts::Uniform(tail), committed)
    } else {
        crate::work::grow(work, &mut out, tail, total).await;
        (Scripts::PerCell(out), committed)
    }
}
fn same_metrics(a: &TextStyle, b: &TextStyle) -> bool {
    a.font == b.font
        && a.lang == b.lang
        && a.letter_spacing == b.letter_spacing
        && a.word_spacing == b.word_spacing
        && a.vertical_align == b.vertical_align
}
/// A cell that is a run of its own. An undecorated empty inline box is not:
/// its paint position is invisible to shaping, so a run (and a ligature)
/// continues across it.
#[inline(always)]
fn special(c: &Cell) -> bool {
    !c.is_text()
        && (c.is_atomic()
            || (c.is_empty_inline() && !c.is_undecorated_empty())
            || c.is_tab()
            || c.is_forced_break())
}
async fn edges(flow: &Flow, work: &mut crate::work::Work) -> Vec<Edge> {
    let mut stack = vec![];
    let mut edges = vec![];
    for e in &flow.edges {
        charge!(work);
        let (start, parts, mut split) = match e.kind {
            ItemKind::InlineBoxStart {
                padding_start,
                border_start,
                margin_start,
                vertical_align,
                ..
            } => (
                true,
                [padding_start, border_start, margin_start],
                vertical_align != VerticalAlign::Baseline,
            ),
            ItemKind::InlineBoxEnd {
                padding_end,
                border_end,
                margin_end,
                ..
            } => (false, [padding_end, border_end, margin_end], false),
            _ => continue,
        };
        split |= parts.iter().any(|&w| w != LayoutUnit::ZERO);
        if start {
            stack.push(edges.len())
        } else if let Some(j) = stack.pop() {
            let opener: &mut Edge = &mut edges[j];
            split |= opener.split;
            opener.split = split
        }
        edges.push(Edge {
            byte: e.bytes.start,
            start,
            width: parts.into_iter().map(LayoutUnit::to_f64).sum(),
            split,
        });
    }
    edges
}
pub fn itemize(
    flow: &Flow,
    styles: &[TextStyle],
    bidi: &Paragraph,
    shaper: &mut dyn Shaper,
) -> Result<Itemization, exact_layout::LayoutRefusal> {
    crate::work::finish(async {
        let work = &mut Default::default();
        let bounds =
            boundary_steps_compact(&flow.text, flow.cells.len(), Some(flow.is_ascii()), work).await;
        itemize_steps(flow, styles, bidi, &bounds, shaper, work).await
    })
}
pub(crate) async fn itemize_steps(
    flow: &Flow,
    styles: &[TextStyle],
    bidi: &Paragraph,
    bounds: &GraphemeBounds,
    shaper: &mut dyn Shaper,
    work: &mut crate::work::Work,
) -> Result<Itemization, exact_layout::LayoutRefusal> {
    let (scripts, committed_through) = scripts(flow, work).await;
    let edges = edges(flow, work).await;
    let mut splits = Vec::with_capacity(edges.len());
    for edge in &edges {
        charge!(work);
        if edge.split {
            splits.push(edge.byte);
        }
    }
    let mut boxes = crate::work::Parts::<InlineBox>::default();
    let mut contexts = Vec::with_capacity(if flow.edges.is_empty() {
        0
    } else {
        flow.cells.len()
    });
    let mut active = None;
    for edge in &flow.edges {
        charge!(work);
        let at = flow.index(edge.bytes.start);
        crate::work::grow(work, &mut contexts, active, at).await;
        match edge.kind {
            ItemKind::InlineBoxStart {
                node,
                direction,
                continuation,
                vertical_align,
                padding_start,
                border_start,
                margin_start,
                paint_only,
                ..
            } => {
                let key = boxes.len();
                boxes.push(InlineBox {
                    culled: paint_only,
                    parent: active,
                    node,
                    align: vertical_align,
                    style: edge.style,
                    direction,
                    cells: at..flow.cells.len(),
                    boundaries: [!continuation, false],
                    edges: [
                        InlineEdge {
                            decoration: padding_start + border_start,
                            margin: margin_start,
                        },
                        InlineEdge::default(),
                    ],
                });
                active = Some(key)
            }
            ItemKind::InlineBoxEnd {
                padding_end,
                border_end,
                margin_end,
                ..
            } => {
                if let Some(i) = active {
                    let bx = boxes.get_mut(i);
                    bx.cells.end = at;
                    bx.boundaries[1] = true;
                    bx.edges[1] = InlineEdge {
                        decoration: padding_end + border_end,
                        margin: margin_end,
                    };
                    active = bx.parent;
                }
            }
            _ => (),
        }
    }
    if !flow.edges.is_empty() {
        crate::work::grow(work, &mut contexts, active, flow.cells.len()).await;
    }
    let boxes = boxes.gather(work).await;
    if boxes.is_empty() {
        contexts = Vec::new();
    }
    let mut runs = crate::work::Parts::with_capacity(1);
    // Removed format characters belong to the surrounding shaping run. In
    // particular, a discretionary hyphen inside a joining word stays invisible.
    let mut preceding = bidi.base;
    let levels = if bidi.levels.is_empty() {
        Vec::new()
    } else {
        crate::work::collect(
            work,
            bidi.levels.iter().map(|level| {
                preceding = level.unwrap_or(preceding);
                preceding
            }),
        )
        .await
    };
    let level_at = |idx: usize| levels.get(idx).copied().unwrap_or(bidi.base);
    let mut i = 0;
    let mut split_at = 0usize;
    let uniform_single = levels.is_empty() && styles.len() == 1 && splits.is_empty();
    while i < flow.cells.len() {
        charge!(work);
        let start = i;
        let c = &flow.cells[i];
        let c_style = flow.style(i);
        let style = &styles[c_style];
        let level = BidiLevel(level_at(i));
        i += 1;
        if !special(c) && uniform_single {
            while i < flow.cells.len() {
                let end = (i + 256).min(flow.cells.len());
                if let Some(pos) = flow.cells[i..end].iter().position(special) {
                    charge_chunk!(work, pos + 1);
                    i += pos;
                    break;
                }
                charge_chunk!(work, end - i);
                i = end;
            }
        } else if !special(c) {
            while i < flow.cells.len() {
                charge!(work);
                let next = &flow.cells[i];
                let next_byte = next.byte();
                while split_at < splits.len() && splits[split_at] < next_byte {
                    charge!(work);
                    split_at += 1;
                }
                if special(next)
                    || level_at(i) != level.0
                    || (flow.style(i) != c_style && !same_metrics(style, &styles[flow.style(i)]))
                    || splits.get(split_at) == Some(&next_byte)
                {
                    break;
                }
                i += 1;
            }
        }
        let bytes = c.byte()..flow.byte(i);
        fallback_runs(
            flow,
            &scripts,
            start..i,
            bounds,
            Run {
                bytes,
                level,
                font: style.font.font,
                script: scripts.get(start),
                style: c_style,
            },
            style,
            shaper,
            &mut runs,
            work,
        )
        .await?;
    }
    Ok(Itemization {
        runs: runs.gather(work).await,
        committed_through,
        edges,
        boxes,
        contexts,
    })
}

/// Own the fallback cursor in the preparation task. A reply is read before
/// the next target is posted, so only one window's reply is retained here.
/// Coalesces font fallback across consecutive same-(style, level) script runs
/// and splits each returned `(range, font)` back into uniform-script `Run`s.
#[allow(clippy::too_many_arguments)]
async fn fallback_runs(
    flow: &Flow,
    scripts: &Scripts,
    cells: Range<usize>,
    paragraph_bounds: &GraphemeBounds,
    run: Run,
    style: &TextStyle,
    shaper: &mut dyn Shaper,
    runs: &mut crate::work::Parts<Run>,
    work: &mut crate::work::Work,
) -> Result<(), exact_layout::LayoutRefusal> {
    let paragraph = &flow.text;
    let text = &paragraph[run.bytes.clone()];
    let scalars = cells.len();
    let limit = shaper
        .fallback_window_limit()
        .min(exact_layout::FALLBACK_BYTES_PER_POLL);
    let mut bounds = None;
    if text.len() > limit {
        bounds = Some(run_boundaries(paragraph_bounds, run.bytes.start, text, scalars, work).await);
    }
    let mut cell_cursor = cells.start;
    let mut at = 0;
    while at < text.len() {
        let (target_end, next) = if text.len() - at > limit {
            let (bounds, origin) = bounds.as_ref().unwrap();
            let cut = origin + at + limit;
            let (last, after) = match &**bounds {
                GraphemeBounds::EveryByte(_) => (cut, cut + 1),
                GraphemeBounds::Explicit(v) => {
                    let i = v.partition_point(|&byte| byte <= cut);
                    (v[i - 1], v[i])
                }
            };
            let end = last - origin;
            if end == at {
                // A grapheme can outgrow a window. Select its font using its
                // first scalar and keep the whole grapheme in that font.
                let scalar_end = at + text[at..].chars().next().unwrap().len_utf8();
                if scalar_end - at > limit {
                    return Err(exact_layout::LayoutRefusal::Leaf(
                        exact_layout::LeafFailure::Unavailable,
                    ));
                }
                (scalar_end, (after - origin).min(text.len()))
            } else {
                (end, end)
            }
        } else {
            (text.len(), text.len())
        };
        if work.can_wait_for_shaping {
            crate::work::checkpoint().await;
        }
        let target = run.bytes.start + at..run.bytes.start + target_end;
        let fonts = shaper.fallback_window(paragraph, target, &style.font, style.lang);
        if fonts.len() > 1 && bounds.is_none() {
            bounds =
                Some(run_boundaries(paragraph_bounds, run.bytes.start, text, scalars, work).await);
        }
        let mut consumed = 0;
        for (range, font) in fonts {
            charge!(work);
            assert!(
                range.start == consumed
                    && range.start < range.end
                    && range.end <= target_end - at
                    && text.is_char_boundary(at + range.end),
                "invalid fallback range"
            );
            let start = at + range.start;
            let end = at + range.end;
            assert!(
                end == text.len()
                    || (end == target_end && end != next)
                    || bounds
                        .as_ref()
                        .is_some_and(|(bounds, origin)| bounds.contains(origin + end)),
                "fallback split a grapheme"
            );
            consumed = range.end;
            let end = if end == target_end { next } else { end };
            let abs_start = run.bytes.start + start;
            let abs_end = run.bytes.start + end;
            let mut stitch_first = at != 0 && range.start == 0;
            let mut push_segment = |bytes: Range<usize>, script: Script| {
                if core::mem::take(&mut stitch_first) {
                    if let Some(prev) = runs
                        .last_mut()
                        .filter(|p| p.font == font && p.script == script)
                    {
                        prev.bytes.end = bytes.end;
                        return;
                    }
                }
                runs.push(Run {
                    bytes,
                    font,
                    script,
                    ..run
                });
            };
            let mut seg_start = abs_start;
            let mut seg_script;
            if let Scripts::Uniform(s) = *scripts {
                seg_script = s;
            } else {
                while cell_cursor < cells.end && flow.cells[cell_cursor].byte() < abs_start {
                    charge!(work);
                    cell_cursor += 1;
                }
                seg_script = (cell_cursor < cells.end)
                    .then(|| scripts.get(cell_cursor))
                    .unwrap_or(run.script);
                while cell_cursor < cells.end && flow.cells[cell_cursor].byte() < abs_end {
                    charge!(work);
                    let c_byte = flow.cells[cell_cursor].byte();
                    let c_script = scripts.get(cell_cursor);
                    if c_script != seg_script && c_byte > seg_start {
                        push_segment(seg_start..c_byte, seg_script);
                        seg_start = c_byte;
                        seg_script = c_script;
                    } else if c_byte == seg_start {
                        seg_script = c_script;
                    }
                    cell_cursor += 1;
                }
            }
            if seg_start < abs_end {
                push_segment(seg_start..abs_end, seg_script);
            }
        }
        assert_eq!(
            at + consumed,
            target_end,
            "font fallback left text uncovered"
        );
        at = next;
    }
    Ok(())
}

/// A style or bidi split inside a grapheme starts a run with its own initial
/// segmentation state. Other runs can use the paragraph's boundary table.
async fn run_boundaries<'a>(
    paragraph: &'a GraphemeBounds,
    start: usize,
    text: &str,
    scalars: usize,
    work: &mut crate::work::Work,
) -> (Cow<'a, GraphemeBounds>, usize) {
    if paragraph.contains(start) {
        (Cow::Borrowed(paragraph), start)
    } else {
        (
            Cow::Owned(boundary_steps_compact(text, scalars, None, work).await),
            0,
        )
    }
}

#[cfg(test)]
#[path = "itemize/script_tests.rs"]
mod tests;

#[cfg(test)]
mod fallback_tests;
