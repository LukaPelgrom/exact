//! A design's history read as edits (LLP 1122 D9, T1): two versions of a
//! `.forma` file compared by what they declare, so a commit reads as
//! "`radius.md` 8px → 12px", and a past commit's inverse planned against the
//! file as it is now.
//!
//! Versions are compared parsed, not checked: a version the checker refuses
//! still reads as edits. Values are compared as written (trimmed), so an
//! edit that only reformats a line is no edit.

use crate::edit::{meta_word, Op};
use crate::syntax::{conds_key, same_conds, Axis, Design, Dial, Token};
use std::collections::{HashMap, HashSet};

/// What an edit is to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum What {
    /// A token's default (`when` empty) or one `when` line.
    Token,
    /// A value in the design's `params` block, or one of its `when` lines.
    Param,
    /// A dial's value.
    Dial,
    /// An axis's values, as `a | b`, and `under scheme=dark` after two
    /// spaces when it has it.
    Axis,
    /// Anything else declared: a token's or dial's kind, range or metadata,
    /// the design's name, its exports, icons or components. Read, never reverted.
    Other,
}

impl What {
    /// As the wire spells it.
    pub fn name(self) -> &'static str {
        match self {
            What::Token => "token",
            What::Param => "param",
            What::Dial => "dial",
            What::Axis => "axis",
            What::Other => "other",
        }
    }
}

/// One edit between two versions: a branch of a token or param, a dial, an axis, or
/// another declaration, with its text before and after (`None`: absent).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edit {
    /// What it is to.
    pub what: What,
    /// The token, param, dial or axis; for [`What::Other`], what changed
    /// (`surface.card meta`, `exports`).
    pub name: String,
    /// The `when` line's conditions; none is the default.
    pub when: Vec<(String, String)>,
    /// The text before.
    pub before: Option<String>,
    /// The text after.
    pub after: Option<String>,
}

/// The edits from `old` to `new`; a version that is `None` (the file did not
/// exist) declares nothing. In the newer version's order, then what it
/// removed. A version that declares a name twice, or a token's or param's `when` twice,
/// has no one reading by name: refused, naming it.
pub fn edits(old: Option<&Design>, new: Option<&Design>) -> Result<Vec<Edit>, String> {
    let empty = Design::default();
    let (a, b) = (old.unwrap_or(&empty), new.unwrap_or(&empty));
    for (d, which) in [(a, "the version before"), (b, "the version after")] {
        if let Some(why) = ambiguous(d) {
            return Err(format!("{which} {why}"));
        }
    }
    let mut out = Vec::new();
    let other =
        |out: &mut Vec<Edit>, name: String, before: Option<String>, after: Option<String>| {
            if before != after {
                out.push(Edit {
                    what: What::Other,
                    name,
                    when: Vec::new(),
                    before,
                    after,
                });
            }
        };
    if a.name != b.name {
        let named = |d: &Design| (!d.name.is_empty()).then(|| d.name.clone());
        other(&mut out, "name".into(), named(a), named(b));
    }
    for (axis, x, y) in union(&a.axes, &b.axes, |x| &x.name.value) {
        if let (Some(x), Some(y)) = (x, y) {
            if x.under_dark == y.under_dark && x.values == y.values {
                continue;
            }
        }
        let (before, after) = (x.map(axis_text), y.map(axis_text));
        if before != after {
            out.push(Edit {
                what: What::Axis,
                name: axis.to_string(),
                when: Vec::new(),
                before,
                after,
            });
        }
    }
    for (dial, x, y) in union(&a.dials, &b.dials, |d| &d.name.value) {
        let (bx, by) = (
            x.map(|d| d.value.value.trim()),
            y.map(|d| d.value.value.trim()),
        );
        if bx != by {
            out.push(Edit {
                what: What::Dial,
                name: dial.to_string(),
                when: Vec::new(),
                before: bx.map(str::to_owned),
                after: by.map(str::to_owned),
            });
        }
        if let (Some(x), Some(y)) = (x, y) {
            if x.kind != y.kind || x.range != y.range || x.meta != y.meta {
                other(
                    &mut out,
                    format!("{dial} declaration"),
                    Some(dial_shape(x)),
                    Some(dial_shape(y)),
                );
            }
        }
    }
    for (what, before, after) in [
        (What::Token, &a.tokens, &b.tokens),
        (What::Param, &a.params, &b.params),
    ] {
        for (name, x, y) in union(before, after, |t| &t.name.value) {
            for when in branches(x, y) {
                let (bx, by) = (branch_str(x, when), branch_str(y, when));
                if bx != by {
                    out.push(Edit {
                        what,
                        name: name.to_string(),
                        when: when.to_vec(),
                        before: bx.map(str::to_owned),
                        after: by.map(str::to_owned),
                    });
                }
            }
            if let (Some(x), Some(y)) = (x, y) {
                if x.kind != y.kind || x.meta != y.meta {
                    other(
                        &mut out,
                        format!("{name} declaration"),
                        Some(token_shape(x)),
                        Some(token_shape(y)),
                    );
                }
            }
        }
    }
    let same_exports = match (&a.exports, &b.exports) {
        (None, None) => true,
        (Some(ea), Some(eb)) => {
            ea.len() == eb.len() && ea.iter().zip(eb).all(|(p, q)| p.value == q.value)
        }
        _ => false,
    };
    if !same_exports {
        let exports = |d: &Design| {
            d.exports.as_ref().map(|e| {
                let mut out = String::new();
                for (i, n) in e.iter().enumerate() {
                    if i > 0 {
                        out.push(' ');
                    }
                    out.push_str(&n.value);
                }
                out
            })
        };
        other(&mut out, "exports".into(), exports(a), exports(b));
    }
    // An icon is no operation's to write (D10): a change to one is reported.
    for (icon, x, y) in union(&a.icons, &b.icons, |t| &t.name.value) {
        let (bx, by) = (
            x.map(|t| t.value.value.trim()),
            y.map(|t| t.value.value.trim()),
        );
        if bx != by {
            other(
                &mut out,
                format!("icon {icon}"),
                bx.map(str::to_owned),
                by.map(str::to_owned),
            );
        }
    }
    for (name, x, y) in union(&a.components, &b.components, |c| &c.name.value) {
        if let (Some(x), Some(y)) = (x, y) {
            if same_component(x, y) {
                continue;
            }
        }
        other(
            &mut out,
            format!("component {name}"),
            x.map(component_text),
            y.map(component_text),
        );
    }
    Ok(out)
}

