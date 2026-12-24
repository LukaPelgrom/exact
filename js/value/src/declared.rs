//! Projection and diagnostics of a declared HTTP source.
use crate::json::Number;
use crate::parse::{Error as ParseError, Items, Members, Parser, Visit};
use crate::Shape;
use exact_plan::{FetchesRow, Plan, TypeKind, TypesId, Value};
use serde_json::Value as Json;
use std::collections::HashMap;
use std::rc::Rc;

pub enum Error {
    Shape(String),
    Data(String, String),
    Unavailable(String),
}

const READ_SERDE_FLOAT: fn(&str) -> Option<f64> = |text| serde_json::from_str(text).ok();

enum Text<'a, const FALLBACK: bool = false> {
    Member(&'static str, Option<&'a str>),
    Value,
}

impl<const FALLBACK: bool> Visit for Text<'_, FALLBACK> {
    type Out = Option<String>;
    const READ_FLOAT: fn(&str) -> Option<f64> = READ_SERDE_FLOAT;

    fn null(self) -> Self::Out {
        None
    }
    fn bool(self, _: bool) -> Self::Out {
        None
    }
    fn number(self, _: Number) -> Self::Out {
        None
    }
    fn string(self, value: &str) -> Self::Out {
        matches!(self, Self::Value).then(|| value.to_owned())
    }
    fn array(self, items: &mut Items<'_, '_>) -> Result<Self::Out, ParseError> {
        items.skip_remaining(Self::READ_FLOAT)?;
        Ok(None)
    }
    fn object(self, members: &mut Members<'_, '_>) -> Result<Self::Out, ParseError> {
        let Self::Member(name, field) = self else {
            members.skip_remaining(Self::READ_FLOAT)?;
            return Ok(None);
        };
        let mut text = None;
        let mut fallback = None;
        while let Some(key) = members.key()? {
            if key == name {
                text = members.value(Self::Value)?;
            } else if FALLBACK && Some(key) == field {
                fallback = members.value(Self::Value)?;
            } else {
                members.skip_value(Self::READ_FLOAT)?;
            }
        }
        Ok(if FALLBACK && text.as_deref().unwrap_or("").is_empty() {
            fallback
        } else {
            text
        })
    }
}

/// A failed HTTP status keeps its diagnostic even when the body is malformed.
pub fn http_reason(body: &[u8]) -> String {
    read_reason::<false>(body, None)
}

/// Read the last occurrence of each key, as JSON.parse does, in one pass.
pub fn http_refusal(plan: &Plan, row: &FetchesRow, body: &[u8]) -> String {
    read_reason::<true>(body, plan.refusal_field(row.source))
}

fn read_reason<const FALLBACK: bool>(body: &[u8], field: Option<&str>) -> String {
    let mut parser = Parser::new(body);
    let Ok(Some(reason)) = parser.value(Text::<FALLBACK>::Member("reason", field)) else {
        return String::new();
    };
    if parser.end().is_ok() {
        reason
    } else {
        String::new()
    }
}

// Only stream shapes whose fields have one unambiguous destination. The tree
// reader owns diagnostics for invalid plans and handles repeated field names.
struct PlanTypeCheck<'a> {
    plan: &'a Plan,
    small: [(TypesId, usize); 16],
    len: usize,
    spill: HashMap<TypesId, usize>,
    visiting: [TypesId; crate::MAX_DEPTH + 1],
}

impl<'a> PlanTypeCheck<'a> {
    fn check(plan: &'a Plan, ty: TypesId) -> bool {
        Self {
            plan,
            small: [(TypesId(0), 0); 16],
            len: 0,
            spill: HashMap::new(),
            visiting: [TypesId(0); crate::MAX_DEPTH + 1],
        }
        .visit(ty, 0)
        .is_some()
    }

