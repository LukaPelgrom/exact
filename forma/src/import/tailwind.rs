//! Tailwind CSS v4 `@theme` (LLP 1121 D14, importer 2): the theme as
//! Tailwind builds it from each `@theme` block (in order: a reset clears
//! what it names, a `default` key yields to a value the key has, a later
//! value wins; an enclosing media query does not condition it), and the
//! stylesheet's own whole blocks: the root (`:root`, `html`) and its dark
//! side (`.dark`, `[data-theme=dark]`, `@media (prefers-color-scheme: dark)`,
//! `@variant dark`).
//!
//! - `--color-<name>` and `--color-<name>-<step>` become `<prefix>.<name>`
//!   and `<prefix>.<name>.s<step>`, read on both sides: a dark redefinition
//!   is the dark side of a `light-dark()`, and `var(--color-x)` a reference.
//!   A backing variable (`:root { --ink }`, its dark side) makes no token; a
//!   key that names it reads its colour on each side. An `inline` key's
//!   redefinition is reported: its utilities read its value.
//! - Spacing, radii, fonts, type, weights, leading, tracking, the three
//!   shadow kinds and easings are their kinds' tokens (stage 6 H):
//!   `space.<n>`, `radius.<n>`, `family.<n>`, `type.<n>` (`--text-<n>` and
//!   its `--line-height` and `--font-weight`, one type token), `weight.<n>`
//!   …, a `var()` the token it names. One that does not fold (a text
//!   shadow list), a sub-property a token holds no part of, and a key the
//!   stylesheet redefines outside `@theme` are reported.
//! - Breakpoints, containers, blur, drop shadows, perspective, aspect and
//!   animations are reported: no Forma kind (breakpoints are layout, CSS's
//!   own).
//! - `--*: initial` and `--<namespace>-*: initial` are resets, honoured as
//!   Tailwind does (`--font-*` keeps `--font-weight-*`): what they clear is
//!   reported, and so is each reset.
//! - A rule narrower than a whole block (`:root:not(.dark)`, `.dark .card`,
//!   `.card { @variant dark { … } }`) is reported: it is no theme's.

use super::engine::{self, Decl, Fate};
use super::{counted, css_read, forma_name, reconcile, Import, Unmapped};
use crate::{Design, Diagnostic};
use std::collections::{HashMap, HashSet};

/// What Forma makes of a variable by its namespace.
enum Kind<'a> {
    /// A colour token, by 1 or 2 borrowed segments under the prefix.
    Colour(&'a str, Option<&'a str>),
    /// A token of another kind: the kind and 1 or 2 borrowed segments.
    Other(&'static str, &'static str, Option<&'a str>),
    /// No Forma kind: why.
    Reported(&'static str),
}

/// `red-500` → `("red", Some("500"))`; `brand` → `("brand", None)`.
fn stepped(rest: &str) -> (&str, Option<&str>) {
    match rest.rsplit_once('-') {
        Some((name, step))
            if !name.is_empty() && !step.is_empty() && step.bytes().all(|b| b.is_ascii_digit()) =>
        {
            (name, Some(step))
        }
        _ => (rest, None),
    }
}

fn kind(var: &str) -> Kind<'_> {
    // A sub-property (`--text-xs--line-height`) belongs to its base's token.
    fn base(rest: &str) -> &str {
        rest.split("--").next().unwrap_or(rest)
    }
    let after = |p: &str| var.strip_prefix(p).filter(|r| !r.is_empty());
    if let Some(r) = after("--color-") {
        let (a, b) = stepped(r);
        return Kind::Colour(a, b);
    }
    for (prefix, kind, group) in [
        ("--font-weight-", "number", "weight"),
        ("--text-shadow-", "text-shadow", "text-shadow"),
        ("--inset-shadow-", "box-shadow (inset)", "inset-shadow"),
        ("--shadow-", "box-shadow", "shadow"),
        ("--spacing-", "length", "space"),
        ("--radius-", "length", "radius"),
        ("--leading-", "number", "leading"),
        ("--tracking-", "length", "tracking"),
        ("--ease-", "easing", "ease"),
        ("--font-size-", "type", "type"),
        ("--font-", "family", "family"),
        ("--text-", "type", "type"),
    ] {
        if let Some(r) = after(prefix) {
            return Kind::Other(kind, group, Some(base(r)));
        }
    }
    match var {
        "--spacing" => return Kind::Other("length", "space", Some("base")),
        "--radius" => return Kind::Other("length", "radius", None),
        "--shadow" => return Kind::Other("box-shadow", "shadow", None),
        _ => {}
    }
    for (prefix, why) in [
        (
            "--breakpoint-",
            "no Forma kind: a breakpoint is layout, CSS's own",
        ),
        ("--container-", "no Forma kind: a container size is layout"),
        ("--blur", "no Forma kind: blur"),
        ("--drop-shadow", "no Forma kind: drop-shadow"),
        ("--perspective-", "no Forma kind: perspective"),
        ("--aspect-", "no Forma kind: aspect ratio"),
        ("--animate-", "no Forma kind: an animation"),
        ("--default-", "Tailwind's own default, no theme value"),
    ] {
        if var.starts_with(prefix) {
            return Kind::Reported(why);
        }
    }
    Kind::Reported(UNNAMED)
}

