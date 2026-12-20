//! Declared order decides matching; parent links decide a deep link's stack.
//!
//! @ref LLP 1038 §3 — Table, Match, Chain; D2's static rejects, D3's path.
//!
//! Parameter records have every name in the table. Ancestors bind only their
//! own names, so matching an ancestor's URL reads the same record back. The
//! leaf keeps the incoming URL, including its query and escape spelling;
//! synthesized ancestors are formatted from their own patterns.

use alloc::collections::BTreeSet;

use crate::location::decode;
use crate::{canonical, CheckError, Destination, Match, Params, PathError, Route, Table};
use alloc::{borrow::ToOwned, boxed::Box, format, string::String, vec, vec::Vec};

impl Table {
    /// Parameter names in first-declaration order, each exactly once.
    /// This is the field order for the plan's positional Params record.
    pub fn param_names(&self) -> Vec<&str> {
        let mut names = Vec::new();
        let mut seen = BTreeSet::new();
        for route in &self.routes {
            if !route.notfound {
                for name in pattern_params(&route.pattern) {
                    if seen.insert(name) {
                        names.push(name);
                    }
                }
            }
        }
        names
    }

    /// D2's static checks. Parameter identifiers use the ASCII subset
    /// `[A-Za-z_$][A-Za-z0-9_$]*`; literals may contain Unicode and spaces. Malformed parent links use route-parent-param;
    /// an empty table uses route-pattern; an unmatched boot location uses route-root.
    pub fn check(&self) -> Result<(), CheckError> {
        let reject = |code: &str, route, message: String| CheckError {
            code: code.into(),
            route,
            message,
        };
        if self.routes.is_empty() {
            return Err(reject(
                "route-pattern",
                0,
                "a route table needs a root".into(),
            ));
        }
        let mut names = BTreeSet::new();
        let mut patterns = Patterns::default();
        let mut notfound = false;
        for (i, route) in self.routes.iter().enumerate() {
            if !names.insert(&route.name) {
                return Err(reject(
                    "route-duplicate",
                    i,
                    format!("duplicate route {}", route.name),
                ));
            }
            if route.name.is_empty()
                || if route.notfound {
                    !route.pattern.is_empty() || route.tab
                } else {
                    !valid_pattern(&route.pattern)
                }
            {
                return Err(reject(
                    "route-pattern",
                    i,
                    format!("invalid pattern for {}", route.name),
                ));
            }
            if route.notfound {
                if notfound {
                    return Err(reject(
                        "route-shadowed",
                        i,
                        "an earlier notfound already absorbs unmatched locations".into(),
                    ));
                }
                notfound = true;
            } else {
                let normalized = crate::location::canonical_cow(&route.pattern);
                let shadowed = with_segments(&normalized, |parts| {
                    if is_shadowed(&patterns, parts, route.allowed_values.as_deref()) {
                        return true;
                    }
                    insert_route_pattern(
                        &mut patterns,
                        parts,
                        route.allowed_values.as_deref(),
                        i,
                        &mut || {},
                    );
                    false
                });
                if shadowed {
                    return Err(reject(
                        "route-shadowed",
                        i,
                        format!("an earlier pattern fully shadows {}", route.name),
                    ));
                }
            }
            if let Some(first_parent) = route.parent {
                let mut seen = Seen::default();
                seen.insert(i);
                let mut parent = Some(first_parent);
                while let Some(p) = parent {
                    let Some(ancestor) = self.routes.get(p).filter(|_| seen.insert(p)) else {
                        return Err(reject(
                            "route-parent-param",
                            i,
                            format!("invalid or cyclic parent of {}", route.name),
                        ));
                    };
                    if ancestor.notfound
                        || pattern_params(&ancestor.pattern)
                            .any(|name| !pattern_has_param(&route.pattern, name))
                    {
                        return Err(reject(
                            "route-parent-param",
                            i,
                            format!("{} cannot supply its parent's parameters", route.name),
                        ));
                    }
                    parent = ancestor.parent;
                }
            }
        }
        for root in self.roots() {
            let route = &self.routes[root];
            if route.notfound || pattern_params(&route.pattern).next().is_some() {
                return Err(reject(
                    "route-pattern",
                    root,
                    format!("tab root {} needs a literal path", route.name),
                ));
            }
        }
        if !notfound && patterns.first(&[], &mut || {}).is_none() {
            return Err(reject(
                "route-root",
                self.roots()[0],
                "the first tab's root must be `/`, or declare `notfound`".into(),
            ));
        }
        Ok(())
    }

    /// Match only declared patterns: a fallback never makes a literal valid.
    pub fn matches_pattern(&self, location: &str) -> Option<Match> {
        let url = crate::location::canonical_cow(location);
        self.match_pattern_index(&url, &mut || {})
            .map(|(index, params)| Match {
                name: self.routes[index].name.clone(),
                params,
            })
    }

    /// Canonicalize, match segment for segment, and bind decoded strings.
    /// A trailing slash (except `/`) matches no pattern. Notfound is a fallback
    /// after all ordinary patterns, wherever its row was declared.
    pub fn matches(&self, location: &str) -> Option<Match> {
        let url = crate::location::canonical_cow(location);
        self.match_index(&url).map(|(index, params)| Match {
            name: self.routes[index].name.clone(),
            params,
        })
    }

    pub(crate) fn match_index(&self, url: &str) -> Option<(usize, Params)> {
        self.match_index_with(url, &mut || {})
    }

