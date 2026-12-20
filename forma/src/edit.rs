//! Edit operations (LLP 1121 D13, stage 3): each takes a design's text and
//! gives the new text and its **inverse**. An edit splices the lines it
//! touches, in `fmt`'s layout, and leaves every other line as it was, so on a
//! formatted design it is a one-line diff (a token's `when` lines with it
//! when it comes or goes whole). The inverse is a preimage restoration: a
//! `restore` of exactly the lines the edit changed, as they were (comments,
//! blank lines, line endings, a block it created), so it gives the bytes back
//! on any design.
//!
//! An edit that leaves the design refused by the checker is refused, with
//! the checker's diagnostics; so is one naming a dial, token, `when` or axis
//! value the design does not have. These operations edit `.forma` files;
//! the compiler driver edits Contract params, state parts and rows.

use crate::lex::{self, Line};
use crate::syntax::{same_conds, Design};
use crate::{Diagnostic, Vocab};

/// A `when` line an `add-token` writes: its conditions (`axis`, `value`),
/// its value, and its trailing comment.
pub type WhenLine = (Vec<(String, String)>, String, Option<String>);

/// One operation (D13's table).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Op {
    /// `set-dial name value`.
    SetDial {
        /// The dial.
        name: String,
        /// Its new value, CSS text.
        value: String,
    },
    /// `set-token name [when …] value`: the default, or one `when` line,
    /// added where there is none.
    SetToken {
        /// The token.
        name: String,
        /// The `when` line's conditions (`axis`, `value`); none is the default.
        when: Vec<(String, String)>,
        /// The value, CSS text.
        value: String,
        /// Where a new `when` line goes among the token's (by index); none
        /// is after the last. An inverse names it.
        at: Option<usize>,
        /// A new `when` line's trailing comment, as written (`// …`).
        comment: Option<String>,
    },
    /// `unset-token-when name when…`: remove one `when` line.
    UnsetTokenWhen {
        /// The token.
        name: String,
        /// The line's conditions.
        when: Vec<(String, String)>,
    },
    /// `add-token`: a new token, before `before` (else after the last).
    AddToken {
        /// Its name.
        name: String,
        /// Its kind, when written (`color`).
        kind: Option<String>,
        /// Its default value.
        value: String,
        /// Its metadata (`scheme=fixed`), as written.
        meta: Vec<String>,
        /// Its `when` lines: conditions, value, trailing comment.
        whens: Vec<WhenLine>,
        /// Its line's trailing comment.
        comment: Option<String>,
        /// The token it goes before; none is after the last.
        before: Option<String>,
    },
    /// `rename-token from to`: the declaration and every use in the design.
    RenameToken {
        /// The name now.
        from: String,
        /// The new name.
        to: String,
    },
    /// `remove-token name`, with its `when` lines.
    RemoveToken {
        /// The token.
        name: String,
    },
    /// `set-param name [when …] value` (D15): the app's value of a
    /// component's param, in the design's `params` block (made at the end
    /// when there is none), its line or one `when` line of it. A `when`
    /// line needs the param's own line first.
    SetParam {
        /// The param, by the name its line has (full or short).
        name: String,
        /// The `when` line's conditions; none is the param's own line.
        when: Vec<(String, String)>,
        /// The value, a token's.
        value: String,
        /// The name the param's line has now, when the write spells it
        /// `name` instead (a library component's param, whose short
        /// spelling the build refuses, written in full: LLP 1139 D8).
        respell: Option<String>,
    },
    /// `unset-param name [when …]`: the param's line and its `when` lines
    /// (the component's default applies again), or one `when` line; an
    /// emptied `params` block goes with it.
    UnsetParam {
        /// The param, by the name its line has.
        name: String,
        /// The `when` line's conditions; none is the whole param.
        when: Vec<(String, String)>,
        /// As `set-param`'s: the line's name now, when the param's line,
        /// which a `when` line's removal keeps, is spelled `name` instead.
        respell: Option<String>,
    },
    /// `add-axis-value axis value`, before `before` (else last).
    AddAxisValue {
        /// The axis.
        axis: String,
        /// The value.
        value: String,
        /// The value it goes before; none is last.
        before: Option<String>,
    },
    /// `remove-axis-value axis value`.
    RemoveAxisValue {
        /// The axis.
        axis: String,
        /// The value.
        value: String,
    },
    /// `add-axis name = a | b`: a new app axis, its first value the default,
    /// after the axes there are (an `axes` block made after the header when
    /// there is none). An importer proposes one for a theme class.
    AddAxis {
        /// The axis.
        name: String,
        /// Its values, the first the default.
        values: Vec<String>,
        /// `under scheme=dark`.
        under_dark: bool,
    },
    /// An inverse: lines `line` (1-based) to `line + remove - 1` replaced by
    /// `lines`, as they were, and whether the text ends with a newline. Only
    /// [`undo`] takes it, and a server takes it only as an inverse it issued
    /// for the file as it is: [`apply`] refuses it.
    Restore {
        /// The first line replaced.
        line: u32,
        /// How many lines are replaced.
        remove: u32,
        /// The lines put back, each without its `\n` (a `\r` kept).
        lines: Vec<String>,
        /// Whether the text ends with a newline.
        newline: bool,
    },
}

/// An edit's result: the new text, and the operations that undo it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edited {
    /// The design after the edit.
    pub text: String,
    /// Applied in order to `text`, they give the text before.
    pub inverse: Vec<Op>,
}

/// Apply `op` to the design `src`, checked against `vocab`.
pub fn apply(src: &str, op: &Op, vocab: &Vocab) -> Result<Edited, Vec<Diagnostic>> {
    apply_all(src, std::slice::from_ref(op), vocab)
}