fn same_component(a: &crate::component::Component, b: &crate::component::Component) -> bool {
    a.name.value == b.name.value
        && a.params.len() == b.params.len()
        && a.params.iter().zip(&b.params).all(|(x, y)| {
            x.name.value == y.name.value
                && x.kind == y.kind
                && x.value.value.trim() == y.value.value.trim()
                && x.range == y.range
                && x.meta == y.meta
        })
}

/// What a design declares twice, in words, if anything: the checker refuses
/// it, but a past version is read unchecked.
fn ambiguous(d: &Design) -> Option<String> {
    fn twice<'a>(
        seen: &mut HashSet<&'a str>,
        mut names: impl ExactSizeIterator<Item = &'a str>,
        what: &str,
    ) -> Option<String> {
        if names.len() < 2 {
            return None;
        }
        seen.clear();
        seen.reserve(names.len());
        names
            .find(|n| !seen.insert(*n))
            .map(|n| format!("declares the {what} `{n}` twice"))
    }
    let mut seen = HashSet::new();
    let axes = d.axes.iter().map(|x| x.name.value.as_str());
    let dials = d.dials.iter().map(|x| x.name.value.as_str());
    fn names(t: &Token) -> &str {
        t.name.value.as_str()
    }
    if let Some(error) = twice(&mut seen, axes, "axis")
        .or_else(|| twice(&mut seen, dials, "dial"))
        .or_else(|| twice(&mut seen, d.tokens.iter().map(names), "token"))
        .or_else(|| twice(&mut seen, d.params.iter().map(names), "param"))
        .or_else(|| twice(&mut seen, d.icons.iter().map(names), "icon"))
    {
        return Some(error);
    }
    // A `when` naming an axis twice reads as no set of conditions.
    for t in d.tokens.iter().chain(&d.params) {
        for w in &t.whens {
            let dup = if w.conds.len() <= 1 {
                false
            } else if w.conds.len() <= 4 {
                w.conds
                    .iter()
                    .enumerate()
                    .any(|(i, (a, _))| w.conds[..i].iter().any(|(p, _)| p == a))
            } else {
                seen.clear();
                !w.conds.iter().all(|(a, _)| seen.insert(a.as_str()))
            };
            if dup {
                return Some(format!(
                    "names an axis twice in one `when` of `{}`",
                    t.name.value
                ));
            }
        }
    }
    for (entries, what) in [(&d.tokens, "token"), (&d.params, "param")] {
        for t in entries {
            if t.whens.len() <= 1 {
                continue;
            }
            let dup = if t.whens.len() <= 4 {
                t.whens.iter().enumerate().any(|(i, w)| {
                    t.whens[..i]
                        .iter()
                        .any(|prev| same_conds(&prev.conds, &w.conds))
                })
            } else {
                let mut seen_w = HashSet::with_capacity(t.whens.len());
                t.whens.iter().any(|w| !seen_w.insert(conds_key(&w.conds)))
            };
            if dup {
                return Some(format!(
                    "gives the {what} `{}` one `when` twice",
                    t.name.value
                ));
            }
        }
    }
    None
}

/// Why one edit of a past commit cannot be reverted on the file as it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Conflict {
    /// The commit's edit.
    pub edit: Edit,
    /// What the file has there now (`None`: absent).
    pub now: Option<String>,
    /// Why, in words.
    pub why: String,
}

/// A past commit's inverse, planned on the file as it is.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Revert {
    /// The operations that put each edit's `before` back, in an order each
    /// applies in: axis values and tokens added first, removed last.
    pub ops: Vec<Op>,
    /// The commit's edits the file already has as they were before it.
    pub already: Vec<Edit>,
    /// The edits it cannot revert. Any at all and the revert is refused.
    pub conflicts: Vec<Conflict>,
}