    pub(crate) fn matches_any_canonical(&self, url: &str) -> bool {
        self.match_pattern_index_only(url, &mut || {}).is_some()
            || self.routes.iter().any(|r| r.notfound)
    }

    pub(crate) fn match_index_with(
        &self,
        url: &str,
        visit: &mut impl FnMut(),
    ) -> Option<(usize, Params)> {
        self.match_pattern_index(url, visit).or_else(|| {
            self.routes
                .iter()
                .position(|r| {
                    visit();
                    r.notfound
                })
                .map(|i| (i, self.empty_params()))
        })
    }

    pub(crate) fn match_pattern_index(
        &self,
        url: &str,
        visit: &mut impl FnMut(),
    ) -> Option<(usize, Params)> {
        let path = url.split('?').next().unwrap_or(url);
        if path != "/" && path.ends_with('/') {
            return None;
        }
        with_segments(path, |parts| {
            let idx = self.match_parts_index(parts, visit)?;
            let pattern = crate::location::canonical_cow(&self.routes[idx].pattern);
            let params = with_segments(&pattern, |pat_parts| {
                bind(self.empty_params(), pat_parts, parts)
            });
            Some((idx, params))
        })
    }

    pub(crate) fn match_pattern_index_only(
        &self,
        url: &str,
        visit: &mut impl FnMut(),
    ) -> Option<usize> {
        let path = url.split('?').next().unwrap_or(url);
        if path != "/" && path.ends_with('/') {
            return None;
        }
        with_segments(path, |parts| self.match_parts_index(parts, visit))
    }

    fn match_parts_index(&self, parts: &[&str], visit: &mut impl FnMut()) -> Option<usize> {
        for (i, route) in self.routes.iter().enumerate() {
            visit();
            if route.notfound {
                continue;
            }
            // Different ordinary first segments cannot match. A non-ASCII or
            // escaped segment still goes through canonicalization below.
            let first = route
                .pattern
                .strip_prefix('/')
                .and_then(|p| p.split('/').next());
            if let (Some(first), Some(value)) = (first, parts.first()) {
                if first != *value
                    && first
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
                {
                    continue;
                }
            }
            let pattern = crate::location::canonical_cow(&route.pattern);
            let matched = with_segments(&pattern, |pat_parts| {
                pat_parts.len() == parts.len()
                    && pat_parts.iter().zip(parts).all(|(segment, value)| {
                        if segment.starts_with(':') {
                            if value.is_empty() {
                                return false;
                            }
                            match &route.allowed_values {
                                Some(allowed) => {
                                    let decoded = decode(value, false);
                                    allowed.iter().any(|candidate| {
                                        candidate == &decoded
                                            && encode_route_segment(candidate).ok().is_some_and(
                                                |enc| {
                                                    let canon = canonical(&format!("/{enc}"));
                                                    canon.strip_prefix('/').unwrap_or(&canon)
                                                        == *value
                                                },
                                            )
                                    })
                                }
                                None => true,
                            }
                        } else {
                            segment == value
                        }
                    })
            });
            if matched {
                return Some(i);
            }
        }
        None
    }

