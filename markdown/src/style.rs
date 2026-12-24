//! How to draw a source string: paragraphs, spans, and what to hide.

use crate::atoms::{self, Atom, Atoms};
use crate::block::{self, Block, BlockKind, MarkerKind, B};
use crate::inline::{self, Construct, Mark};
use crate::offsets::Offsets;
use crate::{Range, IMAGE, LINK, MARKER};
use std::collections::BTreeMap;

/// A block's paragraph style.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ParagraphKind {
    /// Ordinary prose.
    Body,
    /// A heading of level 1 to 6.
    Heading(u8),
    /// A bulleted list item.
    Bullet,
    /// A numbered list item; its number is visible text.
    Ordered,
    /// A task item, checked or not.
    Task(bool),
    /// A thematic break.
    Rule,
    /// A code block's fence line: collapsed unless revealed.
    Fence,
    /// A code block's lines, with its info string.
    Code(String),
    /// A footnote definition.
    Footnote,
    /// A pipe table's source lines, drawn in a fixed pitch.
    Table,
    /// A lone URL of a known provider.
    Embed,
    /// A lone image.
    Image,
    /// A lone video file.
    Video,
}

/// One block of the source and how its paragraphs are set.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Paragraph {
    /// The block's lines, without the final newline.
    pub range: Range,
    /// Start of the first line's content after block markers, or `range.end`
    /// for a block with no inline content.
    pub content: u32,
    /// Its style.
    pub kind: ParagraphKind,
    /// List nesting, from zero.
    pub depth: u8,
    /// Block quote nesting; zero is unquoted.
    pub quote: u8,
}

/// A stretch of one inline style. Spans are sorted and never overlap.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Span {
    /// The text it covers.
    pub range: Range,
    /// `BOLD | ITALIC | …` flags.
    pub style: u8,
    /// A link's target or an image's source; empty otherwise.
    pub href: String,
}

/// What is drawn in place of a range of source.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Replacement {
    /// A bullet glyph.
    Bullet,
    /// A checkbox.
    TaskBox(bool),
    /// A horizontal rule across the line.
    Rule,
    /// A superscript footnote mark with this text.
    Footnote(String),
}

/// A range drawn as something other than its characters.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Replaced {
    /// The source it stands for.
    pub range: Range,
    /// What is drawn.
    pub with: Replacement,
}

/// Everything a host needs to draw a source string.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Styled {
    /// Every block, in order.
    pub paragraphs: Vec<Paragraph>,
    /// Inline styles, sorted, never overlapping.
    pub spans: Vec<Span>,
    /// Marker ranges that draw nothing, sorted, never overlapping.
    pub hidden: Vec<Range>,
    /// Ranges drawn as a glyph or a mark, sorted.
    pub replaced: Vec<Replaced>,
    /// Every footnote label, in the order its first reference appears.
    pub footnotes: Vec<Footnote>,
    /// Every bracketed link and image that is not an atom, in source order.
    pub links: Vec<LinkSyntax>,
    /// Matched (opener, closer) ranges for emphasis, code and strikethrough,
    /// excluding syntax inside atoms.
    pub delimiters: Vec<(Range, Range)>,
    /// The inline atoms (LLP 1045.000 D1), sorted, never overlapping. No
    /// hidden range lies inside one, and an atom link is not in `links`.
    pub atoms: Vec<Atom>,
}

/// A bracketed link's or image's own syntax, whether hidden or revealed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkSyntax {
    /// Its opener: `[`, or an image's `![`.
    pub open: Range,
    /// Its `](target)`, a title included.
    pub close: Range,
}

/// A footnote of the document: its label, and where it is written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Footnote {
    /// The label as written after `[^`.
    pub label: String,
    /// The number drawn for it: its position in first-reference order, from 1.
    pub ordinal: u32,
    /// Each `[^label]` reference, in order.
    pub references: Vec<Range>,
    /// The `[^label]:` definition paragraph, if there is one.
    pub definition: Option<Range>,
}