fn contains_ascii_ci(haystack: &str, needle_lower: &[u8]) -> bool {
    let h = haystack.as_bytes();
    if needle_lower.is_empty() || h.len() < needle_lower.len() {
        return false;
    }
    h.windows(needle_lower.len())
        .any(|w| w.eq_ignore_ascii_case(needle_lower))
}

fn eq_squashed_ascii_ci(s: &str, target_lower: &str) -> bool {
    let mut tb = target_lower.bytes();
    for c in s.chars() {
        if c.is_whitespace() {
            continue;
        }
        if !c.is_ascii() {
            return false;
        }
        match tb.next() {
            Some(expected) if (c as u8).to_ascii_lowercase() == expected => {}
            _ => return false,
        }
    }
    tb.next().is_none()
}

/// A variable in none of the namespaces Forma's mapping names.
const UNNAMED: &str = "a namespace Forma's Tailwind mapping does not name";

/// The project's `@custom-variant dark` when it is one Forma does not read
/// as a whole dark block (`.dark`, `[data-theme=dark]`, the dark colour
/// scheme), as written; `None` when there is none or it is one of those.
fn custom_variant(css: &str) -> Option<String> {
    if !contains_ascii_ci(css, b"@custom-variant") {
        return None;
    }
    // The last `@custom-variant dark`, comments aside, any case and spacing.
    let text = super::strip_comments(css);
    let lower = text.to_ascii_lowercase();
    let mut def = None;
    let mut from = 0;
    while let Some(at) = lower[from..].find("@custom-variant") {
        let start = from + at + "@custom-variant".len();
        from = start;
        let rest = &text[start..];
        let name_at = rest.len() - rest.trim_start().len();
        let after = &rest[name_at..];
        if !after.to_ascii_lowercase().starts_with("dark") {
            continue;
        }
        let tail = &after[4..];
        if tail
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        {
            continue;
        }
        let body = tail.trim_start();
        // `(selector)` to its close, or a block form, read whole.
        let (open, close) = match body.chars().next() {
            Some('(') => ('(', ')'),
            Some('{') => ('{', '}'),
            _ => continue,
        };
        let mut depth = 0;
        let mut end = body.len();
        for (i, c) in body.char_indices() {
            if c == open {
                depth += 1;
            } else if c == close {
                depth -= 1;
                if depth == 0 {
                    end = i + 1;
                    break;
                }
            }
        }
        def = Some(body[..end].trim().to_string());
    }
    let def = def?;
    let squashed: String = def
        .split_whitespace()
        .collect::<String>()
        .replace(['"', '\''], "");
    let known = [
        "(&:where(.dark,.dark*))",
        "(&:is(.dark*))",
        "(&:where(.dark*))",
        "(&:is(.dark,.dark*))",
        "(&:where([data-theme=dark],[data-theme=dark]*))",
        "(&:is([data-theme=dark]*))",
        "(&:where([data-theme=dark]*))",
        "(@media(prefers-color-scheme:dark))",
    ];
    (!known.contains(&squashed.to_ascii_lowercase().as_str())).then_some(def)
}

/// Whether a selector is a whole theme block: the root's (`None`), or its
/// dark side (`Some(true)`): `.dark`, `[data-theme=dark]`, alone or on the
/// root. Anything narrower (`:not(.dark)`, `.card`, a state) is an error.
fn block_of(selector: &str) -> Result<bool, String> {
    let mut dark = false;
    for word in selector.split_whitespace() {
        for part in engine::split_compound(word) {
            let unquoted = if part.contains(['"', '\'']) {
                std::borrow::Cow::Owned(part.replace(['"', '\''], ""))
            } else {
                std::borrow::Cow::Borrowed(part)
            };
            match unquoted.as_ref() {
                ".dark" | "[data-theme=dark]" => dark = true,
                ":root" | "html" | "body" | ".light" => {}
                _ => {
                    return Err(format!(
                        "`{selector}` sets the variables on some elements only, not the theme"
                    ))
                }
            }
        }
    }
    Ok(dark)
}

/// Whether `reset` (`--*`, `--color-*`, or one name) clears `var`, as
/// Tailwind's theme does: a namespace keeps the keys another namespace owns
/// (`--font-*` keeps `--font-weight-*`).
fn resets(reset: &str, var: &str) -> bool {
    if reset == "--*" {
        return true;
    }
    let Some(ns) = reset.strip_suffix("-*") else {
        return var == reset;
    };
    let kept = kept_under(ns);
    var.starts_with(ns) && !kept.iter().any(|k| var.starts_with(k))
}

/// The names a namespace reset keeps (`--font-*` keeps `--font-weight…`).
fn kept_under(ns: &str) -> &'static [&'static str] {
    match ns {
        "--font" => &["--font-weight", "--font-size"],
        "--inset" => &["--inset-shadow", "--inset-ring"],
        "--text" => &[
            "--text-color",
            "--text-decoration-color",
            "--text-decoration-thickness",
            "--text-indent",
            "--text-shadow",
            "--text-underline-offset",
        ],
        "--grid-column" => &["--grid-column-start", "--grid-column-end"],
        "--grid-row" => &["--grid-row-start", "--grid-row-end"],
        _ => &[],
    }
}

