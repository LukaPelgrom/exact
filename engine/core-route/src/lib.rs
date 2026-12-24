#![cfg_attr(exact_core_no_std, no_std)]
#![forbid(unsafe_code)]
//! The format's positional Router, Tab, Entry and Params values at the
//! boundary to the pure route operations.
extern crate alloc;
use alloc::borrow::{Cow, ToOwned};
use alloc::boxed::Box;
use alloc::collections::BTreeSet;
use alloc::rc::Rc;
use alloc::string::{String, ToString};
use alloc::sync::Arc;
use alloc::{format, vec, vec::Vec};
use core::cell::{Cell, RefCell};
use core::ops::Deref;
use exact_plan::{Items, Plan, RoutePresentation, Value};
pub use exact_route::{
    active_split_layout, compute_column_rects, encode_uri_component, open,
    project_stacks_for_viewport, project_stacks_with_presentation_requests, replace_entity, reset,
    top, ActiveSplitLayout, ColumnRect, Entry, HingeRect, Router, SplitSpec, StackPresentation,
    Table, ViewportGeometry, WidthClass, PLACEHOLDER_VISIT_BIT,
};
use exact_route::{loc, Tab};

/// Admit a document load or restore from outside the app on the web.
/// A fragment belongs to the browser and is not passed here; supply the path and query.
pub fn web_entry_url(plan: &Plan, raw: &str) -> Result<String, exact_location::Refusal> {
    let filtered = exact_location::web_entry_query(raw, |name| {
        plan.query_params.iter().any(|q| plan.str(q.name) == name)
    })?;
    canonical_url(plan, Some(&filtered))
}

/// Canonicalize a route URL against the plan's declared router table.
/// `None` validates the plan's table at construction; `Some` opens a URL.
pub fn canonical_url(plan: &Plan, raw: Option<&str>) -> Result<String, exact_location::Refusal> {
    use loc::{canonical_resolved, undeclared, Declared, Redirect};
    let mut ty = plan.slot(plan.router.ok_or_else(undeclared)?).ty;
    for name in ["tabs", "stack", "params"] {
        ty = plan
            .type_(ty)
            .fields
            .iter()
            .find_map(|id| {
                let f = plan.field(id);
                (plan.str(f.name) == name).then_some(f.ty)
            })
            .ok_or_else(undeclared)?;
        if name != "params" {
            ty = plan.type_(ty).elem.ok_or_else(undeclared)?;
        }
    }
    let params: Vec<_> = plan
        .type_(ty)
        .fields
        .iter()
        .map(|f| plan.str(plan.field(f).name))
        .collect();
    let queries: Vec<_> = plan.query_params.iter().map(|q| plan.str(q.name)).collect();
    let rows: Vec<_> = plan
        .routes
        .iter()
        .map(|r| Declared {
            name: plan.str(r.name),
            pattern: plan.str(r.pattern),
            parent: r.parent.map(|p| p.0 as usize),
            tab: r.tab,
            notfound: r.notfound,
            pages: plan.route_static_pages(r).map(loc::StaticPages::new),
        })
        .collect();
    let enums = enum_lists(plan);
    let typed: Vec<_> = typed_params(plan, &enums).collect();
    let maps: Vec<Vec<_>> = plan
        .redirects
        .iter()
        .map(|r| parse_param_map(plan.str(r.param_map)).collect())
        .collect();
    let redirects: Vec<_> = plan
        .redirects
        .iter()
        .zip(&maps)
        .filter_map(|(r, param_map)| {
            let target = plan.routes.get(r.to_route.0 as usize)?;
            Some(Redirect {
                from_pattern: plan.str(r.from_pattern),
                to_route: plan.str(target.name),
                param_map,
                status: r.status as u16,
            })
        })
        .collect();
    canonical_resolved(&rows, &params, &queries, &typed, &redirects, true, raw)
}

fn param_kind<'a>(
    kind: exact_plan::RouteParamKind,
    variants: &'a [&'a str],
) -> exact_location::Kind<'a> {
    use exact_location::Kind;
    match kind {
        exact_plan::RouteParamKind::Text => Kind::Text,
        exact_plan::RouteParamKind::SafeUint => Kind::SafeUint,
        exact_plan::RouteParamKind::SafeInt => Kind::SafeInt,
        exact_plan::RouteParamKind::Bool => Kind::Bool,
        exact_plan::RouteParamKind::Enum => Kind::Enum(variants),
    }
}

fn parse_param_map(raw: &str) -> impl Iterator<Item = (&str, &str)> {
    raw.split(',')
        .filter(|s| !s.is_empty())
        .filter_map(|p| p.split_once('='))
}

fn enum_lists(plan: &Plan) -> Vec<Vec<&str>> {
    plan.route_params
        .iter()
        .map(|p| match plan.str(p.enum_values) {
            "" => Vec::new(),
            r => r.split(',').collect(),
        })
        .collect()
}