/// The analysis in bytes, shared by styling, editing and plain text.
#[derive(Default)]
pub(crate) struct Analysis {
    pub blocks: Vec<Block>,
    pub spans: Vec<(B, u8, String)>,
    pub hidden: Vec<B>,
    pub replaced: Vec<(B, Replacement)>,
    pub constructs: Vec<Construct>,
    /// (label, reference ranges, definition block range)
    pub footnotes: Vec<(String, Vec<B>, Option<B>)>,
    /// The inline atoms, sorted (LLP 1045.000 D1).
    pub atoms: Vec<atoms::Found>,
}

fn touches(reveal: &Option<B>, construct: &B) -> bool {
    reveal.as_ref().is_some_and(|r| {
        r.start <= construct.end
            && (if r.is_empty() {
                construct.start <= r.end
            } else {
                construct.start < r.end
            })
    })
}

#[derive(Default)]
struct FlattenScratch {
    events: Vec<(usize, i8, usize)>,
    /// Open marks with a target. A label nests at most `MAX_LABEL_DEPTH` deep,
    /// so they stay few however deep emphasis nests.
    links: Vec<usize>,
}

/// Marks into sorted spans that never overlap: flags joined, the innermost
/// link's target kept, and nothing over a hidden marker. One sweep over the
/// range boundaries, so a paragraph of many marks stays linear.
fn flatten(
    source: &str,
    marks: &[Mark],
    hidden: &[B],
    scratch: &mut FlattenScratch,
    spans: &mut Vec<(B, u8, String)>,
) {
    if marks.is_empty() {
        return;
    }
    if marks.len() == 1 && hidden.is_empty() {
        let m = &marks[0];
        if !m.range.is_empty() {
            let href = m.href.as_ref().map_or("", |h| h.as_str(source));
            match spans.last_mut() {
                Some(last)
                    if last.0.end == m.range.start && last.1 == m.flags && last.2 == href =>
                {
                    last.0.end = m.range.end;
                }
                _ => spans.push((m.range.clone(), m.flags, href.to_string())),
            }
        }
        return;
    }
    // (position, +1 opens / -1 closes, mark index; hidden marks use usize::MAX)
    scratch.events.clear();
    scratch.events.reserve((marks.len() + hidden.len()) * 2);
    for (n, m) in marks.iter().enumerate() {
        if !m.range.is_empty() {
            scratch.events.push((m.range.start, 1, n));
            scratch.events.push((m.range.end, -1, n));
        }
    }
    for h in hidden {
        scratch.events.push((h.start, 1, usize::MAX));
        scratch.events.push((h.end, -1, usize::MAX));
    }
    scratch.events.sort_unstable();
    scratch.links.clear();
    // How many open marks carry each flag bit, and the bits any of them carries.
    let mut counts = [0usize; u8::BITS as usize];
    let mut flags = 0u8;
    let mut covered = 0usize;
    let mut at = 0usize;
    for &(pos, delta, mark) in &scratch.events {
        if pos > at && flags != 0 && covered == 0 {
            let href = scratch
                .links
                .iter()
                .map(|&m| &marks[m])
                .min_by_key(|m| m.range.len())
                .and_then(|m| m.href.as_ref())
                .map_or("", |h| h.as_str(source));
            match spans.last_mut() {
                Some(last) if last.0.end == at && last.1 == flags && last.2 == href => {
                    last.0.end = pos
                }
                _ => spans.push((at..pos, flags, href.to_string())),
            }
        }
        at = pos.max(at);
        if mark == usize::MAX {
            covered = (covered as isize + delta as isize) as usize;
            continue;
        }
        let m = &marks[mark];
        let mut bits = m.flags;
        while bits != 0 {
            let bit = bits.trailing_zeros() as usize;
            bits &= bits - 1;
            counts[bit] = counts[bit].wrapping_add_signed(delta as isize);
            flags = flags & !(1 << bit) | u8::from(counts[bit] > 0) << bit;
        }
        if m.href.is_some() {
            if delta > 0 {
                scratch.links.push(mark);
            } else {
                scratch.links.retain(|&open| open != mark);
            }
        }
    }
}