/// Apply an inverse an edit returned (its `restore`s) to the text that edit
/// left, checked against `vocab`: the text before it, and its own inverse.
pub fn undo(src: &str, inverse: &[Op], vocab: &Vocab) -> Result<Edited, Vec<Diagnostic>> {
    if inverse.iter().any(|op| !matches!(op, Op::Restore { .. })) {
        return Err(refuse("an inverse is the restores an edit returned"));
    }
    // The preimage as it was, even a design that did not check.
    let mut text = src.to_string();
    let mut undone = Vec::with_capacity(inverse.len());
    for op in inverse {
        let (next, back) = step(&text, op, vocab, &crate::params::NONE, None)?;
        text = next;
        undone.push(back);
    }
    undone.reverse();
    Ok(Edited {
        text,
        inverse: undone,
    })
}

/// One edit, unchecked: the new text and the `restore` that undoes it.
/// One operation on `src`; a rename is proved folded with the app's
/// `params` (LLP 1121 D15), as the build folds the design.
fn step(
    src: &str,
    op: &Op,
    vocab: &Vocab,
    params: &crate::params::Params,
    modes: Option<&[crate::syntax::Axis]>,
) -> Result<(String, Op), Vec<Diagnostic>> {
    valid(op)?;
    let design = crate::parse(src)?;
    if let Op::RenameToken { from, to } = op {
        // A word colour syntax reads (a channel, a space, a hue method) is
        // never renamed from or to, whatever it folds to now.
        for n in [from, to] {
            if KEYWORDS.iter().any(|k| k.eq_ignore_ascii_case(n)) {
                return Err(refuse(format!(
                    "`{n}` is a word colour syntax reads: rename it by hand"
                )));
            }
        }
        // A role override keeps its role's name, which rows spell three ways:
        // a name the schema's roles have, whether or not the design checks.
        if vocab_role_key(&vocab.roles, from).is_some() {
            let line = token_index_roles(&design, &vocab.roles, from)
                .map_or(1, |i| design.tokens[i].name.line);
            return Err(refuse_at(
                line,
                format!("`{from}` overrides a role: a role keeps its name"),
            ));
        }
    }
    let mut doc = Doc::new(src);
    doc.apply(&design, &vocab.roles, op, None)?;
    let out_text = doc.text();
    if let Op::RenameToken { .. } = op {
        modes::prove_rename(src, &out_text, vocab, params, modes)?;
    }
    let undo = restore_lines(src, &doc.lines);
    Ok((out_text, undo))
}

/// The restore that puts `before`'s lines back where `after` changed them.
fn restore_lines(before: &str, after: &[impl AsRef<str>]) -> Op {
    let newline = before.ends_with('\n');
    let body = before.strip_suffix('\n').unwrap_or(before);
    let a: Vec<&str> = body.split('\n').collect();
    let prefix = a
        .iter()
        .zip(after)
        .take_while(|(x, y)| **x == y.as_ref())
        .count();
    let suffix = a[prefix..]
        .iter()
        .rev()
        .zip(after[prefix..].iter().rev())
        .take_while(|(x, y)| **x == y.as_ref())
        .count();
    Op::Restore {
        line: prefix as u32 + 1,
        remove: (after.len() - prefix - suffix) as u32,
        lines: a[prefix..a.len() - suffix]
            .iter()
            .map(|s| (*s).to_owned())
            .collect(),
        newline,
    }
}

fn restore_str(before: &str, after: &str) -> Op {
    let lines: Vec<_> = after
        .strip_suffix('\n')
        .unwrap_or(after)
        .split('\n')
        .collect();
    restore_lines(before, &lines)
}

