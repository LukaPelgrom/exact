#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use core::{cell::OnceCell, ops::Range};
use exact_layout::{Direction, LayoutUnit, NodeKey, TextStyle, UnicodeBidi, VerticalAlign};
#[derive(Clone, Debug, PartialEq)]
pub enum ItemKind {
    Text,
    InlineBoxStart {
        node: NodeKey,
        direction: Direction,
        continuation: bool,
        padding_start: LayoutUnit,
        border_start: LayoutUnit,
        margin_start: LayoutUnit,
        vertical_align: VerticalAlign,
        /// No padding, border or margin on any side and not positioned:
        /// the box's rectangles are those of its contents.
        paint_only: bool,
    },
    InlineBoxEnd {
        node: NodeKey,
        padding_end: LayoutUnit,
        border_end: LayoutUnit,
        margin_end: LayoutUnit,
    },
    EmptyInline {
        decorated: bool,
    },
    AtomicInline {
        node: NodeKey,
        width: LayoutUnit,
        height: LayoutUnit,
        baseline: LayoutUnit,
        vertical_align: VerticalAlign,
        /// The place of an out-of-flow box: it has no fragment on the line,
        /// so white space before it at a line's end is still the line's
        /// trailing white space (CSS Text 3 §4.1.3).
        out_of_flow: bool,
    },
    ForcedBreak,
    Tab,
    SoftHyphen,
    BidiControl(char),
}
/// The parts of the place rule (LLP 1186). A development paragraph can leave
/// one out, so that a captured control family shows which of its controls
/// each decides (LLP 1177.010 W1); a release build cannot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlaceRule {
    /// A box whose entire text collapses keeps an empty inline position.
    CollapsedBox,
    /// A preserved newline supplies its source range at the line edge.
    NewlineRange,
    /// A forced ending outside a kept space’s bidi item follows its soft wrap.
    WrapBeforeNewline,
    /// A preserved tab spans the distance to its stop in text selection.
    TabRange,
    /// A directional mark occupies its source position in the visual line.
    DirectionalMark,
    /// A discretionary hyphen has a source position and a separate painted glyph.
    DiscretionaryPiece,
    /// A word ending in a discretionary hyphen must fit before its following space.
    HyphenBeforeSpace,
    /// Break-spaces fits bidi text items and publishes a space at its visual level.
    BreakSpacesLevel,
    /// A paragraph’s first preserved spaces are a separate text item.
    LeadingSpaceRun,
    /// A fitting soft continuation of a hanging text item splits at its first space.
    SpaceAfterPlace,
    /// A break between preserved spaces also falls after the intervening places.
    PlaceBetweenSpaces,
    /// A soft break projected through separated places retains the leading opportunity.
    SeparatedPlaces,
    /// An overflowing word keeps the place within a continuous run of hanging space.
    OverflowingWord,
    /// White-space collapsing reads past a place.
    Collapsing,
    /// A line's leading collapsible spaces are removed past a place.
    LeadingTrim,
    /// White space before a place that ends a line trails by its own
    /// `white-space`, not the place's.
    TrailingTrim,
    /// White space a reordered line keeps before its last places is reset.
    Reset,
    /// A wrap the text allows where a place stands may fall on either side
    /// of it.
    Wrap,
    /// A soft hyphen taken before a place draws its hyphen.
    SoftHyphen,
    /// A paragraph's last break stays its end where an empty inline box
    /// and a place end the paragraph.
    EndStays,
    /// A character the reordering removed is painted beside the cell after
    /// it on its line, at that cell's level.
    RemovedBesideNext,
}
impl ItemKind {
    /// A source-bearing instance has its own selection interval outside glyph clusters.
    pub fn glyphless_interval(&self) -> bool {
        matches!(
            self,
            Self::Tab | Self::ForcedBreak | Self::BidiControl('\u{200e}' | '\u{200f}' | '\u{61c}')
        )
    }