fn scan_content(
    source: &str,
    block: &Block,
    scratch: &mut inline::Scratch,
    out: &mut inline::Out,
    need_constructs: bool,
    need_construct_href: bool,
) {
    if block.kind == BlockKind::Table {
        // Delimiters in one cell cannot pair with delimiters in another.
        for cell in crate::segment::table_rows(source, block).flatten() {
            let range = source
                .substr_range(cell)
                .expect("table cells borrow their source");
            inline::scan_with(
                source,
                &[range.into()],
                scratch,
                out,
                need_constructs,
                need_construct_href,
            );
        }
    } else {
        inline::scan_with(
            source,
            &block.content,
            scratch,
            out,
            need_constructs,
            need_construct_href,
        );
    }
}

/// Inline syntax cannot cross a block boundary. Only style the selected blocks.
pub(crate) fn analyze_selection(source: &str, sel: &B) -> Analysis {
    analyze(
        source,
        sel,
        None,
        &Atoms::default(),
        block::scan_with_selection(source, Some(sel)),
        true,
        true,
    )
}

pub(crate) fn analyze_with(source: &str, reveal: Option<B>, atoms: &Atoms) -> Analysis {
    analyze(
        source,
        &(0..source.len()),
        reveal,
        atoms,
        block::scan(source),
        true,
        !atoms.is_empty(),
    )
}

pub(crate) fn analyze_for_pieces(source: &str, atoms: &Atoms) -> Analysis {
    let has_atoms = !atoms.is_empty();
    analyze(
        source,
        &(0..source.len()),
        None,
        atoms,
        block::scan(source),
        has_atoms,
        has_atoms,
    )
}

