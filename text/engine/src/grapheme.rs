#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use exact_text_tables::{
    grapheme_break_class, indic_conjunct_break, is_extended_pictographic, GraphemeBreakClass as G,
    IndicConjunctBreak as I,
};

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct GraphemeState {
    previous: Option<G>,
    ri_odd: bool,
    linker: bool,
    pictographic: bool,
    pictographic_zwj: bool,
}
impl GraphemeState {
    /// Consumes one scalar and reports a boundary immediately before it.
    #[inline]
    pub fn advance(&mut self, ch: char) -> bool {
        use G::*;
        if matches!(ch, ' '..='~') {
            let split = self.previous != Some(Prepend);
            self.ri_odd = false;
            self.linker = false;
            self.pictographic_zwj = false;
            self.pictographic = false;
            self.previous = Some(Other);
            return split;
        }
        let current = grapheme_break_class(ch);
        let indic = indic_conjunct_break(ch);
        let pict = is_extended_pictographic(ch);
        let split = match (self.previous, current) {
            (None, _) => true,
            (Some(CR), LF) => false,
            (Some(Control | CR | LF), _) | (_, Control | CR | LF) => true,
            (Some(L), L | V | LV | LVT) | (Some(LV | V), V | T) | (Some(LVT | T), T) => false,
            (_, Extend | ZWJ | SpacingMark) | (Some(Prepend), _) => false,
            _ if self.linker && indic == I::Consonant => false,
            _ if self.pictographic_zwj && pict => false,
            (Some(RegionalIndicator), RegionalIndicator) => !self.ri_odd,
            _ => true,
        };
        self.ri_odd = current == RegionalIndicator && !self.ri_odd;
        self.linker = indic == I::Linker || (indic == I::Extend && self.linker);
        self.pictographic_zwj = self.pictographic && current == ZWJ;
        self.pictographic = pict || (current == Extend && self.pictographic);
        self.previous = Some(current);
        split
    }
}

/// Number of preceding scalars to replay from a known grapheme boundary.
/// Supply characters in reverse order, stopping at the start of the text
/// or another known boundary. A nonempty prefix always replays at least one.
pub fn restart_distance(mut before: impl Iterator<Item = char>) -> usize {
    let Some(mut right) = before.next() else {
        return 0;
    };
    let mut distance = 1;
    for left in before {
        // Assume every possible join across the pair. A preceding linker
        // or pictograph may still apply. A regional indicator on the
        // left may be the first of a pair. The other rules need only left.
        let mut state = GraphemeState {
            linker: true,
            pictographic: true,
            ..Default::default()
        };
        state.advance(left);
        if state.advance(right) {
            break;
        }
        right = left;
        distance += 1;
    }
    distance
}

/// Compact grapheme-cluster boundaries. Pure ASCII without `\r` has a boundary
/// at every byte offset `0..=len` without allocating a `Vec<usize>`.
#[derive(Clone)]
pub(crate) enum GraphemeBounds {
    EveryByte(usize),
    Explicit(Vec<usize>),
}

impl GraphemeBounds {
    #[inline]
    pub(crate) fn len(&self) -> usize {
        match self {
            Self::EveryByte(len) => len + 1,
            Self::Explicit(bounds) => bounds.len(),
        }
    }

    pub(crate) fn iter(&self) -> impl ExactSizeIterator<Item = usize> + '_ {
        (0..self.len()).map(|i| match self {
            Self::EveryByte(_) => i,
            Self::Explicit(bounds) => bounds[i],
        })
    }

    #[inline]
    pub(crate) fn contains(&self, byte: usize) -> bool {
        match self {
            Self::EveryByte(len) => byte <= *len,
            Self::Explicit(bounds) => bounds.binary_search(&byte).is_ok(),
        }
    }
}

pub fn boundaries(text: &str) -> Vec<usize> {
    match crate::work::finish(boundary_steps_compact(
        text,
        0,
        None,
        &mut Default::default(),
    )) {
        GraphemeBounds::EveryByte(len) => (0..=len).collect(),
        GraphemeBounds::Explicit(bounds) => bounds,
    }
}

/// The boundaries of `text`, which has `scalars` characters or fewer: the list takes its
/// room once, so a boundary written moves none before it.
pub(crate) async fn boundary_steps_compact(
    text: &str,
    scalars: usize,
    known_ascii: Option<bool>,
    work: &mut crate::work::Work,
) -> GraphemeBounds {
    let ascii = match known_ascii {
        Some(a) => a,
        None => crate::work::is_ascii(text, work).await,
    };
    // CRLF is the only ASCII pair without a boundary. If a CR appears
    // late, build the explicit table in bounded steps from the beginning.
    if ascii {
        let mut has_cr = false;
        for chunk in text.as_bytes().chunks(256) {
            charge_chunk!(work, chunk.len());
            if chunk.contains(&b'\r') {
                has_cr = true;
                break;
            }
        }
        if !has_cr {
            return GraphemeBounds::EveryByte(text.len());
        }
    }
    let mut state = GraphemeState::default();
    let mut bounds = Vec::with_capacity(if ascii { text.len() } else { scalars } + 1);
    for (i, c) in text.char_indices() {
        charge!(work);
        if state.advance(c) {
            bounds.push(i);
        }
    }
    bounds.push(text.len());
    GraphemeBounds::Explicit(bounds)
}

#[cfg(test)]
#[path = "grapheme_tests.rs"]
mod tests;