/// The held names a reset clears, by place in `by_name`: its own name, every
/// name (`--*`), or its namespace's but for the names it keeps, each kept
/// range passed over whole, not read name by name.
fn cleared_by(reset: &str, by_name: &std::collections::BTreeMap<String, usize>) -> Vec<usize> {
    let Some(ns) = reset.strip_suffix("-*") else {
        return by_name.get(reset).copied().into_iter().collect();
    };
    let ns = if reset == "--*" { "" } else { ns };
    let mut kept: Vec<&str> = kept_under(ns).to_vec();
    kept.sort_unstable();
    let mut out = Vec::new();
    let mut from = ns.to_string();
    for k in kept.into_iter().map(Some).chain([None]) {
        let names = by_name
            .range::<String, _>(from.clone()..)
            .take_while(|(n, _)| n.starts_with(ns) && k.is_none_or(|k| n.as_str() < k));
        out.extend(
            names
                .filter(|(n, _)| resets(reset, n))
                .map(|(_, &slot)| slot),
        );
        let Some(k) = k else { break };
        // Past every name `k` begins: its last byte one higher (the kept
        // names are ASCII).
        let mut past = k.as_bytes().to_vec();
        *past.last_mut().expect("a kept name") += 1;
        from = String::from_utf8(past).expect("ASCII");
    }
    out
}

/// One theme declaration as read, before resets and defaults decide.
struct Entry {
    /// Its block's place in the stylesheet.
    seq: usize,
    rank: engine::Specificity,
    block: String,
    name: String,
    value: String,
    dark: bool,
    default: bool,
    inline: bool,
}

/// Import `css` under `prefix` (`tw` by default), planned against
/// `design`.
pub fn import(css: &str, prefix: &str, design: &Design) -> Result<Import, Vec<Diagnostic>> {
    import_with(css, prefix, design, &crate::Vocab::default())
}

/// [`import`], the design checked against `vocab` where the import lands.
pub fn import_with(
    css: &str,
    prefix: &str,
    design: &Design,
    vocab: &crate::Vocab,
) -> Result<Import, Vec<Diagnostic>> {
    // Its work charged to one import's budget, as DTCG's and Pencil's is.
    let _work = crate::budget::Work::begin(crate::budget::IMPORT);
    super::bounded(import_with_unbounded(css, prefix, design, vocab))
}