fn analyze(
    source: &str,
    scope: &B,
    reveal: Option<B>,
    atoms: &Atoms,
    blocks: Vec<Block>,
    need_constructs: bool,
    need_construct_href: bool,
) -> Analysis {
    let mut analysis = Analysis {
        blocks,
        ..Analysis::default()
    };
    let blocks = &mut analysis.blocks;
    let start = blocks.partition_point(|b| b.range.end < scope.start);
    let end = blocks.partition_point(|b| b.range.start <= scope.end);
    let blocks = &mut blocks[start..end];
    // Footnotes number by first reference in document order, whatever their
    // labels say, and never by what the selection reveals. A definition with
    // no reference numbers after every referenced one.
    let mut footnotes: Vec<(String, Vec<B>, Option<B>)> = Vec::new();
    let mut ordinals = BTreeMap::new();
    fn index(
        footnotes: &mut Vec<(String, Vec<B>, Option<B>)>,
        ordinals: &mut BTreeMap<String, usize>,
        label: &str,
    ) -> usize {
        if let Some(&at) = ordinals.get(label) {
            return at;
        }
        let at = footnotes.len();
        footnotes.push((label.to_string(), Vec::new(), None));
        ordinals.insert(label.to_string(), at);
        at
    }
    let mut inline_scratch = inline::Scratch::default();
    let mut flatten_scratch = FlattenScratch::default();
    // Reuse inline scans from blocks that contain `[^` so they are never scanned twice.
    let mut scanned_footnote_blocks: Vec<(usize, inline::Out)> = Vec::new();
    for (bi, block) in blocks.iter().enumerate() {
        if matches!(
            block.kind,
            BlockKind::Fence | BlockKind::Code | BlockKind::Rule
        ) {
            continue;
        }
        // Content ranges join with newlines, so a reference's `[^` opener
        // must occur within one range. Skip parsing blocks that cannot have one.
        if !block
            .content
            .iter()
            .any(|range| source[range.clone()].contains("[^"))
        {
            continue;
        }
        let mut out = inline::Out::default();
        scan_content(
            source,
            block,
            &mut inline_scratch,
            &mut out,
            need_constructs,
            need_construct_href,
        );
        for (range, label) in &out.footnotes {
            let at = index(&mut footnotes, &mut ordinals, label);
            footnotes[at].1.push(range.clone());
        }
        // A figure can use a single link span instead of its inline marks.
        if !matches!(
            block.kind,
            BlockKind::Embed | BlockKind::Image | BlockKind::Video
        ) {
            scanned_footnote_blocks.push((bi, out));
        }
    }
    for block in blocks.iter() {
        for (_, kind) in &block.markers {
            if let MarkerKind::FootnoteLabel(label) = kind {
                let at = index(&mut footnotes, &mut ordinals, label);
                footnotes[at].2.get_or_insert(block.range.clone());
            }
        }
    }
    let ordinal = |label: &str| -> String {
        ordinals
            .get(label)
            .map_or_else(|| "?".to_string(), |at| (at + 1).to_string())
    };

    let mut reusable_out = inline::Out::default();
    let mut cached_it = scanned_footnote_blocks.into_iter().peekable();
    for (bi, block) in blocks.iter_mut().enumerate() {
        let mut cached_out = cached_it.next_if(|(idx, _)| *idx == bi).map(|(_, out)| out);
        reusable_out.clear();
        let is_cached = cached_out.is_some();
        let out = cached_out.as_mut().unwrap_or(&mut reusable_out);
        let revealed = touches(&reveal, &block.group);
        let first_hidden = analysis.hidden.len();
        for (range, kind) in &block.markers {
            let dim = || Mark {
                range: range.clone(),
                flags: MARKER,
                href: None,
            };
            match kind {
                _ if revealed => out.marks.push(dim()),
                MarkerKind::Hide => analysis.hidden.push(range.clone()),
                MarkerKind::Bullet => analysis.replaced.push((range.clone(), Replacement::Bullet)),
                MarkerKind::TaskBox(checked) => analysis
                    .replaced
                    .push((range.clone(), Replacement::TaskBox(*checked))),
                MarkerKind::Ordered => out.marks.push(dim()),
                MarkerKind::Rule => analysis.replaced.push((range.clone(), Replacement::Rule)),
                MarkerKind::FootnoteLabel(label) => {
                    analysis
                        .replaced
                        .push((range.clone(), Replacement::Footnote(ordinal(label))));
                }
            }
        }
        if !is_cached {
            match block.kind {
                BlockKind::Fence | BlockKind::Code | BlockKind::Rule => {}
                // A figure is one link or image span over its caption, or over
                // the bare URL; the syntax around a caption hides as usual.
                BlockKind::Embed | BlockKind::Image | BlockKind::Video => {
                    let range = block.content[0].clone();
                    let text = &source[range.clone()];
                    match crate::segment::figure(text) {
                        Some(("", target, false)) => out.marks.push(Mark {
                            range,
                            flags: LINK,
                            href: Some(inline::Href::Owned(target.to_string())),
                        }),
                        _ => scan_content(
                            source,
                            block,
                            &mut inline_scratch,
                            out,
                            need_constructs,
                            need_construct_href,
                        ),
                    }
                }
                _ => scan_content(
                    source,
                    block,
                    &mut inline_scratch,
                    out,
                    need_constructs,
                    need_construct_href,
                ),
            }
        }
        if !atoms.is_empty() {
            let found = atoms::recognize(source, &block.content, out, atoms);
            if !found.is_empty() {
                // A lone image or link that is an atom is a pill in a line of
                // text, not a figure.
                if matches!(
                    block.kind,
                    BlockKind::Embed | BlockKind::Image | BlockKind::Video
                ) {
                    block.kind = BlockKind::Body;
                }
                let inside = |r: &B| in_atom(&found, r);
                out.hidden.retain(|(m, _)| !inside(m));
                out.footnotes.retain(|(r, _)| !inside(r));
                out.marks
                    .retain(|m| m.flags & MARKER == 0 || !inside(&m.range));
                analysis.atoms.extend(found);
            }
        }
        for (marker, _) in out.hidden.drain(..) {
            if marker.is_empty() {
                continue;
            }
            if revealed {
                out.marks.push(Mark {
                    range: marker,
                    flags: MARKER,
                    href: None,
                });
            } else {
                analysis.hidden.push(marker);
            }
        }
        for (range, label) in out.footnotes.drain(..) {
            if revealed {
                out.marks.push(Mark {
                    range,
                    flags: MARKER,
                    href: None,
                });
            } else {
                analysis
                    .replaced
                    .push((range, Replacement::Footnote(ordinal(&label))));
            }
        }
        flatten(
            source,
            &out.marks,
            &analysis.hidden[first_hidden..],
            &mut flatten_scratch,
            &mut analysis.spans,
        );
        if need_constructs {
            analysis.constructs.append(&mut out.constructs);
        }
    }

    analysis.hidden.sort_unstable_by_key(|r| (r.start, r.end));
    if !analysis.hidden.is_empty() {
        let mut write = 0usize;
        for read in 1..analysis.hidden.len() {
            let next = analysis.hidden[read].clone();
            if next.start <= analysis.hidden[write].end {
                analysis.hidden[write].end = analysis.hidden[write].end.max(next.end);
            } else {
                write += 1;
                analysis.hidden[write] = next;
            }
        }
        analysis.hidden.truncate(write + 1);
    }
    analysis.replaced.sort_by_key(|r| r.0.start);
    analysis.footnotes = footnotes;
    analysis
}

