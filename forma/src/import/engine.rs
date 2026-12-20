//! What the CSS importers share once each declaration has its blocks: the
//! winner of each block (the last, as in CSS), each block's colour (a
//! literal, or a reference resolved where the block reads it), and the
//! tokens: a `light-dark()` of each theme's sides, `when` lines for themes.

use super::Mapped;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

/// A block a declaration sets: its theme (`None` the default) and whether
/// it is the dark side.
pub type Target = (Option<String>, bool);

// Accepted selectors contain only classes, attributes, pseudo-classes and types.
pub(super) type Specificity = (usize, usize);

pub(super) fn specificity(selector: &str) -> Specificity {
    let mut rank = (0, 0);
    for part in selector.split_whitespace().flat_map(split_compound) {
        match part {
            "html" | "body" => rank.1 += 1,
            _ => rank.0 += 1,
        }
    }
    rank
}

/// One declaration as read: its block (as the report names it), variable,
/// value and the blocks it sets.
pub type Decl = (String, String, String, Vec<Target>);

/// What became of a declaration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fate {
    /// It wins a block and is a colour there.
    Mapped,
    /// Its variable would be the same token as this earlier one's.
    Collided(String),
    /// A later declaration wins every block it sets.
    Superseded,
    /// It wins a block but is a colour in none.
    NotColour,
    /// Its variable makes no token; it is read only through references.
    Aux,
    /// It reads through more than 256 references, as no stylesheet does;
    /// its variable makes no token.
    Deep,
    /// It is a colour, but its variable is no colour in this other block
    /// it is set in, so it makes no token (one side would wear the other's).
    Unresolved(Target),
}

/// Each variable's token name, first seen first; a later variable whose
/// name is taken collides with the first.
#[derive(Debug, Default)]
pub struct Names {
    /// Variable → token.
    pub names: BTreeMap<String, String>,
    /// The variables with tokens, in order.
    pub order: Vec<String>,
    /// Variable → the variable whose token name it would have.
    pub collided: BTreeMap<String, String>,
    /// Variables that make no token but may be read through a reference
    /// (Tailwind's backing variables): a reference to one is written as the
    /// colour it resolves to.
    pub aux: BTreeSet<String>,
}

/// Name every variable `decls` declare by `token`; `None` is a variable
/// with no token of its own.
pub fn name(decls: &[Decl], token: impl Fn(&str) -> Option<String>) -> Names {
    let mut out = Names::default();
    let mut taken: BTreeMap<String, String> = BTreeMap::new();
    for (_, var, _, _) in decls {
        if out.names.contains_key(var) || out.collided.contains_key(var) || out.aux.contains(var) {
            continue;
        }
        let Some(t) = token(var) else {
            out.aux.insert(var.clone());
            continue;
        };
        match taken.get(&t) {
            Some(first) => {
                out.collided.insert(var.clone(), first.clone());
            }
            None => {
                taken.insert(t.clone(), var.clone());
                out.names.insert(var.clone(), t);
                out.order.push(var.clone());
            }
        }
    }
    out
}

/// A block as a report names it: `:root`, `.dark`, `.theme-x`,
/// `.dark .theme-x`.
pub fn block_name(t: &Target) -> String {
    match t {
        (None, false) => ":root".into(),
        (None, true) => ".dark".into(),
        (Some(theme), false) => format!(".theme-{theme}"),
        (Some(theme), true) => format!(".dark .theme-{theme}"),
    }
}

/// `var(--x)`'s name.
pub fn reference(value: &str) -> Option<&str> {
    let (function, argument) = value.trim().split_once('(')?;
    if !function.eq_ignore_ascii_case("var") {
        return None;
    }
    argument
        .strip_suffix(')')
        .map(str::trim)
        .filter(|n| n.starts_with("--") && !n.contains(','))
}

/// Borrowed lookup key `(theme, dark, var)` avoiding per-lookup `Target`/`String` clones.
type TargetRef<'a> = (Option<&'a str>, bool);
type Key<'a> = (TargetRef<'a>, &'a str);

fn target_ref(t: &Target) -> TargetRef<'_> {
    (t.0.as_deref(), t.1)
}

