//! A Contract routes table as the location table reads it: every row in the main place,
//! its path parameters those its pattern captures and the router's parameter record
//! declares, then the declared query names, all text. Both engines and the web emitter
//! open URLs through this one rule (LLP 1209 D1).
use crate::*;
use alloc::{borrow::ToOwned, collections::BTreeSet, string::String, vec::Vec};

/// One declared route row.
#[derive(Clone, Debug)]
pub struct Declared<'a> {
    pub name: &'a str,
    pub pattern: &'a str,
    /// The index of the parent row.
    pub parent: Option<usize>,
    pub tab: bool,
    pub notfound: bool,
    pub pages: Option<StaticPages>,
}

const MAIN_ONLY: &[Place<'static>] = &[Place::Main];
const MAIN_AND_CONTEXT: &[Place<'static>] = &[Place::Main, Place::Context];

fn ancestor_tab<'a>(rows: &[Declared<'a>], start: usize, tabs: &[&'a str]) -> Option<&'a str> {
    let mut cur = rows.get(start)?.parent;
    for _ in 0..rows.len() {
        let row = rows.get(cur?)?;
        if row.tab && tabs.contains(&row.name) {
            return Some(row.name);
        }
        cur = row.parent;
    }
    tabs.first().copied()
}

/// One typed parameter declaration attached to a declared route row (`LLP 1209` D1, `LLP 1212.000` D3).
#[derive(Clone, Copy, Debug)]
pub struct DeclaredParam<'a> {
    pub route_index: usize,
    pub name: &'a str,
    pub kind: Kind<'a>,
    pub required: bool,
    pub identity: bool,
    pub default_value: Option<&'a str>,
}

pub(crate) fn with_table_typed<T>(
    rows: &[Declared<'_>],
    params: &[&str],
    queries: &[&str],
    typed_params: &[DeclaredParam<'_>],
    f: impl FnOnce(&Routes<'_>, &[Vec<Param<'_>>]) -> Result<T, Refusal>,
) -> Result<T, Refusal> {
    let mut param_defs = Vec::with_capacity(rows.len());
    for (row_idx, r) in rows.iter().enumerate() {
        let mut out: Vec<Param<'_>> = Vec::with_capacity(queries.len());
        let mut add = |name, kind, required| {
            if !out.iter().any(|e| e.name == name) {
                out.push(Param {
                    name,
                    kind,
                    required,
                });
            }
        };
        for name in r
            .pattern
            .split('/')
            .filter_map(|s| s.strip_prefix(':'))
            .filter(|n| params.contains(n))
        {
            let kind = typed_params
                .iter()
                .find(|p| p.route_index == row_idx && p.name == name)
                .map_or(Kind::Text, |p| p.kind);
            add(name, kind, true);
        }
        for p in typed_params.iter().filter(|p| p.route_index == row_idx) {
            add(p.name, p.kind, p.required);
        }
        for &q in queries {
            add(q, Kind::Text, false);
        }
        param_defs.push(out);
    }
    let tab_contexts: Vec<&str> = rows
        .iter()
        .zip(&param_defs)
        .filter(|(r, ps)| !r.notfound && r.tab && !ps.iter().any(|p| p.required))
        .map(|(r, _)| r.name)
        .collect();
    let has_tab_contexts = tab_contexts.len() >= 2;
    let routes: Vec<_> = rows
        .iter()
        .enumerate()
        .zip(&param_defs)
        .filter(|((_, r), _)| !r.notfound)
        .map(|((idx, r), params)| {
            let is_context_tab = has_tab_contexts && r.tab && tab_contexts.contains(&r.name);
            let allows_context = has_tab_contexts && !r.tab;
            Route {
                name: r.name,
                pattern: r.pattern,
                params,
                places: if is_context_tab {
                    MAIN_AND_CONTEXT
                } else {
                    MAIN_ONLY
                },
                contexts: if allows_context {
                    tab_contexts.as_slice()
                } else {
                    &[]
                },
                default_context: allows_context
                    .then(|| ancestor_tab(rows, idx, &tab_contexts))
                    .flatten(),
                outlets: &[],
                // A parent index past the rows names no row, which the table refuses.
                parent: r.parent.map(|p| rows.get(p).map_or("", |r| r.name)),
                presentation: Presentation::Column,
            }
        })
        .collect();
    let table = Routes::with_static_pages(
        &routes,
        rows.iter().filter_map(|r| Some((r.name, r.pages.clone()?))),
    )?;
    f(&table, &param_defs)
}

/// Resolve static redirects and canonicalize `raw` against a declared route table with typed
/// parameter schemas, E5 tab contexts, and optional `#fragment` preservation (`LLP 1212` D1).
pub fn canonical_resolved(
    rows: &[Declared<'_>],
    params: &[&str],
    queries: &[&str],
    typed_params: &[DeclaredParam<'_>],
    redirects: &[Redirect<'_>],
    allow_fragment: bool,
    raw: Option<&str>,
) -> Result<String, Refusal> {
    with_table_typed(rows, params, queries, typed_params, |table, param_defs| {
        let redirect_table = (!redirects.is_empty())
            .then(|| RedirectTable::new(table, redirects))
            .transpose()?;
        let Some(url) = raw else {
            return Ok(String::new());
        };
        if !allow_fragment && url.contains('#') {
            return Err(crate::model::refuse(
                Reason::Syntax,
                "fragment",
                "use an origin-relative path without a fragment or backslash",
            ));
        }
        if let Some(rt) = &redirect_table {
            match rt.resolve(url) {
                Ok(resolved) => return Ok(resolved.url),
                Err(error) if error.reason == Reason::UnknownRoute => {}
                Err(error) => return Err(error),
            }
        }
        spell_url(table, rows, param_defs, allow_fragment, url)
    })
}

fn spell_url(
    table: &Routes<'_>,
    rows: &[Declared<'_>],
    param_defs: &[Vec<Param<'_>>],
    allow_fragment: bool,
    url: &str,
) -> Result<String, Refusal> {
    let spell = |input: &str| {
        if allow_fragment {
            table.url_with_fragment(&table.open_with_fragment(input)?)
        } else {
            table.url(&table.open(input)?)
        }
    };
    let error = match spell(url) {
        Err(error) if error.reason == Reason::UnknownRoute => error,
        result => return result,
    };
    let Some(i) = rows.iter().position(|r| r.notfound) else {
        return Err(error);
    };
    if table.rows().is_empty() {
        return Err(undeclared());
    }
    let fallback = [Route {
        name: "notfound",
        pattern: "/",
        params: &param_defs[i],
        places: MAIN_ONLY,
        contexts: &[],
        default_context: None,
        outlets: &[],
        parent: None,
        presentation: Presentation::Column,
    }];
    let (base, frag) = allow_fragment
        .then(|| url.split_once('#'))
        .flatten()
        .map_or((url, None), |(b, f)| (b, Some(f)));
    let mut spelled = Routes::new(&fallback)?.unmatched_url(base)?;
    if let Some(encoded) = frag
        .map(crate::url::encode_fragment)
        .filter(|e| !e.is_empty())
    {
        spelled.push('#');
        spelled.push_str(&encoded);
    }
    // A canonical spelling can reopen on a declared route, whose rules then win.
    match spell(&spelled) {
        Err(error) if error.reason == Reason::UnknownRoute => Ok(spelled),
        result => result,
    }
}

/// Canonicalize `raw` against a declared route table supporting typed parameter schemas
/// and optional `#fragment` preservation (`LLP 1209` D1).
pub fn canonical_typed(
    rows: &[Declared<'_>],
    params: &[&str],
    queries: &[&str],
    typed_params: &[DeclaredParam<'_>],
    allow_fragment: bool,
    raw: Option<&str>,
) -> Result<String, Refusal> {
    canonical_resolved(
        rows,
        params,
        queries,
        typed_params,
        &[],
        allow_fragment,
        raw,
    )
}

/// Canonicalize `raw` against a declared route table, preserving `#fragment` (`LLP 1209` D1).
pub fn canonical_with_fragment(
    rows: &[Declared<'_>],
    params: &[&str],
    queries: &[&str],
    raw: Option<&str>,
) -> Result<String, Refusal> {
    canonical_typed(rows, params, queries, &[], true, raw)
}

/// The canonical URL of `raw` under the table, or its refusal; `None` checks the table
/// alone and answers the empty string. `params` are the router's declared parameter
/// names and `queries` the table's query names. An unmatched URL is spelled by the
/// notfound row when there is one and the whole table reopens that spelling.
pub fn canonical(
    rows: &[Declared<'_>],
    params: &[&str],
    queries: &[&str],
    raw: Option<&str>,
) -> Result<String, Refusal> {
    with_table_typed(rows, params, queries, &[], |table, param_defs| match raw {
        Some(url) => spell_url(table, rows, param_defs, false, url),
        None => Ok(String::new()),
    })
}

/// Match a batch of URLs against a declared table built once, returning all matching route names
/// (including the declared `notfound` row name when present).
pub fn match_route_names(
    rows: &[Declared<'_>],
    params: &[&str],
    queries: &[&str],
    addresses: &BTreeSet<String>,
) -> Result<BTreeSet<String>, Refusal> {
    with_table_typed(rows, params, queries, &[], |table, _| {
        let fallback = rows.iter().find(|r| r.notfound).map(|r| r.name);
        Ok(table.match_route_names(addresses, fallback))
    })
}

impl Routes<'_> {
    /// Match route hints against this checked table, ignoring malformed addresses.
    pub fn match_route_names(
        &self,
        addresses: &BTreeSet<String>,
        fallback: Option<&str>,
    ) -> BTreeSet<String> {
        addresses
            .iter()
            .filter_map(|raw| match self.open(raw) {
                Ok(value) => Some(value.destination().route().to_owned()),
                Err(error) if error.reason == Reason::UnknownRoute => fallback.map(str::to_owned),
                Err(_) => None,
            })
            .collect()
    }
}

/// The refusal of a router whose parameter record is not the declared one.
pub fn undeclared() -> Refusal {
    refuse(
        Reason::Table,
        "router parameter declaration",
        "supply the router's typed Params record",
    )
}