    // Cache the longest suffix so sharing a type at a deeper site still
    // checks the entire path against the plan's depth limit.
    fn visit(&mut self, ty: TypesId, depth: usize) -> Option<usize> {
        if depth > crate::MAX_DEPTH || self.visiting[..depth].contains(&ty) {
            return None;
        }
        let cached = self.small[..self.len]
            .iter()
            .find(|(id, _)| *id == ty)
            .map(|&(_, d)| d)
            .or_else(|| self.spill.get(&ty).copied());
        if let Some(d) = cached {
            return (depth + d <= crate::MAX_DEPTH).then_some(d);
        }
        self.visiting[depth] = ty;
        let row = self.plan.types.get(ty.0 as usize)?;
        let height = match row.kind {
            TypeKind::Number | TypeKind::Bool | TypeKind::String | TypeKind::Unit => 0,
            TypeKind::Option | TypeKind::List => self.visit(row.elem?, depth + 1)? + 1,
            TypeKind::Record => {
                let start = row.fields.start as usize;
                let rows = self
                    .plan
                    .fields
                    .get(start..)?
                    .get(..row.fields.len as usize)?;
                let mut height = 0;
                let mut names = std::collections::HashSet::new();
                for (i, field) in rows.iter().enumerate() {
                    let name = self.plan.strings.get(field.name.0 as usize)?;
                    let repeated = if rows.len() <= 16 {
                        rows[..i]
                            .iter()
                            .any(|other| self.plan.str(other.name) == name)
                    } else {
                        !names.insert(name)
                    };
                    if repeated {
                        return None;
                    }
                    height = height.max(self.visit(field.ty, depth + 1)? + 1);
                }
                height
            }
        };
        if self.len < self.small.len() {
            self.small[self.len] = (ty, height);
            self.len += 1;
        } else {
            self.spill.insert(ty, height);
        }
        Some(height)
    }
}

fn describe_plan_type(plan: &Plan, ty: TypesId) -> String {
    match plan.type_(ty).kind {
        TypeKind::Number => "a number".into(),
        TypeKind::Bool => "a bool".into(),
        TypeKind::String => "a string".into(),
        TypeKind::Unit => "null".into(),
        TypeKind::Option => format!(
            "null or {}",
            describe_plan_type(plan, plan.type_(ty).elem.unwrap())
        ),
        TypeKind::List => "an array".into(),
        TypeKind::Record => "an object".into(),
    }
}

#[derive(Clone, Copy)]
struct PlanProject<'a> {
    plan: &'a Plan,
    ty: TypesId,
}

impl<'a> PlanProject<'a> {
    fn unwrap_options(self) -> (TypesId, usize) {
        let mut ty = self.ty;
        let mut options = 0usize;
        while self.plan.type_(ty).kind == TypeKind::Option {
            ty = self.plan.type_(ty).elem.unwrap();
            options += 1;
        }
        (ty, options)
    }

    fn wrap_options(mut value: Value, options: usize) -> Value {
        for _ in 0..options {
            value = Value::Option(Some(Rc::new(value)));
        }
        value
    }

    fn mismatch(plan: &Plan, ty: TypesId, actual: &str) -> Result<Value, String> {
        Err(format!(
            "expected {}, got {actual}",
            describe_plan_type(plan, ty)
        ))
    }
}