fn typed_params<'a>(
    plan: &'a Plan,
    enums: &'a [Vec<&'a str>],
) -> impl Iterator<Item = loc::DeclaredParam<'a>> + 'a {
    plan.route_params.iter().zip(enums).map(|(p, v)| {
        let def = plan.str(p.default_value);
        loc::DeclaredParam {
            route_index: p.route.0 as usize,
            name: plan.str(p.name),
            kind: param_kind(p.kind, v),
            required: p.required,
            identity: p.identity,
            default_value: (!def.is_empty()).then_some(def),
        }
    })
}

/// Validate the open route patterns in a plan whose enumerated pages have already
/// been checked against their concrete output paths (LLP 1235 D1).
pub fn check_open_patterns(plan: &Plan) -> Result<(), exact_location::Refusal> {
    let enums = enum_lists(plan);
    let mut params = vec![Vec::new(); plan.routes.len()];
    for p in typed_params(plan, &enums) {
        let route = params.get_mut(p.route_index).ok_or_else(loc::undeclared)?;
        route.push(loc::Param {
            name: p.name,
            kind: p.kind,
            required: p.required,
        });
    }
    let patterns: Vec<_> = plan
        .routes
        .iter()
        .zip(&params)
        .filter(|(r, _)| !r.notfound && plan.str(r.pages) != exact_plan::STATIC_PAGES)
        .map(|(r, params)| loc::PathPattern {
            name: plan.str(r.name),
            pattern: plan.str(r.pattern),
            params,
        })
        .collect();
    loc::check_path_patterns(&patterns)
}

fn with_buf<T: Copy, const N: usize, R>(
    iter: impl ExactSizeIterator<Item = T>,
    fill: T,
    f: impl FnOnce(&[T]) -> R,
) -> R {
    let n = iter.len();
    if n > N {
        return f(&iter.collect::<Vec<_>>());
    }
    let mut a = [fill; N];
    for (slot, item) in a.iter_mut().zip(iter) {
        *slot = item;
    }
    f(&a[..n])
}

struct StoredRedirect {
    from_pattern: Box<str>,
    to_route: Box<str>,
    param_map: Box<[(Box<str>, Box<str>)]>,
    status: u16,
}

struct StoredTypedParam {
    route_index: usize,
    name: Box<str>,
    kind: exact_plan::RouteParamKind,
    enum_values: Box<[Box<str>]>,
    required: bool,
    identity: bool,
    default_value: Option<Box<str>>,
}

type DeclaredArgs<'a> = (
    &'a [loc::Declared<'a>],
    &'a [&'a str],
    &'a [&'a str],
    &'a [loc::DeclaredParam<'a>],
    &'a [loc::Redirect<'a>],
    &'a [loc::WindowPolicy],
);

/// What a plan's routes declare, checked once. Nothing writes it once built, so the
/// threads of one publication read one.
pub struct RouteTables {
    pub table: exact_route::CheckedTable,
    names: Vec<String>,
    param_order: Vec<usize>,
    queries: Vec<String>,
    typed_params: Vec<StoredTypedParam>,
    presentations: Vec<StackPresentation>,
    splits: Vec<SplitSpec>,
    window_policies: Vec<exact_route::loc::WindowPolicy>,
    detents: Vec<String>,
    identity_queries: Vec<String>,
    redirects: Vec<StoredRedirect>,
    plain_routes: Vec<bool>,
}

pub struct Routes {
    tables: Arc<RouteTables>,
    refused: Option<String>,
    rooted: bool,
    location_valid: Cell<bool>,
    /// The router value last read, one allocation, and what it read as. A turn reads its
    /// router once for the step, once for each admission, once for each `top` or `stack`
    /// a binding calls and once for the projection, and matches every visit each time.
    last: RefCell<Option<Read>>,
}
/// The selected tab's stack, and how many visits the tabs before it hold.
pub struct Selected<'a> {
    before: usize,
    stack: &'a [Value],
}
impl<'a> Selected<'a> {
    /// The visits over the one that `order` numbers among the visits of every tab, or none
    /// where it is not on this stack.
    pub fn over(&self, order: u32) -> Option<impl Iterator<Item = u64> + 'a> {
        let at = (order as usize).checked_sub(self.before)?;
        Some(self.stack.get(at + 1..)?.iter().filter_map(visit_id))
    }
}
/// A router value's reading and, once a caller has asked, its top visit's spelling.
struct Read {
    value: Value,
    router: Option<Rc<Router>>,
    spelling: Option<Option<String>>,
}
/// One record allocation: what it holds cannot have changed.
fn same(a: &Value, b: &Value) -> bool {
    matches!((a, b), (Value::Record(a), Value::Record(b)) if Items::ptr_eq(a, b))
}
pub fn route_table(p: &Plan) -> Table {
    Table {
        routes: p
            .routes
            .iter()
            .map(|r| exact_route::Route {
                name: p.str(r.name).into(),
                pattern: p.str(r.pattern).into(),
                parent: r.parent.map(|id| id.0 as usize),
                tab: r.tab,
                notfound: r.notfound,
                allowed_values: p.route_static_pages(r),
            })
            .collect(),
    }
}

