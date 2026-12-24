//! The block pass: lines into blocks, with the ranges of their markers.
//!
//! Nesting is a depth, never a tree: a host styles paragraphs, and a paragraph
//! has an indent and a quote level.

use crate::segment;

pub(crate) type B = std::ops::Range<usize>;

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum BlockKind {
    Body,
    Heading(u8),
    Bullet,
    Ordered,
    Task(bool),
    Rule,
    Fence,
    Code,
    FootnoteDef,
    Table,
    Embed,
    Image,
    Video,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum MarkerKind {
    /// Hidden unless the selection touches the block's group.
    Hide,
    /// Always drawn as a bullet glyph.
    Bullet,
    /// Always drawn as a checkbox.
    TaskBox(bool),
    /// Stays visible, dimmed.
    Ordered,
    /// The whole line drawn as a rule unless touched.
    Rule,
    /// A footnote definition's `[^label]:`.
    FootnoteLabel(String),
}

#[derive(Clone, Debug)]
pub(crate) struct Block {
    pub kind: BlockKind,
    /// The block's lines, without the final newline.
    pub range: B,
    /// What the selection must touch to reveal `Hide` markers: the block, or
    /// for a fence or code paragraph the whole fenced block.
    pub group: B,
    pub depth: u8,
    pub quote: u8,
    /// A code block's info string, on its `Code` and opening `Fence`.
    pub lang: String,
    pub markers: Vec<(B, MarkerKind)>,
    /// Inline content, one range per line.
    pub content: Vec<B>,
}

impl Block {
    pub(crate) fn new(kind: BlockKind, range: B) -> Self {
        Self {
            kind,
            group: range.clone(),
            range,
            depth: 0,
            quote: 0,
            lang: String::new(),
            markers: Vec::new(),
            content: Vec::new(),
        }
    }

    /// Whether following plain lines continue this block.
    fn continues(&self) -> bool {
        matches!(
            self.kind,
            BlockKind::Body
                | BlockKind::Bullet
                | BlockKind::Ordered
                | BlockKind::Task(_)
                | BlockKind::FootnoteDef
        )
    }
}

/// A line's list marker, in bytes relative to the line.
pub(crate) struct ListMarker {
    /// Columns of indent; a tab is one level.
    pub columns: usize,
    /// The symbol: `-`, or `12.`.
    pub symbol: B,
    /// A task's `[ ]`, and whether it is checked.
    pub task: Option<(B, bool)>,
    /// The ordered number, if ordered.
    pub number: Option<u64>,
    /// Where the item's text begins.
    pub content: usize,
}

pub(crate) fn scan_quotes(line: &str, mut marker: impl FnMut(B)) -> (u8, usize) {
    let b = line.as_bytes();
    let (mut depth, mut i) = (0u8, 0);
    loop {
        let mut j = i;
        while j < b.len() && b[j] == b' ' && j - i < 3 {
            j += 1;
        }
        if j >= b.len() || b[j] != b'>' || depth == u8::MAX {
            return (depth, i);
        }
        let mut end = j + 1;
        if end < b.len() && b[end] == b' ' {
            end += 1;
        }
        marker(j..end);
        depth += 1;
        i = end;
    }
}

/// `#` to `######` and the spaces or tabs after, as (level, marker length).
/// CommonMark 0.31.2 §4.2: up to three spaces of indent come first, inside the
/// marker.
pub fn heading(s: &str) -> Option<(u8, usize)> {
    heading_bytes(s.bytes())
}

/// Like [`heading`] over a line without its ending. Reads at most
/// one byte past the marker, so the title can stay in the editor.
pub fn heading_bytes(line: impl Iterator<Item = u8>) -> Option<(u8, usize)> {
    let mut line = line.peekable();
    let mut run = |byte, limit| {
        let mut n = 0;
        while line.next_if_eq(&byte).is_some() {
            n += 1;
            if n > limit {
                return None;
            }
        }
        Some(n)
    };
    let indent = run(b' ', 3)?;
    let level = run(b'#', 6)?;
    if level == 0 || !matches!(line.peek(), None | Some(b' ' | b'\t')) {
        return None;
    }
    let spaces = line.take_while(|&c| matches!(c, b' ' | b'\t')).count();
    Some((level as u8, indent + level + spaces))
}

#[test]
fn seeded_heading_reader_stops_before_the_rest_of_the_line() {
    for (prefix, expected) in [
        ("   ######\t x", Some((6, 11))),
        ("#x", None),
        ("#######", None),
        ("    ", None),
        ("x", None),
    ] {
        let line = prefix
            .bytes()
            .chain(std::iter::once_with(|| panic!("read past {prefix:?}")));
        assert_eq!(heading_bytes(line), expected);
    }
    for (line, expected) in [("", None), ("#", Some((1, 1))), (" ##\t", Some((2, 4)))] {
        assert_eq!(heading_bytes(line.bytes()), expected);
    }
}

pub(crate) fn rule(s: &str) -> bool {
    let b = s.trim().as_bytes();
    matches!(b.first(), Some(&c @ (b'-' | b'*' | b'_'))
        if b.iter().all(|&x| x == c || matches!(x, b' ' | b'\t'))
            && b.iter().filter(|&&x| x == c).count() >= 3)
}

fn after_quotes(line: &str) -> (usize, &str) {
    let (_, offset) = scan_quotes(line, |_| {});
    (offset, &line[offset..])
}

/// Whether a line ends a paragraph outside fenced code, including
/// a line containing only quote prefixes and whitespace.
pub fn is_blank_line(line: &str) -> bool {
    let (_, rest) = after_quotes(line);
    rest.trim().is_empty()
}

/// Whether a single source line starts a list item outside tables
/// and fenced code. Pass the line without its line ending.
pub fn starts_list_item(line: &str) -> bool {
    let (offset, rest) = after_quotes(line);
    !rule(rest) && list_marker(rest, offset).is_some()
}

/// Whether a marker starts a fresh block outside tables and fenced code.
/// Pass a single line without its line ending.
pub fn starts_marked_block(line: &str) -> bool {
    let (offset, rest) = after_quotes(line);
    heading(rest).is_some()
        || rule(rest)
        || footnote_def(rest).is_some()
        || list_marker(rest, offset).is_some()
}

#[test]
fn seeded_marked_starts_agree_with_block_parsing() {
    for prefix in ["", "  ", "\t", "> ", " > > "] {
        for body in [
            "",
            " \t\u{2003}",
            "\u{200b}",
            "- ",
            "+ [ ] todo",
            "* [X] done",
            "* * *",
            "- - -",
            "\u{2003}---",
            "\u{000c}***",
            "-\tno",
            "1. item",
            "123456789) a",
            "1234567890) b",
            "1.b",
            "## title",
            "#nospace",
            "######",
            "####### title",
            "---",
            "--",
            "[^note]: text",
            "[^two words]: text",
            "plain",
        ] {
            let line = format!("{prefix}{body}");
            let blocks = scan(&line);
            assert_eq!(is_blank_line(&line), blocks.is_empty(), "{line:?}");
            let list = blocks.first().is_some_and(|b| {
                matches!(
                    b.kind,
                    BlockKind::Bullet | BlockKind::Ordered | BlockKind::Task(_)
                )
            });
            assert_eq!(starts_list_item(&line), list, "{line:?}");
            let marked = blocks.first().is_some_and(|b| {
                matches!(
                    b.kind,
                    BlockKind::Heading(_) | BlockKind::Rule | BlockKind::FootnoteDef
                )
            });
            assert_eq!(starts_marked_block(&line), list || marked, "{line:?}");
        }
    }
}

/// Tab stops count from the start of the line, including any quote prefix.
pub(crate) fn list_marker(s: &str, quote_columns: usize) -> Option<ListMarker> {
    let b = s.as_bytes();
    let advance = |column: usize, c: u8| match c {
        b'\t' => (column / 4 + 1) * 4,
        _ => column + 1,
    };
    let (mut i, mut indent) = (0, 0);
    let mut column = quote_columns;
    while i < b.len() && matches!(b[i], b' ' | b'\t') {
        indent += if b[i] == b'\t' { 2 } else { 1 };
        column = advance(column, b[i]);
        i += 1;
    }
    let start = i;
    let mut number = None;
    if i < b.len() && matches!(b[i], b'-' | b'*' | b'+') {
        i += 1;
    } else {
        while i < b.len() && b[i].is_ascii_digit() && i - start < 9 {
            i += 1;
        }
        if i == start || i >= b.len() || !matches!(b[i], b'.' | b')') {
            return None;
        }
        number = s[start..i].parse().ok();
        i += 1;
    }
    let symbol = start..i;
    if i < b.len() && !matches!(b[i], b' ' | b'\t') {
        return None;
    }
    // CommonMark 0.31.2 §5.2 allows up to four columns after the symbol.
    // For wider gaps, leave all but the first space or tab in the source text.
    column += symbol.len();
    let after = column;
    let mut content = i;
    while content < b.len() && matches!(b[content], b' ' | b'\t') {
        column = advance(column, b[content]);
        if column - after > 4 {
            content = i + 1;
            break;
        }
        content += 1;
    }
    let mut marker = ListMarker {
        columns: indent,
        symbol,
        task: None,
        number,
        content,
    };
    let rest = &s[content..];
    if number.is_none()
        && rest.len() >= 3
        && rest.as_bytes()[0] == b'['
        && rest.as_bytes()[2] == b']'
    {
        let mark = rest.as_bytes()[1];
        let after = rest.as_bytes().get(3);
        if matches!(mark, b' ' | b'x' | b'X') && matches!(after, None | Some(b' ' | b'\t')) {
            marker.task = Some((content..content + 3, mark != b' '));
            marker.content = (content + 4).min(b.len());
        }
    }
    Some(marker)
}

/// Whether any line could open a fence outside a table or code block.
pub fn has_fence_marker(source: &str) -> bool {
    (source.contains("```") || source.contains("~~~"))
        && source.lines().any(|line| fence(line).is_some())
}

/// Whether a line continues an existing table. Even an escaped pipe
/// keeps the line in the table. The cell pass handles escapes.
pub fn continues_table(line: &str) -> bool {
    line.contains('|')
}

/// Whether a line could separate a table header from its rows.
pub fn has_table_rule(source: &str) -> bool {
    source.contains('|') && source.lines().any(table_rule)
}

/// The context an editor needs to style a hard line in the source.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceLine {
    /// A line that can need other lines for inline styling.
    Text,
    /// A blank separator outside code.
    Blank,
    /// An opening code fence.
    OpenFence,
    /// A line between fences, including an empty one.
    Code,
    /// A closing code fence.
    CloseFence,
    /// The alignment line belongs with its table header.
    TableRule,
    /// A data row. Each cell has its own inline scope.
    TableRow,
}