impl Visit for PlanProject<'_> {
    type Out = Result<Value, String>;
    const READ_FLOAT: fn(&str) -> Option<f64> = READ_SERDE_FLOAT;

    fn null(self) -> Result<Value, String> {
        match self.plan.type_(self.ty).kind {
            TypeKind::Unit => Ok(Value::Unit),
            TypeKind::Option => Ok(Value::Option(None)),
            _ => Self::mismatch(self.plan, self.ty, "null"),
        }
    }

    fn bool(self, value: bool) -> Result<Value, String> {
        let (inner, opts) = self.unwrap_options();
        if self.plan.type_(inner).kind == TypeKind::Bool {
            Ok(Self::wrap_options(Value::Bool(value), opts))
        } else {
            Self::mismatch(self.plan, inner, "a bool")
        }
    }

    fn number(self, value: Number) -> Result<Value, String> {
        let (inner, opts) = self.unwrap_options();
        if self.plan.type_(inner).kind == TypeKind::Number {
            let n = match value {
                Number::PosInt(n) => n as f64,
                Number::NegInt(n) => n as f64,
                Number::Float(n) => n,
            };
            if !n.is_finite() {
                return Err("a non-finite number".into());
            }
            Ok(Self::wrap_options(Value::Number(n), opts))
        } else {
            Self::mismatch(self.plan, inner, "a number")
        }
    }

    fn string(self, value: &str) -> Result<Value, String> {
        let (inner, opts) = self.unwrap_options();
        if self.plan.type_(inner).kind == TypeKind::String {
            Ok(Self::wrap_options(Value::str(value), opts))
        } else {
            Self::mismatch(self.plan, inner, "a string")
        }
    }

    fn array(self, items: &mut Items<'_, '_>) -> Result<Result<Value, String>, ParseError> {
        let (inner, opts) = self.unwrap_options();
        let row = self.plan.type_(inner);
        if row.kind != TypeKind::List {
            items.skip_remaining(Self::READ_FLOAT)?;
            return Ok(Self::mismatch(self.plan, inner, "an array"));
        }
        let elem = row.elem.unwrap();
        let base = items.value_scratch_len();
        while let Some(res) = items.next(PlanProject {
            plan: self.plan,
            ty: elem,
        })? {
            match res {
                Ok(v) => items.push_value(v),
                Err(e) => {
                    items.truncate_values(base);
                    items.skip_remaining(Self::READ_FLOAT)?;
                    return Ok(Err(e));
                }
            }
        }
        let values = items.finish_value_items(base);
        Ok(Ok(Self::wrap_options(Value::List(values), opts)))
    }

    fn object(self, members: &mut Members<'_, '_>) -> Result<Result<Value, String>, ParseError> {
        let (inner, opts) = self.unwrap_options();
        let row = self.plan.type_(inner);
        if row.kind != TypeKind::Record {
            members.skip_remaining(Self::READ_FLOAT)?;
            return Ok(Self::mismatch(self.plan, inner, "an object"));
        }
        let range = row.fields;
        let fields = &self.plan.fields[range.start as usize..][..range.len as usize];
        let mut stack_slots: [Option<Result<Value, String>>; 16] = [const { None }; 16];
        let mut heap_slots = Vec::new();
        let slots: &mut [Option<Result<Value, String>>] = if fields.len() <= stack_slots.len() {
            &mut stack_slots[..fields.len()]
        } else {
            heap_slots.resize_with(fields.len(), || None);
            &mut heap_slots
        };
        let mut cursor = 0usize;
        while let Some(key) = members.key()? {
            let found = if fields
                .get(cursor)
                .is_some_and(|f| self.plan.str(f.name) == key)
            {
                Some(cursor)
            } else {
                fields.iter().position(|f| self.plan.str(f.name) == key)
            };
            match found {
                Some(i) => {
                    cursor = i + 1;
                    slots[i] = Some(members.value(PlanProject {
                        plan: self.plan,
                        ty: fields[i].ty,
                    })?);
                }
                None => members.skip_value(Self::READ_FLOAT)?,
            }
        }
        let base = members.value_scratch_len();
        for ((slot, field), id) in slots.iter_mut().zip(fields).zip(range.iter()) {
            let v = match slot.take().or_else(|| {
                let row = self.plan.default_for(id)?;
                self.plan.default_value(row).map(Ok)
            }) {
                Some(Ok(v)) => v,
                Some(Err(e)) => {
                    members.truncate_values(base);
                    return Ok(Err(format!("field `{}`: {e}", self.plan.str(field.name))));
                }
                None if self.plan.type_(field.ty).kind == TypeKind::Option => Value::Option(None),
                None => {
                    members.truncate_values(base);
                    return Ok(Err(format!(
                        "field `{}` is missing",
                        self.plan.str(field.name)
                    )));
                }
            };
            members.push_value(v);
        }
        let values = members.finish_value_items(base);
        Ok(Ok(Self::wrap_options(Value::Record(values), opts)))
    }
}