/// An operation's fields, each its own kind: a value on one line, names and
/// conditions as the grammar has them, a comment that is one, so a field
/// cannot write a second line or name.
pub(crate) fn valid(op: &Op) -> Result<(), Vec<Diagnostic>> {
    let one_line = |field: &str, v: &str| match v.contains(['\n', '\r']) {
        true => Err(refuse(format!("`{field}` is one line"))),
        false => Ok(()),
    };
    // A value is a value: no comment after it, no metadata or range clause,
    // which the line keeps from before.
    let value = |v: &str| {
        // Past the checker's bound, refused before anything reads it, in words that give its
        // size and never echo it; measured trimmed, as a design's line is read.
        let trimmed = v.trim();
        if let Some((id, why)) = crate::css::over_limit(trimmed) {
            return Err(vec![Diagnostic::new(id, why, 1, 1)]);
        }
        one_line("value", v)?;
        let clause = (trimmed.as_bytes().contains(&b'=') || trimmed.contains("in")) && {
            let words = lex::words(trimmed);
            words.last().is_some_and(|(_, w)| {
                w.split_once('=')
                    .is_some_and(|(k, x)| lex::is_ident(k) && !x.is_empty())
            }) || words.iter().any(|(_, w)| *w == "in")
        };
        if lex::split_comment(v).1.is_some() || clause || trimmed.is_empty() {
            return Err(refuse(format!(
                "`{trimmed}`: a value alone, with no comment, metadata or range after it"
            )));
        }
        Ok(())
    };
    // A name, an axis or a param past a value's bound is no name: refused
    // without echoing it.
    let long = |v: &str| {
        crate::css::over_bytes("a name", v).map(|(id, why)| vec![Diagnostic::new(id, why, 1, 1)])
    };
    let name_of = |v: &str| match lex::is_name(v) || crate::syntax::role_spelling(v).is_some() {
        true => Ok(()),
        false => Err(refuse(format!(
            "`{v}`: a token's name is identifiers joined by `.`, or a role's"
        ))),
    };
    let name = |v: &str| match long(v) {
        Some(no) => Err(no),
        None => name_of(v),
    };
    let param = |v: &str| match long(v) {
        Some(no) => Err(no),
        None if crate::syntax::param_name(v) => Ok(()),
        None => Err(refuse(format!(
            "`{v}`: a param is named `Component.param`, or in full, `file.contract#Component.param`"
        ))),
    };
    let ident = |v: &str| match long(v) {
        Some(no) => Err(no),
        None if lex::is_ident(v) => Ok(()),
        None => Err(refuse(format!(
            "`{v}`: an axis and its values are identifiers"
        ))),
    };
    let conds = |c: &[(String, String)]| {
        if c.len() <= 4 {
            for (i, (a, _)) in c.iter().enumerate() {
                if c[..i].iter().any(|(prev, _)| prev == a) {
                    return Err(refuse("a `when` names each axis once"));
                }
            }
        } else {
            let mut seen = std::collections::HashSet::with_capacity(c.len());
            if !c.iter().all(|(a, _)| seen.insert(a.as_str())) {
                return Err(refuse("a `when` names each axis once"));
            }
        }
        c.iter()
            .try_for_each(|(a, v)| ident(a).and_then(|_| ident(v)))
    };
    let comment = |c: &Option<String>| match c {
        Some(c) if !c.starts_with("//") || c.contains(['\n', '\r']) => {
            Err(refuse("a comment is one line starting `//`"))
        }
        _ => Ok(()),
    };
    match op {
        Op::SetDial { name: n, value: v } => ident(n).and_then(|_| value(v)),
        Op::SetToken {
            name: n,
            when,
            value: v,
            comment: c,
            ..
        } => {
            name(n)?;
            conds(when)?;
            comment(c)?;
            value(v)
        }
        Op::UnsetTokenWhen { name: n, when } => name(n).and_then(|_| conds(when)),
        Op::AddToken {
            name: n,
            kind,
            value: v,
            meta,
            whens,
            comment: c,
            before,
        } => {
            name(n)?;
            if let Some(k) = kind {
                // In a design's words for a kind (`bound::preflight`).
                if let Some((id, why)) = crate::css::over_bytes("a kind", k) {
                    return Err(vec![Diagnostic::new(id, why, 1, 1)]);
                }
                ident(k)?;
            }
            value(v)?;
            comment(c)?;
            // One metadata word each: `name=value`, a quoted value whole.
            for m in meta {
                // Measured as a design on disk measures it: its name, `=`
                // and its value unquoted (`bound::preflight`).
                let (k, v) = m.split_once('=').unwrap_or((m.as_str(), ""));
                let v = lex::unquote(v).unwrap_or_else(|_| v.to_string());
                if let Some((id, why)) =
                    crate::css::over_bytes("a metadata word", &format!("{k}={v}"))
                {
                    return Err(vec![Diagnostic::new(id, why, 1, 1)]);
                }
                one_line("meta", m)?;
                let one = lex::words(m).len() == 1;
                let shaped = m.split_once('=').is_some_and(|(k, x)| {
                    lex::is_ident(k)
                        && !x.is_empty()
                        && (!x.starts_with('"') || lex::unquote(x).is_ok())
                });
                if !one || !shaped || lex::split_comment(m).1.is_some() {
                    return Err(refuse(format!("`{m}`: metadata is one `name=value`")));
                }
            }
            for (w, wv, wc) in whens {
                conds(w)?;
                value(wv)?;
                comment(wc)?;
            }
            before.as_deref().map_or(Ok(()), name)
        }
        Op::RenameToken { from, to } => name(from).and_then(|_| name(to)),
        Op::RemoveToken { name: n } => name(n),
        Op::SetParam {
            name: n,
            when,
            value: v,
            respell,
        } => {
            param(n)?;
            respell.as_deref().map_or(Ok(()), param)?;
            conds(when)?;
            value(v)
        }
        Op::UnsetParam {
            name: n,
            when,
            respell,
        } => {
            param(n)?;
            respell.as_deref().map_or(Ok(()), param)?;
            conds(when)
        }
        Op::AddAxisValue {
            axis,
            value,
            before,
        } => {
            ident(axis)?;
            ident(value)?;
            before.as_deref().map_or(Ok(()), ident)
        }
        Op::RemoveAxisValue { axis, value } => ident(axis).and_then(|_| ident(value)),
        Op::AddAxis {
            name: n, values, ..
        } => {
            ident(n)?;
            let dup = if values.len() <= 8 {
                values
                    .iter()
                    .enumerate()
                    .any(|(i, v)| values[..i].iter().any(|p| p == v))
            } else {
                let mut seen = std::collections::HashSet::with_capacity(values.len());
                !values.iter().all(|v| seen.insert(v.as_str()))
            };
            if values.is_empty() || dup {
                return Err(refuse(format!("`{n}`: an axis has values, each once")));
            }
            values.iter().try_for_each(|v| ident(v))
        }
        // A restored line keeps its `\r`.
        Op::Restore { lines, .. } => lines
            .iter()
            .try_for_each(|l| one_line("lines", l.strip_suffix('\r').unwrap_or(l))),
    }
}

/// Apply `ops` in order: a transaction's edits to one file. Its inverse is
/// theirs, last first.
pub fn apply_all(src: &str, ops: &[Op], vocab: &Vocab) -> Result<Edited, Vec<Diagnostic>> {
    if ops.iter().any(|op| matches!(op, Op::Restore { .. })) {
        return Err(refuse("a restore is an inverse: undo applies it"));
    }
    run(src, ops, vocab, &crate::params::NONE)
}