/// Where a block reads a variable it does not set, nearest first, as CSS
/// does: a dark theme block from the theme, then the default dark side.
fn chain<'a>(at: TargetRef<'a>) -> ([TargetRef<'a>; 4], usize) {
    match at {
        (Some(t), true) => (
            [
                (Some(t), true),
                (Some(t), false),
                (None, true),
                (None, false),
            ],
            4,
        ),
        (Some(t), false) => (
            [
                (Some(t), false),
                (None, false),
                (None, false),
                (None, false),
            ],
            2,
        ),
        (None, true) => (
            [(None, true), (None, false), (None, false), (None, false)],
            2,
        ),
        (None, false) => (
            [(None, false), (None, false), (None, false), (None, false)],
            1,
        ),
    }
}

/// The variables on a cycle of `graph` (each reaches itself by one step or
/// more): its strongly connected components of two or more, and a variable
/// that names itself. Tarjan's, iteratively, so each edge is walked once.
fn cyclic(graph: &BTreeMap<String, BTreeSet<String>>) -> BTreeSet<String> {
    let ids: BTreeMap<&str, usize> = graph
        .keys()
        .enumerate()
        .map(|(i, k)| (k.as_str(), i))
        .collect();
    let keys: Vec<&String> = graph.keys().collect();
    let next: Vec<Vec<usize>> = graph
        .values()
        .map(|n| {
            n.iter()
                .filter_map(|r| ids.get(r.as_str()).copied())
                .collect()
        })
        .collect();
    let n = keys.len();
    let (mut index, mut low, mut on) = (vec![usize::MAX; n], vec![0; n], vec![false; n]);
    let (mut stack, mut count, mut out) = (Vec::new(), 0, BTreeSet::new());
    for root in 0..n {
        if index[root] != usize::MAX {
            continue;
        }
        // (node, the next of its edges to walk)
        let mut walk = vec![(root, 0)];
        while let Some(&mut (v, ref mut e)) = walk.last_mut() {
            if *e == 0 && index[v] == usize::MAX {
                index[v] = count;
                low[v] = count;
                count += 1;
                stack.push(v);
                on[v] = true;
            }
            if let Some(&w) = next[v].get(*e) {
                *e += 1;
                if index[w] == usize::MAX {
                    walk.push((w, 0));
                } else if on[w] {
                    low[v] = low[v].min(index[w]);
                }
                continue;
            }
            walk.pop();
            if let Some(&(u, _)) = walk.last() {
                low[u] = low[u].min(low[v]);
            }
            if low[v] == index[v] {
                let mut component = Vec::new();
                while let Some(w) = stack.pop() {
                    on[w] = false;
                    component.push(w);
                    if w == v {
                        break;
                    }
                }
                if component.len() > 1 || next[v].contains(&v) {
                    out.extend(component.into_iter().map(|w| keys[w].clone()));
                }
            }
        }
    }
    out
}

/// The read of the declarations: who wins each block, and what each block
/// sees.
struct Read<'a> {
    decls: &'a [Decl],
    winners: BTreeMap<Key<'a>, usize>,
    names: &'a Names,
    literal: &'a dyn Fn(&str) -> Option<String>,
    /// Each variable's colour as a block sees it, once found, and how many
    /// links down its chain the colour is.
    memo: std::cell::RefCell<Memo<'a>>,
}

/// [`Read::seen`]'s answers by block and variable.
type Memo<'a> = HashMap<Key<'a>, (Option<(String, String)>, usize)>;

/// How many references a colour may be followed through, as the DTCG
/// importer allows: past it, the variable makes no token.
const LINKS: usize = 256;