    /// Resolve a batch of locations using one index. Each lookup returns the
    /// first declared matching pattern.
    /// The observer runs once per indexed node inserted or visited.
    pub fn pattern_indices<'a>(
        &self,
        urls: impl IntoIterator<Item = &'a str>,
        mut visit: impl FnMut(),
    ) -> Vec<Option<usize>> {
        let index = self.pattern_index(&mut visit);
        urls.into_iter()
            .map(|url| index.lookup(url, &mut visit))
            .collect()
    }

    /// Index the declared order once for callers that resolve separate batches.
    pub fn pattern_index(&self, visit: impl FnMut()) -> PatternIndex {
        self.build_index(visit, |_, _| {})
    }

    fn build_index(
        &self,
        mut visit: impl FnMut(),
        mut record: impl FnMut(usize, &[&str]),
    ) -> PatternIndex {
        let mut patterns = Patterns::default();
        let mut fallback = None;
        for (i, route) in self.routes.iter().enumerate() {
            if route.notfound {
                fallback.get_or_insert(i);
            } else {
                let path = crate::location::canonical_cow(&route.pattern);
                with_segments(&path, |parts| {
                    insert_route_pattern(
                        &mut patterns,
                        parts,
                        route.allowed_values.as_deref(),
                        i,
                        &mut visit,
                    );
                    record(i, parts);
                });
            }
        }
        patterns.compact();
        PatternIndex { patterns, fallback }
    }

    /// Format a named route with encodeURIComponent on each supplied segment.
    /// Unknown names, notfound, wrong arity, and empty/dot-only parameters
    /// report `route-unknown`; every parameter must survive canonicalization.
    pub fn path(&self, name: &str, params: &[&str]) -> Result<String, PathError> {
        let route = self
            .routes
            .iter()
            .find(|r| r.name == name && !r.notfound)
            .ok_or_else(|| {
                let choices = self
                    .routes
                    .iter()
                    .filter(|r| !r.notfound)
                    .map(|r| format!("`{}`", r.name))
                    .collect::<Vec<_>>()
                    .join(", ");
                let hint = if choices.is_empty() {
                    "no routes can be used with path".to_owned()
                } else {
                    format!("available routes: {choices}")
                };
                PathError {
                    code: "route-unknown".into(),
                    message: format!("unknown path route `{name}`; {hint}"),
                }
            })?;
        Self::route_path(route, params)
    }

    fn route_path(route: &Route, params: &[&str]) -> Result<String, PathError> {
        {
            let expected = names_in(&route.pattern);
            if expected.len() != params.len() {
                let noun = if expected.len() == 1 {
                    "parameter"
                } else {
                    "parameters"
                };
                let names = if expected.is_empty() {
                    String::new()
                } else {
                    format!(
                        " ({})",
                        expected
                            .iter()
                            .map(|n| format!("`{n}`"))
                            .collect::<Vec<_>>()
                            .join(", ")
                    )
                };
                return Err(PathError {
                    code: "route-unknown".into(),
                    message: format!(
                        "`{}` expects {} path {noun}{names}, received {}",
                        route.name,
                        expected.len(),
                        params.len()
                    ),
                });
            }
        }
        let mut values = params.iter();
        let mut path = String::new();
        for (i, segment) in route.pattern.split('/').enumerate() {
            if i > 0 {
                path.push('/');
            }
            if segment.starts_with(':') {
                path.push_str(&encode_route_segment(values.next().copied().unwrap_or(""))?);
            } else {
                path.push_str(segment);
            }
        }
        Ok(path)
    }

    /// The declared root-to-leaf chain without ids, or empty on no match.
    /// Only the leaf carries the incoming query. Notfound belongs to the first
    /// tab and carries the unmatched location verbatim in canonical form.
    pub fn chain(&self, location: &str) -> Vec<Destination> {
        self.chain_with(location, None, || {})
    }

    pub(crate) fn chain_with(
        &self,
        location: &str,
        launch: Option<&LaunchIndex>,
        mut visit: impl FnMut(),
    ) -> Vec<Destination> {
        let url = canonical(location);
        let matched = match launch {
            Some(launch) => launch.match_index(&url, true, &mut visit),
            None => self.match_index_with(&url, &mut visit),
        };
        let Some((index, params)) = matched else {
            return Vec::new();
        };
        let roots = launch.map_or_else(|| self.roots(), |_| Vec::new());
        let roots = launch.map_or(roots.as_slice(), |launch| launch.roots.as_ref());
        // Honor E5 visible context (`_context=<tab_url>`) when it matches a declared tab root,
        // seating the chain in that context tab instead of the route's default tab (LLP 1172.007 E5).
        if !self.routes[index].notfound && !self.routes[index].tab {
            let ctx_raw = exact_location::search_param_url(&url, "_context");
            if !ctx_raw.is_empty() {
                let ctx_url = canonical(&ctx_raw);
                let ctx_matched = match launch {
                    Some(launch) => launch.match_index(&ctx_url, true, &mut visit),
                    None => self.match_index_with(&ctx_url, &mut visit),
                };
                if let Some((ctx_idx, ctx_params)) = ctx_matched {
                    if self.routes[ctx_idx].tab && roots.contains(&ctx_idx) {
                        let tab = self.routes[ctx_idx].name.clone();
                        let ctx_route = &self.routes[ctx_idx];
                        let leaf_route = &self.routes[index];
                        return vec![
                            Destination {
                                name: ctx_route.name.clone(),
                                url: ctx_url,
                                tab: tab.clone(),
                                params: ctx_params,
                            },
                            Destination {
                                name: leaf_route.name.clone(),
                                url,
                                tab,
                                params,
                            },
                        ];
                    }
                }
            }
        }
        let Some(root) = self.root_for(index, roots) else {
            return Vec::new();
        };
        let tab = self.routes[root].name.clone();
        let mut indices = vec![index];
        if !self.routes[index].notfound {
            let mut parent = self.routes[index].parent;
            while *indices.last().unwrap_or(&root) != root {
                let Some(p) = parent else {
                    break;
                };
                if indices.contains(&p) {
                    return Vec::new();
                }
                let Some(route) = self.routes.get(p) else {
                    return Vec::new();
                };
                indices.push(p);
                parent = route.parent;
            }
        }
        if !indices.contains(&root) {
            indices.push(root);
        }
        let mut out = Vec::with_capacity(indices.len());
        for &i in indices[1..].iter().rev() {
            let route = &self.routes[i];
            let values: Vec<&str> = names_in(&route.pattern)
                .iter()
                .map(|name| params.get(name).map(String::as_str).unwrap_or(""))
                .collect();
            let path = if launch.is_some() {
                Self::route_path(route, &values)
            } else {
                self.path(&route.name, &values)
            };
            let Ok(path) = path else {
                continue;
            };
            let path = canonical(&path);
            // A more specific route can own a synthesized parent's URL.
            if route.pattern.contains(':') {
                let owner = match launch {
                    Some(launch_index) => launch_index.patterns.lookup_path(&path, &mut visit),
                    None => self.match_pattern_index(&path, &mut visit).map(|(i, _)| i),
                };
                if owner != Some(i) {
                    continue;
                }
            }
            let mut own =
                launch.map_or_else(|| self.empty_params(), |launch| launch.params.clone());
            if let Some(launch_index) = launch {
                for &(_, param_slot) in launch_index.route_bindings(i) {
                    let param_slot = param_slot as usize;
                    let value = &params.0[param_slot].1;
                    if !value.is_empty() {
                        own.set_at(param_slot, value.clone());
                    }
                }
            } else {
                for name in pattern_params(&route.pattern) {
                    if let Some(value) = params.get(name) {
                        own.set_existing(name, value.clone());
                    }
                }
            }
            out.push(Destination {
                name: route.name.clone(),
                url: path,
                tab: tab.clone(),
                params: own,
            });
        }
        out.push(Destination {
            name: self.routes[index].name.clone(),
            url,
            tab,
            params,
        });
        out
    }

    pub(crate) fn empty_params(&self) -> Params {
        self.param_names()
            .into_iter()
            .map(|name| (name.to_owned(), String::new()))
            .collect()
    }

    /// Tab names in declaration order, including the implicit first-route tab.
    pub fn tab_names(&self) -> Vec<&str> {
        self.roots()
            .into_iter()
            .map(|i| self.routes[i].name.as_str())
            .collect()
    }

    pub(crate) fn roots(&self) -> Vec<usize> {
        let roots: Vec<_> = self
            .routes
            .iter()
            .enumerate()
            .filter(|(_, r)| r.tab)
            .map(|(i, _)| i)
            .collect();
        if roots.is_empty() && !self.routes.is_empty() {
            vec![0]
        } else {
            roots
        }
    }

    fn root_for(&self, index: usize, roots: &[usize]) -> Option<usize> {
        if !self.routes.get(index)?.notfound {
            let mut current = Some(index);
            for _ in 0..self.routes.len() {
                let Some(i) = current else {
                    break;
                };
                if self.routes.get(i)?.tab || roots.first() == Some(&i) {
                    return Some(i);
                }
                current = self.routes.get(i)?.parent;
            }
        }
        roots.first().copied()
    }
}