    /// The place of an out-of-flow box. It is no content of its line (LLP
    /// 1186): white-space collapsing, the trimming of a line's leading and
    /// trailing white space, the reset of trailing white space when a line
    /// is reordered and the hyphen of a taken soft hyphen all read the
    /// paragraph as if the place were not there, whatever its own style.
    pub(crate) fn place(&self) -> bool {
        matches!(
            self,
            ItemKind::AtomicInline {
                out_of_flow: true,
                ..
            }
        )
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub kind: ItemKind,
    pub bytes: Range<usize>,
    pub source: Range<usize>,
    pub style: usize,
}
#[derive(Clone, Default)]
pub struct Items {
    text: String,
    items: crate::work::Parts<Item>,
    contiguous: OnceCell<Vec<Item>>,
    releases: Option<exact_layout::FragmentArena>,
    utf16: OnceCell<Vec<(usize, usize)>>,
    /// The open inline boxes and whether each, or a box around it, has an
    /// edge: an empty box's paint position is derived here, so every path
    /// that builds items (the collector, an edit's window) makes the same.
    open: Vec<(NodeKey, bool)>,
}
impl core::fmt::Debug for Items {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Items")
            .field("text", &self.text)
            .field("items", &self.items)
            .finish_non_exhaustive()
    }
}
impl Items {
    /// An inline collector whose parts are released by its layout job.
    pub(crate) fn with_releases(releases: exact_layout::FragmentArena) -> Self {
        let mut items = Self::default();
        items.attach_releases(releases);
        items
    }
    pub(crate) fn attach_releases(&mut self, releases: exact_layout::FragmentArena) {
        self.releases = Some(releases);
    }
    pub fn plain(text: &str) -> Self {
        let mut items = Self::default();
        items.push_text(text, 0, 0);
        items
    }
    pub fn text(&self) -> &str {
        &self.text
    }
    pub fn items(&self) -> &[Item] {
        self.contiguous
            .get_or_init(|| self.iter().cloned().collect())
    }
    pub(crate) fn iter(&self) -> impl Iterator<Item = &Item> {
        self.items.iter()
    }
    pub fn utf16_offset(&self, byte: usize) -> Option<usize> {
        let map = self.utf16.get_or_init(|| {
            let mut utf16 = 0;
            let mut map: Vec<_> = self
                .text
                .char_indices()
                .map(|(i, ch)| {
                    let entry = (i, utf16);
                    utf16 += ch.len_utf16();
                    entry
                })
                .collect();
            map.push((self.text.len(), utf16));
            map
        });
        map.binary_search_by_key(&byte, |p| p.0)
            .ok()
            .map(|i| map[i].1)
    }
    pub fn push_text(&mut self, s: &str, source: usize, style: usize) {
        let mut run = 0;
        for (i, ch) in s.char_indices() {
            let kind = match ch {
                '\r' | '\n' | '\u{b}' | '\u{c}' | '\u{85}' | '\u{2028}' | '\u{2029}' => {
                    ItemKind::ForcedBreak
                }
                '\t' => ItemKind::Tab,
                '\u{ad}' => ItemKind::SoftHyphen,
                '\u{202a}'..='\u{202e}'
                | '\u{2066}'..='\u{2069}'
                | '\u{200e}'
                | '\u{200f}'
                | '\u{61c}' => ItemKind::BidiControl(ch),
                _ => continue,
            };
            if i > run {
                self.append(ItemKind::Text, &s[run..i], source + run..source + i, style)
            }
            run = i + ch.len_utf8();
            self.append(kind, &s[i..run], source + i..source + run, style);
        }
        if run < s.len() {
            self.append(
                ItemKind::Text,
                &s[run..],
                source + run..source + s.len(),
                style,
            )
        }
    }
    pub fn push(&mut self, kind: ItemKind, source: Range<usize>, style: usize) {
        match kind {
            ItemKind::InlineBoxStart {
                node, paint_only, ..
            } => {
                let outer = self.open.last().is_some_and(|o| o.1);
                self.open.push((node, outer || !paint_only));
            }
            ItemKind::InlineBoxEnd { node, .. } => {
                let decorated = self
                    .open
                    .iter()
                    .rposition(|o| o.0 == node)
                    .map(|i| self.open.drain(i..).next().unwrap().1);
                let empty = matches!(
                    self.items.last(),
                    Some(Item { kind: ItemKind::InlineBoxStart { node: start, .. }, .. }) if *start == node
                );
                if let (true, Some(decorated)) = (empty, decorated) {
                    self.push(
                        ItemKind::EmptyInline { decorated },
                        source.start..source.start,
                        style,
                    );
                }
            }
            _ => (),
        }
        let mut buf = [0; 4];
        let s = match kind {
            ItemKind::AtomicInline { .. } => "\u{fffc}",
            // A paint position that is no character of the paragraph: a
            // word joiner is removed by the bidi algorithm (UAX #9 X9), is
            // not white space and has no script; line breaking projects it
            // out.
            ItemKind::EmptyInline { .. } => "\u{2060}",
            ItemKind::ForcedBreak => "\u{2028}",
            ItemKind::Tab => "\t",
            ItemKind::SoftHyphen => "\u{ad}",
            ItemKind::BidiControl(c) => c.encode_utf8(&mut buf),
            ItemKind::InlineBoxStart { .. } | ItemKind::InlineBoxEnd { .. } => "",
            ItemKind::Text => panic!("use push_text for text"),
        };
        self.append(kind, s, source, style)
    }
    /// Appends the controls surrounding a styled inline. Each virtual scalar maps
    /// to the insertion point at its opening or closing source edge.
    pub fn push_bidi_edge(
        &mut self,
        mode: UnicodeBidi,
        direction: Direction,
        opening: bool,
        source: usize,
        style: usize,
    ) {
        let (open, close) = crate::bidi::controls(mode, direction);
        for ch in (if opening { open } else { close }).chars() {
            self.push(ItemKind::BidiControl(ch), source..source, style)
        }
    }
    fn append(&mut self, kind: ItemKind, s: &str, source: Range<usize>, style: usize) {
        self.utf16.take();
        let start = self.text.len();
        self.text.push_str(s);
        let item = Item {
            kind,
            bytes: start..self.text.len(),
            source,
            style,
        };
        if let Some(view) = self.contiguous.get_mut() {
            view.push(item.clone());
        }
        self.items.push(item);
    }
}
impl Drop for Items {
    fn drop(&mut self) {
        if let Some(arena) = &self.releases {
            core::mem::take(&mut self.items).retire(arena);
        }
    }
}
const TAG_TEXT: u32 = 0;
const TAG_FORCED_BREAK: u32 = 1;
const TAG_TAB: u32 = 2;
const TAG_SOFT_HYPHEN: u32 = 3;
const TAG_EMPTY_PLAIN: u32 = 4;
const TAG_EMPTY_DECORATED: u32 = 5;
const TAG_BIDI_CONTROL: u32 = 6;
const TAG_ATOMIC_INLINE: u32 = 7;
const TAG_ATOMIC_PLACE: u32 = 8;
const TAG_CLOSING_EDGE: u32 = 9;
const TAG_LEADING_PLACE: u32 = 10;

