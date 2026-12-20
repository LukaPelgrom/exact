//! The host's bitmap font: its glyph table, and the one line breaker that both layout's
//! measurement and the painter use, so that a measured line is the painted line.
//!
//! The strike is drawn at [`SIZE`] CSS pixels. Another font size is shown at the nearest
//! whole multiple of the strike, never between pixels.

use exact_engine_api::Metrics;
use exact_scene::text::{AxisOffer, Measurement, StyledPlatform, WhiteSpace};

mod table {
    include!(concat!(env!("OUT_DIR"), "/glyphs.rs"));
}

pub use table::{FIRST, GLYPHS};

/// The font size the strike is drawn at, in CSS pixels.
pub const SIZE: f32 = 16.0;
/// A line's height at scale one, in pixels.
pub const LINE: u32 = table::LINE;
/// The baseline's distance below a line's top at scale one, in pixels.
pub const ASCENT: u32 = table::ASCENT;

// Scene values reserve zero for an unspecified alignment.
pub(crate) fn xalign(alignment: u32, rtl: bool) -> f32 {
    match alignment {
        1 => 0.,
        2 => 0.5,
        3 => 1.,
        _ => f32::from(rtl),
    }
}

/// The whole multiple of the strike that shows text of `size` CSS pixels.
pub fn scale(size: f32) -> u32 {
    if size.is_finite() {
        ((size / SIZE).round() as u32).max(1)
    } else {
        1
    }
}

/// Index into the shared strike, including the missing character fallback.
pub fn glyph_index(character: char) -> usize {
    let index = (character as u32)
        .checked_sub(table::FIRST)
        .map(|i| i as usize);
    let fallback = ('?' as u32 - table::FIRST) as usize;
    index.filter(|&i| i < GLYPHS.len()).unwrap_or(fallback)
}

/// A character's advance and rows. One the font lacks is drawn as `?`.
pub fn glyph(character: char) -> (u32, &'static [u16]) {
    let (advance, rows) = &GLYPHS[glyph_index(character)];
    (u32::from(*advance), rows)
}

/// The width of `text` on one line at scale one. Each advance ends in a column of spacing,
/// which the last glyph of a line does not need.
pub fn width(text: &str) -> u32 {
    let advances: u32 = text.chars().map(|c| glyph(c).0).sum();
    advances.saturating_sub(1)
}

/// The lines of `text` within `limit` pixels at scale one; no limit breaks only where the
/// text forces a break. A word wider than the limit keeps its own line and overflows it.
pub fn wrap(text: &str, limit: Option<u32>, white_space: WhiteSpace) -> Vec<String> {
    let mut lines = Vec::new();
    each_line(text, limit, white_space, |line, _| {
        lines.push(line.to_owned());
        true
    });
    lines
}

/// Send the painter and measurer the same line and its trimmed width.
/// A following word makes any trailing spaces part of the interior.
/// Stop at the first line for which the caller returns false.
pub(crate) fn each_line(
    text: &str,
    limit: Option<u32>,
    white_space: WhiteSpace,
    mut emit: impl FnMut(&str, u32) -> bool,
) -> bool {
    let preserves = matches!(white_space, WhiteSpace::Pre | WhiteSpace::PreWrap);
    let breaks = preserves || white_space == WhiteSpace::PreLine;
    let limit = limit.filter(|_| !matches!(white_space, WhiteSpace::Nowrap | WhiteSpace::Pre));
    let mut line = String::with_capacity(text.len().min(128));
    let mut paragraph = |part: &str| {
        line.clear();
        let (mut advance, mut end) = (0u32, 0u32);
        let add = |word: &str| {
            let gap = !preserves && !line.is_empty();
            let start = advance + if gap { glyph(' ').0 } else { 0 };
            let (mut next, mut ink) = (start, end);
            for c in word.chars() {
                next += glyph(c).0;
                if !c.is_whitespace() {
                    ink = next;
                }
            }
            if !line.is_empty() && limit.is_some_and(|w| ink.saturating_sub(1) > w) {
                if !emit(&line, end.saturating_sub(1)) {
                    return false;
                }
                line.clear();
                next -= start;
                ink = ink.saturating_sub(start);
            } else if gap {
                line.push(' ');
            }
            line.push_str(word);
            advance = next;
            end = ink;
            true
        };
        let complete = if preserves {
            part.split_inclusive(' ').all(add)
        } else {
            part.split_ascii_whitespace().all(add)
        };
        complete && emit(&line, end.saturating_sub(1))
    };
    if breaks {
        text.split('\n').all(paragraph)
    } else {
        paragraph(text)
    }
}

/// The measurement layout asks for, answered from the same breaker the painter uses.
pub struct Measurer;

impl StyledPlatform for Measurer {
    fn measure(&self, request: &Measurement<'_>) -> Metrics {
        let joined: String;
        let text = if let [run] = request.runs {
            run.text.as_ref()
        } else {
            joined = request.runs.iter().map(|run| run.text.as_ref()).collect();
            &joined
        };
        let scale = request
            .runs
            .first()
            .map_or(1, |run| scale(run.style.font_size));
        let limit = match request.width {
            AxisOffer::Definite(width) => Some(pixels(width) / scale),
            AxisOffer::MinContent => Some(0),
            AxisOffer::MaxContent => None,
        };
        let mut count = 0;
        let mut widest = 0;
        each_line(text, limit, request.paragraph.white_space, |_, ink| {
            widest = widest.max(ink);
            count += 1;
            true
        });
        Metrics::new(
            (widest * scale) as f32,
            (count * LINE * scale) as f32,
            (ASCENT * scale) as f32,
        )
    }
}

/// A layout length as whole pixels: layout carries sixty-fourths, and a length a hair
/// under a whole pixel is that pixel.
pub fn pixels(length: f32) -> u32 {
    if length.is_finite() && length > 0.0 {
        length.round() as u32
    } else {
        0
    }
}

#[cfg(test)]
#[path = "font_tests.rs"]
mod line_checks;