fn bind(mut params: Params, pattern: &[&str], parts: &[&str]) -> Params {
    for (segment, value) in pattern.iter().zip(parts) {
        if let Some(name) = segment.strip_prefix(':') {
            params.set_existing(name, decode(value, false));
        }
    }
    params
}

pub(crate) struct LaunchIndex {
    patterns: PatternIndex,
    pub(crate) names: Box<[(Box<str>, u32)]>,
    pub(crate) roots: Box<[usize]>,
    pub(crate) root_urls: Box<[Box<str>]>,
    pub(crate) params: Params,
    /// Flattened CSR `(segment_index, param_slot)` bindings derived once from each canonical pattern.
    binding_offsets: Box<[u32]>,
    bindings: Box<[(u32, u32)]>,
}

impl LaunchIndex {
    pub(crate) fn new(table: &Table, mut visit: impl FnMut()) -> Self {
        let params = table.empty_params();
        let mut binding_offsets = Vec::with_capacity(table.routes.len() + 1);
        let mut bindings = Vec::new();
        let patterns = table.build_index(&mut visit, |i, parts| {
            binding_offsets.resize(i + 1, bindings.len() as u32);
            for (segment, part) in parts.iter().enumerate() {
                if let Some(name) = part.strip_prefix(':') {
                    let slot = params.index_of(name).expect("checked parameter name");
                    bindings.push((segment as u32, slot as u32));
                }
            }
        });
        binding_offsets.resize(table.routes.len() + 1, bindings.len() as u32);
        let roots: Box<[usize]> = table.roots().into_boxed_slice();
        let root_urls: Box<[Box<str>]> = roots
            .iter()
            .map(|&r| canonical(&table.routes[r].pattern).into_boxed_str())
            .collect();
        let mut names: Vec<(Box<str>, u32)> = Vec::with_capacity(table.routes.len());
        for (i, row) in table.routes.iter().enumerate() {
            visit();
            names.push((row.name.as_str().into(), i as u32));
        }
        names.sort_unstable_by(|a, b| a.0.cmp(&b.0));
        Self {
            patterns,
            names: names.into_boxed_slice(),
            roots,
            root_urls,
            params,
            binding_offsets: binding_offsets.into_boxed_slice(),
            bindings: bindings.into_boxed_slice(),
        }
    }

    pub(crate) fn route_bindings(&self, route: usize) -> &[(u32, u32)] {
        let start = self.binding_offsets[route] as usize;
        let end = self.binding_offsets[route + 1] as usize;
        &self.bindings[start..end]
    }

    pub(crate) fn match_index(
        &self,
        url: &str,
        fallback: bool,
        mut visit: impl FnMut(),
    ) -> Option<(usize, Params)> {
        let path = url.split('?').next().unwrap_or(url);
        if path == "/" || !path.ends_with('/') {
            let matched = with_segments(path, |parts| {
                self.patterns.patterns.first(parts, &mut visit).map(|i| {
                    let mut params = self.params.clone();
                    for &(seg_idx, param_slot) in self.route_bindings(i) {
                        params.set_at(param_slot as usize, decode(parts[seg_idx as usize], false));
                    }
                    (i, params)
                })
            });
            if matched.is_some() {
                return matched;
            }
        }
        fallback
            .then(|| self.patterns.fallback())
            .flatten()
            .map(|i| (i, self.params.clone()))
    }

    pub(crate) fn match_pattern_index_only(&self, url: &str, visit: impl FnMut()) -> Option<usize> {
        let path = url.split('?').next().unwrap_or(url);
        self.patterns.lookup_path(path, visit)
    }

    pub(crate) fn named(&self, name: &str) -> Option<usize> {
        self.names
            .binary_search_by(|(k, _)| k.as_ref().cmp(name))
            .ok()
            .map(|idx| self.names[idx].1 as usize)
    }
}