/// Rare out-of-band payload for an `ItemKind::AtomicInline` cell, stored in
/// `Flow::atomics` so plain text cells stay 20 bytes (LLP 1186.004 S1).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AtomicCell {
    pub node: NodeKey,
    pub width: LayoutUnit,
    pub height: LayoutUnit,
    pub baseline: LayoutUnit,
    pub vertical_align: VerticalAlign,
    pub out_of_flow: bool,
}

/// Compact 8-byte cell in a collapsed paragraph flow (LLP 1186.004 S1).
/// Source ranges and style indices live in optional side tables on `Flow`
/// (`sources`, `cell_styles`), costing zero bytes on plain single-style text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cell {
    byte: u32,
    /// Bits 0..21 hold the scalar, bit 21 the collapsed wrap, bits 22..24
    /// a place's following separator, bits 24..28 the tag and bit 28 whether
    /// letter spacing follows.
    ch_and_tag: u32,
}

// A removed space may allow wrapping while the retained space owns the glyph.
const COLLAPSED_WRAP: u32 = 1 << 21;
const BEFORE_SPACE: u32 = 1 << 22;
const BEFORE_BREAK: u32 = 1 << 23;
const TAG_SHIFT: u32 = 24;
const LETTER_SPACING: u32 = 1 << 28;
const CHAR_MASK: u32 = 0x001F_FFFF;

