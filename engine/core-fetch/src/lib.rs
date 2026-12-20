//! The declared HTTP source link for format-6 plans.
#![forbid(unsafe_code)]

use exact_core_data::{Answer, Failure, FetchLink, HttpRequest};
use exact_js_value::{PlanShapes, Shape};

mod select;
use exact_plan::{FetchesRow, Plan, TypesId, Value};
pub use select::paged::{
    decode_bound_paged, decode_bound_paged_spelled, normalized_request_url, DecodedPage,
    PageFailure, PageReply,
};
pub use select::Counts;
use serde_json::Value as Json;

pub const FETCHES: FetchLink = FetchLink {
    request,
    page: None,
    reply,
    failure: None,
};
pub const FAILURE_RECORDS: FetchLink = FetchLink {
    failure: Some(&exact_core_data::FetchFailures {
        decode: failure,
        http_reason: |_, _, body| exact_js_value::declared::http_reason(body),
    }),
    ..FETCHES
};
pub const REFUSAL_FIELDS: FetchLink = FetchLink {
    failure: Some(&exact_core_data::FetchFailures {
        decode: failure,
        http_reason: exact_js_value::declared::http_refusal,
    }),
    ..FETCHES
};

fn failure(plan: &Plan, row: &FetchesRow, ty: TypesId, body: &[u8]) -> exact_core_data::Failure {
    use exact_core_data::Failure;
    use exact_js_value::declared::{project, Error};
    match project(plan, row, ty, body) {
        Err(Error::Shape(message)) => Failure::new("shape", &message, ""),
        Err(Error::Data(message, reason)) => Failure::new("error", &message, &reason),
        Err(Error::Unavailable(message)) => Failure::new("error", &message, ""),
        Ok(_) => Failure::unspecified(),
    }
}

fn request(
    plan: &Plan,
    row: &FetchesRow,
    args: &[Value],
    seal: Option<&str>,
) -> Result<HttpRequest, Failure> {
    let source = plan.str(plan.sources[row.source.0 as usize].name);
    if plan.str(row.origin) == Plan::SERVING_ORIGIN {
        return Err(Failure::new(
            "refused",
            &format!("{source}: {}", Plan::MISSING_SERVING_ORIGIN),
            "",
        ));
    }
    let push_arg = |name: &str, url_encode: bool, out: &mut String| -> Option<()> {
        let pos = plan
            .fetch_parts(row.params)
            .position(|(field, _)| field == name)?;
        match args.get(pos)? {
            Value::Number(n) => {
                let start = out.len();
                exact_num::push_js(*n, out);
                if url_encode && out.as_bytes()[start..].contains(&b'+') {
                    let s = out.split_off(start);
                    encode_into(&s, out);
                }
            }
            Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
            value if url_encode => encode_into(value.as_str()?, out),
            value => out.push_str(value.as_str()?),
        }
        Some(())
    };
    let url =
        expand(plan.str(row.url), |name, out| push_arg(name, true, out)).ok_or_else(|| {
            Failure::new(
                "error",
                &format!("{source}: an argument its URL names is not text"),
                "",
            )
        })?;
    let mut headers = Vec::with_capacity(plan.fetch_parts(row.headers).size_hint().0 + 2);
    for (name, expression) in plan.fetch_parts(row.headers) {
        let value = expand(expression, |part, out| match part.strip_prefix("secret:") {
            Some(secret_name) => {
                out.push('\u{1}');
                out.push_str(seal?);
                out.push_str(secret_name);
                out.push('\u{1}');
                Some(())
            }
            None => push_arg(part, false, out),
        })
        .ok_or_else(|| Failure::new("refused", &format!("{source}: the kept secret `` its header `{name}` names is absent or not granted, so nothing was sent"), ""))?;
        if value.contains(['\r', '\n', '\0']) {
            return Err(Failure::new(
                "error",
                &format!("{source}: the header `{name}` would have a line break"),
                "",
            ));
        }
        headers.push((name.to_owned(), value));
    }
    fn default_header(headers: &mut Vec<(String, String)>, key: &str) {
        if !headers
            .iter()
            .any(|(name, _)| name.eq_ignore_ascii_case(key))
        {
            headers.push((key.to_owned(), "application/json".into()));
        }
    }
    default_header(&mut headers, "Accept");
    let mut body = Vec::new();
    let encoding = plan.str(row.body);
    if !encoding.is_empty() {
        let signature = &plan.sources[row.source.0 as usize];
        let mut shapes = PlanShapes::new(plan);
        let mut vars = Vec::with_capacity(args.len().min(row.params.len as usize));
        for ((name, _), (arg, ty)) in plan
            .fetch_parts(row.params)
            .zip(args.iter().zip(signature.params.iter()))
        {
            let shape = shapes
                .shape(plan.source_param(ty).ty)
                .map_err(|why| Failure::new("error", &why, ""))?;
            let val = exact_js_value::to_json(arg, &shape)
                .map_err(|why| Failure::new("error", &format!("{source}: `{name}`: {why}"), ""))?;
            vars.push((name, val));
        }
        if vars.windows(2).any(|w| w[0].0 >= w[1].0) {
            vars.sort_by_key(|(k, _)| *k);
            vars.dedup_by(|later, kept| {
                if later.0 != kept.0 {
                    return false;
                }
                std::mem::swap(&mut later.1, &mut kept.1);
                true
            });
        }
        let mut num = String::new();
        let graphql = encoding == "graphql";
        let doc = if graphql { plan.str(row.document) } else { "" };
        body.reserve(doc.len() + 32 + vars.len() * 24);
        if graphql {
            body.extend_from_slice(b"{\"query\":");
            serde_json::to_writer(&mut body, doc).expect("encode query");
            body.extend_from_slice(b",\"variables\":");
        }
        encode_entries(vars.iter().map(|(k, v)| (*k, v)), &mut body, &mut num);
        if graphql {
            body.push(b'}');
        }
        default_header(&mut headers, "Content-Type");
    }
    Ok(HttpRequest {
        method: plan.str(row.method).to_owned(),
        url,
        headers,
        body,
    })
}

