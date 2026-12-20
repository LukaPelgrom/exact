use super::{MeasureParagraph, MeasureRun, Measurement, Metrics, StyledMeasure};
use exact_schema::{OverflowWrap, WhiteSpace};

pub(super) fn advance(
    measure: StyledMeasure,
    runs: &[MeasureRun],
    paragraph: &MeasureParagraph,
    bytes: &[u8],
) -> f32 {
    let mut metrics = Metrics {
        width: f32::NAN,
        height: f32::NAN,
        baseline: f32::NAN,
    };
    // Each run borrows a UTF-8 range in the current call's arena.
    unsafe {
        measure(
            runs.as_ptr(),
            runs.len(),
            paragraph,
            bytes.as_ptr(),
            bytes.len(),
            f32::INFINITY,
            &mut metrics,
        );
    }
    metrics.width
}

pub(super) fn width(
    request: &Measurement<'_>,
    runs: &[MeasureRun],
    bytes: &[u8],
    mut shape: impl FnMut(&[MeasureRun], &[u8]) -> f32,
) -> f32 {
    let ws = request.paragraph.white_space;
    if matches!(ws, WhiteSpace::Nowrap | WhiteSpace::Pre) {
        return f32::INFINITY;
    }
    let single_run = request.runs.len() == 1 && runs.len() == 1;
    let (mut owned, mut spans) = (String::new(), Vec::new());
    let text: &str = if single_run {
        &request.runs[0].text
    } else {
        owned.reserve(request.runs.iter().map(|r| r.text.len()).sum());
        spans.reserve(runs.len());
        for (input, run) in request.runs.iter().zip(runs) {
            if !input.text.is_empty() {
                let start = owned.len();
                owned.push_str(&input.text);
                spans.push((start, owned.len(), run));
            }
        }
        &owned
    };
    if text.is_empty() {
        return 0.0;
    }
    let hyphen_advance = if text.contains('\u{ad}') {
        let mut owned_arena = Vec::new();
        let (offset, arena) = match bytes.iter().position(|&b| b == b'-') {
            Some(pos) => (pos, bytes),
            None => {
                owned_arena.reserve_exact(bytes.len() + 1);
                owned_arena.extend_from_slice(bytes);
                owned_arena.push(b'-');
                (bytes.len(), owned_arena.as_slice())
            }
        };
        shape(
            &[MeasureRun {
                text_offset: offset.try_into().expect("measurement arena exceeds u32"),
                text_count: 1,
                ..runs[0]
            }],
            arena,
        )
    } else {
        0.0
    };
    let mut invalid = false;
    let mut parts = Vec::new();
    let slice_run = |run: MeasureRun, off: usize, len: usize| MeasureRun {
        text_offset: run.text_offset + off as u32,
        text_count: len as u32,
        ..run
    };
    let mut advance = |range: std::ops::Range<usize>| {
        let adv = if single_run {
            shape(&[slice_run(runs[0], range.start, range.len())], bytes)
        } else {
            parts.clear();
            let first = spans.partition_point(|&(_, end, _)| end <= range.start);
            for &(start, end, run) in &spans[first..] {
                if start >= range.end {
                    break;
                }
                let (lo, hi) = (range.start.max(start), range.end.min(end));
                parts.push(slice_run(*run, lo - start, hi - lo));
            }
            shape(&parts, bytes)
        };
        invalid |= !adv.is_finite() || adv < 0.0;
        adv
    };

    let preserve = ws == WhiteSpace::PreWrap;
    let forced = |c: char| c == '\n' && matches!(ws, WhiteSpace::PreWrap | WhiteSpace::PreLine);
    let is_ws = |c: char| matches!(c, ' ' | '\t' | '\n' | '\r');

    let mut max: f32 = 0.0;
    if request.paragraph.overflow_wrap == OverflowWrap::Anywhere {
        for pair in exact_text::grapheme::boundaries(text).windows(2) {
            let slice = &text[pair[0]..pair[1]];
            if slice.is_empty() || slice.chars().all(is_ws) || slice.chars().all(forced) {
                continue;
            }
            let adv = advance(pair[0]..pair[1]);
            if adv.is_finite() {
                max = max.max(adv);
            }
        }
    } else {
        let mut start = 0usize;
        for end in exact_text::linebreak::boundaries(text) {
            if end <= start {
                continue;
            }
            let segment = &text[start..end];
            let hard = segment.ends_with('\n') && forced('\n');
            let without_break = segment.trim_end_matches(forced);
            let without_space = without_break.trim_end_matches(is_ws);
            let hyphen = without_break.ends_with('\u{ad}') && !hard && end < text.len();
            let trimmed_end = without_space.trim_end_matches(['\u{ad}', '\u{200b}']);
            let content = if preserve {
                trimmed_end
            } else {
                trimmed_end.trim_start_matches(is_ws)
            };
            let seg_w = if content.is_empty() {
                0.0
            } else {
                let cs = start + (trimmed_end.len() - content.len());
                advance(cs..cs + content.len())
            };
            let total = seg_w + if hyphen { hyphen_advance } else { 0.0 };
            if total.is_finite() {
                max = max.max(total);
            }
            start = end;
        }
    }
    if invalid || !hyphen_advance.is_finite() || hyphen_advance < 0.0 {
        f32::NAN
    } else {
        max
    }
}

#[cfg(test)]
#[path = "min_content_tests.rs"]
mod tests;