/// [`import_with`] before the checker's bound at import (`super::bounded`).
fn import_with_unbounded(
    css: &str,
    prefix: &str,
    design: &Design,
    vocab: &crate::Vocab,
) -> Result<Import, Vec<Diagnostic>> {
    let mut source = 0;
    let mut unmapped = Vec::new();
    let report = |unmapped: &mut Vec<Unmapped>,
                  block: &str,
                  name: &str,
                  value: &str,
                  why: String,
                  token: Option<String>| {
        unmapped.push(Unmapped {
            block: block.to_string(),
            name: name.to_string(),
            value: value.to_string(),
            why,
            token,
        });
    };
    let dark_media = |p: &str| eq_squashed_ascii_ci(p, "@media(prefers-color-scheme:dark)");
    let variant_dark = |p: &str| eq_squashed_ascii_ci(p, "@variantdark");
    // The theme's declarations in source order (`@theme` keys, light), and
    // the stylesheet's own blocks (`:root`, `.dark` …), each as an entry.
    let mut theme: Vec<Entry> = Vec::new();
    let mut own: Vec<Entry> = Vec::new();
    // Where Tailwind writes the theme: at its first `@theme`.
    let mut first_theme = None;
    let custom_dark = custom_variant(css);
    let (blocks, deep) = css_read(css);
    super::source_read(&blocks, &deep)?;
    // A rule the reader did not read: one value, reported with its line.
    for d in &deep {
        source += 1;
        let why = format!("not read: {} (line {})", d.why, d.line);
        report(&mut unmapped, "(not read)", &d.prelude, "", why, None);
    }
    for (seq, block) in blocks.into_iter().enumerate() {
        let label = block.context.join(" ");
        let at_theme = block.context.iter().position(|p| p.starts_with("@theme"));
        if let Some(i) = at_theme {
            first_theme.get_or_insert(seq);
            let options: Vec<&str> = block.context[i].split_whitespace().skip(1).collect();
            // `@theme` holds custom properties and keyframes; a rule inside
            // it is none of Tailwind's.
            let nested = block.context.len() > i + 1;
            for (name, value) in block.decls {
                source += 1;
                if nested {
                    let why = format!(
                        "inside `{}` within `@theme`, which Tailwind refuses",
                        block.context[i + 1..].join(" ")
                    );
                    report(&mut unmapped, &label, &name, &value, why, None);
                    continue;
                }
                // An enclosing media query does not condition a theme value.
                theme.push(Entry {
                    seq,
                    rank: (1, 0),
                    block: label.clone(),
                    name,
                    value,
                    dark: false,
                    default: options.contains(&"default"),
                    inline: options.contains(&"inline"),
                });
            }
            continue;
        }
        // The stylesheet's own block: the root's or its dark side, as a
        // whole; any narrower rule or other condition is no theme's.
        let rules: Vec<&String> = block
            .context
            .iter()
            .filter(|p| !p.starts_with('@'))
            .collect();
        let ats: Vec<&String> = block
            .context
            .iter()
            .filter(|p| p.starts_with('@'))
            .collect();
        let other = ats
            .iter()
            .find(|p| !p.starts_with("@layer") && !dark_media(p) && !variant_dark(p));
        let selectors = engine::nested(&rules);
        let side = if !rules.is_empty() && selectors.is_empty() {
            Err("a selector list too long to read".to_string())
        } else if selectors.iter().all(|s| s.trim().is_empty()) {
            Ok(false)
        } else {
            selectors
                .iter()
                .map(|s| block_of(s))
                .collect::<Result<Vec<bool>, String>>()
                .and_then(|sides| match sides.iter().all(|d| *d == sides[0]) {
                    true => Ok(sides[0]),
                    false => Err("a selector list of both the root and its dark side".to_string()),
                })
        };
        let rank = selectors
            .iter()
            .map(|s| engine::specificity(s))
            .max()
            .unwrap_or((1, 0));
        // `@variant dark` as the project defines it: one Forma cannot follow
        // is no theme block.
        let variant = ats.iter().any(|p| variant_dark(p));
        for (name, value) in block.decls {
            source += 1;
            if let (true, Some(def)) = (variant, &custom_dark) {
                let why = format!(
                    "`@variant dark` is `{def}` here (`@custom-variant`), not a theme block"
                );
                report(&mut unmapped, &label, &name, &value, why, None);
                continue;
            }
            if let Some(cond) = other {
                report(
                    &mut unmapped,
                    &label,
                    &name,
                    &value,
                    format!("inside `{cond}`, which no theme block is"),
                    None,
                );
                continue;
            }
            match &side {
                Ok(dark) => own.push(Entry {
                    seq,
                    rank,
                    block: label.clone(),
                    name,
                    value,
                    dark: *dark || ats.iter().any(|p| dark_media(p) || variant_dark(p)),
                    default: false,
                    inline: false,
                }),
                Err(why) => report(&mut unmapped, &label, &name, &value, why.clone(), None),
            }
        }
    }
    // The theme as Tailwind builds it: in order, a reset clears what it
    // names, a default yields to a value the key has, a later value wins.
    // The keys in the order Tailwind first holds them (a reset leaves a
    // gap), and each live one's place by name.
    let mut slots: Vec<Option<(String, usize)>> = Vec::new();
    let mut by_name: std::collections::BTreeMap<String, usize> = Default::default();
    let mut gone: Vec<(usize, String)> = Vec::new();
    for (k, e) in theme.iter().enumerate() {
        let held = |name: &str| {
            by_name
                .get(name)
                .and_then(|&s| slots[s].as_ref())
                .map(|(_, at)| *at)
        };
        // A default yields to a value the key has, its own reset too; a
        // namespace reset clears whatever its declaration.
        if e.default && !e.name.ends_with("-*") {
            if let Some(at) = held(&e.name).filter(|at| !theme[*at].default) {
                let _ = at;
                gone.push((k, "a default, and the key has a value already".into()));
                continue;
            }
        }
        if e.value.trim().eq_ignore_ascii_case("initial") {
            // What it clears, in the order they are held.
            let mut cleared = cleared_by(&e.name, &by_name);
            cleared.sort_unstable();
            for slot in cleared {
                if let Some((name, at)) = slots[slot].take() {
                    gone.push((at, format!("reset by `{}: initial`", e.name)));
                    by_name.remove(&name);
                }
            }
            gone.push((k, "a reset: what it names before it is not imported".into()));
            continue;
        }
        match by_name.get(&e.name) {
            Some(&slot) => {
                let held = slots[slot].as_mut().expect("a live key");
                gone.push((
                    held.1,
                    "declared again later in the theme, which wins".into(),
                ));
                held.1 = k;
            }
            None => {
                by_name.insert(e.name.clone(), slots.len());
                slots.push(Some((e.name.clone(), k)));
            }
        }
    }
    let keys: Vec<(String, usize)> = slots.into_iter().flatten().collect();
    for (k, why) in &gone {
        let e = &theme[*k];
        report(
            &mut unmapped,
            &e.block,
            &e.name,
            &e.value,
            why.clone(),
            None,
        );
    }
    let inline: HashSet<&str> = keys
        .iter()
        .filter(|(_, k)| theme[*k].inline)
        .map(|(n, _)| n.as_str())
        .collect();
    // The stylesheet's own blocks: a namespace "reset" is no custom property
    // CSS keeps; a single `initial` makes the variable invalid on its side
    // (kept, so its side is no colour); a theme key's redefinition is that
    // side, unless the key is `inline` (its utilities read its value, not
    // it); any other variable is a backing one, read through references.
    let mut own_gone: Vec<Option<String>> = vec![None; own.len()];
    for (k, e) in own.iter().enumerate() {
        if e.name.ends_with("-*") {
            own_gone[k] = Some("a namespace reset outside `@theme`, which CSS drops".into());
        } else if inline.contains(e.name.as_str()) {
            own_gone[k] = Some(
                "an `inline` theme key: its utilities read its value, not this redefinition".into(),
            );
        }
    }
    // An inline key the stylesheet redefines: a key that reads it follows the
    // redefinition, which the key's own token does not; such a key is
    // reported, not mapped wrong.
    // The inline keys the stylesheet redefines, and what reads one, through
    // backing variables and redefinitions, to the end of the chain (the
    // inline key's own token stays).
    let own_names: HashSet<&str> = own.iter().map(|e| e.name.as_str()).collect();
    let first: HashSet<&str> = inline
        .iter()
        .copied()
        .filter(|n| own_names.contains(n))
        .collect();
    // Who reads each variable, then everything that reads a shadowed one,
    // each found once.
    let mut shadowed: HashSet<&str> = first.clone();
    if !first.is_empty() {
        let mut readers: HashMap<&str, Vec<&str>> = HashMap::new();
        for e in keys.iter().map(|(_, k)| &theme[*k]).chain(own.iter()) {
            if let Some(r) = engine::reference(&e.value) {
                readers.entry(r).or_default().push(e.name.as_str());
            }
        }
        let mut next: Vec<&str> = first.iter().copied().collect();
        while let Some(n) = next.pop() {
            for &reader in readers.get(n).into_iter().flatten() {
                if shadowed.insert(reader) {
                    next.push(reader);
                }
            }
        }
    }
    let tainted = |name: &str| shadowed.contains(name) && !first.contains(name);
    let dark_set: HashSet<&str> = own
        .iter()
        .enumerate()
        .filter(|(k, e)| e.dark && own_gone[*k].is_none())
        .map(|(_, e)| e.name.as_str())
        .collect();
    let both = |name: &str, dark: bool| match (dark, dark_set.contains(name)) {
        (true, _) => vec![(None, true)],
        (false, true) => vec![(None, false)],
        (false, false) => vec![(None, false), (None, true)],
    };
    let mut decls = Vec::with_capacity(keys.len() + own.len());
    let mut others: Vec<Other> = Vec::new();
    let mut redefined: Vec<(String, String)> = Vec::new();
    let at_theme = first_theme.unwrap_or(0);
    for (_, k) in &keys {
        let e = &theme[*k];
        if let Some(r) = engine::reference(&e.value).filter(|_| tainted(&e.name)) {
            let why = format!("reads `{r}`, an `inline` key the stylesheet redefines, which its token cannot follow");
            report(&mut unmapped, &e.block, &e.name, &e.value, why, None);
            continue;
        }
        match kind(&e.name) {
            // A theme key is the root's, read on both sides: its references
            // resolve where each side reads them, and a dark redefinition
            // later takes the dark side.
            Kind::Colour(..) => decls.push((
                (e.rank, at_theme),
                (
                    e.block.clone(),
                    e.name.clone(),
                    e.value.clone(),
                    both(&e.name, false),
                ),
            )),
            // A variable in no namespace backs keys that name it.
            Kind::Reported(why) if why == UNNAMED => decls.push((
                (e.rank, at_theme),
                (
                    e.block.clone(),
                    e.name.clone(),
                    e.value.clone(),
                    both(&e.name, false),
                ),
            )),
            Kind::Other(kind, group, sub) => {
                let token = match sub {
                    Some(s) => forma_name(prefix, &[group, s]),
                    None => forma_name(prefix, &[group]),
                };
                others.push(Other {
                    block: e.block.clone(),
                    name: e.name.clone(),
                    value: e.value.clone(),
                    kind,
                    token,
                });
            }
            Kind::Reported(why) => report(
                &mut unmapped,
                &e.block,
                &e.name,
                &e.value,
                why.to_string(),
                None,
            ),
        }
    }
    let theme_keys: HashSet<&str> = keys.iter().map(|(n, _)| n.as_str()).collect();
    for (k, e) in own.iter().enumerate() {
        if tainted(&e.name) {
            let r = engine::reference(&e.value).unwrap_or_default();
            let why = format!("reads `{r}`, which follows an `inline` key the stylesheet redefines, which no token can follow");
            report(&mut unmapped, &e.block, &e.name, &e.value, why, None);
            continue;
        }
        if let Some(why) = &own_gone[k] {
            report(
                &mut unmapped,
                &e.block,
                &e.name,
                &e.value,
                why.clone(),
                None,
            );
            continue;
        }
        let backing = matches!(kind(&e.name), Kind::Colour(..) | Kind::Reported(UNNAMED));
        if theme_keys.contains(e.name.as_str()) && !backing {
            report(
                &mut unmapped,
                &e.block,
                &e.name,
                &e.value,
                "a redefinition of a theme key that is no colour: its utilities follow it, which one token value cannot (and only a colour has a dark side)".into(),
                None,
            );
            redefined.push((e.name.clone(), e.block.clone()));
            continue;
        }
        // The root's variable is what the dark side inherits: a root
        // declaration sets both, unless the variable has a dark declaration,
        // which then holds the dark side (Tailwind's dark variant reaches the
        // descendants of `.dark`, whatever a later root rule says).
        let targets = both(&e.name, e.dark);
        decls.push((
            (e.rank, e.seq),
            (e.block.clone(), e.name.clone(), e.value.clone(), targets),
        ));
    }
    // Tailwind emits its theme on :root. Later declarations win only among equal selectors.
    decls.sort_by_key(|(priority, _)| *priority);
    let decls: Vec<Decl> = decls.into_iter().map(|(_, d)| d).collect();
    let named = engine::name(&decls, |var| match kind(var) {
        // A colour the theme declares is a token; any other variable backs
        // one.
        Kind::Colour(a, Some(b)) if theme_keys.contains(var) => Some(forma_name(prefix, &[a, b])),
        Kind::Colour(a, None) if theme_keys.contains(var) => Some(forma_name(prefix, &[a])),
        _ => None,
    });
    let (tokens, fates) = engine::assemble(&decls, &named, &[], &super::colour_literal);
    let mut mapped = 0;
    for ((label, var, value, _), fate) in decls.iter().zip(&fates) {
        let token = named.names.get(var).cloned();
        let (why, token) = match fate {
            Fate::Mapped => {
                mapped += 1;
                continue;
            }
            Fate::Aux => (
                "not a theme key: read only where a theme key names it".to_string(),
                None,
            ),
            Fate::Unresolved(t) => (
                format!(
                    "`{var}` is no colour in `{}`, where it is set too, so it makes no token",
                    engine::block_name(t)
                ),
                None,
            ),
            Fate::Collided(first) => (
                format!("its name is `{first}`'s ({})", named.names[first]),
                None,
            ),
            Fate::Superseded => (
                "another declaration wins by selector specificity or source order".to_string(),
                None,
            ),
            Fate::Deep => ("an alias chain longer than 256".to_string(), None),
            Fate::NotColour if value.trim().is_empty() => ("an empty value".to_string(), None),
            Fate::NotColour if value.trim().eq_ignore_ascii_case("initial") => (
                "`initial` makes the variable invalid on its side".to_string(),
                None,
            ),
            Fate::NotColour => match engine::reference(value) {
                Some(r) => (
                    format!("`{r}` is no colour where this block reads it"),
                    token,
                ),
                None => match super::unfolded(value) {
                    Some(why) if exact_color::parse(value).is_some() => {
                        (format!("a colour Forma does not fold yet: {why}"), token)
                    }
                    _ => ("not a colour".to_string(), token),
                },
            },
        };
        report(&mut unmapped, label, var, value, why, token);
    }
    let mut tokens = tokens;
    // Each token's source declarations, for a token refused where it lands.
    let mut sources: Vec<(String, Vec<Unmapped>)> = Vec::new();
    mapped += other_kinds(
        &others,
        &named.names,
        (&redefined, &shadowed),
        (design, vocab),
        (&mut tokens, &mut unmapped, &mut sources),
    );
    // Each colour's declarations mapped, by its token.
    // Each token's place in `sources`, by name.
    let mut source_at: HashMap<&str, usize> = HashMap::new();
    for ((label, var, value, _), fate) in decls.iter().zip(&fates) {
        let Some(name) = named.names.get(var).filter(|_| *fate == Fate::Mapped) else {
            continue;
        };
        let record = Unmapped {
            block: label.clone(),
            name: var.clone(),
            value: value.clone(),
            why: String::new(),
            token: Some(name.clone()),
        };
        match source_at.get(name.as_str()) {
            Some(&k) => sources[k].1.push(record),
            None => {
                source_at.insert(name.as_str(), sources.len());
                sources.push((name.clone(), vec![record]));
            }
        }
    }
    // What would not hold where it lands: its declarations reported.
    mapped -= super::landing::settle(
        &mut tokens,
        &sources,
        (&[], &[]),
        design,
        vocab,
        &mut unmapped,
    )?;
    let ops = reconcile(design, &[], &[], &tokens);
    let reported = unmapped.len();
    let counted = counted(source, mapped, reported)?;
    Ok(Import {
        ops,
        offers: Vec::new(),
        unmapped,
        counted,
        dials: Vec::new(),
        pins: Vec::new(),
        notes: Vec::new(),
    })
}