/// How to draw `source`. `reveal` is the selection while editing: a construct
/// touching a paragraph reveals all its markers, as [`MARKER`](crate::MARKER) spans. `None`
/// is reading: every marker hidden.
pub fn style(source: &str, reveal: Option<Range>) -> Styled {
    style_with(source, reveal, &Atoms::default())
}

// Disjoint atoms end in source order. Only the first to reach r.end can contain r.
fn in_atom(found: &[atoms::Found], r: &B) -> bool {
    let i = found.partition_point(|a| a.range.end < r.end);
    found.get(i).is_some_and(|a| a.range.start <= r.start)
}

/// How to draw `source` with `atoms` recognized (LLP 1045.000 D1).
pub fn style_with(source: &str, reveal: Option<Range>, atoms: &Atoms) -> Styled {
    let offsets = Offsets::new(source);
    let analysis = analyze_with(source, reveal.map(|r| offsets.range8(r)), atoms);
    styled(source, &offsets, analysis, atoms)
}

/// Style the visible source of a single table row without its line ending.
/// The caller has already established its context with [crate::source_lines].
pub fn style_table_row(source: &str) -> Styled {
    let range = 0..source.len();
    let mut row = Block::new(BlockKind::Table, range.clone());
    row.content.push(range.clone());
    let atoms = Atoms::default();
    let analysis = analyze(
        source,
        &range,
        Some(range.clone()),
        &atoms,
        vec![row],
        true,
        false,
    );
    styled(source, &Offsets::new(source), analysis, &atoms)
}