/// Classify lines without scanning inline markup. Include the empty
/// line after a final newline. A table can consume apparent fences.
pub fn source_lines(source: &str) -> impl Iterator<Item = SourceLine> + '_ {
    use SourceLine::*;

    let blocks = if has_fence_marker(source) || has_table_rule(source) {
        scan(source)
    } else {
        Vec::new()
    };
    let mut blocks = blocks.into_iter().peekable();
    let mut inside = false;
    let mut offset = 0;
    source.split('\n').map(move |line| {
        let start = offset;
        offset += line.len() + 1;
        while blocks.peek().is_some_and(|b| b.range.end < start) {
            blocks.next();
        }
        if let Some(block) = blocks.peek() {
            match block.kind {
                BlockKind::Fence if block.range.start == start => {
                    inside = !inside;
                    return if inside { OpenFence } else { CloseFence };
                }
                BlockKind::Table if start >= block.content[1].start => {
                    return if start == block.content[1].start {
                        TableRule
                    } else {
                        TableRow
                    };
                }
                _ => {}
            }
        }
        if inside {
            Code
        } else if is_blank_line(line) {
            Blank
        } else {
            Text
        }
    })
}

#[test]
fn seeded_table_rows_and_code_are_not_fences() {
    for line in ["    ~~~", "> ~~~", "```a`b", "## ```code```"] {
        assert!(!has_fence_marker(line), "{line}");
    }
    let table = "City | Visits\r\n--- | ---\r\n~~~ | 東京\r\n";
    assert!(has_fence_marker(table));
    let code = "   ````rust\r\n```\r\n~~~\r\n````more\r\n";
    let source = format!("{table}{code}  `````");
    use SourceLine::*;
    assert_eq!(
        source_lines(&source).collect::<Vec<_>>(),
        [Text, TableRule, TableRow, OpenFence, Code, Code, Code, CloseFence]
    );
    assert_eq!(
        source_lines("~~~\n\n").collect::<Vec<_>>(),
        [OpenFence, Code, Code]
    );
    assert_eq!(
        source_lines("--- | ---\n").collect::<Vec<_>>(),
        [Text, Blank]
    );
}