/// `value` with each `var()` replaced by what the key it names holds,
/// through a chain of them (16 deep at most). Each key is written out once
/// at each depth (`memo`); one value no longer than [`LONGEST`], and all of
/// them together no further than [`WRITTEN`]: `var(--a) var(--a)` at each
/// of 16 levels is 2¹⁶ copies.
fn written_out(
    value: &str,
    value_of: &dyn Fn(&str) -> Result<String, String>,
    depth: u8,
    memo: &Memo,
) -> Result<String, String> {
    if depth > 16 {
        return Err("a chain of `var()` past 16".into());
    }
    let failed = std::cell::RefCell::new(None);
    let out = super::kinds::bare(value, |var| {
        let key = (var.to_string(), depth);
        let known = memo.keys.borrow().get(&key).cloned();
        let found = known.unwrap_or_else(|| {
            let found = value_of(var).and_then(|v| written_out(&v, value_of, depth + 1, memo));
            memo.keys.borrow_mut().insert(key, found.clone());
            found
        });
        match found.and_then(|v| memo.spend(v.len()).map(|()| v)) {
            Ok(v) => Some(v),
            Err(why) => {
                failed.borrow_mut().get_or_insert(why);
                None
            }
        }
    });
    match failed.into_inner() {
        Some(why) => Err(why),
        None => out.and_then(|out| match out.len() > LONGEST {
            true => Err(format!("its `var()`s write out past {} KiB", LONGEST >> 10)),
            false => Ok(out),
        }),
    }
}

