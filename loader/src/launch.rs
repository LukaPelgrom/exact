//! A launch row resolved at a launch URL (LLP 1162.000 D3, LLP 1240.002 D1–D2): the request
//! `Open` makes there, or nothing. Respects route-guard Hold suppression (`LLP 1212.001` D2),
//! encodes verified query-only GraphQL `POST` JSON bodies byte-identically to `engine/core-fetch`,
//! and keeps every function `#[inline]` so products with no launch rows compile none of it.
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use crate::Request;
use exact_plan::launch_set::{Launch, LaunchBody, LaunchRow, LaunchSet};
use exact_plan::{Plan, Value};
use exact_route::{Entry, Route, Router, Table};

#[inline]
fn push_hex(out: &mut String, b: u8, upper: bool) {
    let alpha = if upper { b'A' - 10 } else { b'a' - 10 };
    for n in [b >> 4, b & 0xF] {
        out.push(char::from(if n < 10 { b'0' + n } else { alpha + n }));
    }
}

/// Resolved launch-set requests for `url`, derived from an encoded plan.
#[inline]
pub fn requests(plan_bytes: &[u8], url: &str) -> Vec<Request> {
    requests_with::<true>(plan_bytes, url)
}

/// Like [`requests`], omitting route resolution when `ROUTED` is `false`.
#[inline]
pub fn requests_with<const ROUTED: bool>(plan_bytes: &[u8], url: &str) -> Vec<Request> {
    let Ok(plan) = Plan::decode(plan_bytes) else {
        return Vec::new();
    };
    let set: LaunchSet<String> = LaunchSet::derive(&plan);
    let path = url.find("://").map_or(url, |i| {
        url[i + 3..].find('/').map_or("/", |j| &url[i + 3 + j..])
    });
    let Some((entry, params, route_idx)) = (!set.rows.is_empty())
        .then(|| top::<ROUTED>(&plan, path))
        .flatten()
    else {
        return Vec::new();
    };
    set.rows
        .iter()
        .filter_map(|row| resolve_with::<ROUTED>(&plan, row, entry.as_ref(), &params, route_idx))
        .collect()
}

#[inline]
fn resource_id(plan: &Plan, name: &str) -> Option<u32> {
    plan.resources
        .iter()
        .position(|r| plan.str(r.name) == name)
        .map(|i| i as u32)
}

/// Whether `row` is safe to fire before the launch URL is known (`LLP 1240.002` D1/D3):
/// unconditional literal gate, all args literal, and never suppressed by any route guard.
#[inline]
pub fn guard_safe_pre_url(plan: &Plan, row: &LaunchRow) -> bool {
    if row.gate != Launch::Literal(Value::Bool(true))
        || !row.args.iter().all(|(_, a)| is_pure_literal(a))
    {
        return false;
    }
    if plan.route_guards.is_empty() {
        return true;
    }
    let Some(res) = resource_id(plan, &row.resource) else {
        return false;
    };
    // The compiler emits ancestors together with each route's own guard.
    // Group other plan producers' rows before taking the union per route.
    let mut guards = alloc::borrow::Cow::Borrowed(plan.route_guards.as_slice());
    if !guards.is_sorted_by_key(|g| g.route.0) {
        guards.to_mut().sort_unstable_by_key(|g| g.route.0);
    }
    guards.chunk_by(|a, b| a.route == b.route).all(|group| {
        group
            .iter()
            .any(|g| plan.route_guard_resource_ids(g).any(|id| id == res))
    })
}

#[inline]
fn is_pure_literal(t: &Launch) -> bool {
    match t {
        Launch::Literal(_) => true,
        Launch::Record(fields) => fields.iter().all(|(_, v)| is_pure_literal(v)),
        Launch::OptSome(inner) => is_pure_literal(inner),
        _ => false,
    }
}

/// The request `row` makes when `plan` opens `url`, or `None` when `Open` there would not.
#[inline]
pub fn resolve(plan: &Plan, row: &LaunchRow, url: &str) -> Option<Request> {
    let (entry, params, route_idx) = top::<true>(plan, url)?;
    resolve_with::<true>(plan, row, entry.as_ref(), &params, route_idx)
}