/// An opening or closing fence: (character, length, info string).
fn fence(s: &str) -> Option<(u8, usize, &str)> {
    let t = s.trim_start_matches(' ');
    if s.len() - t.len() > 3 {
        return None;
    }
    let ch = *t.as_bytes().first()?;
    if ch != b'`' && ch != b'~' {
        return None;
    }
    let len = t.bytes().take_while(|&c| c == ch).count();
    let info = t[len..].trim();
    (len >= 3 && !(ch == b'`' && info.contains('`'))).then_some((ch, len, info))
}

/// `[^label]: ` as (label, marker length).
pub(crate) fn footnote_def(s: &str) -> Option<(&str, usize)> {
    let (label, rest) = s.strip_prefix("[^")?.split_once(']')?;
    let after = rest.strip_prefix(':')?;
    if label.is_empty() || label.contains(char::is_whitespace) {
        return None;
    }
    Some((
        label,
        4 + label.len() + after.bytes().take_while(|&c| c == b' ').count(),
    ))
}

fn table_rule(s: &str) -> bool {
    let b = s.trim().as_bytes();
    b.contains(&b'-')
        && b.contains(&b'|')
        && b.iter().all(|x| matches!(x, b'-' | b'|' | b':' | b' '))
}

struct Line<'a> {
    start: usize,
    text: &'a str,
}