impl Deref for Routes {
    type Target = RouteTables;
    fn deref(&self) -> &RouteTables {
        &self.tables
    }
}

impl Routes {
    pub fn new(p: &Plan) -> Result<Self, String> {
        Self::with_index(p, p.routes.len() > 4)
    }

    /// Routes with their own reading caches over tables other routes checked.
    pub fn sharing(tables: Arc<RouteTables>) -> Self {
        Self {
            tables,
            refused: None,
            rooted: false,
            location_valid: Cell::new(false),
            last: RefCell::new(None),
        }
    }

    pub fn tables(&self) -> &Arc<RouteTables> {
        &self.tables
    }

    pub fn with_index(p: &Plan, indexed: bool) -> Result<Self, String> {
        let table =
            exact_route::CheckedTable::new(route_table(p), indexed).map_err(|e| e.message)?;
        let names: Vec<String> = table.param_names().into_iter().map(str::to_owned).collect();
        let mut param_order: Vec<usize> = (0..names.len()).collect();
        param_order.sort_by(|&a, &b| names[a].cmp(&names[b]));
        let queries = p
            .query_params
            .iter()
            .map(|q| p.str(q.name).into())
            .collect();
        let mut typed_params = Vec::with_capacity(p.route_params.len());
        let mut identity_queries = Vec::new();
        // A plain spelling already matches the location codec. Every ancestor
        // must also accept the path without typing it or requiring a query.
        let mut node_plain: Vec<bool> = table
            .routes
            .iter()
            .map(|r| !r.notfound && r.allowed_values.is_none())
            .collect();
        for rp in &p.route_params {
            let (raw_enum, raw_default) = (p.str(rp.enum_values), p.str(rp.default_value));
            let name = p.str(rp.name);
            let ri = rp.route.0 as usize;
            if let Some(r) = table.routes.get(ri) {
                let in_path = r
                    .pattern
                    .split('/')
                    .any(|s| s.strip_prefix(':') == Some(name));
                if (in_path && rp.kind != exact_plan::RouteParamKind::Text)
                    || (!in_path && rp.required)
                {
                    node_plain[ri] = false;
                }
            }
            if rp.is_query && rp.identity && !identity_queries.iter().any(|n| n == name) {
                identity_queries.push(name.to_owned());
            }
            let enum_values = (!raw_enum.is_empty())
                .then(|| raw_enum.split(',').map(Box::from).collect())
                .unwrap_or_default();
            typed_params.push(StoredTypedParam {
                route_index: ri,
                name: Box::from(name),
                kind: rp.kind,
                enum_values,
                required: rp.required,
                identity: rp.identity,
                default_value: (!raw_default.is_empty()).then(|| Box::from(raw_default)),
            });
        }
        typed_params.sort_by_key(|tp| tp.route_index);
        let mut presentations = Vec::with_capacity(p.routes.len());
        let mut detents = Vec::with_capacity(p.routes.len());
        for r in &p.routes {
            presentations.push(match r.presentation {
                RoutePresentation::Push => StackPresentation::Push,
                RoutePresentation::Sheet => StackPresentation::Sheet,
                RoutePresentation::FullScreen => StackPresentation::FullScreen,
                RoutePresentation::ModalOnCompact => StackPresentation::ModalOnCompact,
            });
            detents.push(p.str(r.detents).to_owned());
        }
        let splits = p
            .route_splits
            .iter()
            .map(|s| SplitSpec {
                route: s.route.0 as usize,
                width: s.width,
                min_width: s.min_width,
            })
            .collect();
        let mut window_policies = alloc::vec![loc::WindowPolicy::Current; p.routes.len()];
        for w in &p.route_windows {
            if let Some(slot) = window_policies.get_mut(w.route.0 as usize) {
                *slot = loc::WindowPolicy::from_u32(w.policy);
            }
        }
        let redirects = p
            .redirects
            .iter()
            .filter_map(|rd| {
                let target = p.routes.get(rd.to_route.0 as usize)?;
                Some(StoredRedirect {
                    from_pattern: Box::from(p.str(rd.from_pattern)),
                    to_route: Box::from(p.str(target.name)),
                    param_map: parse_param_map(p.str(rd.param_map))
                        .map(|(d, s)| (Box::from(d), Box::from(s)))
                        .collect(),
                    status: rd.status as u16,
                })
            })
            .collect();
        let plain_routes = (0..table.routes.len())
            .map(|i| {
                let mut chain = core::iter::successors(Some(i), |&j| table.routes[j].parent);
                chain.by_ref().take(16).all(|j| node_plain[j]) && chain.next().is_none()
            })
            .collect();
        let routes = Self::sharing(Arc::new(RouteTables {
            table,
            names,
            param_order,
            queries,
            typed_params,
            presentations,
            splits,
            window_policies,
            detents,
            identity_queries,
            redirects,
            plain_routes,
        }));
        routes.check_shape(p)?;
        Ok(routes)
    }