/// The inverse of the commit that took a file from `old` to `new`, on `now`,
/// the file as it is. Each edit is put back where `now` still has the
/// commit's `after`; one `now` has as `before` already is left; anything
/// else conflicts, as does an edit no operation can invert (a dial added or
/// removed, an axis added, a kind, metadata, param spelling or component
/// declaration changed).
pub fn revert(old: &Design, new: &Design, now: &Design) -> Revert {
    let mut out = Revert::default();
    let (mut first, mut middle, mut last) = (Vec::new(), Vec::new(), Vec::new());
    let read = edits(Some(old), Some(new)).and_then(|all| match ambiguous(now) {
        Some(why) => Err(format!("the file now {why}")),
        None => Ok(all),
    });
    let all = match read {
        Ok(all) => all,
        Err(why) => {
            out.conflicts.push(Conflict {
                edit: Edit {
                    what: What::Other,
                    name: "declarations".into(),
                    when: Vec::new(),
                    before: None,
                    after: None,
                },
                now: None,
                why,
            });
            return out;
        }
    };
    if all.is_empty() {
        return out;
    }
    let has_axes = all.iter().any(|e| e.what == What::Axis);
    let has_dials = all.iter().any(|e| e.what == What::Dial);
    let has_tokens = all.iter().any(|e| e.what == What::Token);
    let has_removed_token = all
        .iter()
        .any(|e| e.what == What::Token && e.before.is_some() && e.after.is_none());
    let has_params = all.iter().any(|e| e.what == What::Param);
    // Each version's entries by name, made once (linear: the checker
    // bound's sweep).
    fn index<T>(needed: bool, entries: &[T], name: impl Fn(&T) -> &String) -> ByName<'_, T> {
        ByName::new(if needed { entries } else { &[] }, name)
    }
    let new_axes = index(has_axes, &new.axes, |x| &x.name.value);
    let new_tokens = index(has_tokens, &new.tokens, |x| &x.name.value);
    let new_params = index(has_params, &new.params, |x| &x.name.value);
    let now_axes = index(has_axes, &now.axes, |x| &x.name.value);
    let now_dials = index(has_dials, &now.dials, |x| &x.name.value);
    let now_tokens = index(has_tokens, &now.tokens, |x| &x.name.value);
    let now_params = index(has_params, &now.params, |x| &x.name.value);
    let old_axes = index(has_axes, &old.axes, |x| &x.name.value);
    let old_dials = index(has_dials, &old.dials, |x| &x.name.value);
    let old_tokens = index(has_tokens, &old.tokens, |x| &x.name.value);
    let old_params = index(has_params, &old.params, |x| &x.name.value);
    // The server resolves short and full names to the same line (LLP 1121
    // stage 7 B). An inverse must not set it by one name then unset the other.
    let respelled: HashSet<&str> = if has_params {
        let param_names: HashSet<&str> = old
            .params
            .iter()
            .chain(&new.params)
            .chain(&now.params)
            .map(|p| p.name.value.as_str())
            .collect();
        param_names
            .iter()
            .filter_map(|name| name.rsplit_once('#').map(|(_, short)| (*name, short)))
            .filter(|(_, short)| param_names.contains(short))
            .flat_map(|(full, short)| [full, short])
            .collect()
    } else {
        HashSet::new()
    };
    let old_at: HashMap<&str, usize> = if has_removed_token {
        old.tokens
            .iter()
            .enumerate()
            .rev()
            .map(|(i, t)| (t.name.value.as_str(), i))
            .collect()
    } else {
        HashMap::new()
    };
    let old_next = if has_removed_token {
        next_present(&old.tokens, &now_tokens)
    } else {
        Vec::new()
    };
    let comment = |line| old.comments.get(&line).cloned();
    for edit in all {
        let conflict = |out: &mut Revert, now: Option<String>, why: &str| {
            out.conflicts.push(Conflict {
                edit: edit.clone(),
                now,
                why: why.to_string(),
            })
        };
        match edit.what {
            What::Other => conflict(
                &mut out,
                None,
                "no operation changes a kind, a range, metadata, the design's name, exports, icons or component declarations",
            ),
            What::Dial => {
                let current = now_dials
                    .get(&edit.name)
                    .map(|d| d.value.value.trim().to_string());
                match (&edit.before, &edit.after) {
                    (Some(before), Some(_)) if current == edit.after => middle.push(Op::SetDial {
                        name: edit.name.clone(),
                        value: before.clone(),
                    }),
                    (Some(_), Some(_)) if current == edit.before => out.already.push(edit.clone()),
                    (Some(_), Some(_)) => conflict(&mut out, current, "changed since"),
                    (None, Some(_)) if current.is_none() => out.already.push(edit.clone()),
                    // Removed by the commit and there again: as it was, or
                    // with another declaration, which no operation changes.
                    (Some(_), None)
                        if current == edit.before
                            && now_dials.get(&edit.name).map(dial_shape)
                                == old_dials.get(&edit.name).map(dial_shape) =>
                    {
                        out.already.push(edit.clone())
                    }
                    (Some(_), None) if current.is_some() => conflict(
                        &mut out,
                        current,
                        "a dial by that name is there again, with another declaration",
                    ),
                    _ => conflict(&mut out, current, "no operation adds or removes a dial"),
                }
            }
            What::Axis => {
                let current = now_axes.get(&edit.name);
                let (x, y) = (old_axes.get(&edit.name), new_axes.get(&edit.name));
                if current.map(axis_text) == edit.before {
                    out.already.push(edit.clone());
                    continue;
                }
                match (x, y, current) {
                    (Some(x), None, None) => first.push(Op::AddAxis {
                        name: edit.name.clone(),
                        values: x.values.clone(),
                        under_dark: x.under_dark,
                    }),
                    (None, Some(_), _) => conflict(
                        &mut out,
                        current.map(axis_text),
                        "no operation removes an axis",
                    ),
                    (Some(x), Some(y), Some(c)) if !same_order(&x.values, &y.values) => conflict(
                        &mut out,
                        Some(axis_text(c)),
                        "no operation reorders an axis's values (the first is its default)",
                    ),
                    (Some(x), Some(y), Some(c))
                        if x.under_dark == y.under_dark && c.under_dark == y.under_dark =>
                    {
                        // The values the commit left, in the order it left
                        // them, or the file reordered them since (a later
                        // default the revert would undo): refused.
                        if !same_order(&y.values, &c.values) {
                            conflict(
                                &mut out,
                                Some(axis_text(c)),
                                "its values have moved since; reverting would leave them in another order",
                            );
                            continue;
                        }
                        // Values the commit added go, where they still are;
                        // values it removed come back, before the next of
                        // the old ones the axis has now.
                        let gone: Vec<&String> = y
                            .values
                            .iter()
                            .filter(|v| !x.values.contains(v) && c.values.contains(v))
                            .collect();
                        let mut list: Vec<&String> =
                            c.values.iter().filter(|v| !gone.contains(v)).collect();
                        let mut back = Vec::new();
                        for (i, v) in x.values.iter().enumerate() {
                            if !y.values.contains(v) && !c.values.contains(v) {
                                let before =
                                    x.values[i + 1..].iter().find(|n| c.values.contains(n));
                                let at = before
                                    .and_then(|b| list.iter().position(|l| *l == b))
                                    .unwrap_or(list.len());
                                list.insert(at, v);
                                back.push(Op::AddAxisValue {
                                    axis: edit.name.clone(),
                                    value: v.clone(),
                                    before: before.cloned(),
                                });
                            }
                        }
                        // The old values in their old order (the first the
                        // default), or the file moved them since: refused.
                        let kept: Vec<&String> =
                            list.into_iter().filter(|v| x.values.contains(v)).collect();
                        if kept != x.values.iter().collect::<Vec<_>>() {
                            conflict(
                                &mut out,
                                Some(axis_text(c)),
                                "its values have moved since; reverting would leave them in another order",
                            );
                            continue;
                        }
                        first.extend(back);
                        last.extend(gone.into_iter().map(|v| Op::RemoveAxisValue {
                            axis: edit.name.clone(),
                            value: v.clone(),
                        }));
                    }
                    (Some(_), Some(_), Some(_)) => conflict(
                        &mut out,
                        current.map(axis_text),
                        "no operation changes an axis's `under`",
                    ),
                    _ => conflict(&mut out, current.map(axis_text), "changed since"),
                }
            }
            What::Token | What::Param => {
                let param = edit.what == What::Param;
                let (old, new, now) = if param {
                    (&old_params, &new_params, &now_params)
                } else {
                    (&old_tokens, &new_tokens, &now_tokens)
                };
                let (x, y) = (old.get(&edit.name), new.get(&edit.name));
                let current = now.get(&edit.name);
                let what = edit.what.name();
                if param && respelled.contains(edit.name.as_str()) {
                    conflict(
                        &mut out,
                        branch(current, &edit.when),
                        "the param's spelling differs between short and full names; no operation restores it",
                    );
                    continue;
                }
                match (x, y) {
                    // Tokens come back whole. Params need a result per branch
                    // so a partial selection also keeps its conflicts.
                    (Some(x), None) => {
                        if !param && !edit.when.is_empty() {
                            continue;
                        }
                        match current {
                            None if param && !x.meta.is_empty() => conflict(
                                &mut out,
                                None,
                                "no operation restores a param's metadata",
                            ),
                            None if param => middle.push(Op::SetParam {
                                name: edit.name.clone(),
                                value: edit.before.clone().unwrap(),
                                when: edit.when.clone(),
                                respell: None,
                            }),
                            None => first.push(Op::AddToken {
                                name: x.name.value.clone(),
                                kind: x.kind.clone(),
                                value: x.value.value.trim().to_string(),
                                meta: x.meta.iter().map(|(k, v)| meta_word(k, v)).collect(),
                                whens: x
                                    .whens
                                    .iter()
                                    .map(|w| {
                                        (w.conds.clone(), w.value.value.trim().to_string(), comment(w.line))
                                    })
                                    .collect(),
                                comment: comment(x.name.line),
                                before: old_at
                                    .get(edit.name.as_str())
                                    .and_then(|&i| old_next[i])
                                    .map(str::to_string),
                            }),
                            Some(c) if same_token(c, x) => out.already.push(edit.clone()),
                            Some(c) => conflict(
                                &mut out,
                                branch(Some(c), &edit.when),
                                &format!("a {what} by that name is there again, with other values"),
                            ),
                        }
                    }
                    // The commit added it: it goes, if it is as the commit
                    // left it.
                    (None, Some(y)) => {
                        if !edit.when.is_empty() {
                            continue;
                        }
                        match current {
                            None => out.already.push(edit.clone()),
                            Some(c) if param && same_token(c, y) => middle.push(Op::UnsetParam {
                                name: edit.name.clone(),
                                when: Vec::new(),
                                respell: None,
                            }),
                            Some(c) if same_token(c, y) => last.push(Op::RemoveToken {
                                name: edit.name.clone(),
                            }),
                            Some(c) => {
                                conflict(&mut out, branch(Some(c), &edit.when), "changed since")
                            }
                        }
                    }
                    _ => {
                        let Some(c) = current else {
                            conflict(&mut out, None, &format!("the {what} has been removed since"));
                            continue;
                        };
                        let now_value = branch(Some(c), &edit.when);
                        if now_value == edit.before {
                            out.already.push(edit.clone());
                        } else if now_value != edit.after {
                            conflict(&mut out, now_value, "changed since");
                        } else {
                            middle.push(match &edit.before {
                                Some(v) if param => Op::SetParam {
                                    name: edit.name.clone(),
                                    when: edit.when.clone(),
                                    value: v.clone(),
                                    respell: None,
                                },
                                None if param => Op::UnsetParam {
                                    name: edit.name.clone(),
                                    when: edit.when.clone(),
                                    respell: None,
                                },
                                Some(v) => Op::SetToken {
                                    name: edit.name.clone(),
                                    when: edit.when.clone(),
                                    value: v.clone(),
                                    at: None,
                                    // Only a removed branch needs its old comment.
                                    // An existing line may have been annotated since.
                                    comment: if edit.after.is_none() {
                                        x.and_then(|t| t.whens.iter().find(|w| same_conds(&w.conds, &edit.when)))
                                            .and_then(|w| comment(w.line))
                                    } else {
                                        None
                                    },
                                },
                                None => Op::UnsetTokenWhen {
                                    name: edit.name.clone(),
                                    when: edit.when.clone(),
                                },
                            });
                        }
                    }
                }
            }
        }
    }
    out.ops = first.into_iter().chain(middle).chain(last).collect();
    out
}