fn styled(source: &str, offsets: &Offsets, analysis: Analysis, atoms: &Atoms) -> Styled {
    let Analysis {
        blocks,
        spans,
        hidden,
        replaced,
        constructs,
        footnotes,
        atoms: found_atoms,
    } = analysis;
    // A link's label is scanned before the link, so an image in it comes first.
    let mut links = Vec::new();
    let mut delimiters = Vec::new();
    let has_atoms = !found_atoms.is_empty();
    for c in &constructs {
        if c.kind & (LINK | IMAGE) != 0
            && source[c.inner.end..].starts_with("](")
            && (!has_atoms || !in_atom(&found_atoms, &c.outer))
        {
            links.push(LinkSyntax {
                open: offsets.range16(&(c.outer.start..c.inner.start)),
                close: offsets.range16(&(c.inner.end..c.outer.end)),
            });
        }
        if c.kind & (crate::BOLD | crate::ITALIC | crate::CODE | crate::STRIKE) != 0
            && (!has_atoms || !in_atom(&found_atoms, &c.outer))
        {
            delimiters.push((
                offsets.range16(&(c.outer.start..c.inner.start)),
                offsets.range16(&(c.inner.end..c.outer.end)),
            ));
        }
    }
    links.sort_unstable_by_key(|l| l.open.start);
    Styled {
        paragraphs: blocks
            .into_iter()
            .map(|b| Paragraph {
                range: offsets.range16(&b.range),
                content: offsets.to16(b.content.first().map_or(b.range.end, |r| r.start)),
                kind: match b.kind {
                    BlockKind::Body => ParagraphKind::Body,
                    BlockKind::Heading(level) => ParagraphKind::Heading(level),
                    BlockKind::Bullet => ParagraphKind::Bullet,
                    BlockKind::Ordered => ParagraphKind::Ordered,
                    BlockKind::Task(checked) => ParagraphKind::Task(checked),
                    BlockKind::Rule => ParagraphKind::Rule,
                    BlockKind::Fence => ParagraphKind::Fence,
                    BlockKind::Code => ParagraphKind::Code(b.lang),
                    BlockKind::FootnoteDef => ParagraphKind::Footnote,
                    BlockKind::Table => ParagraphKind::Table,
                    BlockKind::Embed => ParagraphKind::Embed,
                    BlockKind::Image => ParagraphKind::Image,
                    BlockKind::Video => ParagraphKind::Video,
                },
                depth: b.depth,
                quote: b.quote,
            })
            .collect(),
        spans: spans
            .into_iter()
            .map(|(r, style, href)| Span {
                range: offsets.range16(&r),
                style,
                href,
            })
            .collect(),
        hidden: hidden.iter().map(|r| offsets.range16(r)).collect(),
        replaced: replaced
            .into_iter()
            .map(|(r, with)| Replaced {
                range: offsets.range16(&r),
                with,
            })
            .collect(),
        footnotes: footnotes
            .into_iter()
            .enumerate()
            .map(|(n, (label, references, definition))| Footnote {
                label,
                ordinal: n as u32 + 1,
                references: references.iter().map(|r| offsets.range16(r)).collect(),
                definition: definition.as_ref().map(|r| offsets.range16(r)),
            })
            .collect(),
        links,
        delimiters,
        atoms: found_atoms
            .into_iter()
            .map(|a| {
                let text = &source[a.range.clone()];
                let label = match atoms
                    .face(text)
                    .map(|f| f.label.as_str())
                    .filter(|l| !l.is_empty())
                {
                    Some(l) => l.to_string(),
                    None => a.default,
                };
                Atom {
                    range: offsets.range16(&a.range),
                    kind: a.kind,
                    source: text.to_string(),
                    href: a.href,
                    label,
                }
            })
            .collect(),
    }
}

#[test]
fn editing_only_styles_selected_blocks() {
    let source = "🌊\r\n\r\n1. **one**\n2. **two**\n\nafter";
    let at = source.find("one").unwrap();
    let a = analyze_selection(source, &(at..at));
    assert_eq!(a.blocks.len(), 2);
    assert_eq!(&source[a.blocks[1].range.clone()], "2. **two**");
    assert_eq!(a.constructs.len(), 1);
    assert_eq!(a.constructs[0].inner, at..at + 3);
}

#[test]
fn an_empty_line_in_a_fence_keeps_the_selection_in_code() {
    for opener in ["~~~", "```", "   ```rust"] {
        let source = format!("{opener}\n\n**two**\n\n");
        let at = source.find("two").unwrap();
        let a = analyze_selection(&source, &(at..at));
        assert!(a.constructs.is_empty());
        assert_eq!(a.blocks[1].kind, BlockKind::Code);
    }
}