impl Cell {
    #[inline(always)]
    fn new(byte: usize, ch: char, tag: u32) -> Self {
        Self {
            byte: u32::try_from(byte).expect("paragraph exceeds u32 byte range"),
            ch_and_tag: (ch as u32) | (tag << TAG_SHIFT),
        }
    }
    #[inline(always)]
    fn tag(self) -> u32 {
        (self.ch_and_tag >> TAG_SHIFT) & 0xF
    }
    #[inline(always)]
    pub fn byte(self) -> usize {
        self.byte as usize
    }
    #[inline(always)]
    pub fn ch(self) -> char {
        char::from_u32(self.ch_and_tag & CHAR_MASK).expect("valid cell scalar")
    }
    pub(crate) fn allow_collapsed_wrap(&mut self) {
        self.ch_and_tag |= COLLAPSED_WRAP;
    }
    pub(crate) fn collapsed_wrap(self) -> bool {
        self.ch_and_tag & COLLAPSED_WRAP != 0
    }

    pub(crate) fn space_letter(&mut self) {
        self.ch_and_tag |= LETTER_SPACING;
    }

    pub(crate) fn add_spacing(self, advance: &mut f64, style: &TextStyle) {
        if self.ch_and_tag & LETTER_SPACING != 0 {
            *advance += style.letter_spacing.to_f64();
        }
        if self.ch() == ' ' {
            *advance += style.word_spacing.to_f64();
        }
    }

    #[inline(always)]
    pub fn is_text(self) -> bool {
        self.tag() == TAG_TEXT
    }
    #[inline(always)]
    pub fn is_forced_break(self) -> bool {
        self.tag() == TAG_FORCED_BREAK
    }
    #[inline(always)]
    pub fn is_tab(self) -> bool {
        self.tag() == TAG_TAB
    }
    #[inline(always)]
    pub fn is_soft_hyphen(self) -> bool {
        self.tag() == TAG_SOFT_HYPHEN
    }
    #[inline(always)]
    pub fn is_empty_inline(self) -> bool {
        matches!(
            self.tag(),
            TAG_EMPTY_PLAIN | TAG_EMPTY_DECORATED | TAG_CLOSING_EDGE
        )
    }
    #[inline(always)]
    pub(crate) fn is_closing_edge(self) -> bool {
        self.tag() == TAG_CLOSING_EDGE
    }
    #[inline(always)]
    pub fn is_undecorated_empty(self) -> bool {
        self.tag() == TAG_EMPTY_PLAIN
    }
    #[inline(always)]
    pub fn is_bidi_control(self) -> bool {
        self.tag() == TAG_BIDI_CONTROL
    }
    #[inline(always)]
    pub fn is_atomic(self) -> bool {
        matches!(
            self.tag(),
            TAG_ATOMIC_INLINE | TAG_ATOMIC_PLACE | TAG_LEADING_PLACE
        )
    }
    #[inline(always)]
    pub fn is_place(self) -> bool {
        matches!(self.tag(), TAG_ATOMIC_PLACE | TAG_LEADING_PLACE)
    }

    pub(crate) fn mark_separator(&mut self, next: Option<Self>) {
        debug_assert!(self.is_place());
        self.ch_and_tag |= match next {
            Some(c) if matches!(c.ch(), ' ' | '\t') => BEFORE_SPACE,
            Some(c) if c.is_forced_break() => BEFORE_BREAK,
            _ => 0,
        };
    }

    pub(crate) fn precedes_space(self) -> bool {
        self.ch_and_tag & BEFORE_SPACE != 0
    }

    pub(crate) fn precedes_break(self) -> bool {
        self.ch_and_tag & BEFORE_BREAK != 0
    }

    pub(crate) fn is_leading_place(self) -> bool {
        self.tag() == TAG_LEADING_PLACE
    }

    #[inline(always)]
    pub fn is_outside_line_breaking(self) -> bool {
        self.is_empty_inline() || self.is_place()
    }