struct PointerStep<'a> {
    project: PlanProject<'a>,
    pointer: &'a str,
    // Only the root object of a GraphQL reply can supply errors.
    errors: Option<&'a mut Option<(String, String)>>,
}

impl<'a> PointerStep<'a> {
    fn split(&self) -> Option<(&'a str, &'a str)> {
        let rest = self.pointer.strip_prefix('/')?;
        Some(rest.split_at(rest.find('/').unwrap_or(rest.len())))
    }

    fn child(&self, pointer: &'a str) -> Self {
        Self {
            project: self.project,
            pointer,
            errors: None,
        }
    }
}

impl Visit for PointerStep<'_> {
    type Out = Option<Result<Value, String>>;
    const READ_FLOAT: fn(&str) -> Option<f64> = READ_SERDE_FLOAT;

    fn null(self) -> Self::Out {
        self.pointer.is_empty().then(|| self.project.null())
    }
    fn bool(self, value: bool) -> Self::Out {
        self.pointer.is_empty().then(|| self.project.bool(value))
    }
    fn number(self, value: Number) -> Self::Out {
        self.pointer.is_empty().then(|| self.project.number(value))
    }
    fn string(self, value: &str) -> Self::Out {
        self.pointer.is_empty().then(|| self.project.string(value))
    }

    fn array(self, items: &mut Items<'_, '_>) -> Result<Self::Out, ParseError> {
        let Some((head, tail)) = self.split() else {
            return self.project.array(items).map(Some);
        };
        // Neither pointer escape can spell a decimal digit.
        let Some(index) = array_index(head) else {
            items.skip_remaining(Self::READ_FLOAT)?;
            return Ok(None);
        };
        for _ in 0..index {
            if !items.skip_next(Self::READ_FLOAT)? {
                return Ok(None);
            }
        }
        let found = items.next(self.child(tail))?.flatten();
        items.skip_remaining(Self::READ_FLOAT)?;
        Ok(found)
    }

    fn object(mut self, members: &mut Members<'_, '_>) -> Result<Self::Out, ParseError> {
        let Some((head, tail)) = self.split() else {
            return self.project.object(members).map(Some);
        };
        let escaped = head.contains('~');
        let mut found = None;
        while let Some(key) = members.key()? {
            let matches = if escaped {
                decoded_chars(head).eq(key.chars())
            } else {
                head == key
            };
            if matches {
                found = members.value(self.child(tail))?;
            } else if let Some(errors) = self.errors.as_deref_mut().filter(|_| key == "errors") {
                *errors = members.value(GqlErrors)?;
            } else {
                members.skip_value(Self::READ_FLOAT)?;
            }
        }
        Ok(found)
    }
}

struct GqlFirstError;
impl Visit for GqlFirstError {
    type Out = (String, String);
    const READ_FLOAT: fn(&str) -> Option<f64> = READ_SERDE_FLOAT;
    fn null(self) -> (String, String) {
        ("the GraphQL operation failed".into(), String::new())
    }
    fn bool(self, _: bool) -> (String, String) {
        ("the GraphQL operation failed".into(), String::new())
    }
    fn number(self, _: Number) -> (String, String) {
        ("the GraphQL operation failed".into(), String::new())
    }
    fn string(self, _: &str) -> (String, String) {
        ("the GraphQL operation failed".into(), String::new())
    }
    fn array(self, items: &mut Items<'_, '_>) -> Result<(String, String), ParseError> {
        items.skip_remaining(Self::READ_FLOAT)?;
        Ok(("the GraphQL operation failed".into(), String::new()))
    }
    fn object(self, members: &mut Members<'_, '_>) -> Result<(String, String), ParseError> {
        let mut message = None;
        let mut code = None;
        while let Some(key) = members.key()? {
            if key == "message" {
                message = members.value(Text::<false>::Value)?;
            } else if key == "extensions" {
                let [primary, fallback] = GRAPHQL_REASON_KEYS;
                code = members.value(Text::<true>::Member(primary, Some(fallback)))?;
            } else {
                members.skip_value(Self::READ_FLOAT)?;
            }
        }
        Ok((
            message.unwrap_or_else(|| "the GraphQL operation failed".into()),
            code.unwrap_or_default(),
        ))
    }
}