fn expand(template: &str, fill: impl Fn(&str, &mut String) -> Option<()>) -> Option<String> {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some((text, argument)) = rest.split_once('{') {
        out.push_str(text);
        let (name, tail) = argument.split_once('}')?;
        fill(name, &mut out)?;
        rest = tail;
    }
    out.push_str(rest);
    Some(out)
}

pub(crate) fn encode_into(text: &str, out: &mut String) {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    out.reserve(text.len());
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(b));
        } else {
            out.push('%');
            out.push(HEX[(b >> 4) as usize] as char);
            out.push(HEX[(b & 0x0f) as usize] as char);
        }
    }
}

fn encode_entries<'a>(
    entries: impl Iterator<Item = (&'a str, &'a Json)>,
    out: &mut Vec<u8>,
    num: &mut String,
) {
    out.push(b'{');
    for (i, (key, value)) in entries.enumerate() {
        if i > 0 {
            out.push(b',');
        }
        serde_json::to_writer(&mut *out, key).expect("encode an object key");
        out.push(b':');
        encode_json(value, out, num);
    }
    out.push(b'}');
}

fn encode_json(json: &Json, out: &mut Vec<u8>, num: &mut String) {
    match json {
        Json::Number(n) => {
            num.clear();
            exact_num::push_js(n.as_f64().expect("JSON number"), num);
            out.extend_from_slice(num.as_bytes());
        }
        Json::Array(values) => {
            out.push(b'[');
            for (i, value) in values.iter().enumerate() {
                if i > 0 {
                    out.push(b',');
                }
                encode_json(value, out, num);
            }
            out.push(b']');
        }
        Json::Object(fields) => {
            encode_entries(fields.iter().map(|(k, v)| (k.as_str(), v)), out, num)
        }
        scalar => serde_json::to_writer(out, scalar).expect("write JSON to memory"),
    }
}

pub const fn with_pages(link: FetchLink) -> FetchLink {
    FetchLink {
        page: Some(if link.failure.is_some() {
            page::<true>
        } else {
            page::<false>
        }),
        ..link
    }
}

fn page<const REPORT: bool>(
    plan: &Plan,
    row: &FetchesRow,
    ty: TypesId,
    body: &[u8],
    budget: (u64, usize),
) -> Answer {
    let left = std::cell::Cell::new(Ok(budget));
    let (value, _) = with_selection(plan, row, ty, None, |sel| {
        select::select_with(
            body,
            sel,
            select::Page {
                plan,
                ty,
                left: &left,
            },
        )
    });
    let source = || plan.str(plan.sources[row.source.0 as usize].name);
    let shape = |why: String| Failure::new("shape", &format!("{}: {why}", source()), "");
    match (left.get(), value) {
        (Err(select::Limit::Aggregate), _) => Err(Failure::page_limit()),
        (Ok(_), Some(v)) if v.conforms(plan, ty) => Ok(v),
        _ if !REPORT => Err(Failure::unspecified()),
        (Err(select::Limit::List(maximum)), _) => Err(shape(format!(
            "list exceeds the declared maximum {maximum}"
        ))),
        (Ok(_), Some(v)) => Err(shape(exact_plan::mismatch(plan, &v, ty))),
        (Ok(_), None) => {
            use exact_js_value::declared::{graphql_error, pointer};
            let json: Json = serde_json::from_slice(body).map_err(|e| {
                Failure::new(
                    "error",
                    &format!("{}: the reply is not JSON: {e}", source()),
                    "",
                )
            })?;
            if plan.str(row.body) == "graphql" {
                if let Some((message, code)) = graphql_error(&json) {
                    return Err(Failure::new(
                        "error",
                        &format!("{}: {message}", source()),
                        &code,
                    ));
                }
            }
            let path = plan.str(row.pointer);
            Err(shape(if pointer(&json, path).is_none() {
                format!("the reply has nothing at `{path}`")
            } else {
                format!("the reply does not match {}", plan.str(plan.type_(ty).name))
            }))
        }
    }
}