    /// Declared route stack presentations in `table.routes` order (`LLP 1209` D2/D3).
    pub fn presentations(&self) -> &[StackPresentation] {
        &self.presentations
    }

    /// Static adaptive split definitions declared on parent routes (`LLP 1212.000` D2).
    pub fn splits(&self) -> &[SplitSpec] {
        &self.splits
    }

    /// Per-route inbound window targeting policies aligned with `table.routes` (`LLP 1212.000` D3).
    pub fn window_policies(&self) -> &[exact_route::loc::WindowPolicy] {
        &self.window_policies
    }

    fn typed_for(&self, r: usize) -> &[StoredTypedParam] {
        let lo = self.typed_params.partition_point(|tp| tp.route_index < r);
        let hi = self.typed_params[lo..].partition_point(|tp| tp.route_index == r);
        &self.typed_params[lo..lo + hi]
    }

    fn fast_plain(&self, raw: &str) -> Option<usize> {
        if !self.location_valid.get() || !is_fast_path(raw) {
            return None;
        }
        let idx = self.table.matches_pattern_index(raw)?;
        (*self.plain_routes.get(idx)?).then_some(idx)
    }

    fn with_redirects<T>(&self, f: impl FnOnce(&[loc::Redirect<'_>]) -> T) -> T {
        if self.redirects.is_empty() {
            return f(&[]);
        }
        let pairs: Vec<_> = self
            .redirects
            .iter()
            .flat_map(|r| r.param_map.iter().map(|(d, s)| (d.as_ref(), s.as_ref())))
            .collect();
        let mut cur = 0;
        let rules: Vec<_> = self
            .redirects
            .iter()
            .map(|r| {
                let s = cur;
                cur += r.param_map.len();
                loc::Redirect {
                    from_pattern: &r.from_pattern,
                    to_route: &r.to_route,
                    param_map: &pairs[s..cur],
                    status: r.status,
                }
            })
            .collect();
        f(&rules)
    }

    fn with_declared<T>(
        &self,
        subset: Option<&[usize]>,
        with_queries: bool,
        f: impl FnOnce(DeclaredArgs<'_>) -> T,
    ) -> T {
        let all: Vec<usize> =
            subset.map_or_else(|| (0..self.table.routes.len()).collect(), |_| Vec::new());
        let indices = subset.unwrap_or(&all);
        let enums: Vec<&str> = indices
            .iter()
            .flat_map(|&r| self.typed_for(r))
            .flat_map(|tp| tp.enum_values.iter().map(Box::as_ref))
            .collect();
        let (mut cur, mut typed) = (0, Vec::new());
        for (pos, &r) in indices.iter().enumerate() {
            for tp in self.typed_for(r) {
                let end = cur + tp.enum_values.len();
                typed.push(loc::DeclaredParam {
                    route_index: pos,
                    name: &tp.name,
                    kind: param_kind(tp.kind, &enums[cur..end]),
                    required: tp.required,
                    identity: tp.identity,
                    default_value: tp.default_value.as_deref(),
                });
                cur = end;
            }
        }
        let rows: Vec<_> = indices
            .iter()
            .map(|&idx| {
                let r = &self.table.routes[idx];
                let parent = r
                    .parent
                    .and_then(|p| subset.map_or(Some(p), |s| s.iter().position(|&x| x == p)));
                loc::Declared {
                    name: &r.name,
                    pattern: &r.pattern,
                    parent,
                    tab: r.tab,
                    notfound: r.notfound,
                    pages: r.allowed_values.clone().map(loc::StaticPages::new),
                }
            })
            .collect();
        let q_len = if with_queries { self.queries.len() } else { 0 };
        with_buf::<_, 32, _>(self.names.iter().map(String::as_str), "", |p| {
            with_buf::<_, 32, _>(self.queries[..q_len].iter().map(String::as_str), "", |q| {
                if let Some(s) = subset {
                    let pols = s
                        .iter()
                        .map(|&i| self.window_policies.get(i).copied().unwrap_or_default());
                    with_buf::<_, 16, _>(pols, loc::WindowPolicy::Current, |pol| {
                        f((&rows, p, q, &typed, &[], pol))
                    })
                } else {
                    self.with_redirects(|rd| f((&rows, p, q, &typed, rd, &self.window_policies)))
                }
            })
        })
    }

    /// Keep the HTTP status when resolving a declared redirect for a document load.
    pub fn web_request(&self, raw: &str) -> Result<(String, Option<u16>), loc::Refusal> {
        self.with_declared(None, true, |(r, p, q, t, rd, _)| {
            let url = loc::web_entry_query(raw, |name| q.contains(&name))?;
            let canonical = loc::canonical_resolved(r, p, q, t, rd, false, Some(&url))?;
            if !rd.is_empty() {
                let redirect = self.rewrite_redirect(raw)?;
                // A target outside its pages= set falls back to the original URL with notfound.
                if redirect.1.is_some() && self.table.matches_pattern_index(&redirect.0).is_some() {
                    // Location also forwards the external parameters filtered out above.
                    loc::split_query(raw)?;
                    return Ok(redirect);
                }
            }
            Ok((canonical, None))
        })
    }

    fn rewrite_redirect(&self, raw: &str) -> Result<(String, Option<u16>), loc::Refusal> {
        self.with_redirects(|rules| {
            loc::RedirectTable::rewrite(rules, raw, |name| {
                let i = self.table.index_named(name).ok_or_else(loc::undeclared)?;
                Ok(self.table.routes[i].pattern.as_str())
            })
        })
    }

    fn fast_chain<'a>(&self, raw: &'a str) -> Option<(Cow<'a, str>, [usize; 16], usize)> {
        if raw.contains("_context") || raw.contains("_outlet.") {
            return None;
        }
        let match_url = |s: &str| {
            let p = s.split(['#', '?']).next().unwrap_or("");
            is_fast_path(p)
                .then(|| self.table.matches_pattern_index(p))
                .flatten()
        };
        // Validated redirects are statically disjoint from every non-static-page route.
        let no_rd = self.redirects.is_empty();
        let direct =
            match_url(raw).filter(|&i| no_rd || self.table.routes[i].allowed_values.is_none());
        let (candidate, idx) = match direct {
            Some(idx) => (Cow::Borrowed(raw), idx),
            None if no_rd => return None,
            None => {
                let (out, _) = self.rewrite_redirect(raw).ok()?;
                let idx = match_url(&out)?;
                (Cow::Owned(out), idx)
            }
        };
        let (mut chain, mut len, mut cur) = ([0usize; 16], 0usize, Some(idx));
        while let Some(i) = cur {
            *chain.get_mut(len)? = i;
            len += 1;
            cur = self.table.routes[i].parent;
        }
        chain[..len].reverse();
        Some((candidate, chain, len))
    }

    fn eval_url<T>(
        &self,
        raw: &str,
        eval: impl Fn(DeclaredArgs<'_>, &str) -> Result<T, loc::Refusal>,
    ) -> Result<T, String> {
        if self.location_valid.get() {
            if let Some((url, chain, len)) = self.fast_chain(raw) {
                let has_q = url.contains('?');
                if let Ok(v) = self.with_declared(Some(&chain[..len]), has_q, |a| eval(a, &url)) {
                    return Ok(v);
                }
            }
        }
        // The first successful full lookup also validates the declarations. A
        // refused URL alone tells us nothing about the rest of the table.
        let value = self
            .with_declared(None, true, |args| eval(args, raw))
            .map_err(|e| e.to_string())?;
        self.location_valid.set(true);
        Ok(value)
    }

    /// Resolve static redirects and validate/canonicalize `raw` (`LLP 1212.000` D3 pre-commit check).
    pub fn canonical_url(&self, raw: &str) -> Result<String, String> {
        if self.fast_plain(raw).is_some() {
            return Ok(raw.to_owned());
        }
        self.eval_url(raw, |(r, p, q, t, rd, _), url| {
            loc::canonical_resolved(r, p, q, t, rd, true, Some(url))
        })
    }

    /// Compute canonical `targetContentIdentifier` for `raw` using the route's declared
    /// `window=` policy or an explicit `reuse_override` (`LLP 1212.000` D3).
    pub fn entity_key(
        &self,
        raw: &str,
        reuse_override: Option<bool>,
        webpage_origin: Option<&str>,
    ) -> Result<Option<String>, String> {
        if reuse_override == Some(false) {
            return Ok(None);
        }
        if let Some(idx) = self.fast_plain(raw) {
            use loc::WindowPolicy as P;
            let policy = (reuse_override == Some(true))
                .then_some(P::Reuse)
                .or_else(|| self.window_policies.get(idx).copied())
                .unwrap_or_default();
            let name = &self.table.routes[idx].name;
            let origin = webpage_origin.map(str::trim).filter(|s| !s.is_empty());
            return Ok(match policy {
                P::Current | P::New => None,
                P::Single => Some(format!("exact:route:{name}")),
                P::Reuse => Some(match origin {
                    Some(o) => format!("{}{raw}", o.trim_end_matches('/')),
                    None => format!("exact:entity:{name}:{raw}"),
                }),
            });
        }
        self.eval_url(raw, |(r, p, q, t, rd, policies), url| {
            if reuse_override == Some(true) {
                let reuse = loc::WindowPolicy::Reuse;
                loc::canonical_entity_key_for_policy(r, p, q, t, rd, reuse, webpage_origin, url)
            } else {
                loc::canonical_entity_key(r, p, q, t, rd, policies, webpage_origin, url)
            }
        })
    }

    /// Declared static sheet detents string for route index `route_idx` (`LLP 1209` D3).
    pub fn detents(&self, route_idx: usize) -> &str {
        self.detents.get(route_idx).map_or("", String::as_str)
    }

    /// Query parameter names declared as entity-identity keys for `replace_entity` (`LLP 1209` D1/D2).
    pub fn identity_queries(&self) -> &[String] {
        &self.identity_queries
    }

    /// Resolve single-hop static redirects through `exact_location::RedirectTable`
    /// (decoding, `.`/`..` refusal, escaping, and typed canonicalization; LLP 1212 D1).
    pub fn resolve_redirect(&self, raw: &str) -> String {
        if self.redirects.is_empty() {
            return raw.to_owned();
        }
        self.canonical_url(raw).unwrap_or_else(|_| raw.to_owned())
    }
    fn check_shape(&self, p: &Plan) -> Result<(), String> {
        use exact_plan::TypeKind::{List, Number, Record, String as Str};
        fn rec<S: AsRef<str>>(
            p: &Plan,
            id: exact_plan::TypesId,
            name: &str,
            keys: &[S],
        ) -> Option<exact_plan::FieldsRange> {
            let r = p.type_(id);
            let ok =
                r.kind == Record && p.str(r.name) == name && r.fields.len as usize == keys.len();
            (ok && r
                .fields
                .iter()
                .zip(keys)
                .all(|(f, k)| p.str(p.field(f).name) == k.as_ref()))
            .then_some(r.fields)
        }
        let ft = |r: exact_plan::FieldsRange, i| p.field(exact_plan::FieldsId(r.start + i)).ty;
        let list = |id| {
            let row = p.type_(id);
            (row.kind == List).then_some(row.elem).flatten()
        };
        let ok = (|| -> Option<()> {
            let r = rec(p, p.slot(p.router?).ty, "Router", &["tab", "tabs", "next"])?;
            let t = rec(p, list(ft(r, 1))?, "Tab", &["name", "stack"])?;
            let e = rec(
                p,
                list(ft(t, 1))?,
                "Entry",
                &["id", "name", "url", "tab", "params", "fragment"],
            )?;
            let pr = rec(p, ft(e, 4), "Params", &self.names)?;
            (p.type_(ft(r, 2)).kind == Number
                && p.type_(ft(e, 0)).kind == Number
                && pr
                    .iter()
                    .map(|f| p.field(f).ty)
                    .chain([ft(r, 0), ft(t, 0), ft(e, 1), ft(e, 2), ft(e, 3), ft(e, 5)])
                    .all(|id| p.type_(id).kind == Str))
            .then_some(())
        })();
        ok.ok_or_else(|| {
            "router slot requires the declared Router, Tab, Entry and Params shapes".into()
        })
    }
    /// A refused location boots `/` and is journaled, as the runner does.
    pub fn from_launch(p: &Plan, location: &str) -> Result<(Self, Value), String> {
        Self::boot(p, location, false)
    }
    /// Boot a secondary window rooted solely at `location`, without ancestor or sibling
    /// tab history (`LLP 1212.000` D3, `LLP 1212.003` D1).
    pub fn from_launch_rooted(p: &Plan, location: &str) -> Result<(Self, Value), String> {
        Self::boot(p, location, true)
    }
    /// Read visits under the same stack rules as the window that owns them.
    pub fn for_window(p: &Plan, rooted: bool) -> Result<Self, String> {
        let mut routes = Self::new(p)?;
        routes.rooted = rooted;
        Ok(routes)
    }
    fn boot(p: &Plan, location: &str, rooted: bool) -> Result<(Self, Value), String> {
        let mut routes = Self::for_window(p, rooted)?;
        let initial = routes.open_initial(location, rooted).or_else(|message| {
            routes.refused = Some(format!("router launch refused: {message}"));
            routes.open_initial("/", rooted)
        })?;
        Ok((routes, initial))
    }
    pub fn launch_refusal(&self) -> Option<&str> {
        self.refused.as_deref()
    }
    pub fn launch(&self, location: &str) -> Result<Value, String> {
        self.open_initial(location, false)
    }
    pub fn launch_rooted(&self, location: &str) -> Result<Value, String> {
        self.open_initial(location, true)
    }
    fn open_initial(&self, location: &str, rooted: bool) -> Result<Value, String> {
        let resolved = self.resolve_redirect(location);
        let (router, refusal) = self.table.launch(&resolved, rooted);
        match refusal {
            None => Ok(self.value(&router)),
            Some(e) => Err(e.message),
        }
    }
    pub fn value(&self, r: &Router) -> Value {
        let tabs = collect_items(r.tabs.iter().map(|t| {
            let stack = collect_items(t.stack.iter().map(|e| self.entry_value(e)));
            Value::Record(Items::from([Value::str(&t.name), Value::List(stack)]))
        }));
        Value::Record(Items::from([
            Value::str(&r.tab),
            Value::List(tabs),
            Value::Number(r.next as f64),
        ]))
    }
    pub fn entry_value(&self, e: &Entry) -> Value {
        let params = collect_items(
            self.names
                .iter()
                .map(|n| Value::str(e.params.get(n).map_or("", String::as_str))),
        );
        Value::Record(Items::from([
            Value::Number(e.id as f64),
            Value::str(&e.name),
            Value::str(&e.url),
            Value::str(&e.tab),
            Value::Record(params),
            Value::str(&e.fragment),
        ]))
    }
    pub fn entry(&self, value: &Value) -> Option<Entry> {
        let [id, name, url, tab, params, fragment] = fields(value)? else {
            return None;
        };
        let values = fields(params)?;
        if values.len() != self.names.len() {
            return None;
        }
        let mut params = exact_route::Params::with_capacity(self.names.len());
        for &i in &self.param_order {
            params.insert(self.names[i].clone(), values[i].as_str()?.into());
        }
        Some(Entry {
            id: integer(id)?,
            name: name.as_str()?.into(),
            url: url.as_str()?.into(),
            tab: tab.as_str()?.into(),
            params,
            fragment: fragment.as_str()?.into(),
        })
    }
    fn router_rc(&self, value: &Value) -> Option<Rc<Router>> {
        let last = self.last.borrow();
        if let Some(read) = last.as_ref().filter(|r| same(&r.value, value)) {
            return read.router.clone();
        }
        drop(last);
        let router = self.read(value).map(Rc::new);
        if matches!(value, Value::Record(_)) {
            *self.last.borrow_mut() = Some(Read {
                value: value.clone(),
                router: router.clone(),
                spelling: None,
            });
        }
        router
    }
    pub fn router(&self, value: &Value) -> Option<Router> {
        self.router_rc(value).map(|r| (*r).clone())
    }
    /// A router value's selected tab, read where the value holds it: none where the tab is
    /// not a declared one. `read` is told each declaration read.
    pub fn selected<'a>(&self, value: &'a Value, read: impl Fn()) -> Option<Selected<'a>> {
        let (tab, tabs, _) = router_fields(value)?;
        let declared = |route: &exact_route::Route| {
            read();
            route.tab && route.name == tab
        };
        self.table.routes.iter().any(declared).then_some(())?;
        let mut before = 0;
        for held in tabs {
            let (name, stack) = tab_fields(held)?;
            if name == tab {
                return Some(Selected { before, stack });
            }
            before += stack.len();
        }
        None
    }
    /// Only a retained secondary root can return to the first tab without a pop.
    pub fn tab_return<'a>(&'a self, value: &Value) -> Option<(u64, &'a str)> {
        (!self.rooted).then_some(())?;
        let first = self.table.routes.iter().find(|r| r.tab)?.name.as_str();
        let [only] = self.selected(value, || {})?.stack else {
            return None;
        };
        let [id, name, _, tab, ..] = fields(only)? else {
            return None;
        };
        (name.as_str()? == tab.as_str()? && tab.as_str()? != first).then_some((integer(id)?, first))
    }