#[inline]
fn resolve_with<const ROUTED: bool>(
    plan: &Plan,
    row: &LaunchRow,
    entry: Option<&Entry>,
    params: &[String],
    route_idx: Option<usize>,
) -> Option<Request> {
    if ROUTED && route_idx.is_some_and(|r| !admitted_by_route_guards(plan, r, &row.resource)) {
        return None;
    }
    let value = |t| eval::<ROUTED>(t, entry, params);
    if value(&row.gate)? != Value::Bool(true) {
        return None;
    }
    let mut out = String::with_capacity(row.url.len());
    let (mut rest, mut scratch) = (row.url.as_str(), String::new());
    while let Some(open) = rest.find('{') {
        let close = open + rest[open..].find('}')?;
        let (_, arg) = row.args.iter().find(|(n, _)| *n == rest[open + 1..close])?;
        out.push_str(&rest[..open]);
        let val = value(arg)?;
        let text: &str = match &val {
            Value::Number(n) => {
                scratch.clear();
                exact_num::push_js(*n, &mut scratch);
                &scratch
            }
            Value::Bool(true) => "true",
            Value::Bool(false) => "false",
            v => v.as_str()?,
        };
        // RFC 6570 simple expansion: every byte but the unreserved, as `%XX`.
        for b in text.bytes() {
            if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
                out.push(char::from(b));
            } else {
                out.push('%');
                push_hex(&mut out, b, true);
            }
        }
        rest = &rest[close + 1..];
    }
    out.push_str(rest);
    let mut buf = String::new();
    match &row.body {
        LaunchBody::Empty => {}
        LaunchBody::Json => {
            buf.reserve(32 + row.args.len() * 16);
            write_fields_json::<ROUTED>(&row.args, entry, params, &mut buf)?;
        }
        LaunchBody::Graphql(doc) => {
            buf.reserve(doc.len() + 48 + row.args.len() * 16);
            buf.push_str("{\"query\":");
            write_json_string(doc, &mut buf);
            buf.push_str(",\"variables\":");
            write_fields_json::<ROUTED>(&row.args, entry, params, &mut buf)?;
            buf.push('}');
        }
    }
    let body = buf.into_bytes();
    let cacheable = (row.method == "GET" && body.is_empty())
        || (row.method == "POST" && matches!(row.body, LaunchBody::Graphql(_)));
    Some(Request {
        capability: (),
        target: row.resource.clone(),
        method: row.method.clone(),
        url: out,
        headers: row.headers.clone(),
        body,
        forced: false,
        cacheable,
    })
}

/// Route-guard Hold suppression matching `CoreEngine::open` and `web/src/route_requests.rs:76-97`.
#[inline]
fn admitted_by_route_guards(plan: &Plan, route: usize, resource: &str) -> bool {
    if plan.route_guards.is_empty() {
        return true;
    }
    let res = resource_id(plan, resource);
    let (mut guarded, mut cursor) = (false, Some(route));
    while let Some(r_idx) = cursor {
        for g in plan
            .route_guards
            .iter()
            .filter(|g| g.route.0 as usize == r_idx)
        {
            guarded = true;
            if plan.route_guard_resource_ids(g).any(|id| Some(id) == res) {
                return true;
            }
        }
        cursor = plan
            .routes
            .get(r_idx)
            .and_then(|r| r.parent.map(|p| p.0 as usize));
    }
    !guarded
}

/// The top route entry, its parameter record, and its matched route index when `plan` opens `url`.
#[inline]
fn top<const ROUTED: bool>(
    plan: &Plan,
    url: &str,
) -> Option<(Option<Entry>, Vec<String>, Option<usize>)> {
    if plan.router.is_none() {
        return (url == "/").then(|| (None, Vec::new(), None));
    }
    if !ROUTED {
        return None;
    }
    let table = Table {
        routes: plan
            .routes
            .iter()
            .map(|r| Route {
                name: plan.str(r.name).into(),
                pattern: plan.str(r.pattern).into(),
                parent: r.parent.map(|p| p.0 as usize),
                tab: r.tab,
                notfound: r.notfound,
                allowed_values: plan.route_static_pages(r),
            })
            .collect(),
    };
    let declared: Vec<_> = table
        .routes
        .iter()
        .map(|r| exact_location::Declared {
            name: &r.name,
            pattern: &r.pattern,
            parent: r.parent,
            tab: r.tab,
            notfound: r.notfound,
            pages: r
                .allowed_values
                .clone()
                .map(exact_location::StaticPages::new),
        })
        .collect();
    let names = table.param_names();
    let queries: Vec<_> = plan.query_params.iter().map(|q| plan.str(q.name)).collect();
    let location = exact_location::canonical(&declared, &names, &queries, Some(url)).ok()?;
    let router = match Router::launch_rooted(&table, &location) {
        (router, None) => router,
        (_, Some(_)) => Router::launch_rooted(&table, "/").0,
    };
    let entry = exact_route::top(&router)?;
    let route_idx = plan
        .routes
        .iter()
        .position(|r| !r.notfound && plan.str(r.name) == entry.name);
    let params = names
        .iter()
        .map(|n| entry.params.get(n).cloned().unwrap_or_default());
    Some((Some(entry.clone()), params.collect(), route_idx))
}