fn with_segments<R>(path: &str, f: impl FnOnce(&[&str]) -> R) -> R {
    if path == "/" {
        return f(&[]);
    }
    let body = path.strip_prefix('/').unwrap_or(path);
    let mut stack = [""; 16];
    let mut len = 0usize;
    let mut iter = body.split('/');
    while let Some(seg) = iter.next() {
        if len < stack.len() {
            stack[len] = seg;
            len += 1;
        } else {
            let mut heap = Vec::with_capacity(32);
            heap.extend_from_slice(&stack);
            heap.push(seg);
            heap.extend(iter);
            return f(&heap);
        }
    }
    f(&stack[..len])
}

fn pattern_params(pattern: &str) -> impl Iterator<Item = &str> {
    pattern
        .split('/')
        .filter_map(|segment| segment.strip_prefix(':'))
}

fn pattern_has_param(pattern: &str, wanted: &str) -> bool {
    pattern_params(pattern).any(|name| name == wanted)
}

fn names_in(pattern: &str) -> Vec<&str> {
    pattern_params(pattern).collect()
}

/// Most routes have few parameters and ancestors. Only longer lists allocate.
#[derive(Default)]
struct Seen<T> {
    inline: [T; 16],
    len: usize,
    rest: Vec<T>,
}

impl<T: PartialEq> Seen<T> {
    fn insert(&mut self, item: T) -> bool {
        if self.inline[..self.len].contains(&item) || self.rest.contains(&item) {
            return false;
        }
        if self.len < self.inline.len() {
            self.inline[self.len] = item;
            self.len += 1;
        } else {
            self.rest.push(item);
        }
        true
    }
}

fn is_dot_segment(segment: &str) -> bool {
    matches!(segment.len(), 1 | 2 | 3 | 4 | 6)
        && (segment == "."
            || segment == ".."
            || segment.eq_ignore_ascii_case("%2e")
            || segment.eq_ignore_ascii_case(".%2e")
            || segment.eq_ignore_ascii_case("%2e.")
            || segment.eq_ignore_ascii_case("%2e%2e"))
}

fn valid_pattern(pattern: &str) -> bool {
    if !pattern.starts_with('/')
        || pattern.starts_with("//")
        || pattern.ends_with(|c: char| c <= ' ')
    {
        return false;
    }
    if pattern == "/" {
        return true;
    }
    let mut names = Seen::default();
    pattern[1..].split('/').all(|segment| {
        if let Some(name) = segment.strip_prefix(':') {
            let mut chars = name.chars();
            // The whole segment is a name, not URLPattern's name + suffix.
            let valid_id = chars
                .next()
                .is_some_and(|c| c.is_ascii_alphabetic() || matches!(c, '_' | '$'))
                && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '$'));
            valid_id && names.insert(name)
        } else {
            !segment.is_empty()
                && !segment.chars().any(|c| {
                    c < ' '
                        || matches!(
                            c,
                            ':' | '?' | '#' | '*' | '(' | ')' | '{' | '}' | '+' | '\\'
                        )
                })
                && !is_dot_segment(segment)
        }
    })
}

struct Patterns {
    nodes: Vec<PatternNode>,
    has_constrained: bool,
}

impl Default for Patterns {
    fn default() -> Self {
        Self {
            nodes: vec![PatternNode::default()],
            has_constrained: false,
        }
    }
}

#[derive(Default)]
struct PatternNode {
    literals: Vec<(Box<str>, u32)>,
    parameter: Option<u32>,
    /// Rows with unconstrained `:param` segments (or literal segments) at this node.
    row: Option<u32>,
    /// Rows with closed `allowed_values` domains reaching this node: `(row, sorted_allowed)`.
    constrained: Option<Box<Vec<(u32, Box<[Box<str>]>)>>>,
}

impl PatternNode {
    #[inline]
    fn get_literal(&self, key: &str) -> Option<usize> {
        if self.literals.len() <= 8 {
            self.literals
                .iter()
                .find(|(k, _)| k.as_ref() == key)
                .map(|&(_, child)| child as usize)
        } else {
            self.literals
                .binary_search_by(|(k, _)| k.as_ref().cmp(key))
                .ok()
                .map(|idx| self.literals[idx].1 as usize)
        }
    }

    fn insert_literal(&mut self, key: &str, child: u32) -> usize {
        match self.literals.binary_search_by(|(k, _)| k.as_ref().cmp(key)) {
            Ok(idx) => self.literals[idx].1 as usize,
            Err(idx) => {
                self.literals.insert(idx, (key.into(), child));
                child as usize
            }
        }
    }
}

/// Canonical encoded segment strings for a closed `allowed_values` set, matching `match_pattern_index`.
fn canonical_allowed_set(allowed: &[String]) -> Box<[Box<str>]> {
    let mut out = BTreeSet::new();
    for candidate in allowed {
        if let Ok(enc) = encode_route_segment(candidate) {
            let canon = canonical(&format!("/{enc}"));
            let seg = canon.strip_prefix('/').unwrap_or(&canon);
            if !seg.is_empty() && decode(seg, false) == *candidate {
                out.insert(seg.to_owned());
            }
        }
    }
    out.into_iter().map(String::into_boxed_str).collect()
}

fn insert_route_pattern(
    patterns: &mut Patterns,
    parts: &[&str],
    allowed: Option<&[String]>,
    row: usize,
    visit: &mut impl FnMut(),
) {
    let has_param = parts.iter().any(|p| p.starts_with(':'));
    match allowed {
        Some(allowed) if has_param => {
            let set = canonical_allowed_set(allowed);
            if !set.is_empty() {
                patterns.insert_constrained(parts, row, set, visit);
            }
        }
        Some(_) | None => patterns.insert(parts, row, visit),
    }
}