pub(crate) fn scan(source: &str) -> Vec<Block> {
    scan_with_selection(source, None)
}

pub(crate) fn scan_with_selection(source: &str, mut selection: Option<&B>) -> Vec<Block> {
    let mut lines = Vec::with_capacity((source.len() / 64).clamp(4, 256));
    let mut at = 0;
    for raw in source.split_inclusive('\n') {
        let text = raw.strip_suffix('\n').unwrap_or(raw);
        let text = text.strip_suffix('\r').unwrap_or(text);
        if let Some(sel) = selection {
            // An empty line ends both a paragraph and the list Return may
            // renumber. Once a fence could be open, keep the remaining lines.
            match text.as_bytes() {
                [] if at > sel.end => break,
                [] if at < sel.start => lines.clear(),
                [b' ' | b'`' | b'~', ..] if fence(text).is_some() => selection = None,
                _ => {}
            }
        }
        lines.push(Line { start: at, text });
        at += raw.len();
    }
    blocks(source, &lines)
}

fn blocks(source: &str, lines: &[Line]) -> Vec<Block> {
    let mut blocks: Vec<Block> = Vec::with_capacity((lines.len() / 3).clamp(4, 256));
    let mut open = false; // whether the last block takes continuation lines
    let mut i = 0;
    while i < lines.len() {
        let Line { start, text } = lines[i];
        let end = start + text.len();
        let (quote, offset) = match text.as_bytes().first() {
            Some(b' ' | b'>') => scan_quotes(text, |_| {}),
            _ => (0, 0),
        };
        let rest = &text[offset..];
        let base = start + offset;
        // A rule accepts any leading whitespace. Each parser still sees the full line.
        let Some(&first) = rest.trim_start().as_bytes().first() else {
            open = false;
            i += 1;
            continue;
        };
        let maybe_marked = matches!(
            first,
            b'`' | b'~' | b'#' | b'-' | b'*' | b'_' | b'+' | b'[' | b'0'..=b'9'
        );
        if quote == 0 && maybe_marked {
            if let Some((ch, len, info)) = fence(rest) {
                i = fenced(lines, i, (ch, len, info), &mut blocks);
                open = false;
                continue;
            }
        }
        let mut block = Block::new(BlockKind::Body, start..end);
        block.quote = quote;
        let push_quotes = |markers: &mut Vec<(B, MarkerKind)>| {
            if quote > 0 {
                scan_quotes(text, |m| {
                    markers.push((start + m.start..start + m.end, MarkerKind::Hide));
                });
            }
        };
        let put_marker = |markers: &mut Vec<(B, MarkerKind)>, item: (B, MarkerKind)| {
            push_quotes(markers);
            if markers.is_empty() {
                *markers = vec![item];
            } else {
                markers.push(item);
            }
        };
        if let Some((level, marker)) = maybe_marked.then(|| heading(rest)).flatten() {
            block.kind = BlockKind::Heading(level);
            put_marker(&mut block.markers, (base..base + marker, MarkerKind::Hide));
            block.content = vec![base + marker..end];
            open = false;
        } else if maybe_marked && rule(rest) {
            block.kind = BlockKind::Rule;
            put_marker(&mut block.markers, (base..end, MarkerKind::Rule));
            open = false;
        } else if let Some((label, marker)) = maybe_marked.then(|| footnote_def(rest)).flatten() {
            block.kind = BlockKind::FootnoteDef;
            let item = (
                base..base + marker,
                MarkerKind::FootnoteLabel(label.to_string()),
            );
            put_marker(&mut block.markers, item);
            block.content.push(base + marker..end);
            open = true;
        } else if let Some(m) = maybe_marked
            .then(|| list_marker(rest, offset))
            .flatten()
            // On a paragraph's later line, a bare marker or a number other than
            // 1 is text (CommonMark 0.31.2 §5.2). So is an empty item there, but
            // a marker with a space after it is one that an editor is filling in.
            .filter(|m| {
                let paragraph = blocks.last().filter(|b| open && b.quote == quote);
                !paragraph.is_some_and(|b| b.kind == BlockKind::Body)
                    || m.number.is_none_or(|n| n == 1) && m.symbol.end < rest.len()
            })
        {
            block.depth = (m.columns / 2).min(u8::MAX as usize) as u8;
            match (&m.task, m.number) {
                (Some((task, checked)), _) => {
                    push_quotes(&mut block.markers);
                    block.kind = BlockKind::Task(*checked);
                    let pair = [
                        (base + m.symbol.start..base + task.start, MarkerKind::Hide),
                        (
                            base + task.start..base + task.end,
                            MarkerKind::TaskBox(*checked),
                        ),
                    ];
                    if block.markers.is_empty() {
                        block.markers = pair.into();
                    } else {
                        block.markers.extend(pair);
                    }
                }
                (None, num) => {
                    let (kind, mk) = if num.is_some() {
                        (BlockKind::Ordered, MarkerKind::Ordered)
                    } else {
                        (BlockKind::Bullet, MarkerKind::Bullet)
                    };
                    block.kind = kind;
                    put_marker(
                        &mut block.markers,
                        (base + m.symbol.start..base + m.symbol.end, mk),
                    );
                }
            }
            block.content.push(base + m.content..end);
            open = true;
        } else if quote == 0
            && lines.get(i + 1).is_some_and(|next| table_rule(next.text))
            && rest.contains('|')
        {
            block.kind = BlockKind::Table;
            let last = i
                + 1
                + lines[i + 2..]
                    .iter()
                    .take_while(|l| continues_table(l.text))
                    .count();
            block.range = start..lines[last].start + lines[last].text.len();
            block.group = block.range.clone();
            block.content = lines[i..=last]
                .iter()
                .map(|l| l.start..l.start + l.text.len())
                .collect();
            blocks.push(block);
            open = false;
            i = last + 1;
            continue;
        } else {
            // A plain line continues an open paragraph, item or definition.
            if let Some(previous) = blocks
                .last_mut()
                .filter(|b| open && b.continues() && (quote == 0 || quote == b.quote))
            {
                previous.range.end = end;
                previous.group.end = end;
                push_quotes(&mut previous.markers);
                let indent = rest.len() - rest.trim_start().len();
                previous.content.push(base + indent..end);
                i += 1;
                continue;
            }
            push_quotes(&mut block.markers);
            block.content.push(base..end);
            open = true;
        }
        blocks.push(block);
        i += 1;
    }

    for block in &mut blocks {
        if block.kind == BlockKind::Body && block.quote == 0 && block.content.len() == 1 {
            if let Some(kind) = segment::kind(&source[block.content[0].clone()]) {
                block.kind = kind;
            }
        }
    }
    blocks
}