/// [`apply_all`], the result checked laid out with the app's params (LLP
/// 1121 D15), as the build checks it: a dial only a param reads is read.
pub fn apply_all_with(
    src: &str,
    ops: &[Op],
    vocab: &Vocab,
    params: &crate::params::Params,
) -> Result<Edited, Vec<Diagnostic>> {
    if ops.iter().any(|op| matches!(op, Op::Restore { .. })) {
        return Err(refuse("a restore is an inverse: undo applies it"));
    }
    run(src, ops, vocab, params)
}

fn run(
    src: &str,
    ops: &[Op],
    vocab: &Vocab,
    params: &crate::params::Params,
) -> Result<Edited, Vec<Diagnostic>> {
    // Values and dials alone, with one parse of the design (`batch`), and
    // one restore that puts back every line they changed; anything else a
    // parse each (the checker bound's sweep: a parse per operation was K x N).
    let batched = batch::stepped(src, ops, vocab).map(|text| {
        let undo = restore_str(src, &text);
        (text, vec![undo])
    });
    let (text, inverse) = match batched {
        Some(done) => done,
        None => {
            let mut text = src.to_string();
            let mut inverse = Vec::new();
            let modes = modes::final_axes(src, ops, vocab);
            let mut k = 0;
            while k < ops.len() {
                // A run of new tokens (an import's) with one parse, and one restore that
                // takes them all out. An import's values and new tokens, in its tokens'
                // order: the new tokens first, then the values, each kind in one parse
                // (`batch::mixed`), when no value is a new token's.
                let seg = ops[k..]
                    .iter()
                    .take_while(|op| {
                        matches!(
                            op,
                            Op::SetToken { .. }
                                | Op::SetDial { .. }
                                | Op::AddToken { before: None, .. }
                        )
                    })
                    .count();
                if let Some(next) = batch::mixed(&text, &ops[k..k + seg], vocab) {
                    inverse.push(restore_str(&text, &next));
                    (text, k) = (next, k + seg);
                    continue;
                }
                if let Some((next, taken)) = batch::added(&text, &ops[k..], vocab) {
                    inverse.push(restore_str(&text, &next));
                    (text, k) = (next, k + taken);
                    continue;
                }
                // And a run of values and dials (an import's `set-token`s
                // beside its new tokens).
                let run = ops[k..]
                    .iter()
                    .take_while(|op| {
                        matches!(op, Op::SetToken { .. } | Op::SetDial { .. }) && valid(op).is_ok()
                    })
                    .count();
                if run >= 2 {
                    // Those with a target in one parse, and the first without
                    // one stepped for its words.
                    let found = batch::present(&text, &ops[k..k + run], vocab);
                    let take = found.min(run);
                    if take >= 2 {
                        if let Some(next) = batch::stepped(&text, &ops[k..k + take], vocab) {
                            inverse.push(restore_str(&text, &next));
                            (text, k) = (next, k + take);
                            continue;
                        }
                    }
                }
                let (next, undo) = step(&text, &ops[k], vocab, params, modes.as_deref())?;
                text = next;
                inverse.push(undo);
                k += 1;
            }
            inverse.reverse();
            (text, inverse)
        }
    };
    match params.is_empty() {
        true => drop(crate::check(&text, vocab)?),
        false => drop(crate::check_design(
            crate::params::laid(&crate::parse(&text)?, params),
            vocab,
        )?),
    }
    Ok(Edited { text, inverse })
}

/// [`apply_all`] in two halves, for a caller that tries operations one group
/// at a time on what it has accepted (re-import's transaction): `ops` applied
/// to `src` with no check (a refused operation is `Err`, as [`apply_all`]
/// says it), then the check. A rename is checked in the transaction's final
/// modes, so keep renames and axis changes together when splitting edits.
pub(crate) fn stepped(src: &str, ops: &[Op], vocab: &Vocab) -> Result<String, Vec<Diagnostic>> {
    if ops.iter().any(|op| matches!(op, Op::Restore { .. })) {
        return Err(refuse("a restore is an inverse: undo applies it"));
    }
    let modes = modes::final_axes(src, ops, vocab);
    let mut text = src.to_string();
    for op in ops {
        text = step(&text, op, vocab, &crate::params::NONE, modes.as_deref())?.0;
    }
    Ok(text)
}

/// [`stepped`], many `SetToken` and `SetDial` operations with one parse
/// (`batch`): the same text and the same refusal, as stepping them one at a
/// time, which it falls back to for any other operation or any refusal.
pub(crate) fn stepped_all(src: &str, ops: &[Op], vocab: &Vocab) -> Result<String, Vec<Diagnostic>> {
    match batch::stepped(src, ops, vocab) {
        Some(text) => Ok(text),
        None => stepped(src, ops, vocab),
    }
}

/// A refusal with nowhere in the design to point (a name it lacks).
fn refuse(message: impl Into<String>) -> Vec<Diagnostic> {
    refuse_at(1, message)
}

/// A refusal at line `line`, which names what the operation clashes with.
fn refuse_at(line: u32, message: impl Into<String>) -> Vec<Diagnostic> {
    vec![Diagnostic::new("forma-edit", message, line, 1)]
}

