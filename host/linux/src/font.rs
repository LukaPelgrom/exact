//! The host's bitmap font: its glyph table, and the one line breaker that both layout's
//! measurement and the painter use, so that a measured line is the painted line.
//!
//! The strike is drawn at [`SIZE`] CSS pixels. Another font size is shown at the nearest
//! whole multiple of the strike, never between pixels.

pub use exact_core_engine::ParagraphFacts;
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
    pixels(size / SIZE).max(1)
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

/// Send the painter and measurer the same line and its trimmed width.
/// A following word makes any trailing spaces part of the interior.
/// Stop at the first line for which the caller returns false.
pub(crate) fn each_line(
    text: &str,
    limit: Option<u32>,
    white_space: WhiteSpace,
    break_words: bool,
    emit: &mut dyn FnMut(&str, u32) -> bool,
) -> bool {
    let limit = limit.filter(|_| !matches!(white_space, WhiteSpace::Nowrap | WhiteSpace::Pre));
    let break_words = BREAKS_WORDS && break_words && limit.is_some();
    let cap = limit.unwrap_or(u32::MAX);
    ParagraphFacts::lines(text, white_space).all(|part| {
        #[cfg(feature = "bitmap-wrap")]
        let mut clusters = exact_text::grapheme::GraphemeState::default();
        let (mut start, mut origin) = (0, 0);
        let (mut pen, mut ink) = (0u32, 0u32);
        let mut after_space = false;
        // Each candidate keeps its byte offset, pen position and trimmed ink end.
        let mut word = (0, 0, 0);
        let mut cluster = word;
        let span = |end: u32, from| end.saturating_sub(from).saturating_sub(1);
        for (i, c) in part.char_indices() {
            #[cfg(feature = "bitmap-wrap")]
            let boundary = !break_words || clusters.advance(c);
            #[cfg(not(feature = "bitmap-wrap"))]
            let boundary = true;
            if boundary && after_space {
                word = (i, pen, ink);
            }
            if boundary && break_words {
                cluster = (i, pen, ink);
            }
            after_space = boundary && c == ' ';
            pen += glyph(c).0;
            if c != ' ' {
                ink = pen;
            } else if break_words {
                continue;
            }
            if span(ink, origin) <= cap {
                continue;
            }
            // Move the word to a fresh line before splitting it. A single
            // cluster can overflow even there and must stay intact.
            for (end, next, last) in [word, cluster] {
                if end <= start || span(ink, origin) <= cap {
                    continue;
                }
                let line = &part[start..end];
                let collapsed = line.strip_suffix(' ').filter(|_| !white_space.preserves());
                if !emit(collapsed.unwrap_or(line), span(last, origin)) {
                    return false;
                }
                start = end;
                origin = next;
            }
        }
        emit(&part[start..], span(ink, origin))
    })
}

/// The measurement layout asks for, answered from the same breaker the painter uses.
pub struct Measurer;

/// Whether this build links the grapheme tables that breaking a word needs.
pub const BREAKS_WORDS: bool = cfg!(feature = "bitmap-wrap");

/// A bitmap build without grapheme tables admits only labels that keep their words whole.
pub fn platform(plan: &exact_plan::Plan) -> Result<Box<dyn StyledPlatform>, String> {
    if !BREAKS_WORDS {
        check_whole_words(plan)?;
    }
    Ok(Box::new(Measurer))
}

fn check_whole_words(plan: &exact_plan::Plan) -> Result<(), String> {
    use exact_core_plan::{node_bindings, vocab::*, BindingKey};
    // Contract gives every textarea `break-word`, and a field draws its own text.
    let labels = plan.nodes.iter();
    let mut styles = labels
        .filter(|n| n.node_type != NodeType::TextInput as u8)
        .flat_map(|n| node_bindings(plan, &n));
    if styles.any(|b| b.is_style(StyleId::OverflowWrap) && b.direct_text(plan) != Some("normal")) {
        return Err("Rebuild with --features bitmap-wrap to use overflow-wrap.".into());
    }
    Ok(())
}

impl StyledPlatform for Measurer {
    fn measure(&self, request: &Measurement<'_>) -> Metrics {
        let (text, split) = ParagraphFacts::measurement(request);
        let first = request.runs.first();
        let scale = first.map_or(1, |run| scale(run.style.font_size));
        let limit = match request.width {
            AxisOffer::Definite(width) => Some(pixels(width) / scale),
            AxisOffer::MinContent => Some(0),
            AxisOffer::MaxContent => None,
        };
        let (mut count, mut widest) = (0, 0);
        let space = request.paragraph.white_space;
        each_line(&text, limit, space, split, &mut |_, ink| {
            widest = widest.max(ink);
            count += 1;
            true
        });
        // A long text at an extreme font size is taller than u32 can hold.
        let px = |units: f64| (units * f64::from(scale)) as f32;
        let height = f64::from(count) * f64::from(LINE);
        Metrics::new(px(widest.into()), px(height), px(ASCENT.into()))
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