/// Whether earlier routes in `patterns` cover every concrete path matched by `(parts, allowed)`.
///
/// For a candidate with unconstrained `:param` segments, an earlier route covers it only if
/// `patterns` has an unconstrained matching pattern (finite `allowed_values` cannot cover an
/// infinite parameter domain). For a candidate with finite `allowed_values`, check whether an
/// unconstrained earlier pattern covers it or every valid combination of allowed values is
/// covered by earlier routes (bounded Cartesian product).
fn is_shadowed(patterns: &Patterns, parts: &[&str], allowed: Option<&[String]>) -> bool {
    let param_positions: Vec<usize> = parts
        .iter()
        .enumerate()
        .filter_map(|(idx, seg)| seg.starts_with(':').then_some(idx))
        .collect();
    if param_positions.is_empty() {
        return patterns.first(parts, &mut || {}).is_some();
    }
    let Some(allowed) = allowed else {
        return patterns.first_unconstrained(parts, &mut || {}).is_some();
    };
    let canon_values = canonical_allowed_set(allowed);
    if canon_values.is_empty() {
        // Empty closed domain matches zero URLs; it is unreachable, not shadowed by an earlier route.
        return false;
    }
    if patterns.first_unconstrained(parts, &mut || {}).is_some() {
        return true;
    }
    // Check whether every concrete path in the finite Cartesian product is already matched.
    let mut concrete: Vec<&str> = parts.to_vec();
    all_combinations_matched(patterns, &mut concrete, &param_positions, 0, &canon_values)
}

fn all_combinations_matched<'a>(
    patterns: &Patterns,
    concrete: &mut Vec<&'a str>,
    param_positions: &[usize],
    depth: usize,
    values: &'a [Box<str>],
) -> bool {
    if depth == param_positions.len() {
        return patterns.first(concrete, &mut || {}).is_some();
    }
    let pos = param_positions[depth];
    for val in values {
        concrete[pos] = val.as_ref();
        if !all_combinations_matched(patterns, concrete, param_positions, depth + 1, values) {
            return false;
        }
    }
    true
}

/// A table's route patterns indexed in declaration order, with its fallback row.
pub struct PatternIndex {
    patterns: Patterns,
    fallback: Option<usize>,
}

impl PatternIndex {
    /// The first matching pattern. The observer counts each visited node.
    pub fn lookup(&self, url: &str, visit: impl FnMut()) -> Option<usize> {
        let url = crate::location::canonical_cow(url);
        let path = url.split('?').next().unwrap_or(&url);
        self.lookup_path(path, visit)
    }

    fn lookup_path(&self, path: &str, mut visit: impl FnMut()) -> Option<usize> {
        if path != "/" && path.ends_with('/') {
            return None;
        }
        with_segments(path, |parts| self.patterns.first(parts, &mut visit))
    }

    /// The row used when no declared pattern matches.
    pub fn fallback(&self) -> Option<usize> {
        self.fallback
    }
}

#[derive(Clone, Default)]
struct Captured {
    mask: u64,
    extra: Option<Vec<usize>>,
}

impl Captured {
    #[inline]
    fn push(&mut self, depth: usize) {
        if depth < 64 {
            self.mask |= 1u64 << depth;
        } else {
            self.extra.get_or_insert_with(Vec::new).push(depth);
        }
    }

    #[inline]
    fn all_allowed(&self, parts: &[&str], allowed: &[Box<str>]) -> bool {
        let contains = |value: &str| {
            if allowed.len() <= 8 {
                allowed.iter().any(|s| s.as_ref() == value)
            } else {
                allowed.binary_search_by(|s| s.as_ref().cmp(value)).is_ok()
            }
        };
        let mut bits = self.mask;
        while bits != 0 {
            let pos = bits.trailing_zeros() as usize;
            if !contains(parts[pos]) {
                return false;
            }
            bits &= bits - 1;
        }
        self.extra
            .as_ref()
            .is_none_or(|extra| extra.iter().all(|&pos| contains(parts[pos])))
    }
}

impl Patterns {
    fn compact(&mut self) {
        self.nodes.shrink_to_fit();
        for node in &mut self.nodes {
            node.literals.shrink_to_fit();
            if let Some(constrained) = &mut node.constrained {
                constrained.shrink_to_fit();
            }
        }
    }

    fn walk_or_create(&mut self, parts: &[&str], visit: &mut impl FnMut()) -> usize {
        let mut current = 0;
        for part in parts {
            visit();
            let next = self.nodes.len();
            let next_u32 = next as u32;
            let node = &mut self.nodes[current];
            current = if part.starts_with(':') {
                *node.parameter.get_or_insert(next_u32) as usize
            } else {
                node.insert_literal(part, next_u32)
            };
            if current == next {
                self.nodes.push(PatternNode::default());
            }
        }
        visit();
        current
    }

    fn insert(&mut self, parts: &[&str], row: usize, visit: &mut impl FnMut()) {
        let current = self.walk_or_create(parts, visit);
        self.nodes[current].row.get_or_insert(row as u32);
    }