/// What `t` is at the top entry `entry` with the parameter record `params`.
#[inline]
fn eval<const ROUTED: bool>(t: &Launch, entry: Option<&Entry>, params: &[String]) -> Option<Value> {
    let bool = |t| match eval::<ROUTED>(t, entry, params)? {
        Value::Bool(b) => Some(b),
        _ => None,
    };
    Some(match t {
        Launch::Literal(v) => v.clone(),
        Launch::RouteName if ROUTED => Value::str(&entry?.name),
        Launch::Param(k) => Value::str(params.get(usize::from(*k))?),
        Launch::Query(q) if ROUTED => Value::str(&exact_route::search_param(entry?, q)),
        Launch::RouteName | Launch::Query(_) => return None,
        Launch::Eq(a, b) => {
            Value::Bool(eval::<ROUTED>(a, entry, params)? == eval::<ROUTED>(b, entry, params)?)
        }
        Launch::Not(a) => Value::Bool(!bool(a)?),
        Launch::If(c, a, b) => eval::<ROUTED>(if bool(c)? { a } else { b }, entry, params)?,
        Launch::Record(fields) => Value::record(
            fields
                .iter()
                .map(|(_, v)| eval::<ROUTED>(v, entry, params))
                .collect::<Option<Vec<_>>>()?,
        ),
        Launch::OptSome(inner) => Value::some(eval::<ROUTED>(inner, entry, params)?),
    })
}

#[inline]
fn write_fields_json<const ROUTED: bool>(
    fields: &[(String, Launch)],
    entry: Option<&Entry>,
    params: &[String],
    out: &mut String,
) -> Option<()> {
    out.push('{');
    let ordered = fields.windows(2).all(|w| w[0].0 < w[1].0);
    let mut idx: Vec<usize> = if ordered {
        Vec::new()
    } else {
        (0..fields.len()).collect()
    };
    idx.sort_unstable_by(|&a, &b| fields[a].0.cmp(&fields[b].0).then(a.cmp(&b)));
    let mut first = true;
    for pos in 0..fields.len() {
        let i = if ordered { pos } else { idx[pos] };
        if idx
            .get(pos + 1)
            .is_some_and(|&n| fields[n].0 == fields[i].0)
        {
            // Only the last value is sent, but a bad earlier value still refuses the row.
            let start = out.len();
            write_launch_json::<ROUTED>(&fields[i].1, entry, params, out)?;
            out.truncate(start);
            continue;
        }
        if !core::mem::take(&mut first) {
            out.push(',');
        }
        write_json_string(&fields[i].0, out);
        out.push(':');
        write_launch_json::<ROUTED>(&fields[i].1, entry, params, out)?;
    }
    out.push('}');
    Some(())
}

#[inline]
fn write_launch_json<const ROUTED: bool>(
    t: &Launch,
    entry: Option<&Entry>,
    params: &[String],
    out: &mut String,
) -> Option<()> {
    match t {
        Launch::Record(fields) => write_fields_json::<ROUTED>(fields, entry, params, out),
        Launch::OptSome(inner) => write_launch_json::<ROUTED>(inner, entry, params, out),
        Launch::If(c, a, b) => match eval::<ROUTED>(c, entry, params)? {
            Value::Bool(v) => {
                write_launch_json::<ROUTED>(if v { a } else { b }, entry, params, out)
            }
            _ => None,
        },
        _ => {
            let val = eval::<ROUTED>(t, entry, params)?;
            let mut cur = &val;
            while let Value::Option(Some(inner)) = cur {
                cur = inner;
            }
            match cur {
                Value::Option(None) => out.push_str("null"),
                Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
                Value::Number(n) if n.is_finite() => exact_num::push_js(*n, out),
                other => write_json_string(other.as_str()?, out),
            }
            Some(())
        }
    }
}

