use crate::block::{self, BlockKind, B};
use crate::offsets::Offsets;
use crate::{Edit, Range};

/// Move a top-level Markdown block past one neighbor.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum BlockMove {
    /// Put the block before its predecessor.
    Up,
    /// Put the block after its successor.
    Down,
}

impl BlockMove {
    /// Recognize the optional field commands without linking them into every editor.
    #[inline]
    pub fn command(name: &str) -> Option<Self> {
        match name {
            "moveBlockUp" => Some(Self::Up),
            "moveBlockDown" => Some(Self::Down),
            _ => None,
        }
    }

    /// One source replacement, or none if the selection cannot move.
    // Keep this body out of unused Wasm modules. Inlining on native
    // would export the offset constructor even for ordinary edits.
    #[cfg_attr(target_arch = "wasm32", inline)]
    pub fn edit(self, source: &str, selection: Range) -> Option<Edit> {
        let offsets = Offsets::new(source);
        let sel = offsets.range8(selection);
        if offsets.range16(&sel) != selection {
            return None;
        }
        let (blocks, unclosed) = top_level(source);
        let index = blocks
            .iter()
            .position(|b| b.start <= sel.start && sel.end <= b.end)?;
        let first = match self {
            Self::Up => index.checked_sub(1)?,
            Self::Down => index,
        };
        let left = &blocks[first];
        let right = blocks.get(first + 1)?;
        // An open fence would swallow the block placed after it.
        if unclosed && first + 2 == blocks.len() {
            return None;
        }
        let gap = |at: usize| {
            if source[at..].starts_with("\r\n") {
                "\r\n\r\n"
            } else {
                "\n\n"
            }
        };
        let mut span = left.start..right.end;
        let mut text = String::new();
        if first > 0 {
            let end = blocks[first - 1].end;
            if &source[end..left.start] != gap(end) {
                span.start = end;
                text.push_str(gap(end));
            }
        }
        let right_start = text.len();
        text.push_str(&source[right.clone()]);
        text.push_str(gap(left.end));
        let left_start = text.len();
        text.push_str(&source[left.clone()]);
        if let Some(next) = blocks
            .get(first + 2)
            .filter(|next| &source[right.end..next.start] != gap(right.end))
        {
            span.end = next.start;
            text.push_str(gap(right.end));
        }
        if text == source[span.clone()] {
            return None;
        }
        let new_start = if self == Self::Up {
            right_start
        } else {
            left_start
        };
        let range = offsets.range16(&span);
        let base = range.start + text[..new_start].encode_utf16().count() as u32;
        let carry = |at| base + (at - offsets.to16(blocks[index].start));
        Some(Edit {
            replacements: vec![(range, text)],
            selection: Range::new(carry(selection.start), carry(selection.end)),
        })
    }
}

// The scanner emits one group per fence, one record per list item and
// no record for an empty quoted line. Keep those lines inside their quote.
#[inline]
fn top_level(source: &str) -> (Vec<B>, bool) {
    use BlockKind::*;
    let blocks = block::scan(source);
    let unclosed = blocks
        .last()
        .is_some_and(|b| b.kind == Code || b.kind == Fence && b.range == b.group);
    let mut groups: Vec<B> = Vec::new();
    let mut list = None;
    let mut quoted = false;
    let mut append = |range: B, quote: bool, ordered: Option<bool>, depth: u8| {
        let continues = if quote {
            quoted
                && matches!(
                    &source[groups.last().unwrap().end..range.start],
                    "\n" | "\r\n"
                )
        } else {
            list.is_some() && ordered.is_some() && (depth > 0 || ordered == list)
        };
        if continues {
            groups.last_mut().unwrap().end = range.end;
        } else {
            groups.push(range);
            list = if quote { None } else { ordered };
        }
        quoted = quote;
    };
    let mut at = 0;
    let mut records = blocks.into_iter();
    loop {
        let next = records.next();
        let start = next.as_ref().map_or(source.len(), |b| b.group.start);
        if start < at {
            continue;
        }
        // Only blank lines and empty quote markers can fall between records.
        for line in source[at..start].split_inclusive('\n') {
            if line.contains('>') {
                let end = at + line.trim_end_matches(['\r', '\n']).len();
                append(at..end, true, None, 0);
            }
            at += line.len();
        }
        let Some(block) = next else { break };
        let ordered = match block.kind {
            Bullet | Task(_) => Some(false),
            Ordered => Some(true),
            _ => None,
        };
        at = block.group.end;
        append(block.group, block.quote > 0, ordered, block.depth);
    }
    (groups, unclosed)
}