/// Words relative colours, `color()` and `color-mix()` read (channels,
/// spaces, hue methods), which a rename never touches.
const KEYWORDS: &[&str] = &[
    "r",
    "g",
    "b",
    "h",
    "s",
    "l",
    "w",
    "c",
    "a",
    "x",
    "y",
    "z",
    "alpha",
    "from",
    "in",
    "srgb",
    "srgb-linear",
    "display-p3",
    "a98-rgb",
    "prophoto-rgb",
    "rec2020",
    "xyz",
    "xyz-d50",
    "xyz-d65",
    "lab",
    "lch",
    "oklab",
    "oklch",
    "hsl",
    "hwb",
    "shorter",
    "longer",
    "increasing",
    "decreasing",
    "transparent",
    "currentcolor",
];

mod batch;
mod declarations;
pub use declarations::{Declaration, EditNames};
mod modes;
mod params;

/// The design's lines, which an edit splices.
struct Doc {
    lines: Vec<String>,
    /// Whether the text ended with a newline.
    newline: bool,
    /// Where the last new token's lines ended (`batch::added` puts the next
    /// one there).
    added_at: Option<usize>,
}

impl Doc {
    fn new(src: &str) -> Doc {
        let newline = src.ends_with('\n');
        let body = src.strip_suffix('\n').unwrap_or(src);
        Doc {
            lines: body.split('\n').map(str::to_string).collect(),
            newline,
            added_at: None,
        }
    }

    fn text(&self) -> String {
        let cap: usize = self.lines.iter().map(|l| l.len() + 1).sum();
        let mut out = String::with_capacity(cap);
        for (i, l) in self.lines.iter().enumerate() {
            if i > 0 {
                out.push('\n');
            }
            out.push_str(l);
        }
        if self.newline {
            out.push('\n');
        }
        out
    }

    fn indent_of(&self, n: u32) -> usize {
        let raw = self.lines[n as usize - 1].trim_end_matches('\r');
        raw.bytes().take_while(|&b| b == b' ').count()
    }

    /// The line `n` (1-based) split into its indent, code and comment.
    /// The indents a new token's lines take: the first token's, and the
    /// first `when` line's (two deeper with none).
    pub(crate) fn indents(&self, design: &Design) -> (usize, usize) {
        let indent = design
            .tokens
            .first()
            .map_or(2, |t| self.indent_of(t.name.line));
        let when_indent = design
            .tokens
            .iter()
            .find_map(|t| t.whens.first())
            .map_or(indent + 2, |w| self.indent_of(w.line));
        (indent, when_indent)
    }

    fn parts(&self, n: u32) -> (usize, String, Option<String>) {
        let raw = self.lines[n as usize - 1].trim_end_matches('\r');
        let (body, comment) = lex::split_comment(raw);
        let indent = body.len() - body.trim_start_matches(' ').len();
        (
            indent,
            body.trim().to_string(),
            comment.map(|c| c.trim_end().to_string()),
        )
    }

    /// A new line, ending as the design's lines do (`\r\n` where they do).
    fn ended(&self, mut l: String) -> String {
        if self.lines.first().is_some_and(|f| f.ends_with('\r')) {
            l.push('\r');
        }
        l
    }

    /// Line `n` rewritten, keeping its `\r` if it had one.
    fn set(&mut self, n: u32, indent: usize, code: &str, comment: Option<&str>) {
        let cr = self.lines[n as usize - 1].ends_with('\r');
        let mut l = line(indent, code, comment);
        if cr {
            l.push('\r');
        }
        self.lines[n as usize - 1] = l;
    }