/// Names in `a`'s order, then those only `b` has, each with its entry in
/// either (the first of the name), by maps (linear: the checker bound's
/// sweep).
type Paired<'a, T> = Vec<(&'a str, Option<&'a T>, Option<&'a T>)>;

fn union<'a, T>(a: &'a [T], b: &'a [T], name: impl Fn(&T) -> &String) -> Paired<'a, T> {
    if a.is_empty() && b.is_empty() {
        return Vec::new();
    }
    let (x, y) = (ByName::new(a, &name), ByName::new(b, &name));
    let cap = a.len().max(b.len());
    let mut seen = HashSet::with_capacity(cap);
    let mut out = Vec::with_capacity(cap);
    for e in a.iter().chain(b) {
        let n = name(e).as_str();
        if seen.insert(n) {
            out.push((n, x.get(n), y.get(n)));
        }
    }
    out
}

/// A list's entries by name, the first of each.
struct ByName<'a, T>(HashMap<&'a str, &'a T>);

impl<'a, T> ByName<'a, T> {
    fn new(all: &'a [T], name: impl Fn(&T) -> &String) -> Self {
        let mut map = HashMap::with_capacity(all.len());
        for e in all.iter().rev() {
            map.insert(name(e).as_str(), e);
        }
        ByName(map)
    }