struct GqlErrors;
impl Visit for GqlErrors {
    type Out = Option<(String, String)>;
    const READ_FLOAT: fn(&str) -> Option<f64> = READ_SERDE_FLOAT;
    fn null(self) -> Option<(String, String)> {
        None
    }
    fn bool(self, _: bool) -> Option<(String, String)> {
        None
    }
    fn number(self, _: Number) -> Option<(String, String)> {
        None
    }
    fn string(self, _: &str) -> Option<(String, String)> {
        None
    }
    fn array(self, items: &mut Items<'_, '_>) -> Result<Option<(String, String)>, ParseError> {
        let first = items.next(GqlFirstError)?;
        if first.is_some() {
            items.skip_remaining(Self::READ_FLOAT)?;
        }
        Ok(first)
    }
    fn object(self, members: &mut Members<'_, '_>) -> Result<Option<(String, String)>, ParseError> {
        members.skip_remaining(Self::READ_FLOAT)?;
        Ok(None)
    }
}

fn project_dom(plan: &Plan, row: &FetchesRow, ty: TypesId, body: &[u8]) -> Result<Value, Error> {
    let source = plan.str(plan.sources[row.source.0 as usize].name);
    let json: Json = serde_json::from_slice(body).map_err(|e| {
        Error::Data(
            format!("{source}: the reply is not JSON: {e}"),
            String::new(),
        )
    })?;
    if plan.str(row.body) == "graphql" {
        if let Some((message, code)) = graphql_error(&json) {
            return Err(Error::Data(format!("{source}: {message}"), code));
        }
    }
    let pointer = plan.str(row.pointer);
    let shaped = |why: String| Error::Shape(format!("{source}: {why}"));
    let at = self::pointer(&json, pointer)
        .ok_or_else(|| shaped(format!("the reply has nothing at `{pointer}`")))?;
    let shape = Shape::from_plan(plan, ty).map_err(Error::Unavailable)?;
    let value = crate::project_json(at, &shape).map_err(&shaped)?;
    if !value.conforms(plan, ty) {
        return Err(shaped(exact_plan::mismatch(plan, &value, ty)));
    }
    Ok(value)
}

pub fn project(plan: &Plan, row: &FetchesRow, ty: TypesId, body: &[u8]) -> Result<Value, Error> {
    let source = plan.str(plan.sources[row.source.0 as usize].name);
    let is_graphql = plan.str(row.body) == "graphql";
    let pointer = plan.str(row.pointer);
    // The tree handles selections that also need the same value for GraphQL
    // errors, and supplies the original diagnostics for invalid input.
    if (!pointer.is_empty() && !pointer.starts_with('/'))
        || (is_graphql && (pointer.is_empty() || pointer.split('/').nth(1) == Some("errors")))
        || !PlanTypeCheck::check(plan, ty)
    {
        return project_dom(plan, row, ty, body);
    }
    let mut parser = Parser::new(body);
    let mut gql_err = None;
    let parsed = parser.value(PointerStep {
        project: PlanProject { plan, ty },
        pointer,
        errors: is_graphql.then_some(&mut gql_err),
    });
    let Ok(found) = parsed.and_then(|value| parser.end().map(|()| value)) else {
        return project_dom(plan, row, ty, body);
    };
    if let Some((message, code)) = gql_err {
        return Err(Error::Data(format!("{source}: {message}"), code));
    }
    let shaped = |why: String| Error::Shape(format!("{source}: {why}"));
    let value = found
        .ok_or_else(|| shaped(format!("the reply has nothing at `{pointer}`")))?
        .map_err(&shaped)?;
    if !value.conforms(plan, ty) {
        return Err(shaped(exact_plan::mismatch(plan, &value, ty)));
    }
    Ok(value)
}

