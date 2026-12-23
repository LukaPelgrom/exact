//! A literal edit keeps the site contents and shifts the source coordinates after it.
use contract_syntax::{Lexer, TokenKind};
use serde::Serialize;

#[derive(Serialize)]
pub(crate) struct Shift {
    file: &'static str,
    start: usize,
    end: usize,
    line: usize,
    column: usize,
    delta: isize,
}

impl Shift {
    pub(crate) fn literal(before: &str, after: &str, token: bool) -> Option<Self> {
        let first = before
            .bytes()
            .zip(after.bytes())
            .take_while(|(a, b)| a == b)
            .count();
        (first != before.len() || first != after.len()).then_some(())?;
        let tail = before.as_bytes()[first..]
            .iter()
            .rev()
            .zip(after.as_bytes()[first..].iter().rev())
            .take_while(|(a, b)| a == b)
            .count();
        let end = |text: &str| {
            let end = text.len() - tail;
            (!text.as_bytes()[first..end].contains(&b'\n')).then_some(end)
        };
        let old_end = end(before)?;
        let new_end = end(after)?;

        let line_start = before.as_bytes()[..first]
            .iter()
            .rposition(|&b| b == b'\n')
            .map_or(0, |at| at + 1);
        let line = before.as_bytes()[..line_start]
            .iter()
            .filter(|&&b| b == b'\n')
            .count()
            + 1;

        let (file, start, end) = if token {
            // Forma applies one checked token operation. Token provenance spans the line.
            ("app.forma", first, old_end)
        } else {
            let span = |text: &str, end| {
                literal_on_line(&text[line_start..], first - line_start, end - line_start)
            };
            let (start, end) = span(before, old_end)?;
            let (after_start, after_end) = span(after, new_end)?;
            (start == after_start && before.len() - end == after.len() - after_end).then_some(())?;
            ("app.contract", line_start + start, line_start + end)
        };
        Some(Self {
            file,
            start,
            end,
            line,
            column: end - line_start + 1,
            delta: after.len() as isize - before.len() as isize,
        })
    }
}

fn literal_on_line(text: &str, first: usize, last: usize) -> Option<(usize, usize)> {
    let line = text.lines().next()?;
    let trimmed = line.trim_start();
    let indent = line.len() - trimmed.len();
    Lexer::tokenize(trimmed, 1).ok()?.iter().find_map(|token| {
        let start = indent + token.span.col as usize - 1;
        let end = indent + token.span.end_col as usize - 1;
        (start <= first
            && last <= end
            && matches!(token.kind, TokenKind::Number(_) | TokenKind::Str(_)))
        .then_some((start, end))
    })
}