/// A fenced block from line `i`: an opening fence, the code, a closing fence
/// if there is one. Returns the next line.
fn fenced(
    lines: &[Line],
    i: usize,
    (ch, len, info): (u8, usize, &str),
    blocks: &mut Vec<Block>,
) -> usize {
    let open = &lines[i];
    let close = (i + 1..lines.len()).find(|&j| {
        fence(lines[j].text).is_some_and(|(c, l, info)| c == ch && l >= len && info.is_empty())
    });
    let last = close.unwrap_or(lines.len() - 1);
    let group = open.start..lines[last].start + lines[last].text.len();
    let body_end = close.unwrap_or(lines.len());

    let mut opening = Block::new(BlockKind::Fence, open.start..open.start + open.text.len());
    opening.lang = info.to_string();
    opening.markers = vec![(opening.range.clone(), MarkerKind::Hide)];
    opening.group = group.clone();
    blocks.push(opening);
    if body_end > i + 1 {
        let tail = &lines[body_end - 1];
        let mut code = Block::new(
            BlockKind::Code,
            lines[i + 1].start..tail.start + tail.text.len(),
        );
        code.lang = info.to_string();
        code.group = group.clone();
        blocks.push(code);
    }
    if let Some(c) = close {
        let mut closing = Block::new(
            BlockKind::Fence,
            lines[c].start..lines[c].start + lines[c].text.len(),
        );
        closing.markers = vec![(closing.range.clone(), MarkerKind::Hide)];
        closing.group = group;
        blocks.push(closing);
    }
    last + 1
}