    fn apply(
        &mut self,
        design: &Design,
        roles: &[crate::Role],
        op: &Op,
        resolved_token: Option<usize>,
    ) -> Result<(), Vec<Diagnostic>> {
        match op {
            Op::Restore {
                line,
                remove,
                lines,
                newline,
            } => {
                let start = (*line as usize).saturating_sub(1);
                let end = start.checked_add(*remove as usize);
                if *line == 0 || end.is_none_or(|e| e > self.lines.len()) {
                    return Err(refuse("a restore names lines the design does not have"));
                }
                let end = end.unwrap_or(start);
                self.lines.splice(start..end, lines.iter().cloned());
                self.newline = *newline;
                Ok(())
            }
            Op::SetDial { name, value } => {
                let d = design
                    .dials
                    .iter()
                    .find(|d| d.name.value == *name)
                    .ok_or_else(|| refuse(format!("no dial `{name}`")))?;
                let (indent, code, comment) = self.parts(d.name.line);
                let line = Line {
                    indent,
                    text: code,
                    line: d.name.line,
                    col: 1,
                };
                let new = crate::fmt::dial_with(&line, value.trim());
                self.set(d.name.line, indent, &new, comment.as_deref());
                Ok(())
            }
            Op::SetToken {
                name,
                when,
                value,
                at,
                comment,
            } => {
                let i = match resolved_token {
                    Some(i) => i,
                    None => token_index_roles(design, roles, name)?,
                };
                let t = &design.tokens[i];
                if when.is_empty() {
                    let (indent, code, trailing) = self.parts(t.name.line);
                    let line = Line {
                        indent,
                        text: code,
                        line: t.name.line,
                        col: 1,
                    };
                    let new = crate::fmt::token_with(&line, value.trim());
                    self.set(t.name.line, indent, &new, trailing.as_deref());
                    return Ok(());
                }
                if let Some(w) = t.whens.iter().find(|w| same_conds(&w.conds, when)) {
                    // The line's own order of its conditions.
                    let code = when_code(&w.conds, value.trim());
                    let (indent, _, trailing) = self.parts(w.line);
                    self.set(w.line, indent, &code, trailing.as_deref());
                    return Ok(());
                }
                let code = when_code(when, value.trim());
                // A new `when` line: among the token's, at its siblings' indent.
                let indent = match t.whens.first() {
                    Some(w) => self.indent_of(w.line),
                    None => self.indent_of(t.name.line) + 2,
                };
                let index = at.unwrap_or(t.whens.len()).min(t.whens.len());
                let after = match index {
                    0 => t.name.line,
                    k => t.whens[k - 1].line,
                };
                let new = self.ended(line(indent, &code, comment.as_deref()));
                self.lines.insert(after as usize, new);
                Ok(())
            }
            Op::UnsetTokenWhen { name, when } => {
                let t = &design.tokens[token_index_roles(design, roles, name)?];
                let w = t
                    .whens
                    .iter()
                    .find(|w| same_conds(&w.conds, when))
                    .ok_or_else(|| {
                        refuse_at(t.name.line, format!("`{name}` has no such `when` line"))
                    })?;
                self.lines.remove(w.line as usize - 1);
                Ok(())
            }
            Op::AddToken {
                name,
                kind,
                value,
                meta,
                whens,
                comment,
                before,
            } => {
                if let Some(t) = design.tokens.iter().find(|t| t.name.value == *name) {
                    return Err(refuse_at(
                        t.name.line,
                        format!("a token `{name}` is declared already"),
                    ));
                }
                let indents = self.indents(design);
                let new = added_lines(indents, name, kind, value, meta, whens, comment);
                let at = match before {
                    Some(b) => {
                        let t = &design.tokens[token_index_roles(design, roles, b)?];
                        t.name.line as usize - 1
                    }
                    // After the block's last line, a comment closing it too;
                    // a design with no `theme` gains one, as fmt lays it out.
                    None => match self.block_end("theme").zip(design.tokens.last()) {
                        Some((_, t)) => {
                            // After the last token's last line, and the
                            // indented comments and blanks that close the block.
                            let mut end = t.whens.last().map_or(t.name.line, |w| w.line) as usize;
                            for (i, l) in self.lines.iter().enumerate().skip(end) {
                                if !l.trim().is_empty() && !l.starts_with(' ') {
                                    break;
                                }
                                if !l.trim().is_empty() {
                                    end = i + 1;
                                }
                            }
                            end
                        }
                        None if self.block_end("theme").is_some() => {
                            self.block_end("theme").unwrap_or(0)
                        }
                        None => {
                            while self.lines.last().is_some_and(|l| l.trim().is_empty()) {
                                self.lines.pop();
                            }
                            let (blank, head) =
                                (self.ended(String::new()), self.ended("theme".into()));
                            self.lines.push(blank);
                            self.lines.push(head);
                            self.newline = true;
                            self.lines.len()
                        }
                    },
                };
                let count = new.len();
                let cr = self.lines.first().is_some_and(|f| f.ends_with('\r'));
                self.lines.splice(
                    at..at,
                    new.into_iter().map(|mut l| {
                        if cr {
                            l.push('\r');
                        }
                        l
                    }),
                );
                self.added_at = Some(at + count);
                Ok(())
            }
            Op::RemoveToken { name } => {
                let i = token_index_roles(design, roles, name)?;
                let t = &design.tokens[i];
                let last = t.whens.last().map_or(t.name.line, |w| w.line);
                let at = t.name.line as usize - 1;
                self.lines.drain(at..last as usize);
                // fmt's blanks: none opening a block, never two together.
                let blank = |l: Option<&String>| l.is_some_and(|l| l.trim().is_empty());
                let opens = at == 0
                    || blank(self.lines.get(at - 1))
                    || !self.lines[at - 1].starts_with(' ');
                if blank(self.lines.get(at)) && opens && at < self.lines.len() {
                    self.lines.remove(at);
                }
                Ok(())
            }
            Op::RenameToken { from, to } => {
                let token = &design.tokens[token_index_roles(design, roles, from)?];
                if !lex::is_name(to) {
                    return Err(refuse(format!(
                        "`{to}`: a token's name is identifiers joined by `.`"
                    )));
                }
                if let Some(t) = design.tokens.iter().find(|t| t.name.value == *to) {
                    return Err(refuse_at(
                        t.name.line,
                        format!("a token `{to}` is declared already"),
                    ));
                }
                // Edit parsed values, so kinds, conditions and component names stay put.
                // `pair=` names tokens (LLP 1121 D3). Splice it before the value,
                // while its offset is unchanged.
                for t in design.tokens.iter().chain(&design.params) {
                    let line = &mut self.lines[t.value.line as usize - 1];
                    let start = t.value.col as usize - 1 + t.value.value.len();
                    let (meta, _) = lex::split_comment(&line[start..]);
                    if !meta.contains("pair=") {
                        continue;
                    }
                    let end = start + meta.len();
                    let renamed = rename_pairs(meta, from, to);
                    line.replace_range(start..end, &renamed);
                }
                let values = design
                    .tokens
                    .iter()
                    .chain(&design.params)
                    .flat_map(|t| std::iter::once(&t.value).chain(t.whens.iter().map(|w| &w.value)))
                    .chain(design.exports.iter().flatten())
                    .chain(
                        design
                            .components
                            .iter()
                            .flat_map(|c| c.params.iter().map(|p| &p.value)),
                    );
                for value in values {
                    if !value.value.contains(from.as_str()) {
                        continue;
                    }
                    let line = &mut self.lines[value.line as usize - 1];
                    let start = value.col as usize - 1;
                    let renamed =
                        lex::rewrite_names(&value.value, |name| (name == from).then(|| to.clone()));
                    if renamed != value.value {
                        line.replace_range(start..start + value.value.len(), &renamed);
                    }
                }
                let line = &mut self.lines[token.name.line as usize - 1];
                let start = token.name.col as usize - 1;
                line.replace_range(start..start + from.len(), to);
                Ok(())
            }
            Op::AddAxisValue {
                axis,
                value,
                before,
            } => {
                let a = design
                    .axes
                    .iter()
                    .find(|a| a.name.value == *axis)
                    .ok_or_else(|| refuse(format!("no axis `{axis}`")))?;
                if a.values.contains(value) {
                    return Err(refuse_at(
                        a.name.line,
                        format!("`{axis}` has a value `{value}` already"),
                    ));
                }
                let mut values = a.values.clone();
                let at = match before {
                    Some(b) => values.iter().position(|v| v == b).ok_or_else(|| {
                        refuse_at(a.name.line, format!("`{axis}` has no value `{b}`"))
                    })?,
                    None => values.len(),
                };
                values.insert(at, value.clone());
                self.set_axis(a, &values);
                Ok(())
            }
            Op::AddAxis {
                name,
                values,
                under_dark,
            } => self.add_axis(design, name, values, *under_dark),
            Op::SetParam {
                name,
                when,
                value,
                respell,
            } => self
                .set_param(design, name, when, value, respell.as_deref())
                .map(|_| ()),
            Op::UnsetParam {
                name,
                when,
                respell,
            } => self
                .unset_param(design, name, when, respell.as_deref())
                .map(|_| ()),
            Op::RemoveAxisValue { axis, value } => {
                let a = design
                    .axes
                    .iter()
                    .find(|a| a.name.value == *axis)
                    .ok_or_else(|| refuse(format!("no axis `{axis}`")))?;
                let at = a.values.iter().position(|v| v == value).ok_or_else(|| {
                    refuse_at(a.name.line, format!("`{axis}` has no value `{value}`"))
                })?;
                if a.values.len() == 1 {
                    return Err(modes::last_value(design, a, value));
                }
                let mut values = a.values.clone();
                values.remove(at);
                self.set_axis(a, &values);
                Ok(())
            }
        }
    }