    fn insert_constrained(
        &mut self,
        parts: &[&str],
        row: usize,
        allowed: Box<[Box<str>]>,
        visit: &mut impl FnMut(),
    ) {
        self.has_constrained = true;
        let current = self.walk_or_create(parts, visit);
        self.nodes[current]
            .constrained
            .get_or_insert_with(|| Box::new(Vec::new()))
            .push((row as u32, allowed));
    }

    fn first(&self, parts: &[&str], visit: &mut impl FnMut()) -> Option<usize> {
        if self.has_constrained {
            return self.first_constrained(parts, visit);
        }
        self.first_unconstrained(parts, visit)
    }

    // A pattern's :name cannot be a literal edge, so this also checks shadowing.
    fn first_unconstrained(&self, parts: &[&str], visit: &mut impl FnMut()) -> Option<usize> {
        let mut stack = [(0u32, 0u32); 8];
        let mut sp = 0usize;
        let mut overflow = Vec::new();
        let mut first: Option<usize> = None;
        let (mut current, mut depth) = (0usize, 0usize);
        loop {
            visit();
            let node = &self.nodes[current];
            if let Some(&head) = parts.get(depth) {
                let param = node.parameter.filter(|_| !head.is_empty());
                let lit = node.get_literal(head);
                match (lit, param) {
                    (Some(lit_child), Some(param_child)) => {
                        let next_depth = depth + 1;
                        if sp < stack.len() && next_depth <= u32::MAX as usize {
                            stack[sp] = (param_child, next_depth as u32);
                            sp += 1;
                        } else {
                            overflow.push((param_child as usize, next_depth));
                        }
                        current = lit_child;
                        depth = next_depth;
                        continue;
                    }
                    (Some(lit_child), None) => {
                        current = lit_child;
                        depth += 1;
                        continue;
                    }
                    (None, Some(param_child)) => {
                        current = param_child as usize;
                        depth += 1;
                        continue;
                    }
                    (None, None) => {}
                }
            } else if let Some(row) = node.row {
                let row = row as usize;
                first = Some(first.map_or(row, |best| best.min(row)));
            }
            if let Some((next, next_depth)) = overflow.pop() {
                current = next;
                depth = next_depth;
            } else if sp > 0 {
                sp -= 1;
                let (next, next_depth) = stack[sp];
                current = next as usize;
                depth = next_depth as usize;
            } else {
                return first;
            }
        }
    }

    fn first_constrained(&self, parts: &[&str], visit: &mut impl FnMut()) -> Option<usize> {
        let mut stack_buf: [(usize, usize, Captured); 8] =
            core::array::from_fn(|_| (0, 0, Captured::default()));
        let mut stack_len = 0usize;
        let mut overflow: Vec<(usize, usize, Captured)> = Vec::new();
        let mut first = None;
        let mut current = 0usize;
        let mut depth = 0usize;
        let mut captured = Captured::default();
        loop {
            visit();
            let node = &self.nodes[current];
            if let Some(&head) = parts.get(depth) {
                let param = node
                    .parameter
                    .filter(|_| !head.is_empty())
                    .map(|c| c as usize);
                let lit = node.get_literal(head);
                match (lit, param) {
                    (Some(lit_child), Some(param_child)) => {
                        let mut param_cap = captured.clone();
                        param_cap.push(depth);
                        let item = (param_child, depth + 1, param_cap);
                        if stack_len < stack_buf.len() {
                            stack_buf[stack_len] = item;
                            stack_len += 1;
                        } else {
                            overflow.push(item);
                        }
                        current = lit_child;
                        depth += 1;
                        continue;
                    }
                    (Some(lit_child), None) => {
                        current = lit_child;
                        depth += 1;
                        continue;
                    }
                    (None, Some(param_child)) => {
                        captured.push(depth);
                        current = param_child;
                        depth += 1;
                        continue;
                    }
                    (None, None) => {}
                }
            } else {
                if let Some(row) = node.row {
                    let row = row as usize;
                    first = Some(first.map_or(row, |best: usize| best.min(row)));
                }
                if let Some(constrained) = &node.constrained {
                    for (row, allowed) in constrained.iter() {
                        let row = *row as usize;
                        if first.is_some_and(|best| row >= best) {
                            continue;
                        }
                        if captured.all_allowed(parts, allowed) {
                            first = Some(row);
                        }
                    }
                }
            }
            let next = if let Some(item) = overflow.pop() {
                item
            } else if stack_len > 0 {
                stack_len -= 1;
                core::mem::replace(&mut stack_buf[stack_len], (0, 0, Captured::default()))
            } else {
                break;
            };
            (current, depth, captured) = next;
        }
        first
    }
}

/// Encode a route parameter that survives standard URL canonicalization.
/// Empty and dot-only segments have no representable parameter location:
/// even percent-encoded dots are removed by WHATWG URL parsing.
pub fn encode_route_segment(value: &str) -> Result<String, PathError> {
    exact_location::encode_route_segment(value).map_err(|_| PathError {
        code: "route-unknown".into(),
        message: "a path parameter cannot be empty, `.` or `..`".into(),
    })
}