    fn current_stack(value: &Value) -> Option<&[Value]> {
        let (tab, tabs, _) = router_fields(value)?;
        tabs.iter()
            .filter_map(tab_fields)
            .find_map(|(name, stack)| (tab == name).then_some(stack))
    }
    /// Read the selected visit without cloning the router on every drag update.
    pub fn top_visit(&self, value: &Value) -> Option<u64> {
        visit_id(Self::current_stack(value)?.last()?)
    }

    /// Borrowed visit id at the top of the selected stack when its depth exceeds 1,
    /// matching `exact_route::back()` without cloning the router value.
    pub fn back_top_visit(&self, value: &Value) -> Option<u64> {
        let stack = Self::current_stack(value)?;
        (stack.len() > 1).then(|| visit_id(stack.last()?)).flatten()
    }
    /// Borrowed visit ids removed by `CoreEngine::back` on the selected stack, matching
    /// `exact_route::back` (top entry when depth > 1) or `exact_route::dismiss_group`
    /// when `dismiss_root` names a live inspector's detail root above the tab root.
    pub fn back_popped_visits(&self, value: &Value, dismiss_root: Option<u64>) -> Vec<u64> {
        let Some(stack) = Self::current_stack(value) else {
            return Vec::new();
        };
        let start = match dismiss_root {
            Some(root) => match stack.iter().rposition(|e| visit_id(e) == Some(root)) {
                Some(pos) if pos > 0 => pos,
                _ => return Vec::new(),
            },
            None if stack.len() > 1 => stack.len() - 1,
            None => return Vec::new(),
        };
        stack[start..].iter().filter_map(visit_id).collect()
    }
    /// The spelling `spell` gives a router value's reading, `None` for a value that reads
    /// as no router. `spell` is a function of the router alone, so the value last read
    /// keeps what it gave.
    pub fn spelled(
        &self,
        value: &Value,
        spell: impl FnOnce(&Router) -> Option<String>,
    ) -> Option<Option<String>> {
        let last = self.last.borrow();
        if let Some(read) = last.as_ref().filter(|r| same(&r.value, value)) {
            if let Some(spelling) = &read.spelling {
                return Some(spelling.clone());
            }
            read.router.as_ref()?;
        }
        drop(last);
        let router = self.router_rc(value)?;
        let spelling = spell(&router);
        let mut last = self.last.borrow_mut();
        if let Some(read) = last.as_mut().filter(|r| same(&r.value, value)) {
            read.spelling = Some(spelling.clone());
        }
        Some(spelling)
    }
    fn read(&self, value: &Value) -> Option<Router> {
        let (tab, raw_tabs, next) = router_fields(value)?;
        let next = integer(next)?;
        const SMALL: usize = 32;
        let (mut names, mut ids, mut total, mut seen) =
            (BTreeSet::new(), [0; SMALL], 0, BTreeSet::new());
        let mut tabs = Vec::<Tab>::with_capacity(raw_tabs.len());
        for value in raw_tabs.iter() {
            let (name, entries) = tab_fields(value)?;
            let duplicate = if raw_tabs.len() <= SMALL {
                tabs.iter().any(|t| t.name == name)
            } else {
                !names.insert(name)
            };
            if duplicate {
                return None;
            }
            let mut stack = Vec::<Entry>::with_capacity(entries.len());
            for v in entries.iter() {
                let [id, entry_name, url_v, entry_tab, params_v, fragment] = fields(v)? else {
                    return None;
                };
                let id = integer(id)?;
                if entry_tab.as_str()? != name || id >= next {
                    return None;
                }
                if total < SMALL {
                    if ids[..total].contains(&id) {
                        return None;
                    }
                    ids[total] = id;
                } else {
                    if total == SMALL {
                        seen.extend(ids);
                    }
                    if total >= 1 << 31 || !seen.insert(id) {
                        return None;
                    }
                }
                total += 1;
                let (url, values) = (url_v.as_str()?, fields(params_v)?);
                if values.len() != self.names.len()
                    || (!exact_route::is_canonical(url) && exact_route::canonical(url) != url)
                {
                    return None;
                }
                let m = self.table.matches_canonical(url)?;
                if m.name != entry_name.as_str()? || m.params.len() != self.names.len() {
                    return None;
                }
                for ((mk, mv), &i) in m.params.iter().zip(&self.param_order) {
                    if mk != &self.names[i] || values[i].as_str()? != mv {
                        return None;
                    }
                }
                stack.push(Entry {
                    id,
                    name: m.name,
                    url: url.into(),
                    tab: name.into(),
                    params: m.params,
                    fragment: fragment.as_str()?.into(),
                });
            }
            if !stack.first().is_some_and(|e| e.name == name || self.rooted) {
                return None;
            }
            tabs.push(Tab {
                name: name.into(),
                stack,
            });
        }
        let r = Router {
            tab: tab.into(),
            tabs,
            next,
        };
        exact_route::top(&r).is_some().then_some(r)
    }
}
// The route index compares encoded segments, while location decodes before
// checking page membership. Only narrow the table for unambiguous spellings.
fn is_fast_path(path: &str) -> bool {
    path.starts_with('/')
        && !path.contains("//")
        && (path.len() == 1 || !path.ends_with('/'))
        && !path.split('/').any(|s| s == "." || s == "..")
        && path
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'-' | b'_' | b'.' | b'~'))
}
fn collect_items(mut it: impl ExactSizeIterator<Item = Value>) -> Items {
    let n = it.len();
    let mut next = || it.next().unwrap();
    match n {
        0 => Items::default(),
        1 => Items::from([next()]),
        2 => Items::from([next(), next()]),
        3 => Items::from([next(), next(), next()]),
        4 => Items::from([next(), next(), next(), next()]),
        _ => Items::from(it.collect::<Vec<_>>()),
    }
}
fn router_fields(value: &Value) -> Option<(&str, &[Value], &Value)> {
    let [tab, Value::List(tabs), next] = fields(value)? else {
        return None;
    };
    Some((tab.as_str()?, tabs, next))
}
fn tab_fields(value: &Value) -> Option<(&str, &[Value])> {
    let [name, Value::List(stack)] = fields(value)? else {
        return None;
    };
    Some((name.as_str()?, stack))
}
/// The stable visit key of a routed entry.
pub fn visit_id(value: &Value) -> Option<u64> {
    fields(value)?.first().and_then(integer)
}
fn fields(value: &Value) -> Option<&[Value]> {
    match value {
        Value::Record(v) => Some(v),
        _ => None,
    }
}
fn integer(value: &Value) -> Option<u64> {
    let n = value.as_number()?;
    ((0.0..=9_007_199_254_740_991.).contains(&n) && (n as u64) as f64 == n).then_some(n as u64)
}