fn reply(
    plan: &Plan,
    row: &FetchesRow,
    ty: TypesId,
    body: &[u8],
    held: Option<&Value>,
) -> Option<Value> {
    decode(plan, row, ty, body, held).0
}

/// The reply projected against the destination type, with the work it took. What it
/// leaves equal to `held` is `held`'s own allocation; a value shared with `held` already
/// conforms.
pub fn decode(
    plan: &Plan,
    row: &FetchesRow,
    ty: TypesId,
    body: &[u8],
    held: Option<&Value>,
) -> (Option<Value>, select::Counts) {
    let (value, counts) = selected::<select::Converted>(plan, row, ty, body, held);
    (
        value.filter(|v| listed::conforming(plan, ty, v, held, None).is_some()),
        counts,
    )
}

/// The reply projected against the destination type for a reply bound to a collection,
/// with the work it took: [`decode`] with each selected `number` handed over as a string
/// holding its lexeme exactly as the body spells it (`1e3`, `-0`, `12.50`,
/// `9007199254740993`), for the store's converter to apply the number rules. The lexeme
/// has passed the JSON number grammar and nothing more, so one no `f64` holds (`1e400`)
/// is handed over, not refused; a number the type does not select is validated as
/// [`decode`] validates it, so a document `decode` refuses is refused here too. A bound
/// reply is compared in the store, so nothing here reads a held value. Where a member is
/// duplicated and its first list fails on a type error, that list's remaining elements
/// are validated as ignored, so their order decides the reply: `[false,1e400]` is
/// refused and `[1e400,false]` is not.
pub fn decode_bound(
    plan: &Plan,
    row: &FetchesRow,
    ty: TypesId,
    body: &[u8],
) -> (Option<Value>, select::Counts) {
    let (value, _, counts) = decode_bound_flat(plan, row, ty, body);
    (value, counts)
}

/// As [`decode_bound`], with the first shape refusal in the selected flat list.
pub fn decode_bound_flat(
    plan: &Plan,
    row: &FetchesRow,
    ty: TypesId,
    body: &[u8],
) -> (Option<Value>, Option<MappedFieldFailure>, select::Counts) {
    let mut failure = None;
    let (value, counts) = with_selection(plan, row, ty, None, |sel| {
        select::select_spelled_by(body, sel, &mut failure, select::Whole)
    });
    let value = value.filter(|v| select::conforms_spelled(plan, ty, v));
    (value, failure, counts)
}

/// The kind mismatch found at a declared field's path.
/// Its row and field places are zero-based.
pub use select::MappedFieldFailure;

/// Project a list with one RFC 6901 pointer per field. An empty entry uses the field name.
pub fn decode_bound_mapped(
    plan: &Plan,
    row: &FetchesRow,
    ty: TypesId,
    field_pointers: &[String],
    body: &[u8],
) -> (Option<Result<Value, MappedFieldFailure>>, select::Counts) {
    let (value, counts) = with_selection(plan, row, ty, None, |sel| {
        select::select_mapped(body, sel, field_pointers)
    });
    (
        value.filter(|v| {
            v.as_ref()
                .map_or(true, |v| select::conforms_spelled(plan, ty, v))
        }),
        counts,
    )
}

/// The reply at the row's pointer as the type selects it, each number as `P` reads it.
#[inline(always)]
fn selected<P: select::Numbers + Default>(
    plan: &Plan,
    row: &FetchesRow,
    ty: TypesId,
    body: &[u8],
    held: Option<&Value>,
) -> (Option<Value>, select::Counts) {
    with_selection(plan, row, ty, held, |sel| select::select::<P>(body, sel))
}

#[inline(always)]
fn with_selection<T, U: Default>(
    plan: &Plan,
    row: &FetchesRow,
    ty: TypesId,
    held: Option<&Value>,
    f: impl FnOnce(&select::Selection<'_>) -> (Option<T>, U),
) -> (Option<T>, U) {
    let refused = (None, U::default());
    let Ok(shape) = Shape::from_plan(plan, ty) else {
        return refused;
    };
    let path = plan.str(row.pointer);
    let pointer: Vec<String> = if path.is_empty() {
        Vec::new()
    } else {
        let Some(tokens) = path.strip_prefix('/') else {
            return refused;
        };
        tokens
            .split('/')
            .map(|t| exact_js_value::declared::pointer_token(t).into_owned())
            .collect()
    };
    let selection = select::Selection {
        pointer: &pointer,
        shape: &shape,
        errors: plan.str(row.body) == "graphql",
        held,
        #[cfg(test)]
        repeat: false,
    };
    f(&selection)
}

mod listed;
pub use listed::{listed, listing};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_host_without_a_serving_origin_explains_the_missing_grant() {
        let source = r#"source load() -> string:
  url "/api/text"
  origin serving
component App:
  resource answer = load() as shape string
  view:
    text answer
"#;
        let plan = contract::compile(source).unwrap();
        let error = request(&plan, &plan.fetches[0], &[], None).err().unwrap();
        assert_eq!(
            error.message(),
            Some(format!("load: {}", Plan::MISSING_SERVING_ORIGIN).as_str())
        );
    }
}