    #[inline(always)]
    pub fn is_glyphless_interval(self) -> bool {
        match self.tag() {
            TAG_TAB | TAG_FORCED_BREAK => true,
            TAG_BIDI_CONTROL => matches!(self.ch(), '\u{200e}' | '\u{200f}' | '\u{61c}'),
            _ => false,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Flow {
    pub text: exact_layout::ShapeParagraph,
    pub cells: Vec<Cell>,
    pub edges: Vec<Item>,
    /// Optional per-cell `(source_start, source_end)` pairs; empty when every
    /// cell maps 1-to-1 to `cell.byte()..cell.byte() + cell.ch().len_utf8()`.
    sources: Vec<(u32, u32)>,
    /// Optional per-cell style indices; empty when every cell uses style `0`.
    cell_styles: Vec<u32>,
    atomics: Vec<(u32, AtomicCell)>,
    pub(crate) has_paint_positions: bool,
    pub(crate) space_or_hyphen_shapes: Vec<u32>,
    /// An out-of-flow box has its place in the paragraph.
    pub(crate) has_place: bool,
    indices: Vec<u32>,
}
impl Flow {
    pub(crate) fn with_capacity(bytes: usize, cells: usize) -> Self {
        Self {
            text: exact_layout::ShapeParagraph::with_capacity(bytes),
            cells: Vec::with_capacity(cells),
            ..Self::default()
        }
    }

    /// Single-pass constructor for plain single-style text requiring no
    /// white-space collapsing, avoiding temporary `RawCell` storage.
    pub(crate) async fn from_plain_text_steps(s: &str, work: &mut crate::work::Work) -> Self {
        let mut flow = Self::with_capacity(s.len(), s.len());
        let mut start = 0;
        while start < s.len() {
            let end = s.floor_char_boundary(start + 256);
            let chunk = &s[start..end];
            charge_chunk!(work, chunk.len());
            flow.text.push_str(chunk);
            if chunk.is_ascii() {
                flow.cells.extend(
                    chunk
                        .bytes()
                        .enumerate()
                        .map(|(i, b)| Cell::new(start + i, b as char, TAG_TEXT)),
                );
            } else {
                flow.cells.extend(
                    chunk
                        .char_indices()
                        .map(|(i, ch)| Cell::new(start + i, ch, TAG_TEXT)),
                );
            }
            start = end;
        }
        flow.finish_indices(work).await;
        flow
    }

    /// Single-pass constructor for plain single-style text with only repeated
    /// ASCII spaces to collapse, avoiding temporary `RawCell` storage and reallocs.
    pub(crate) async fn from_collapsed_spaces_steps(
        s: &str,
        collapsed_bytes: usize,
        work: &mut crate::work::Work,
    ) -> Self {
        let mut flow = Self::with_capacity(collapsed_bytes, collapsed_bytes);
        flow.sources.reserve(collapsed_bytes);
        u32::try_from(s.len()).expect("source exceeds u32 byte range");
        let mut start = 0;
        while start < s.len() {
            let end = s.floor_char_boundary(start + 256);
            charge_chunk!(work, end - start);
            for (offset, ch) in s[start..end].char_indices() {
                let at = start + offset;
                let next = (at + ch.len_utf8()) as u32;
                if ch == ' ' && at > 0 && s.as_bytes()[at - 1] == b' ' {
                    flow.sources.last_mut().unwrap().1 = next;
                } else {
                    flow.cells.push(Cell::new(flow.text.len(), ch, TAG_TEXT));
                    flow.text.push(ch);
                    flow.sources.push((at as u32, next));
                }
            }
            start = end;
        }
        flow.finish_indices(work).await;
        flow
    }

    pub(crate) fn is_ascii(&self) -> bool {
        self.text.len() == self.cells.len()
    }

    pub(crate) fn push_raw(
        &mut self,
        ch: char,
        source: Range<usize>,
        style: usize,
        kind: ItemKind,
        leading: bool,
    ) {
        let byte = self.text.len();
        let ch_len = ch.len_utf8();
        let tag = match kind {
            ItemKind::Text => TAG_TEXT,
            ItemKind::ForcedBreak => TAG_FORCED_BREAK,
            ItemKind::Tab => TAG_TAB,
            ItemKind::SoftHyphen => TAG_SOFT_HYPHEN,
            ItemKind::EmptyInline { decorated: false } => TAG_EMPTY_PLAIN,
            ItemKind::EmptyInline { decorated: true } => TAG_EMPTY_DECORATED,
            ItemKind::BidiControl(_) => TAG_BIDI_CONTROL,
            ItemKind::AtomicInline {
                node,
                width,
                height,
                baseline,
                vertical_align,
                out_of_flow,
            } => {
                let cell_idx =
                    u32::try_from(self.cells.len()).expect("paragraph exceeds cluster index range");
                self.atomics.push((
                    cell_idx,
                    AtomicCell {
                        node,
                        width,
                        height,
                        baseline,
                        vertical_align,
                        out_of_flow,
                    },
                ));
                if !out_of_flow {
                    TAG_ATOMIC_INLINE
                } else if leading {
                    TAG_LEADING_PLACE
                } else {
                    TAG_ATOMIC_PLACE
                }
            }
            ItemKind::InlineBoxEnd { .. } if ch == '\u{2060}' => TAG_CLOSING_EDGE,
            ItemKind::InlineBoxStart { .. } | ItemKind::InlineBoxEnd { .. } => {
                unreachable!("inline box edges live in Flow::edges")
            }
        };
        let cell = Cell::new(byte, ch, tag);
        let identity_source = source.start == byte && source.end == byte + ch_len;
        if !self.sources.is_empty() || !identity_source {
            if self.sources.is_empty() {
                self.sources
                    .reserve(self.cells.capacity().max(self.cells.len() + 1));
                for &prev in &self.cells {
                    let b = prev.byte;
                    self.sources.push((b, b + prev.ch().len_utf8() as u32));
                }
            }
            self.sources.push((
                u32::try_from(source.start).expect("source exceeds u32 byte range"),
                u32::try_from(source.end).expect("source exceeds u32 byte range"),
            ));
        }
        if !self.cell_styles.is_empty() || style != 0 {
            if self.cell_styles.is_empty() {
                self.cell_styles.resize(self.cells.len(), 0);
            }
            self.cell_styles
                .push(u32::try_from(style).expect("style index exceeds u32 range"));
        }
        self.has_paint_positions |= cell.is_outside_line_breaking();
        self.has_place |= cell.is_place();
        self.text.push(ch);
        if matches!(tag, TAG_TAB | TAG_SOFT_HYPHEN) {
            self.space_or_hyphen_shapes.push(
                u32::try_from(self.cells.len()).expect("paragraph exceeds cluster index range"),
            );
        }
        self.cells.push(cell);
    }

    pub(crate) fn push_copied_cell(&mut self, source: &Flow, i: usize) {
        let cell = source.cells[i];
        self.push_raw(
            cell.ch(),
            source.source(i),
            source.style(i),
            source.cell_kind(i),
            cell.is_leading_place(),
        );
        self.cells.last_mut().unwrap().ch_and_tag = cell.ch_and_tag;
    }

    /// Builds the O(1) byte-to-cell lookup table only when the flow is both
    /// multi-byte UTF-8 and larger than 1024 cells; ASCII and typical flows
    /// resolve directly without retaining `indices`.
    pub(crate) async fn finish_indices(&mut self, work: &mut crate::work::Work) {
        self.cells.shrink_to_fit();
        if !self.sources.is_empty() {
            self.sources.shrink_to_fit();
        }
        if !self.cell_styles.is_empty() {
            self.cell_styles.shrink_to_fit();
        }
        if !self.is_ascii() && self.cells.len() > 1024 {
            let mut indices = Vec::with_capacity(self.text.len());
            for (i, c) in self.cells.iter().enumerate() {
                charge!(work);
                let idx = i as u32;
                indices.push(idx);
                indices.extend(core::iter::repeat_n(idx + 1, c.ch().len_utf8() - 1));
            }
            self.indices = indices;
        }
    }

    #[inline(always)]
    pub fn source_start(&self, i: usize) -> usize {
        if self.sources.is_empty() {
            self.cells[i].byte()
        } else {
            self.sources[i].0 as usize
        }
    }

    #[inline(always)]
    pub fn source_end(&self, i: usize) -> usize {
        if self.sources.is_empty() {
            let c = self.cells[i];
            c.byte() + c.ch().len_utf8()
        } else {
            self.sources[i].1 as usize
        }
    }

    #[inline(always)]
    pub fn source(&self, i: usize) -> Range<usize> {
        self.source_start(i)..self.source_end(i)
    }

    #[inline(always)]
    pub fn style(&self, i: usize) -> usize {
        if self.cell_styles.is_empty() {
            0
        } else {
            self.cell_styles[i] as usize
        }
    }

    #[inline]
    pub(crate) fn has_atomics(&self) -> bool {
        !self.atomics.is_empty()
    }

    /// Looks up the rare `AtomicCell` payload for cell index `i`.
    #[inline]
    pub fn atomic(&self, i: usize) -> Option<&AtomicCell> {
        let key = i as u32;
        self.atomics
            .binary_search_by_key(&key, |&(idx, _)| idx)
            .ok()
            .map(|pos| &self.atomics[pos].1)
    }

    /// Reconstructs the full `ItemKind` for cell index `i`.
    #[inline]
    pub fn cell_kind(&self, i: usize) -> ItemKind {
        let cell = self.cells[i];
        match cell.tag() {
            TAG_TEXT => ItemKind::Text,
            TAG_FORCED_BREAK => ItemKind::ForcedBreak,
            TAG_TAB => ItemKind::Tab,
            TAG_SOFT_HYPHEN => ItemKind::SoftHyphen,
            TAG_EMPTY_PLAIN => ItemKind::EmptyInline { decorated: false },
            TAG_EMPTY_DECORATED | TAG_CLOSING_EDGE => ItemKind::EmptyInline { decorated: true },
            TAG_BIDI_CONTROL => ItemKind::BidiControl(cell.ch()),
            TAG_ATOMIC_INLINE | TAG_ATOMIC_PLACE | TAG_LEADING_PLACE => {
                let a = self.atomic(i).expect("atomic cell payload");
                ItemKind::AtomicInline {
                    node: a.node,
                    width: a.width,
                    height: a.height,
                    baseline: a.baseline,
                    vertical_align: a.vertical_align,
                    out_of_flow: a.out_of_flow,
                }
            }
            _ => unreachable!("invalid cell tag"),
        }
    }

    pub(crate) fn edges_at(&self, byte: usize) -> impl Iterator<Item = &Item> {
        let start = self.edges.partition_point(|edge| edge.bytes.start < byte);
        self.edges[start..]
            .iter()
            .take_while(move |edge| edge.bytes.start == byte)
    }
    /// One flag per opening inline, from outermost to innermost.
    pub(crate) fn opening_decorations_at(&self, byte: usize) -> impl Iterator<Item = bool> + '_ {
        self.edges_at(byte).filter_map(|edge| match edge.kind {
            ItemKind::InlineBoxStart { paint_only, .. } => Some(!paint_only),
            _ => None,
        })
    }
    fn last_edge(&self, start: usize, end: usize) -> Option<&Item> {
        let past = self.edges.partition_point(|edge| edge.bytes.start <= end);
        let edge = self.edges[..past].last()?;
        (edge.bytes.start >= start).then_some(edge)
    }
    pub(crate) fn opens_inline_at(&self, byte: usize) -> bool {
        matches!(
            self.last_edge(byte, byte).map(|edge| &edge.kind),
            Some(ItemKind::InlineBoxStart { .. })
        )
    }
    /// A group of places resumes the surrounding text when the last
    /// edge through the separator closes an inline.
    pub(crate) fn resumes_outer_text(&self, start: usize, end: usize) -> bool {
        self.closing_style(start, end).is_some()
    }
    pub(crate) fn closing_style(&self, start: usize, end: usize) -> Option<usize> {
        let edge = self.last_edge(start, end)?;
        matches!(edge.kind, ItemKind::InlineBoxEnd { .. }).then_some(edge.style)
    }
    /// Whether a source text item continues between these two characters.
    /// Even equal computed styles can belong to distinct text fragments.
    pub(crate) fn same_text_item(&self, left: usize, right: usize) -> bool {
        self.style(left) == self.style(right)
            && self.last_edge(self.byte(left) + 1, self.byte(right)).is_none()
            // An atomic or a place between them ends the item.
            && self
                .atomics
                .get(self.atomics.partition_point(|&(i, _)| (i as usize) < left))
                .is_none_or(|&(i, _)| i as usize > right)
    }

    pub fn styles_valid(&self, styles: &[TextStyle]) -> bool {
        if self.cell_styles.is_empty() {
            !styles.is_empty() || self.cells.is_empty()
        } else {
            self.cell_styles
                .iter()
                .all(|&s| (s as usize) < styles.len())
        }
    }
    #[inline]
    pub fn index(&self, byte: usize) -> usize {
        if self.is_ascii() {
            byte.min(self.cells.len())
        } else if !self.indices.is_empty() {
            self.indices
                .get(byte)
                .map_or(self.cells.len(), |&i| i as usize)
        } else {
            self.cells.partition_point(|c| c.byte() < byte)
        }
    }
    #[inline]
    pub fn byte(&self, i: usize) -> usize {
        self.cells.get(i).map_or(self.text.len(), |c| c.byte())
    }
}

#[cfg(test)]
#[path = "items_tests.rs"]
mod tests;