impl<'a> Read<'a> {
    /// A colour as a block sees `var`: the winner nearest it, never through
    /// a cycle. As written (a reference a token's name) and resolved, and
    /// how many links down the chain it is. The chain is followed once, each
    /// variable on it remembered (a walk cut past `LINKS` remembers only its
    /// start), so a long chain costs its length, however many read it.
    fn seen(&self, at: TargetRef<'a>, var: &'a str) -> (Option<(String, String)>, usize) {
        if let Some(m) = self.memo.borrow().get(&(at, var)) {
            return m.clone();
        }
        // The chain from `var`: each variable and the one its value names.
        let mut path: Vec<(&'a str, Option<&'a str>)> = Vec::new();
        let mut on: HashSet<&'a str> = HashSet::new();
        let mut x = var;
        let (chain_arr, chain_len) = chain(at);
        let chain_slice = &chain_arr[..chain_len];
        let (mut found, mut links) = loop {
            if !path.is_empty() {
                if let Some(m) = self.memo.borrow().get(&(at, x)) {
                    break m.clone();
                }
            }
            on.insert(x);
            let Some(&k) = chain_slice.iter().find_map(|&c| self.winners.get(&(c, x))) else {
                path.push((x, None));
                break (None, 0);
            };
            let value = &self.decls[k].2;
            if let Some(c) = (self.literal)(value) {
                path.push((x, None));
                break (Some((c.clone(), c)), 0);
            }
            let r = reference(value).filter(|r| {
                !on.contains(*r)
                    && (self.names.aux.contains(*r) || self.names.names.contains_key(*r))
            });
            let Some(r) = r else {
                path.push((x, None));
                break (None, 0);
            };
            path.push((x, Some(r)));
            // Past `LINKS` references the walk stops: every block's walk
            // costs at most that. Only `var` is remembered as past them (each
            // later variable on the walk may have a shorter chain of its
            // own); a walk that reaches it later is past them too, at once.
            if path.len() > LINKS {
                self.memo.borrow_mut().insert((at, var), (None, usize::MAX));
                return (None, usize::MAX);
            }
            x = r;
        };
        // Back down the chain: each as it reads the next.
        let mut memo = self.memo.borrow_mut();
        for (v, r) in path.into_iter().rev() {
            if let Some(r) = r {
                found = found.map(|(_, resolved)| match self.names.aux.contains(r) {
                    true => (resolved.clone(), resolved),
                    false => (self.names.names[r].clone(), resolved),
                });
                links = links.saturating_add(1);
            }
            memo.insert((at, v), (found.clone(), links));
        }
        (found, links)
    }
}