/// The value at RFC 6901 JSON Pointer `pointer` in `json`.
pub fn pointer<'a>(json: &'a Json, pointer: &str) -> Option<&'a Json> {
    if pointer.is_empty() {
        return Some(json);
    }
    let mut at = json;
    for token in pointer.strip_prefix('/')?.split('/') {
        let token = pointer_token(token);
        let key = token.as_ref();
        at = match at {
            Json::Object(map) => map.get(key)?,
            Json::Array(items) => items.get(array_index(key)?)?,
            _ => return None,
        };
    }
    Some(at)
}

/// Decode one JSON Pointer token. A decoded tilde never starts another escape.
pub fn pointer_token(token: &str) -> std::borrow::Cow<'_, str> {
    let Some(first) = token.find('~') else {
        return token.into();
    };
    let mut out = String::with_capacity(token.len());
    out.push_str(&token[..first]);
    out.extend(decoded_chars(&token[first..]));
    out.into()
}

fn decoded_chars(token: &str) -> impl Iterator<Item = char> + '_ {
    let mut chars = token.chars().peekable();
    std::iter::from_fn(move || {
        Some(match chars.next()? {
            '~' if chars.next_if_eq(&'1').is_some() => '/',
            '~' if chars.next_if_eq(&'0').is_some() => '~',
            c => c,
        })
    })
}

/// An RFC 6901 array-index token (§4): `0`, or ASCII decimal digits without a leading zero;
/// no sign. Every JSON Pointer reader of a declared source reads an index with it.
pub fn array_index(token: &str) -> Option<usize> {
    let bytes = token.as_bytes();
    match bytes {
        [] => None,
        [b'0'] => Some(0),
        [b'1'..=b'9', rest @ ..] => {
            let mut n = usize::from(bytes[0] - b'0');
            for &b in rest {
                let d = b.wrapping_sub(b'0');
                if d >= 10 {
                    return None;
                }
                n = n.checked_mul(10)?.checked_add(usize::from(d))?;
            }
            Some(n)
        }
        _ => None,
    }
}

/// GraphQL leaves the names in `extensions` to the server. The first nonempty string wins.
pub const GRAPHQL_REASON_KEYS: [&str; 2] = ["code", "errorCode"];

