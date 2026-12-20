#![forbid(unsafe_code)]
//! Static single-hop redirects evaluated deterministically before route matching (LLP 1209 D1).
//!
//! Every redirect source pattern is statically disjoint from all declared route patterns and
//! every redirect target names a declared route, so redirects are acyclic by construction and
//! every resolved destination is validated through the typed location codec before returning.

use crate::codec::{push_escaped, unescape_cow};
use crate::model::{identifier, parts, refuse};
use crate::{Location, Reason, Refusal, Routes};
use alloc::{borrow::Cow, collections::BTreeSet, string::String, vec::Vec};

/// One unconditional redirect rule from a retired or aliased pattern to a declared target route.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Redirect<'a> {
    pub from_pattern: &'a str,
    /// Target route name declared in the owning `Routes` table.
    pub to_route: &'a str,
    /// Pairs of `(target_param, source_capture)` mapping path captures into the destination.
    pub param_map: &'a [(&'a str, &'a str)],
    /// HTTP status code for web/server emission (301, 302, 307, or 308).
    pub status: u16,
}

/// The validated outcome of resolving a URL through a [`RedirectTable`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedRedirect {
    pub url: String,
    pub location: Location,
    pub redirected: bool,
    pub status: Option<u16>,
}

/// Validated, statically acyclic redirect table bound to a [`Routes`] table.
#[derive(Clone, Debug)]
pub struct RedirectTable<'a> {
    routes: &'a Routes<'a>,
    rules: &'a [Redirect<'a>],
}