    /// A new axis: after the last axis, or in a new `axes` block after the
    /// header.
    fn add_axis(
        &mut self,
        design: &Design,
        name: &str,
        values: &[String],
        under_dark: bool,
    ) -> Result<(), Vec<Diagnostic>> {
        if let Some(a) = design.axes.iter().find(|a| a.name.value == name) {
            return Err(refuse_at(
                a.name.line,
                format!("an axis `{name}` is declared already"),
            ));
        }
        let mut code = format!("{name} = {}", values.join(" | "));
        if under_dark {
            code.push_str("  under scheme=dark");
        }
        match (design.axes.last(), self.block_end("axes")) {
            (Some(last), Some(end)) => {
                let indent = self.indent_of(last.name.line);
                let l = self.ended(line(indent, &code, None));
                self.lines.insert(end, l);
            }
            (None, Some(end)) => {
                let l = self.ended(line(2, &code, None));
                self.lines.insert(end, l);
            }
            (_, None) => {
                let head = self
                    .lines
                    .iter()
                    .position(|l| lex::split_comment(l).0.trim_start().starts_with("forma "))
                    .ok_or_else(|| refuse("the design has no `forma` header"))?;
                // After the header's own comments, the lines that follow it
                // up to the first blank or block.
                let mut at = head + 1;
                while self.lines.get(at).is_some_and(|l| {
                    let t = l.trim_start();
                    t.starts_with("//") && !t.is_empty()
                }) {
                    at += 1;
                }
                let new = [String::new(), "axes".into(), line(2, &code, None)];
                for (k, l) in new.into_iter().enumerate() {
                    let l = self.ended(l);
                    self.lines.insert(at + k, l);
                }
            }
        }
        Ok(())
    }

    /// The index after block `name`'s last line that is not blank (its
    /// entries and the comments inside it), or `None` without the block.
    fn block_end(&self, name: &str) -> Option<usize> {
        let head = self
            .lines
            .iter()
            .position(|l| lex::split_comment(l).0.trim_end() == name)?;
        let mut end = head + 1;
        for (i, l) in self.lines.iter().enumerate().skip(head + 1) {
            // The next block, or a top-level comment opening what follows.
            if !l.trim().is_empty() && !l.starts_with(' ') {
                break;
            }
            if !l.trim().is_empty() {
                end = i + 1;
            }
        }
        Some(end)
    }

    fn set_axis(&mut self, a: &crate::syntax::Axis, values: &[String]) {
        let (indent, _, comment) = self.parts(a.name.line);
        let mut code = format!("{} = {}", a.name.value, values.join(" | "));
        if a.under_dark {
            code.push_str("  under scheme=dark");
        }
        self.set(a.name.line, indent, &code, comment.as_deref());
    }
}

/// A line: its indent, its code and its trailing comment, as fmt writes them.
fn line(indent: usize, code: &str, comment: Option<&str>) -> String {
    let extra = comment.map_or(0, |c| 2 + c.len());
    let mut out = String::with_capacity(indent + code.len() + extra);
    for _ in 0..indent {
        out.push(' ');
    }
    out.push_str(code);
    if let Some(c) = comment {
        out.push_str("  ");
        out.push_str(c);
    }
    out
}

/// A token by its name as declared, or a role override by any spelling of
/// its role, as the checker reads one: a system role's name in any case
/// (`Canvas`, `canvas`), an Exact role's `-exact-` spelling or bare name in
/// any case (the IR's `-exact-label` for a declared `label`).
pub(crate) fn token_index(
    design: &Design,
    roles: &[(String, bool)],
    name: &str,
) -> Result<usize, Vec<Diagnostic>> {
    find_token(design, name, |n| {
        role_name(roles.iter().map(|(r, sys)| (r.as_str(), *sys)), n)
    })
}