/// The tokens `decls` make, and each declaration's fate. `themes` are the
/// theme blocks' names, in order; `literal` reads a colour as written.
pub fn assemble(
    decls: &[Decl],
    names: &Names,
    themes: &[String],
    literal: &dyn Fn(&str) -> Option<String>,
) -> (Vec<Mapped>, Vec<Fate>) {
    let mut winners: BTreeMap<Key<'_>, usize> = BTreeMap::new();
    for (k, (_, var, _, targets)) in decls.iter().enumerate() {
        if names.collided.contains_key(var) {
            continue;
        }
        for t in targets {
            winners.insert((target_ref(t), var.as_str()), k);
        }
    }
    let read = Read {
        decls,
        winners,
        names,
        literal,
        memo: Default::default(),
    };
    // Each block's own colour for each variable, where its winner is one:
    // as written, resolved, and the variable a reference names.
    let mut sides: BTreeMap<Key<'_>, (String, String, Option<&str>)> = BTreeMap::new();
    // A variable a block sees past `LINKS` references.
    let mut deep: HashSet<Key<'_>> = HashSet::new();
    for (&(t, var), &k) in &read.winners {
        let value = &decls[k].2;
        let (colour, links) = read.seen(t, var);
        if links > LINKS {
            deep.insert((t, var));
            continue;
        }
        if let Some((written, resolved)) = colour {
            let named = if links > 0 {
                reference(value).filter(|r| names.names.contains_key(*r))
            } else {
                None
            };
            sides.insert((t, var), (written, resolved, named));
        }
    }
    // A reference round a cycle of tokens (each side fine alone, the
    // tokens' `light-dark()`s each other's) is written as the colour it
    // resolves to. The tokens fold a missing side as CSS reads it (the
    // `when` lines below), so a reference elsewhere folds to what it read.
    let mut graph: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for ((_, var), (_, _, r)) in &sides {
        if let Some(r) = r {
            graph
                .entry((*var).to_string())
                .or_default()
                .insert((*r).to_string());
        }
    }
    if !graph.is_empty() {
        let cyclic = cyclic(&graph);
        if !cyclic.is_empty() {
            for ((_, var), entry) in sides.iter_mut() {
                if entry.2.is_some() && cyclic.contains(*var) {
                    *entry = (entry.1.clone(), entry.1.clone(), None);
                }
            }
        }
    }
    // A block with a winner that is no colour there: its variable makes no
    // token, rather than one side wearing another's colour.
    let mut failed: BTreeMap<&str, TargetRef<'_>> = BTreeMap::new();
    for &(t, var) in read.winners.keys() {
        if !sides.contains_key(&(t, var)) && names.names.contains_key(var) {
            failed.entry(var).or_insert(t);
        }
    }
    // A value that names a dropped token makes no token either, to the end
    // of the chain: a step down it at a time, each step's in the blocks'
    // order, each variable by the first block it fails in.
    if !failed.is_empty() {
        let mut named_by: HashMap<&str, Vec<Key<'_>>> = HashMap::new();
        for (&key, (_, _, r)) in &sides {
            if let Some(r) = r {
                named_by.entry(r).or_default().push(key);
            }
        }
        let mut step: Vec<&str> = failed.keys().copied().collect();
        while !step.is_empty() {
            let mut more: Vec<Key<'_>> = step
                .iter()
                .flat_map(|r| named_by.get(r).into_iter().flatten().copied())
                .filter(|(_, var)| !failed.contains_key(var))
                .collect();
            more.sort();
            more.dedup();
            step.clear();
            for (t, var) in more {
                if !failed.contains_key(var) {
                    failed.insert(var, t);
                    step.push(var);
                }
            }
        }
    }
    let fates: Vec<Fate> = decls
        .iter()
        .enumerate()
        .map(|(k, (_, var, _, targets))| {
            if let Some(first) = names.collided.get(var) {
                return Fate::Collided(first.clone());
            }
            if names.aux.contains(var) {
                return Fate::Aux;
            }
            let v = var.as_str();
            let mut any_won = false;
            let mut any_deep = false;
            let mut any_side = false;
            for t in targets {
                let key = (target_ref(t), v);
                if read.winners.get(&key) == Some(&k) {
                    any_won = true;
                    if deep.contains(&key) {
                        any_deep = true;
                    }
                    if sides.contains_key(&key) {
                        any_side = true;
                    }
                }
            }
            if !any_won {
                Fate::Superseded
            } else if any_deep {
                Fate::Deep
            } else if any_side {
                match failed.get(v) {
                    Some(&(th, dark)) => Fate::Unresolved((th.map(str::to_string), dark)),
                    None => Fate::Mapped,
                }
            } else {
                Fate::NotColour
            }
        })
        .collect();
    let pair = |l: Option<&str>, d: Option<&str>| match (l, d) {
        (Some(l), Some(d)) if l == d => Some(l.to_string()),
        (Some(l), Some(d)) => Some(format!("light-dark({l}, {d})")),
        (Some(x), None) | (None, Some(x)) => Some(x.to_string()),
        (None, None) => None,
    };
    let mut tokens = Vec::with_capacity(names.order.len());
    for var in names
        .order
        .iter()
        .filter(|v| !failed.contains_key(v.as_str()))
    {
        let v = var.as_str();
        let get = |theme, dark| {
            sides
                .get(&((theme, dark), v))
                .map(|(written, _, _)| written.as_str())
        };
        let mut whens = Vec::new();
        for t in themes {
            let theme = Some(t.as_str());
            if get(theme, false).is_none() && get(theme, true).is_none() {
                continue;
            }
            // A theme's missing side reads as CSS does: its dark side the
            // theme's light, then the default's dark; its light the default's.
            let value = pair(
                get(theme, false).or_else(|| get(None, false)),
                get(theme, true)
                    .or_else(|| get(theme, false))
                    .or_else(|| get(None, true)),
            );
            if let Some(v) = value {
                whens.push((vec![("theme".to_string(), t.clone())], v));
            }
        }
        // A variable only a theme sets takes that theme's value as its
        // default; a `when` equal to the default is none.
        let default = pair(get(None, false), get(None, true));
        let Some(value) = default.or_else(|| whens.first().map(|(_, v)| v.clone())) else {
            continue;
        };
        whens.retain(|(_, v)| *v != value);
        tokens.push(Mapped {
            name: names.names[var].clone(),
            value,
            whens,
            kind: None,
        });
    }
    (tokens, fates)
}