    fn get(&self, n: &str) -> Option<&'a T> {
        self.0.get(n).copied()
    }
}

/// The default (no conditions) and every `when` either version has, in
/// order; conditions the same in any order are one branch.
fn branches<'a>(
    a: Option<&'a Token>,
    b: Option<&'a Token>,
) -> impl Iterator<Item = &'a [(String, String)]> {
    let mut seen = HashSet::new();
    let whens = a
        .into_iter()
        .chain(b)
        .flat_map(|t| &t.whens)
        .filter(move |w| !w.conds.is_empty() && seen.insert(conds_key(&w.conds)))
        .map(|w| w.conds.as_slice());
    std::iter::once(&[][..]).chain(whens)
}

fn branch_str<'a>(t: Option<&'a Token>, when: &[(String, String)]) -> Option<&'a str> {
    let t = t?;
    if when.is_empty() {
        return Some(t.value.value.trim());
    }
    t.whens
        .iter()
        .find(|w| same_conds(&w.conds, when))
        .map(|w| w.value.value.trim())
}

/// A branch's value, as written: the default when `when` is empty.
fn branch(t: Option<&Token>, when: &[(String, String)]) -> Option<String> {
    branch_str(t, when).map(str::to_owned)
}

/// The same declaration: kind, metadata and the value on every branch.
fn same_token(a: &Token, b: &Token) -> bool {
    if (a.kind != b.kind || a.meta != b.meta) && token_shape(a) != token_shape(b) {
        return false;
    }
    if a.value.value.trim() != b.value.value.trim() || a.whens.len() != b.whens.len() {
        return false;
    }
    a.whens.iter().all(|wa| {
        b.whens
            .iter()
            .find(|wb| same_conds(&wa.conds, &wb.conds))
            .is_some_and(|wb| wa.value.value.trim() == wb.value.value.trim())
    })
}

/// Whether the values two lists share come in the same order.
fn same_order(a: &[String], b: &[String]) -> bool {
    a.iter()
        .filter(|v| b.contains(v))
        .eq(b.iter().filter(|v| a.contains(v)))
}

/// For each of `old`'s tokens, the first after it that `now` has: where a
/// removed token goes back. One pass from the end.
fn next_present<'a>(old: &'a [Token], now: &ByName<'_, Token>) -> Vec<Option<&'a str>> {
    let mut out = vec![None; old.len()];
    let mut next = None;
    for (i, t) in old.iter().enumerate().rev() {
        out[i] = next;
        if now.get(&t.name.value).is_some() {
            next = Some(t.name.value.as_str());
        }
    }
    out
}

fn axis_text(a: &Axis) -> String {
    let values = a.values.join(" | ");
    match a.under_dark {
        true => format!("{values}  under scheme=dark"),
        false => values,
    }
}

fn component_text(c: &crate::component::Component) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(32 + c.params.len() * 48);
    let _ = write!(out, "component {}\n  params", c.name.value);
    for p in &c.params {
        let _ = write!(
            out,
            "\n    {}: {} = {}",
            p.name.value,
            p.kind,
            p.value.value.trim()
        );
        if let Some((lo, hi)) = &p.range {
            let _ = write!(out, "  in {lo}..{hi}");
        }
        for (k, v) in &p.meta {
            out.push_str("  ");
            out.push_str(&meta_word(k, v));
        }
    }
    out
}

/// What a dial declares besides its value.
fn dial_shape(d: &Dial) -> String {
    use std::fmt::Write as _;
    let mut s = String::with_capacity(32);
    s.push_str(d.kind.name());
    if let Some((lo, hi)) = &d.range {
        let _ = write!(s, "  in {lo}..{hi}");
    }
    for (k, v) in &d.meta {
        s.push_str("  ");
        s.push_str(&meta_word(k, v));
    }
    s
}