impl<'a> RedirectTable<'a> {
    /// Validate redirect patterns, target routes, disjointness from declared routes, and mappings.
    pub fn new(routes: &'a Routes<'a>, rules: &'a [Redirect<'a>]) -> Result<Self, Refusal> {
        let bad = |detail: &str| {
            refuse(
                Reason::Table,
                detail,
                "declare disjoint redirects targeting declared routes with valid parameter mappings",
            )
        };
        let mut patterns: Vec<Vec<&str>> = Vec::with_capacity(rules.len());
        for rule in rules {
            if !matches!(rule.status, 301 | 302 | 307 | 308) || !rule.from_pattern.starts_with('/')
            {
                return Err(bad(if !rule.from_pattern.starts_with('/') {
                    rule.from_pattern
                } else {
                    "redirect status"
                }));
            }
            let segs: Vec<&str> = parts(rule.from_pattern).collect();
            let mut captures = BTreeSet::new();
            for &seg in &segs {
                if let Some(name) = seg.strip_prefix(':') {
                    if !valid_capture(name) || !captures.insert(name) {
                        return Err(bad(rule.from_pattern));
                    }
                } else if !identifier(seg) {
                    return Err(bad(rule.from_pattern));
                }
            }
            if patterns.iter().any(|prev| intersects(prev, &segs)) {
                return Err(bad(rule.from_pattern));
            }
            for row in routes.rows() {
                let row_segs: Vec<&str> = parts(row.pattern).collect();
                let hits_pages = routes.static_pages(row.name).is_none_or(|pages| {
                    !pages.is_empty()
                        && row_segs.iter().zip(&segs).all(|(r, f)| {
                            !r.starts_with(':') || f.starts_with(':') || pages.contains(f)
                        })
                });
                if hits_pages && intersects(&row_segs, &segs) {
                    return Err(bad(rule.from_pattern));
                }
            }
            let target = routes.row(rule.to_route)?;
            let target_captures: BTreeSet<&str> = parts(target.pattern)
                .filter_map(|s| s.strip_prefix(':'))
                .collect();
            let mut mapped = BTreeSet::new();
            for &(dst, src) in rule.param_map {
                if !captures.contains(src) || !target_captures.contains(dst) || !mapped.insert(dst)
                {
                    return Err(bad(rule.from_pattern));
                }
            }
            if mapped.len() != target_captures.len() {
                return Err(bad(rule.to_route));
            }
            patterns.push(segs);
        }
        Ok(Self { routes, rules })
    }

    /// Resolve a URL through static redirects and validate/canonicalize the resulting destination
    /// (including query parameters and `#fragment`) through the typed location codec.
    pub fn resolve(&self, raw: &str) -> Result<ResolvedRedirect, Refusal> {
        let (candidate, status) = Self::rewrite_cow(self.rules, raw, |name| {
            self.routes.row(name).map(|row| row.pattern)
        })?;
        let location = self.routes.open_with_fragment(&candidate)?;
        let url = self.routes.url_with_fragment(&location)?;
        Ok(ResolvedRedirect {
            url,
            location,
            redirected: status.is_some(),
            status,
        })
    }

    /// Project path captures into the target before its typed route codec runs.
    pub fn rewrite(
        rules: &'a [Redirect<'a>],
        raw: &str,
        pattern: impl FnOnce(&str) -> Result<&'a str, Refusal>,
    ) -> Result<(String, Option<u16>), Refusal> {
        let (candidate, status) = Self::rewrite_cow(rules, raw, pattern)?;
        Ok((candidate.into_owned(), status))
    }

    fn rewrite_cow<'r>(
        rules: &'a [Redirect<'a>],
        raw: &'r str,
        pattern: impl FnOnce(&str) -> Result<&'a str, Refusal>,
    ) -> Result<(Cow<'r, str>, Option<u16>), Refusal> {
        let (path, suffix) = raw.split_at(raw.find(['?', '#']).unwrap_or(raw.len()));
        if !path.starts_with('/') || path.starts_with("//") || path.contains(['?', '#', '\\']) {
            return Ok((Cow::Borrowed(raw), None));
        }
        let incoming: Vec<Cow<'r, str>> =
            parts(path).map(unescape_cow).collect::<Result<_, _>>()?;
        for rule in rules {
            let mut matched = true;
            let mut count = 0usize;
            for (pat, seg) in parts(rule.from_pattern).zip(&incoming) {
                count += 1;
                if pat.starts_with(':') {
                    if seg.is_empty() || seg == "." || seg == ".." || seg.contains(['/', '\\']) {
                        matched = false;
                        break;
                    }
                } else if pat != seg.as_ref() {
                    matched = false;
                    break;
                }
            }
            if !matched || count != incoming.len() || parts(rule.from_pattern).count() != count {
                continue;
            }
            let target = pattern(rule.to_route)?;
            let mut next = String::with_capacity(target.len() + suffix.len() + 16);
            for seg in parts(target) {
                next.push('/');
                if let Some(dst) = seg.strip_prefix(':') {
                    let src = rule
                        .param_map
                        .iter()
                        .find(|(d, _)| *d == dst)
                        .map(|(_, s)| *s)
                        .ok_or_else(|| {
                            refuse(Reason::Missing, dst, "map required redirect parameter")
                        })?;
                    let value = parts(rule.from_pattern)
                        .zip(&incoming)
                        .find_map(|(p, v)| (p.strip_prefix(':') == Some(src)).then_some(v.as_ref()))
                        .ok_or_else(|| refuse(Reason::Missing, src, "capture source parameter"))?;
                    push_escaped(value, &mut next);
                } else {
                    next.push_str(seg);
                }
            }
            if next.is_empty() {
                next.push('/');
            }
            next.push_str(suffix);
            return Ok((Cow::Owned(next), Some(rule.status)));
        }
        Ok((Cow::Borrowed(raw), None))
    }
}

fn valid_capture(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_alphabetic() || matches!(c, '_' | '$'))
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_$".contains(&b))
}

fn intersects(a: &[&str], b: &[&str]) -> bool {
    a.len() == b.len()
        && a.iter()
            .zip(b)
            .all(|(x, y)| x == y || x.starts_with(':') || y.starts_with(':'))
}