/// The selectors a nested rule's chain names, each in full: `&` is its
/// parent, and a rule without `&` is a descendant of it (CSS nesting).
/// Deduplicated level by level; a list past 1024, or a selector past 1 KiB
/// (`&&` doubles one each level), is none.
pub fn nested(rules: &[&String]) -> Vec<String> {
    const LIST: usize = 1024;
    const LONGEST: usize = 1024;
    let mut out = vec![String::new()];
    for prelude in rules {
        let mut alternatives: Vec<&str> = split_top(prelude).into_iter().map(str::trim).collect();
        // The same alternative twice names the same selectors.
        alternatives.sort_unstable();
        alternatives.dedup();
        let mut next = BTreeSet::new();
        for parent in &out {
            for alt in &alternatives {
                let amps = alt.matches('&').count();
                let len = match (amps > 0, parent.is_empty()) {
                    (true, _) => alt.len() - amps + amps * parent.len(),
                    (false, true) => alt.len(),
                    (false, false) => parent.len() + 1 + alt.len(),
                };
                if len > LONGEST {
                    return Vec::new();
                }
                next.insert(match (amps > 0, parent.is_empty()) {
                    (true, _) => alt.replace('&', parent),
                    (false, true) => alt.to_string(),
                    (false, false) => format!("{parent} {alt}"),
                });
                if next.len() > LIST {
                    return Vec::new();
                }
            }
        }
        out = next.into_iter().collect();
    }
    out
}

/// A selector list's selectors: its commas outside parentheses and
/// brackets (`:is(.a, .b)` is one).
fn split_top(list: &str) -> Vec<&str> {
    let (mut out, mut start, mut depth) = (Vec::new(), 0, 0i32);
    for (i, c) in list.char_indices() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            ',' if depth == 0 => {
                out.push(&list[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    out.push(&list[start..]);
    out
}

/// A compound selector's simple selectors: `.dark.theme-x` → `.dark`,
/// `.theme-x`; `[data-theme=x].dark` → `[data-theme=x]`, `.dark`.
pub fn split_compound(w: &str) -> impl Iterator<Item = &str> {
    let mut depth = 0;
    let ends = w.char_indices().filter_map(move |(i, c)| {
        let boundary = depth == 0 && i > 0 && matches!(c, '[' | '.' | ':');
        match c {
            '[' | '(' => depth += 1,
            ']' | ')' => depth -= 1,
            _ => {}
        }
        boundary.then_some(i)
    });
    let mut start = 0;
    ends.chain(std::iter::once(w.len())).map(move |end| {
        let part = &w[start..end];
        start = end;
        part
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn a_colour_alias_walk_visits_at_most_257_declarations() {
        let n = 10_000;
        let decls: Vec<Decl> = (0..=n)
            .map(|k| {
                let value = if k == n {
                    "#102030".to_string()
                } else {
                    format!("var(--color-c{})", k + 1)
                };
                (
                    "@theme".into(),
                    format!("--color-c{k}"),
                    value,
                    vec![(None, false), (None, true)],
                )
            })
            .collect();
        let names = name(&decls, |var| Some(var.replace("--color-", "tw.")));
        let visits = Cell::new(0);
        let literal = |value: &str| {
            visits.set(visits.get() + 1);
            crate::import::colour_literal(value)
        };
        let read = Read {
            winners: decls
                .iter()
                .enumerate()
                .flat_map(|(k, (_, var, _, targets))| {
                    targets
                        .iter()
                        .map(move |at| ((target_ref(at), var.as_str()), k))
                })
                .collect(),
            decls: &decls,
            names: &names,
            literal: &literal,
            memo: Default::default(),
        };
        let target_lo = format!("--color-c{}", n - 256);
        let target_hi = format!("--color-c{n}");
        for dark in [false, true] {
            let at = (None, dark);
            visits.set(0);
            assert_eq!(read.seen(at, "--color-c0"), (None, usize::MAX));
            assert_eq!(visits.get(), 257);
            assert_eq!(read.seen(at, "--color-c0"), (None, usize::MAX));
            assert_eq!(visits.get(), 257, "the refusal is memoized");

            visits.set(0);
            let (colour, links) = read.seen(at, &target_lo);
            assert!(colour.is_some());
            assert_eq!(links, 256);
            assert_eq!(visits.get(), 257, "256 aliases and their literal");
            visits.set(0);
            assert!(read.seen(at, &target_hi).0.is_some());
            assert_eq!(visits.get(), 0, "the resolved tail is memoized");
        }
    }
}