fn token_index_roles(
    design: &Design,
    roles: &[crate::Role],
    name: &str,
) -> Result<usize, Vec<Diagnostic>> {
    find_token(design, name, |n| vocab_role_key(roles, n))
}

fn find_token<'a>(
    design: &Design,
    name: &str,
    key: impl Fn(&str) -> Option<&'a str>,
) -> Result<usize, Vec<Diagnostic>> {
    design
        .tokens
        .iter()
        .position(|t| t.name.value == name)
        .or_else(|| {
            let k = key(name)?;
            design
                .tokens
                .iter()
                .position(|t| key(&t.name.value) == Some(k))
        })
        .ok_or_else(|| refuse(format!("no token `{name}`")))
}

fn vocab_role_key<'a>(roles: &'a [crate::Role], n: &str) -> Option<&'a str> {
    role_name(roles.iter().map(|r| (r.name.as_str(), r.system)), n)
}

pub(crate) fn role_key(roles: &[(String, bool)], n: &str) -> Option<String> {
    role_name(roles.iter().map(|(r, sys)| (r.as_str(), *sys)), n).map(str::to_owned)
}

/// A bare name prefers a system role. The `-exact-` prefix selects an Exact role.
fn role_name<'a>(roles: impl Iterator<Item = (&'a str, bool)>, name: &str) -> Option<&'a str> {
    let bare = crate::exact_role(name);
    let mut exact = None;
    for (row, system) in roles {
        if row.eq_ignore_ascii_case(bare.unwrap_or(name)) {
            if system && bare.is_none() {
                return Some(row);
            }
            if !system {
                exact.get_or_insert(row);
            }
        }
    }
    exact
}

/// A new token's lines (`add-token`'s), at the token and `when` indents.
pub(crate) fn added_lines(
    (indent, when_indent): (usize, usize),
    name: &str,
    kind: &Option<String>,
    value: &str,
    meta: &[String],
    whens: &[WhenLine],
    comment: &Option<String>,
) -> Vec<String> {
    let val = value.trim();
    let meta_len: usize = if meta.is_empty() {
        0
    } else {
        2 + meta.iter().map(|m| m.len() + 1).sum::<usize>()
    };
    let kind_len = kind.as_ref().map_or(0, |k| k.len() + 2);
    let mut code = String::with_capacity(name.len() + kind_len + 3 + val.len() + meta_len);
    code.push_str(name);
    if let Some(k) = kind {
        code.push_str(": ");
        code.push_str(k);
    }
    code.push_str(" = ");
    code.push_str(val);
    if !meta.is_empty() {
        code.push_str("  ");
        for (i, m) in meta.iter().enumerate() {
            if i > 0 {
                code.push(' ');
            }
            code.push_str(m);
        }
    }
    let mut new = Vec::with_capacity(1 + whens.len());
    new.push(line(indent, &code, comment.as_deref()));
    for (conds, v, c) in whens {
        new.push(line(when_indent, &when_code(conds, v.trim()), c.as_deref()));
    }
    new
}

/// `a=b c=d`.
fn conditions(conds: &[(String, String)]) -> String {
    condition_text(conds, "", 0)
}

fn when_code(conds: &[(String, String)], value: &str) -> String {
    let mut out = condition_text(conds, "when ", 2 + value.len());
    out.push_str(": ");
    out.push_str(value);
    out
}

fn condition_text(conds: &[(String, String)], prefix: &str, extra: usize) -> String {
    let len: usize = conds.iter().map(|(a, v)| a.len() + v.len() + 2).sum();
    let mut out = String::with_capacity(prefix.len() + len + extra);
    out.push_str(prefix);
    for (i, (a, v)) in conds.iter().enumerate() {
        if i > 0 {
            out.push(' ');
        }
        out.push_str(a);
        out.push('=');
        out.push_str(v);
    }
    out
}

/// A metadata word as a token line writes it, quoting a value that needs it
/// with the escapes [`lex::unquote`] reads.
pub(crate) fn meta_word(k: &str, v: &str) -> String {
    let bare = |c: char| c.is_ascii_alphanumeric() || "-_.%#".contains(c);
    if !v.is_empty() && v.chars().all(bare) {
        return format!("{k}={v}");
    }
    let quoted = v
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
        .replace('\t', "\\t");
    format!("{k}=\"{quoted}\"")
}

/// A token line's metadata with each `pair=` list's `from` as `to`, the
/// list written back as `meta_word` writes one (quoted when it must be).
fn rename_pairs(meta: &str, from: &str, to: &str) -> String {
    let mut out = String::new();
    let mut at = 0;
    for (start, word) in lex::words(meta) {
        let Some(value) = word.strip_prefix("pair=") else {
            continue;
        };
        let bare = value
            .strip_prefix('"')
            .and_then(|v| v.strip_suffix('"'))
            .map_or_else(
                || value.to_string(),
                |v| v.replace("\\\"", "\"").replace("\\\\", "\\"),
            );
        let names: Vec<&str> = bare
            .split(',')
            .map(|n| if n.trim() == from { to } else { n })
            .collect();
        if !bare.split(',').any(|n| n.trim() == from) {
            continue;
        }
        out.push_str(&meta[at..start]);
        // Names joined by commas, bare as written when every name is plain.
        let list = names.join(",");
        let plain = list
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_.,".contains(c));
        out.push_str(&if plain {
            format!("pair={list}")
        } else {
            meta_word("pair", &list)
        });
        at = start + word.len();
    }
    out.push_str(&meta[at..]);
    out
}