/// How long one value written out may be.
const LONGEST: usize = 64 << 10;

/// How many bytes one import's `var()`s may write out, all told.
const WRITTEN: usize = 1 << 24;

/// The keys written out so far, by key and depth, and the bytes written.
#[derive(Default)]
struct Memo {
    keys: std::cell::RefCell<HashMap<(String, u8), Result<String, String>>>,
    written: std::cell::Cell<usize>,
}

impl Memo {
    fn spend(&self, n: usize) -> Result<(), String> {
        let total = self.written.get().saturating_add(n);
        self.written.set(total);
        match total > WRITTEN {
            true => Err(format!(
                "its `var()`s, all told, write out past {} MiB",
                WRITTEN >> 20
            )),
            false => Ok(()),
        }
    }
}

/// A theme key of a kind besides colour, as the theme leaves it.
struct Other {
    block: String,
    name: String,
    value: String,
    kind: &'static str,
    token: String,
}

/// The theme keys of the kinds besides colour as tokens, beside the colour
/// `tokens` (`colours` names each colour's variable's): a key and the
/// sub-properties beside it (`--text-xs--line-height`, a type's leading)
/// one token, each `var()` the token it names. Each key is mapped (the
/// count returned) or reported.
fn other_kinds(
    others: &[Other],
    colours: &std::collections::BTreeMap<String, String>,
    (redefined, shadowed): (&[(String, String)], &HashSet<&str>),
    (design, vocab): (&Design, &crate::Vocab),
    (tokens, unmapped, sources): super::Written<'_>,
) -> usize {
    if others.is_empty() {
        return 0;
    }
    use super::kinds;
    let report = |unmapped: &mut Vec<Unmapped>, o: &Other, why: String| {
        unmapped.push(Unmapped {
            block: o.block.clone(),
            name: o.name.clone(),
            value: o.value.clone(),
            why,
            token: Some(o.token.clone()),
        });
    };
    // `--text-xs--line-height` → (`--text-xs`, Some(`line-height`)).
    fn split(name: &str) -> (&str, Option<&str>) {
        match name[2..].find("--") {
            Some(idx) => (&name[..2 + idx], Some(&name[2 + idx + 2..])),
            None => (name, None),
        }
    }
    // Each token: its kind, its value, and the keys it carries.
    let mut made: Vec<(&'static str, Vec<&Other>)> = Vec::new();
    let start = tokens.len();
    // Each token's key, in the theme's order: a second key to one token is
    // reported.
    let mut owners: Vec<(&str, &str)> = Vec::new();
    let colour_names: HashSet<&str> = tokens[..start].iter().map(|t| t.name.as_str()).collect();
    let mut owner_of: HashMap<&str, usize> = HashMap::new();
    for o in others {
        let (base, _) = split(&o.name);
        if colour_names.contains(o.token.as_str()) {
            report(unmapped, o, format!("its name is a colour's ({})", o.token));
            continue;
        }
        match owner_of.get(o.token.as_str()).map(|&k| &owners[k]) {
            Some(&(_, b)) if b != base => {
                report(unmapped, o, format!("its token is `{b}`'s ({})", o.token));
            }
            Some(_) => {}
            None => {
                owner_of.insert(&o.token, owners.len());
                owners.push((&o.token, base));
            }
        }
    }
    // A reference names the token of the key that owns it; a key another
    // owns, or one redefined outside `@theme`, makes none.
    let mut redefinitions: HashMap<&str, &String> = HashMap::new();
    for (n, b) in redefined {
        redefinitions.entry(n.as_str()).or_insert(b);
    }
    let redefined_at = |var: &str| redefinitions.get(var).copied();
    let mut by_name: HashMap<&str, &Other> = HashMap::with_capacity(others.len());
    for o in others {
        by_name.entry(o.name.as_str()).or_insert(o);
    }
    // Each token's keys (by its token and its base), in the theme's order.
    let mut keys_of: HashMap<(&str, &str), Vec<&Other>> = HashMap::new();
    for o in others {
        keys_of
            .entry((o.token.as_str(), split(&o.name).0))
            .or_default()
            .push(o);
    }
    let memo = Memo::default();
    let base_of: HashMap<&str, &str> = owners
        .iter()
        .filter(|&&(_, base)| redefined_at(base).is_none())
        .map(|&(token, base)| (base, token))
        .collect();
    // What a key holds: one that owns its token, or a sub-property of one.
    let value_of = |var: &str| match redefined_at(var) {
        Some(block) => Err(format!("`{var}` is redefined in `{block}`")),
        None => by_name
            .get(var)
            .filter(|_| base_of.contains_key(split(var).0))
            .map(|o| o.value.trim().to_string())
            .ok_or_else(|| format!("`{var}` makes no token of another kind")),
    };
    let token_of = |var: &str| {
        colours
            .get(var)
            .filter(|n| colour_names.contains(n.as_str()))
            .cloned()
            .or_else(|| base_of.get(var).map(|t| (*t).to_string()))
    };
    let mut new_tokens: Vec<crate::import::Mapped> = Vec::with_capacity(owners.len());
    for (token, base) in owners {
        let keys: Vec<&Other> = keys_of.remove(&(token, base)).unwrap_or_default();
        let Some(head) = keys.iter().find(|o| o.name == base) else {
            for o in &keys {
                report(
                    unmapped,
                    o,
                    format!("beside `{base}`, which the theme does not declare"),
                );
            }
            continue;
        };
        // Any of its keys redefined outside `@theme`: its utilities follow
        // that, which one token value cannot.
        if let Some((name, block)) = keys
            .iter()
            .find_map(|o| redefined_at(&o.name).map(|b| (&o.name, b)))
        {
            for o in &keys {
                report(unmapped, o, format!("`{name}` is redefined in `{block}`, which its utilities follow and one token value cannot"));
            }
            continue;
        }
        // A key whose value reads an `inline` key the stylesheet redefines
        // (or what follows one), anywhere in it, follows that redefinition.
        if !shadowed.is_empty() {
            if let Some((name, r)) = keys.iter().find_map(|o| {
                kinds::vars_in(&o.value)
                    .into_iter()
                    .find(|v| shadowed.contains(v.as_str()))
                    .map(|r| (&o.name, r))
            }) {
                for o in &keys {
                    report(unmapped, o, format!("`{name}` reads `{r}`, which follows an `inline` key the stylesheet redefines, which its token cannot follow"));
                }
                continue;
            }
        }
        let mut carried = vec![*head];
        // A type's size naming another type key is that key's size alone,
        // not the token its sub-properties make.
        // A type's size is written out, its `var()`s as what the keys hold:
        // another type key's is its size alone, not the token its
        // sub-properties make, and a length key's its length.
        let mut value = match head.kind {
            "type" => written_out(&head.value, &value_of, 0, &memo),
            _ => kinds::bare(&head.value, token_of),
        };
        if head.kind == "type" {
            let (mut weight, mut leading) = (None, None);
            for o in keys.iter().filter(|o| o.name != base) {
                match split(&o.name).1 {
                    // A leading and a weight are written out, their `var()`s
                    // as what the keys hold: a type value's weight is a
                    // number, and its leading one word.
                    Some("line-height") => {
                        leading = Some(written_out(&o.value, &value_of, 0, &memo).and_then(|l| {
                            match l.contains(char::is_whitespace) || l.contains('(') {
                                true => kinds::folded("number", &l),
                                false => Ok(l),
                            }
                        }));
                        carried.push(o);
                    }
                    Some("font-weight") => {
                        weight = Some(written_out(&o.value, &value_of, 0, &memo));
                        carried.push(o);
                    }
                    _ => report(
                        unmapped,
                        o,
                        format!(
                            "a type token holds no `{}`",
                            split(&o.name).1.unwrap_or_default()
                        ),
                    ),
                }
            }
            value = (|| {
                let size = value?;
                let mut out = weight
                    .transpose()?
                    .map_or(String::new(), |w| format!("{w} "));
                out.push_str(&size);
                if let Some(l) = leading.transpose()? {
                    out.push('/');
                    out.push_str(&l);
                }
                // Its size, weight and leading each under the cap, and so the
                // whole value.
                match out.len() > LONGEST {
                    true => Err(format!("its value is past {} KiB", LONGEST >> 10)),
                    false => Ok(out),
                }
            })();
        } else {
            for o in keys.iter().filter(|o| o.name != base) {
                report(
                    unmapped,
                    o,
                    format!(
                        "a {} token holds no `{}`",
                        head.kind,
                        split(&o.name).1.unwrap_or_default()
                    ),
                );
            }
        }
        match value {
            Ok(value) => {
                new_tokens.push(crate::import::Mapped {
                    name: token.to_string(),
                    value,
                    whens: Vec::new(),
                    kind: Some(kinds::written(head.kind)),
                });
                made.push((head.kind, carried));
            }
            Err(why) => {
                for o in carried {
                    report(unmapped, o, why.clone());
                }
            }
        }
    }
    drop(colour_names);
    tokens.extend(new_tokens);
    let why = kinds::unfolded(tokens, &[], design, vocab);
    let mut mapped = 0;
    let mut gone = Vec::new();
    for (i, why) in why.into_iter().enumerate().skip(start) {
        let (kind, carried) = &made[i - start];
        match why {
            None => {
                mapped += carried.len();
                let from = carried
                    .iter()
                    .map(|o| Unmapped {
                        block: o.block.clone(),
                        name: o.name.clone(),
                        value: o.value.clone(),
                        why: String::new(),
                        token: Some(o.token.clone()),
                    })
                    .collect();
                sources.push((tokens[i].name.clone(), from));
            }
            Some(why) => {
                for o in carried {
                    report(unmapped, o, format!("not a {kind} Forma folds: {why}"));
                }
                gone.push(i);
            }
        }
    }
    let gone: HashSet<usize> = gone.into_iter().collect();
    let mut i = 0;
    tokens.retain(|_| {
        i += 1;
        !gone.contains(&(i - 1))
    });
    mapped
}