#[test]
fn deep_literal_prefix_is_checked_matched_and_dropped_on_a_small_stack() {
    std::thread::Builder::new()
        .stack_size(128 * 1024)
        .spawn(|| {
            let prefix = "/segment".repeat(4096);
            let one = format!("{prefix}/one");
            let two = format!("{prefix}/two");
            let table = Table {
                routes: [("home", "/"), ("one", &one), ("two", &two)]
                    .map(|(name, pattern)| crate::Route {
                        name: name.into(),
                        pattern: pattern.into(),
                        parent: None,
                        tab: false,
                        notfound: false,
                        allowed_values: None,
                    })
                    .into(),
            };
            table.check().unwrap();
            let index = table.pattern_index(|| {});
            assert_eq!(index.lookup(&one, || {}), Some(1));
            assert_eq!(index.lookup(&two, || {}), Some(2));
            assert_eq!(index.lookup(&prefix, || {}), None);
            drop(index);
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn closed_domain_allowed_values_matches_enumerated_and_falls_through_to_notfound() {
    let table = Table {
        routes: vec![
            crate::Route {
                name: "home".into(),
                pattern: "/".into(),
                parent: None,
                tab: true,
                notfound: false,
                allowed_values: None,
            },
            crate::Route {
                name: "article".into(),
                pattern: "/articles/:slug".into(),
                parent: Some(0),
                tab: false,
                notfound: false,
                allowed_values: Some(vec!["intro".into(), "guide-v2".into(), "café".into()]),
            },
            crate::Route {
                name: "empty".into(),
                pattern: "/empty/:slug".into(),
                parent: Some(0),
                tab: false,
                notfound: false,
                allowed_values: Some(vec![]),
            },
            crate::Route {
                name: "missing".into(),
                pattern: String::new(),
                parent: None,
                tab: false,
                notfound: true,
                allowed_values: None,
            },
        ],
    };
    table.check().unwrap();
    let index = table.pattern_index(|| {});

    for (url, expected_pattern, expected_name, expected_slug) in [
        ("/articles/intro", Some(1), "article", Some("intro")),
        ("/articles/guide-v2", Some(1), "article", Some("guide-v2")),
        ("/articles/caf%C3%A9", Some(1), "article", Some("café")),
        ("/articles/café", Some(1), "article", Some("café")),
        ("/articles/unlisted", None, "missing", None),
        ("/empty/anything", None, "missing", None),
        ("/", Some(0), "home", None),
    ] {
        assert_eq!(
            index.lookup(url, || {}),
            expected_pattern,
            "PatternIndex mismatch for {url}"
        );
        let linear_pattern = table.matches_pattern(url);
        assert_eq!(
            linear_pattern.as_ref().map(|m| m.name.as_str()),
            expected_pattern.map(|i| table.routes[i].name.as_str()),
            "linear matches_pattern mismatch for {url}"
        );
        let full = table.matches(url).expect("fallback must match");
        assert_eq!(full.name, expected_name, "matches mismatch for {url}");
        if let Some(slug) = expected_slug {
            assert_eq!(full.params.get("slug").map(String::as_str), Some(slug));
        }
        let (router, refusal) = crate::Router::launch(&table, url);
        assert!(refusal.is_none(), "launch refused for {url}: {refusal:?}");
        assert_eq!(
            crate::top(&router).map(|e| e.name.as_str()),
            Some(expected_name),
            "Router::launch mismatch for {url}"
        );
    }
}

#[test]
fn multi_param_allowed_values_matches_checked_table_and_shadow_analysis() {
    let table = Table {
        routes: vec![
            crate::Route {
                name: "home".into(),
                pattern: "/".into(),
                parent: None,
                tab: true,
                notfound: false,
                allowed_values: None,
            },
            crate::Route {
                name: "pair".into(),
                pattern: "/:a/:b".into(),
                parent: Some(0),
                tab: false,
                notfound: false,
                allowed_values: Some(vec!["x".into(), "y".into()]),
            },
            crate::Route {
                name: "literal_after".into(),
                pattern: "/x/z".into(),
                parent: Some(0),
                tab: false,
                notfound: false,
                allowed_values: None,
            },
            crate::Route {
                name: "catch_all".into(),
                pattern: "/:p/:q".into(),
                parent: Some(0),
                tab: false,
                notfound: false,
                allowed_values: None,
            },
        ],
    };
    table
        .check()
        .expect("allowed_values route must not falsely shadow disjoint literal or catch-all");
    let checked = crate::CheckedTable::new(table.clone(), true).unwrap();
    for url in ["/x/y", "/y/x", "/x/x", "/y/y", "/x/z", "/foo/bar"] {
        assert_eq!(
            checked.matches(url),
            table.matches(url),
            "CheckedTable diverged from Table::matches on {url}"
        );
    }
    assert_eq!(checked.matches("/x/y").unwrap().name, "pair");
    assert_eq!(checked.matches("/x/z").unwrap().name, "literal_after");
    assert_eq!(checked.matches("/foo/bar").unwrap().name, "catch_all");

    // True shadowing: a literal inside the allowed_values domain IS shadowed.
    let shadowed = Table {
        routes: vec![
            crate::Route {
                name: "home".into(),
                pattern: "/".into(),
                parent: None,
                tab: true,
                notfound: false,
                allowed_values: None,
            },
            crate::Route {
                name: "pair".into(),
                pattern: "/:a/:b".into(),
                parent: Some(0),
                tab: false,
                notfound: false,
                allowed_values: Some(vec!["x".into(), "y".into()]),
            },
            crate::Route {
                name: "dup".into(),
                pattern: "/x/y".into(),
                parent: Some(0),
                tab: false,
                notfound: false,
                allowed_values: None,
            },
        ],
    };
    let err = shadowed
        .check()
        .expect_err("covered literal must be shadowed");
    assert_eq!(err.code, "route-shadowed");
    assert_eq!(err.route, 2);
}