#[inline]
fn write_json_string(s: &str, out: &mut String) {
    out.push('"');
    let mut start = 0;
    for (i, &b) in s.as_bytes().iter().enumerate() {
        if b >= 0x20 && b != b'"' && b != b'\\' {
            continue;
        }
        out.push_str(&s[start..i]);
        match b {
            b'"' => out.push_str("\\\""),
            b'\\' => out.push_str("\\\\"),
            0x08 => out.push_str("\\b"),
            0x0C => out.push_str("\\f"),
            b'\n' => out.push_str("\\n"),
            b'\r' => out.push_str("\\r"),
            b'\t' => out.push_str("\\t"),
            _ => {
                out.push_str("\\u00");
                push_hex(out, b, false);
            }
        }
        start = i + 1;
    }
    out.push_str(&s[start..]);
    out.push('"');
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_derives_unconditional_get_from_encoded_plan() {
        let source = r#"
type Item = { id: string }

source fetchItems() -> Item[]:
  url "http://127.0.0.1:8787/items"

component App:
  resource items = fetchItems() as shape Item[] else empty()
  view:
    text "ok"
"#;
        let plan = contract::compile(source).expect("compile contract");
        let encoded = plan.encode();
        let reqs = requests(&encoded, "exact3:///");
        assert_eq!(reqs.len(), 1);
        assert_eq!(reqs[0].method, "GET");
        assert_eq!(reqs[0].url, "http://127.0.0.1:8787/items");
        assert!(reqs[0]
            .headers
            .iter()
            .any(|(k, v)| k.eq_ignore_ascii_case("accept") && v == "application/json"));
        assert!(requests(b"not a valid plan", "exact3:///").is_empty());
    }

    #[test]
    fn apps_shop_derives_readonly_graphql_home_post_matching_core_open() {
        use exact_core_engine::{CoreEngine, HostInputs};
        use exact_engine_api::{Engine, Measurement, Metrics, StyledPlatform, Viewport};
        struct Mono;
        impl StyledPlatform for Mono {
            fn measure(&self, r: &Measurement<'_>) -> Metrics {
                let len: usize = r.runs.iter().map(|run| run.text.chars().count()).sum();
                let size = r.runs.first().map_or(16., |run| run.style.font_size);
                Metrics {
                    width: len as f32 * size * 0.5,
                    height: size * 1.2,
                    baseline: size,
                }
            }
        }
        let shop =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../apps/shop/app.contract");
        let plan = contract::compile_path(&shop).expect("compile apps/shop");
        let encoded = plan.encode();
        let reqs = requests(&encoded, "exact3:///");
        assert_eq!(
            reqs.len(),
            1,
            "apps/shop must derive shopApi.home launch row"
        );
        assert_eq!(reqs[0].target, "homeRaw");
        assert_eq!(reqs[0].method, "POST");
        assert_eq!(reqs[0].url, "https://shop.example/api");
        assert!(!reqs[0].body.is_empty());

        // Verify byte-for-byte parity with CoreEngine::open("/")!
        let mut engine = CoreEngine::new(
            plan,
            1,
            HostInputs {
                viewport: Viewport {
                    width: 390.,
                    height: 844.,
                    font: 16.,
                },
                platform: Box::new(Mono),
                column: exact_kernel_style::style::metrics::column(),
            },
        )
        .expect("boot shop");
        engine.open("/").expect("open shop /");
        let open_work = engine.take_work();
        assert_eq!(open_work.len(), 1);
        assert_eq!(reqs[0].target, open_work[0].target);
        assert_eq!(reqs[0].method, open_work[0].method);
        assert_eq!(reqs[0].url, open_work[0].url);
        assert_eq!(reqs[0].headers, open_work[0].headers);
        assert_eq!(
            String::from_utf8_lossy(&reqs[0].body),
            String::from_utf8_lossy(&open_work[0].body)
        );
    }

    #[test]
    fn graphql_mutation_and_multi_op_post_refused_in_launch_set() {
        assert!(exact_plan::launch_set::is_readonly_graphql_document(
            "query Home { items { id } }"
        ));
        assert!(exact_plan::launch_set::is_readonly_graphql_document(
            "# header comment\n{ items { id } }"
        ));
        assert!(!exact_plan::launch_set::is_readonly_graphql_document(
            "mutation DoWrite { write }"
        ));
        assert!(!exact_plan::launch_set::is_readonly_graphql_document(
            "query A { id } mutation B { write }"
        ));
        assert!(!exact_plan::launch_set::is_readonly_graphql_document(
            "subscription Live { tick }"
        ));
    }
}