/// A GraphQL reply's first error (GraphQL §7.1.2), as `(message, reason)`.
pub fn graphql_error(json: &Json) -> Option<(String, String)> {
    let first = json.get("errors")?.as_array()?.first()?;
    let message = (first.get("message").and_then(Json::as_str))
        .unwrap_or("the GraphQL operation failed")
        .to_string();
    let extensions = first.get("extensions");
    let reason = GRAPHQL_REASON_KEYS
        .into_iter()
        .filter_map(|key| extensions?.get(key)?.as_str())
        .find(|reason| !reason.is_empty())
        .unwrap_or_default()
        .to_owned();
    Some((message, reason))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A signed, empty, padded or non-ASCII token is no array index, and stays a legal
    /// member name.
    #[test]
    fn an_array_index_is_unsigned_ascii_digits_without_a_leading_zero() {
        let list: Json = serde_json::from_str(r#"["zero","one"]"#).unwrap();
        let object: Json = serde_json::from_str(r#"{"+1":"one","01":"two"}"#).unwrap();
        assert_eq!(pointer(&list, "/1"), Some(&Json::from("one")));
        assert_eq!(pointer(&list, "/0"), Some(&Json::from("zero")));
        for token in ["+1", "-1", "01", "１", "", " 1"] {
            assert_eq!(pointer(&list, &format!("/{token}")), None, "{token:?}");
            assert_eq!(array_index(token), None, "{token:?}");
        }
        assert_eq!(pointer(&object, "/+1"), Some(&Json::from("one")));
        assert_eq!(pointer(&object, "/01"), Some(&Json::from("two")));
    }

    #[test]
    fn http_reason_checks_the_whole_reply_and_keeps_the_last_reason() {
        let cases: &[(&[u8], &str)] = &[
            (br#"{"reason":"rate limited"}"#, "rate limited"),
            (
                br#"  { "code": 429, "reason": "line\n\"quoted\" \u00e9" }  "#,
                "line\n\"quoted\" \u{00e9}",
            ),
            (
                br#"{"nested":{"reason":"ignore"},"other":[1,{"reason":"no"}]}"#,
                "",
            ),
            (br#"{"reason":"first","reason":"second"}"#, "second"),
            (br#"{"reason":"first","reason":42}"#, ""),
            (br#"{"reason":"ok","v":1.7976931348623157e308}"#, "ok"),
            (br#"{"reason":"overflow","v":1.7976931348623158e308}"#, ""),
            (br#"{"reason":null}"#, ""),
            (br#"{"reason":"ok","x":[{"y":"\uD83D\uDE80"}]}"#, "ok"),
            (br#"{"reason":"bad","x":[{"y":"\uD83D"}]}"#, ""),
            (br#"{"reason":"bad","x":[1,]}"#, ""),
            (b"{\"reason\":\"bad\",\"x\":\"\\t\xff\"}", ""),
            (br#"[{"reason":"in array"}]"#, ""),
            (br#"{"reason":"trailing"} extra"#, ""),
            (br#"{"reason":"unclosed""#, ""),
            (b"", ""),
        ];
        for &(body, expected) in cases {
            assert_eq!(
                http_reason(body),
                expected,
                "body={:?}",
                String::from_utf8_lossy(body)
            );
        }
    }

    #[test]
    fn pointer_unescaping_and_fast_path_match_rfc6901() {
        let mut inner = serde_json::Map::new();
        inner.insert("~1".into(), Json::from("tilde-one"));
        inner.insert("/0".into(), Json::from("slash-zero"));
        inner.insert(["~", "/"].concat(), Json::from("tilde-slash"));
        let doc = serde_json::json!({ "a": { "b": [Json::Object(inner)] } });
        assert_eq!(pointer(&doc, ""), Some(&doc));
        assert_eq!(pointer(&doc, "a/b"), None);
        assert_eq!(pointer(&doc, "/a/b/0/~01"), Some(&Json::from("tilde-one")));
        assert_eq!(pointer(&doc, "/a/b/0/~10"), Some(&Json::from("slash-zero")));
        assert_eq!(
            pointer(&doc, "/a/b/0/~~1"),
            Some(&Json::from("tilde-slash"))
        );
        assert_eq!(
            pointer(&doc, "/a/b/0/~0~1"),
            Some(&Json::from("tilde-slash"))
        );
    }

    fn err_tag(res: Result<Value, Error>) -> Result<Value, (u8, String, String)> {
        res.map_err(|e| match e {
            Error::Shape(s) => (0, s, String::new()),
            Error::Data(m, c) => (1, m, c),
            Error::Unavailable(s) => (2, s, String::new()),
        })
    }

    #[test]
    fn streaming_project_matches_dom_across_rest_graphql_and_errors() {
        use exact_plan::builder::PlanBuilder;
        let mut b = PlanBuilder::new(0, 0);
        let num = b.primitive(TypeKind::Number);
        let text = b.primitive(TypeKind::String);
        let flag = b.primitive(TypeKind::Bool);
        let opt_text = b.option(text);
        let mode = b.string_enum(&["open".into(), "closed".into()]);
        let item = b.record(
            "Item",
            &[
                ("id", num),
                ("title", text),
                ("done", flag),
                ("note", opt_text),
                ("mode", mode),
            ],
        );
        let items = b.list(item);
        let src = b.source("api", &[], items);
        b.fetch(src, "GET", "/", "", &[], &[], "json", "", "/data/0/~01");
        b.fetch(
            src,
            "POST",
            "/gql",
            "",
            &[],
            &[],
            "graphql",
            "",
            "/data/items",
        );
        b.fetch(src, "GET", "/", "", &[], &[], "json", "", "no-slash");
        b.fetch(src, "POST", "/gql", "", &[], &[], "graphql", "", "/0/items");
        let plan = b.plan();

        let rest_cases: &[&[u8]] = &[
            br#"{"extra":{"x":[1,2]},"data":[{"~1":[{"id":1,"title":"hi","done":false,"mode":"open"},{"id":2,"title":"b","done":true,"note":"ok","mode":"closed","ignored":99}]}]}"#,
            br#"{"data":[{"~1":[{"id":1,"title":"old","title":"new","done":true,"note":null,"mode":"open"}]}]}"#,
            br#"{"data":[{"~1":[{"id":1,"title":"bad","done":true,"mode":"invalid"}]}]}"#,
            br#"{"data":[{"~1":[{"id":1,"done":true,"mode":"open"}]}]}"#,
            br#"{"data":[{"~1":"not-an-array"}]}"#,
            br#"{"data":[{"~1":[]}],"data":[{}]}"#,
            br#"{"data":[{"~1":[false,{"ignored":[1,]}]}]}"#,
            br#"{"data":[]}"#,
            br#"{"data":[{"~1":[]}]}"#,
            br#"not json"#,
            br#"{"data":[{"~1":[]}]}{"trailing":1}"#,
        ];
        let rest = &plan.fetches[0];
        assert!(
            matches!(project(plan, rest, items, rest_cases[0]), Ok(Value::List(rows)) if rows.len() == 2)
        );

        let gql_cases: &[&[u8]] = &[
            br#"{"data":{"items":[{"id":7,"title":"g","done":false,"note":"n","mode":"open"}]}}"#,
            br#"{"data":{"items":[]},"errors":[{"message":"boom","extensions":{"code":"E_BOOM"}}]}"#,
            br#"{"errors":[{"message":"first"},{"message":"second"}],"data":null}"#,
            br#"{"errors":[{"extensions":{"code":"ONLY_CODE"}}]}"#,
            br#"{"errors":[{"extensions":{"errorCode":"FALLBACK","code":"FIRST"}}]}"#,
            br#"{"errors":[{"extensions":{"code":7,"errorCode":"LIMIT"}}]}"#,
            br#"{"errors":[{"extensions":{"errorCode":false}}]}"#,
            br#"{"errors":[{"extensions":{"code":"old","errorCode":"FALLBACK","code":null}}]}"#,
            br#"{"errors":[{"extensions":{"code":"","errorCode":"old","errorCode":3}}]}"#,
            br#"{"errors":["non-object"]}"#,
            br#"{"data":{"items":[],"errors":["nested"]}}"#,
            br#"{"data":{"items":[]},"errors":[{"message":"bad","message":7,"extensions":{"code":"x","code":null}}]}"#,
            br#"{"errors":[],"data":{"items":[]}}"#,
            br#"{"data":{"items":[{"id":1,"title":"a","done":true,"mode":"open"}]},"errors":null}"#,
            br#"{"errors":[{"message":"bad"}],"data":{"items":[]},"errors":[]}"#,
            br#"{"data":{"items":[]},"bad":"#,
        ];
        let gql = &plan.fetches[1];
        assert!(
            matches!(project(plan, gql, items, gql_cases[1]), Err(Error::Data(message, code)) if message == "api: boom" && code == "E_BOOM")
        );
        let check = |row: &FetchesRow, ty, body: &[u8]| {
            assert_eq!(
                err_tag(project(plan, row, ty, body)),
                err_tag(project_dom(plan, row, ty, body)),
                "body={}",
                String::from_utf8_lossy(body)
            );
        };
        for (row, cases) in [(rest, rest_cases), (gql, gql_cases)] {
            for body in cases {
                check(row, items, body);
            }
        }
        check(&plan.fetches[2], items, br#"{"data":1}"#);
        check(&plan.fetches[3], items, br#"[{"items":[]},{"items":null}]"#);
        check(rest, TypesId(9999), br#"{"data":[{"~1":[]}]}"#);
    }
}
