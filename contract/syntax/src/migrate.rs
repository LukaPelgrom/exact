//! Source-preserving edits for retired Contract spellings. The parser identifies
//! each construct; comments, literals and user-declared functions stay unchanged.

use crate::{Span, SyntaxError};

mod press;
pub use press::property as press_property;

pub(crate) struct Edit {
    start: Span,
    end: Span,
    text: String,
}

impl Edit {
    pub(crate) fn new(start: Span, end: Span, text: impl Into<String>) -> Self {
        Self {
            start,
            end,
            text: text.into(),
        }
    }
}

/// Rewrite retired spellings, including Contract Slate v1 declarations/operators and
/// literal list projections and press paints moved into an active part. Other syntax errors refuse the migration
/// without changing the source.
pub fn migrate(src: &str) -> Result<String, Vec<SyntaxError>> {
    migrate_checked(src, |_| Ok(())).map(|(text, ())| text)
}

/// Check the converted file. On refusal, repeat the check before calls become methods
/// and press rows move, so the parser can identify the original expressions.
pub fn migrate_checked<T>(
    src: &str,
    check: impl Fn(&str) -> Result<T, Vec<SyntaxError>>,
) -> Result<(String, T), Vec<SyntaxError>> {
    let (mut parsed, mut edits) = crate::parser::parsed_with_edits(src, 0);
    let needs_slate = parsed
        .as_ref()
        .is_err_and(|p| p.errors.iter().any(|e| is_slate_legacy(e.id)));
    let slate;
    let source = if needs_slate {
        slate = crate::fmt_slate::rewrite_legacy(src);
        (parsed, edits) = crate::parser::parsed_with_edits(&slate, 0);
        slate.as_str()
    } else {
        src
    };
    if let Err(mut partial) = parsed {
        partial.errors.retain(|e| !is_retired(e.id));
        if !partial.errors.is_empty() {
            if needs_slate {
                crate::fmt_slate::authored_errors(src, &mut partial.errors);
            }
            return Err(partial.errors);
        }
    }
    let mut repairs = crate::fmt_slate::Boundaries::default();
    let corrected = apply_edits_with(source, edits, |out, input| repairs.mark(out, input));
    let authored = |mut errors: Vec<SyntaxError>| {
        if corrected != source {
            repairs.restore_errors(source, &corrected, &mut errors);
        }
        if needs_slate {
            crate::fmt_slate::authored_errors(src, &mut errors);
        }
        errors
    };
    // A press conflict names its declaration before canonical formatting moves it.
    let file = crate::parse(&corrected).map_err(|e| authored(vec![e]))?;
    let after = press::rewrite(&corrected, &file).map_err(authored)?;
    let after = if needs_slate {
        let shortened = crate::parser::shorten_optional_types(after);
        crate::fmt::format(&shortened).map_err(|e| vec![converted(&shortened, e)])?
    } else {
        crate::parse(&after).map_err(|e| vec![converted(&after, e)])?;
        after
    };
    let mut errors = match check(&after) {
        Ok(result) => return Ok((after, result)),
        Err(errors) if after == source => errors,
        Err(errors) => match check(source) {
            Err(original) => original,
            Ok(_) => return Err(errors.into_iter().map(|e| converted(&after, e)).collect()),
        },
    };
    if needs_slate {
        crate::fmt_slate::authored_errors(src, &mut errors);
    }
    Err(errors)
}

/// An error in converted text. The author has no file with that text, so the message names the
/// place and the span claims none in the source.
pub fn converted(text: &str, mut error: SyntaxError) -> SyntaxError {
    let Span { line, col, .. } = error.span;
    let row = text
        .lines()
        .nth(line.saturating_sub(1) as usize)
        .unwrap_or("");
    let at = row.floor_char_boundary(col.saturating_sub(1) as usize);
    let col = row[..at].chars().count() + 1;
    error.message = format!(
        "At line {line}, column {col} after the syntax conversion, {}",
        error.message
    );
    error.span = Span::default();
    error
}

pub(crate) fn apply_edits(src: &str, edits: Vec<Edit>) -> String {
    apply_edits_with(src, edits, |_, _| {})
}

fn apply_edits_with(src: &str, edits: Vec<Edit>, mut boundary: impl FnMut(usize, usize)) -> String {
    if edits.is_empty() {
        return src.to_string();
    }
    let mut starts = vec![0];
    starts.extend(src.match_indices('\n').map(|(i, _)| i + 1));
    let offset = |span: Span, end: bool| {
        starts[span.line as usize - 1] + (if end { span.end_col } else { span.col }) as usize - 1
    };
    let mut edits: Vec<_> = edits
        .into_iter()
        .map(|e| (offset(e.start, false), offset(e.end, true), e.text))
        .collect();
    edits.sort_by_key(|(start, end, _)| (*start, *end));
    let mut after = String::with_capacity(src.len());
    let mut copied = 0;
    boundary(0, 0);
    for (start, end, text) in edits {
        after.push_str(&src[copied..start]);
        boundary(after.len(), start);
        after.push_str(&text);
        boundary(after.len(), end);
        copied = end;
    }
    after.push_str(&src[copied..]);
    boundary(after.len(), src.len());
    after
}

/// Whether a diagnostic requires a Slate declaration or token rewrite.
pub fn is_slate_legacy(id: &str) -> bool {
    matches!(
        id,
        "syntax-legacy-shape"
            | "syntax-legacy-enum"
            | "syntax-legacy-fn-return"
            | "syntax-legacy-boolean-op"
            | "syntax-legacy-else-if"
            | "syntax-legacy-brace-block"
    )
}

/// Byte-offset edits for every retired spelling found in `src` (`LLP 1223.003` D2).
pub fn retired_edits(src: &str) -> Vec<(usize, usize, String)> {
    let (_, edits) = crate::parser::parsed_with_edits(src, 0);
    let mut starts = vec![0usize];
    starts.extend(src.match_indices('\n').map(|(i, _)| i + 1));
    let offset = |span: Span, end: bool| -> usize {
        let base = starts
            .get((span.line as usize).saturating_sub(1))
            .copied()
            .unwrap_or(src.len());
        let col = if end { span.end_col } else { span.col };
        let mut at = (base + col.saturating_sub(1) as usize).min(src.len());
        while at > 0 && !src.is_char_boundary(at) {
            at -= 1;
        }
        at
    };
    let mut out: Vec<_> = edits
        .into_iter()
        .map(|e| (offset(e.start, false), offset(e.end, true), e.text))
        .collect();
    out.sort_by_key(|(start, end, _)| (*start, *end));
    out
}

/// Whether a diagnostic names a retired spelling repaired by this migrator.
pub fn is_retired(id: &str) -> bool {
    matches!(
        id,
        "syntax-list-type"
            | "syntax-method-form"
            | "syntax-view-keyword"
            | "syntax-else-keyword"
            | "syntax-match-default"
    )
}