/// What a token declares besides its values.
fn token_shape(t: &Token) -> String {
    let mut s = String::with_capacity(32);
    if let Some(k) = &t.kind {
        s.push_str(k);
    }
    for (k, v) in &t.meta {
        s.push_str("  ");
        s.push_str(&meta_word(k, v));
    }
    let trimmed = s.trim();
    if trimmed.len() == s.len() {
        s
    } else {
        trimmed.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{apply_all, parse, Vocab};

    const V1: &str = "forma t\n\naxes\n  dark-style = black | dim  under scheme=dark\n\ntheme\n  surface = #080808\n  ink = light-dark(#000000, #ffffff)\n    when dark-style=dim: light-dark(#000000, #eeeeee)\n  edge = #101010\n";

    fn d(src: &str) -> Design {
        parse(src).unwrap()
    }

    #[test]
    fn history_reads_param_values_and_reverts_them() {
        let v1 = format!("{V1}\nparams\n  PostButton.radius = 8px\n    when dark-style=dim: 4px\n");
        let v2 = v1.replace("8px", "20px").replace("4px", "12px");
        let all = edits(Some(&d(&v1)), Some(&d(&v2))).unwrap();
        assert_eq!(all.len(), 2, "{all:?}");
        assert_eq!(all[0].what.name(), "param");
        assert_eq!(all[0].name, "PostButton.radius");
        assert_eq!(all[0].before.as_deref(), Some("8px"));
        assert_eq!(all[0].after.as_deref(), Some("20px"));
        assert_eq!(all[1].when, vec![("dark-style".into(), "dim".into())]);
        assert_eq!(all[1].before.as_deref(), Some("4px"));
        assert_eq!(all[1].after.as_deref(), Some("12px"));
        let r = revert(&d(&v1), &d(&v2), &d(&v2));
        assert!(r.conflicts.is_empty(), "{:?}", r.conflicts);
        let back = apply_all(&v2, &r.ops, &Vocab::default()).unwrap().text;
        assert_eq!(back, v1);
    }

    #[test]
    fn param_reverts_restore_and_remove_whole_entries_and_when_lines() {
        let name = "post.contract#PostButton.radius";
        let base = V1.replace("  under scheme=dark", "");
        let v1 = format!("{base}\nparams\n  {name} = 8px\n");
        let v2 = format!("{v1}    when dark-style=dim: 4px\n");
        let params = crate::params::Params {
            list: vec![crate::params::Param {
                full: name.into(),
                token: "param.fabc.PostButton.radius".into(),
                kind: "length".into(),
                default: "0px".into(),
                from_design: false,
            }],
            components: vec!["post.contract#PostButton".into()],
            ..Default::default()
        };
        for (old, new) in [(base.as_str(), v2.as_str()), (v1.as_str(), v2.as_str())] {
            for (old, new) in [(old, new), (new, old)] {
                let r = revert(&d(old), &d(new), &d(new));
                assert!(r.conflicts.is_empty(), "{:?}", r.conflicts);
                assert!(!r.ops.is_empty());
                let back = crate::apply_all_with(new, &r.ops, &Vocab::default(), &params)
                    .unwrap()
                    .text;
                assert_eq!(back, old);
                let already = revert(&d(old), &d(new), &d(old));
                assert!(already.ops.is_empty() && already.conflicts.is_empty());
                assert!(!already.already.is_empty());
            }
        }
        // Restoring a param may also restore its token and an axis value;
        // removing it must happen before those dependencies go.
        let with = v2
            .replace("  edge = #101010", "  radius = 8px\n  edge = #101010")
            .replace("black | dim", "black | dim | navy")
            .replace("radius = 8px\n    when", "radius = radius\n    when")
            .replace("when dark-style=dim: 4px", "when dark-style=navy: 4px");
        for (old, new) in [
            (base.as_str(), with.as_str()),
            (with.as_str(), base.as_str()),
        ] {
            let r = revert(&d(old), &d(new), &d(new));
            assert!(r.conflicts.is_empty(), "{:?}", r.conflicts);
            let back = crate::apply_all_with(new, &r.ops, &Vocab::default(), &params)
                .unwrap()
                .text;
            assert_eq!(back, old);
        }
    }

    #[test]
    fn param_reverts_keep_later_edits_and_refuse_conflicts() {
        let v1 = format!("{V1}\nparams\n  PostButton.radius = 8px\n    when dark-style=dim: 4px\n");
        let v2 = v1.replace("8px", "20px");
        let later = v2.replace("4px", "6px");
        let r = revert(&d(&v1), &d(&v2), &d(&later));
        assert!(r.conflicts.is_empty());
        let back = apply_all(&later, &r.ops, &Vocab::default()).unwrap().text;
        assert_eq!(back, v1.replace("4px", "6px"));
        for (old, new, now, conflicts) in [
            (v1.as_str(), v2.as_str(), v2.replace("20px", "30px"), 1),
            (v1.as_str(), v2.as_str(), V1.to_string(), 1),
            (V1, v2.as_str(), later.clone(), 1),
            (v1.as_str(), V1, later, 2),
        ] {
            let r = revert(&d(old), &d(new), &d(&now));
            assert!(r.ops.is_empty());
            assert_eq!(r.conflicts.len(), conflicts, "{r:?}");
            for c in &r.conflicts {
                assert_eq!(c.edit.what, What::Param);
                assert_eq!(c.edit.name, "PostButton.radius");
            }
            assert!(r.conflicts[0].edit.when.is_empty());
            if conflicts == 2 {
                assert_eq!(
                    r.conflicts[1].edit.when,
                    [("dark-style".into(), "dim".into())]
                );
                assert_eq!(r.conflicts[1].now.as_deref(), Some("6px"));
            }
        }
        let duplicate = v1.replace("params\n", "params\n  PostButton.radius = 12px\n");
        let when_twice = format!("{v1}    when dark-style=dim: 6px\n");
        let axis_twice = v1.replace("dark-style=dim:", "dark-style=dim dark-style=black:");
        for bad in [duplicate, when_twice, axis_twice] {
            assert!(edits(Some(&d(&bad)), Some(&d(&v1))).is_err());
            assert!(edits(Some(&d(&v1)), Some(&d(&bad))).is_err());
            let r = revert(&d(&v1), &d(&v2), &d(&bad));
            assert!(r.ops.is_empty());
            assert!(r.conflicts[0].why.contains("twice"));
        }
    }

    #[test]
    fn param_reverts_refuse_short_and_full_spellings_across_versions() {
        let short = format!("{V1}\nparams\n  PostButton.radius = 8px\n");
        let full = short.replace("PostButton.radius", "post.contract#PostButton.radius");
        for (a, b) in [(&short, &full), (&full, &short)] {
            let changed = b.replace("8px", "20px");
            let r = revert(&d(a), &d(&changed), &d(&changed));
            assert!(r.ops.is_empty());
            assert_eq!(r.conflicts.len(), 2);
            assert!(r.conflicts.iter().all(|c| c.why.contains("spelling")));
            // The spelling may also change after the commit being reverted.
            let r = revert(&d(b), &d(&changed), &d(&a.replace("8px", "20px")));
            assert!(r.ops.is_empty());
            assert_eq!(r.conflicts.len(), 1);
            assert!(r.conflicts[0].why.contains("spelling"));
        }
        // Fully qualified names with different owners are distinct params.
        let both = format!("{full}  other.contract#PostButton.radius = 12px\n");
        let changed = both.replace("8px", "20px");
        let r = revert(&d(&both), &d(&changed), &d(&changed));
        assert!(r.conflicts.is_empty());
        assert_eq!(r.ops.len(), 1);
        assert_eq!(
            apply_all(&changed, &r.ops, &Vocab::default()).unwrap().text,
            both
        );
    }

    #[test]
    fn history_reports_component_changes_and_refuses_their_revert() {
        let v1 = format!("{V1}\ncomponent MapCard\n  params\n    radius: length = 8px  in 0px..32px  control=slider\n");
        let v2 = v1.replace("8px", "20px");
        let all = edits(Some(&d(&v1)), Some(&d(&v2))).unwrap();
        assert_eq!(all.len(), 1, "{all:?}");
        assert_eq!(all[0].what, What::Other);
        assert_eq!(all[0].name, "component MapCard");
        let r = revert(&d(&v1), &d(&v2), &d(&v2));
        assert!(r.ops.is_empty());
        assert_eq!(r.conflicts.len(), 1);
        assert_eq!(r.conflicts[0].edit, all[0]);
        assert!(r.conflicts[0].why.contains("component"));
        assert!(all[0]
            .before
            .as_ref()
            .unwrap()
            .contains("radius: length = 8px"));
        assert!(all[0]
            .after
            .as_ref()
            .unwrap()
            .contains("radius: length = 20px"));
        for changed in [
            V1.to_string(),
            v1.replace("length = 8px", "number = 8"),
            v1.replace("0px..32px", "0px..64px"),
            v1.replace("control=slider", "control=slider  label=\"Corner radius\""),
            format!("{v1}    inset: length = 4px\n"),
        ] {
            for (old, new) in [(&v1, &changed), (&changed, &v1)] {
                let all = edits(Some(&d(old)), Some(&d(new))).unwrap();
                assert_eq!(all.len(), 1, "{all:?}");
                assert_eq!(all[0].name, "component MapCard");
                let r = revert(&d(old), &d(new), &d(new));
                assert_eq!(r.conflicts.len(), 1);
                assert_eq!(r.conflicts[0].edit, all[0]);
            }
        }
        let formatted = v1
            .replace("component MapCard", "// map\ncomponent MapCard")
            .replace(" = 8px", " =   8px");
        assert!(edits(Some(&d(&v1)), Some(&d(&formatted)))
            .unwrap()
            .is_empty());
    }

    /// An icon is no operation's to write: its change is reported (D10).
    #[test]
    fn an_icon_change_is_reported() {
        let v1 = format!("{V1}\nicons\n  icon.reply = icon(sf \"bubble.left\")\n");
        let v2 = v1.replace("bubble.left", "arrowshape.turn.up.left");
        let all = edits(Some(&d(&v1)), Some(&d(&v2))).unwrap();
        assert_eq!(all.len(), 1, "{all:?}");
        assert_eq!(all[0].what, What::Other);
        assert_eq!(all[0].name, "icon icon.reply");
        let twice = v1.replace("icons\n", "icons\n  icon.reply = icon(sf \"b\")\n");
        assert!(edits(Some(&d(&twice)), Some(&d(&v2))).is_err());
    }

    #[test]
    fn a_commit_reads_as_token_edits() {
        let v2 = V1
            .replace("#eeeeee", "#dddddd")
            .replace("  edge = #101010\n", "  edge = #202020\n  card = #303030\n");
        let all = edits(Some(&d(V1)), Some(&d(&v2))).unwrap();
        let dim = vec![("dark-style".to_string(), "dim".to_string())];
        assert_eq!(
            all,
            vec![
                Edit {
                    what: What::Token,
                    name: "ink".into(),
                    when: dim,
                    before: Some("light-dark(#000000, #eeeeee)".into()),
                    after: Some("light-dark(#000000, #dddddd)".into())
                },
                Edit {
                    what: What::Token,
                    name: "edge".into(),
                    when: vec![],
                    before: Some("#101010".into()),
                    after: Some("#202020".into())
                },
                Edit {
                    what: What::Token,
                    name: "card".into(),
                    when: vec![],
                    before: None,
                    after: Some("#303030".into())
                },
            ]
        );
        // A new file: everything it declares, from nothing.
        let fresh = edits(None, Some(&d(V1))).unwrap();
        assert!(fresh
            .iter()
            .any(|e| e.what == What::Axis && e.before.is_none()));
        assert_eq!(fresh.iter().filter(|e| e.what == What::Token).count(), 4);
        // Reformatting is no edit.
        assert!(edits(
            Some(&d(V1)),
            Some(&d(&V1.replace("= #101010", "=   #101010")))
        )
        .unwrap()
        .is_empty());
        // A version that declares a token twice has no reading by name.
        let twice = format!("{V1}  edge = #202020\n");
        assert!(edits(Some(&d(V1)), Some(&d(&twice)))
            .unwrap_err()
            .contains("`edge` twice"));
        assert!(revert(&d(V1), &d(&twice), &d(&twice)).conflicts[0]
            .why
            .contains("twice"));
    }

    #[test]
    fn a_reorder_or_a_later_declaration_change_is_refused_not_lost() {
        // The commit reordered an axis (its default changed) and set a token.
        let v2 = V1
            .replace("black | dim", "dim | black")
            .replace("#101010", "#202020");
        let r = revert(&d(V1), &d(&v2), &d(&v2));
        assert!(r
            .conflicts
            .iter()
            .any(|c| c.edit.what == What::Axis && c.why.contains("reorders")));
        // The commit added a token, and a later edit marked it: removing it
        // would lose that.
        let v2 = format!("{V1}  card = #303030\n");
        let later = format!("{V1}  card = #303030  scheme=fixed\n");
        let r = revert(&d(V1), &d(&v2), &d(&later));
        assert!(r.ops.is_empty());
        assert_eq!(r.conflicts[0].edit.name, "card");
        // A value the commit removed comes back in its place, unless the
        // values moved since.
        let three = V1.replace("black | dim", "black | dim | navy");
        let v2 = three.replace("black | dim | navy", "black | navy");
        let back = revert(&d(&three), &d(&v2), &d(&v2));
        let text = apply_all(&v2, &back.ops, &Vocab::default()).unwrap().text;
        assert!(text.contains("black | dim | navy"), "{text}");
        let moved = v2.replace("black | navy", "navy | black");
        assert!(revert(&d(&three), &d(&v2), &d(&moved)).conflicts[0]
            .why
            .contains("moved since"));
        // The commit added a value, and a later edit made it the default:
        // removing it would undo that.
        let later = three.replace("black | dim | navy", "navy | black | dim");
        let r = revert(&d(V1), &d(&three), &d(&later));
        assert!(r.ops.is_empty() && r.conflicts[0].why.contains("moved since"));
    }

    #[test]
    fn a_revert_puts_back_what_the_file_still_has() {
        let vocab = Vocab::default();
        let v2 = V1
            .replace("#eeeeee", "#dddddd")
            .replace("  edge = #101010\n", "  edge = #202020\n  card = #303030\n");
        // The file as the commit left it: every edit reverts, and the result
        // declares what the commit's parent did.
        let r = revert(&d(V1), &d(&v2), &d(&v2));
        assert!(r.conflicts.is_empty(), "{:?}", r.conflicts);
        let back = apply_all(&v2, &r.ops, &vocab).unwrap().text;
        assert!(
            edits(Some(&d(V1)), Some(&d(&back))).unwrap().is_empty(),
            "{back}"
        );
        // Moved since, elsewhere: recomputed on today's file, the later edit kept.
        let today = v2.replace("#080808", "#0a0a0a");
        let r = revert(&d(V1), &d(&v2), &d(&today));
        assert!(r.conflicts.is_empty());
        let back = apply_all(&today, &r.ops, &vocab).unwrap().text;
        assert!(
            back.contains("surface = #0a0a0a")
                && back.contains("edge = #101010")
                && !back.contains("card")
        );
        // Moved since, on an edit of the commit's: refused, naming it.
        let clash = v2.replace("#202020", "#2a2a2a");
        let r = revert(&d(V1), &d(&v2), &d(&clash));
        assert_eq!(r.conflicts.len(), 1);
        assert_eq!(r.conflicts[0].edit.name, "edge");
        assert_eq!(r.conflicts[0].now.as_deref(), Some("#2a2a2a"));
        // Already as it was: nothing to do for that edit.
        let r = revert(&d(V1), &d(&v2), &d(&v2.replace("#202020", "#101010")));
        assert!(r.already.iter().any(|e| e.name == "edge"));
    }

    #[test]
    fn removals_come_back_and_dials_added_cannot_go() {
        let vocab = Vocab::default();
        // A token removed with its `when`, and an axis value added.
        let v2 = V1
            .replace("  ink = light-dark(#000000, #ffffff)\n    when dark-style=dim: light-dark(#000000, #eeeeee)\n", "")
            .replace("black | dim", "black | dim | navy");
        let r = revert(&d(V1), &d(&v2), &d(&v2));
        assert!(r.conflicts.is_empty(), "{:?}", r.conflicts);
        let back = apply_all(&v2, &r.ops, &vocab).unwrap().text;
        assert!(
            edits(Some(&d(V1)), Some(&d(&back))).unwrap().is_empty(),
            "{back}"
        );
        // A dial the commit added has no inverse.
        let with = "forma t\n\ndials\n  accent: color = #1083fe\n\ntheme\n  ink = accent\n";
        let r = revert(
            &d("forma t\n\ntheme\n  ink = #000000\n"),
            &d(with),
            &d(with),
        );
        assert!(r.conflicts.iter().any(|c| c.edit.what == What::Dial));
        // A dial the commit removed, back with another declaration, is no
        // "already".
        let without = "forma t\n\ntheme\n  ink = #111111\n";
        let back = "forma t\n\ndials\n  accent: color = #1083fe  label=\"Other\"\n\ntheme\n  ink = accent\n";
        let r = revert(&d(with), &d(without), &d(back));
        assert!(r
            .conflicts
            .iter()
            .any(|c| c.edit.what == What::Dial && c.why.contains("another declaration")));
    }

    #[test]
    fn reverting_a_deleted_token_or_branch_recovers_comments() {
        let base = "  ink = #112233  // artwork\n";
        let branch = "    when tone=deep: #445566  // night\n";
        let before = format!(
            "forma t\n\naxes\n  tone = pale | deep\n\ntheme\n{base}{branch}  edge = #101010\n"
        );
        for deleted in [format!("{base}{branch}"), branch.to_owned()] {
            let after = before.replace(&deleted, "");
            let now = d(&after);
            let inverse = revert(&d(&before), &now, &now);
            assert!(inverse.conflicts.is_empty());
            let restored = apply_all(&after, &inverse.ops, &Vocab::default()).unwrap();
            assert_eq!(restored.text, before);
        }
    }

    #[test]
    fn reverting_a_deleted_token_writes_its_metadata_as_it_was() {
        let after = "forma t\n\ntheme\n  edge = #101010\n";
        for label in [r#""a\nb""#, r#""a\tb""#, r#""""#, r#""a\\nb""#] {
            let before =
                after.replace("  edge", &format!("  ink = #112233  label={label}\n  edge"));
            let now = d(after);
            let inverse = revert(&d(&before), &now, &now);
            assert!(inverse.conflicts.is_empty(), "{label}");
            let restored = apply_all(after, &inverse.ops, &Vocab::default())
                .unwrap_or_else(|e| panic!("{label}: {e:?}"));
            assert_eq!(restored.text, before);
        }
    }
}
