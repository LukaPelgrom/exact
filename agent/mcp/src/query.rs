//! Policy-scoped, cursor-safe, byte-bounded read-only `query` tool handler (LLP 1216.001 D2, D4).

use serde::Serialize;
use serde_json::{json, Map, Value};

use crate::tools::{
    decode_scalar, owned_value_json, parse_max_bytes, reject_unknown_keys, type_str,
};
use crate::{
    json_encoded_len, push_json_item_len, McpSession, OperationHost, OwnedValue, QueryRequest,
    RegisteredQuery, MAX_CURSOR_BYTES, MAX_QUERY_ROWS,
};

pub(crate) fn describe_query(q: &RegisteredQuery) -> Value {
    let mut properties = Map::new();
    let mut required = Vec::with_capacity(q.params.len());
    for (name, ty) in &q.params {
        properties.insert(name.clone(), json!({ "type": type_str(*ty) }));
        required.push(name.clone());
    }
    json!({
        "name": q.name,
        "description": q.description,
        "read_collections": q.read_collections,
        "input_schema": {
            "type": "object",
            "properties": Value::Object(properties),
            "required": required,
            "additionalProperties": false,
        }
    })
}

impl<H: OperationHost> McpSession<H> {
    pub(crate) fn tool_query(
        &mut self,
        args: &Map<String, Value>,
    ) -> Result<(Value, bool), (i32, String)> {
        reject_unknown_keys(args, &["query", "args", "cursor", "max_bytes"])?;
        let Some(query_name) = args.get("query").and_then(Value::as_str) else {
            return Err((-32602, "query requires string `query`".into()));
        };
        let Some(query_args) = args.get("args").and_then(Value::as_object) else {
            return Err((-32602, "query requires object `args`".into()));
        };
        let cursor = match args.get("cursor") {
            None | Some(Value::Null) => None,
            Some(Value::String(s)) => {
                if !valid_cursor(s) {
                    return Err((
                        -32602,
                        format!(
                            "query `cursor` must be <= {MAX_CURSOR_BYTES} bytes with no control characters"
                        ),
                    ));
                }
                Some(s.as_str())
            }
            Some(_) => return Err((-32602, "query `cursor` must be a string".into())),
        };
        let max_bytes = parse_max_bytes(args.get("max_bytes"), "query")?;

        let (decoded_args, disallowed) = {
            let Some(reg) = self.queries.get(query_name) else {
                return Ok((
                    json!({ "ok": false, "error": "unknown_query", "query": query_name }),
                    true,
                ));
            };
            let decoded = match decode_query_args(reg, query_args) {
                Ok(v) => v,
                Err(msg) => {
                    return Ok((
                        json!({
                            "ok": false,
                            "error": "invalid_arguments",
                            "query": query_name,
                            "message": msg
                        }),
                        true,
                    ));
                }
            };
            let bad = self
                .policy
                .allowed_collections
                .as_ref()
                .and_then(|allowed| {
                    reg.read_collections
                        .iter()
                        .copied()
                        .find(|c| !allowed.contains(c))
                });
            (decoded, bad)
        };

        // Static collection allowlist check before invoking OperationHost::query (0 host calls).
        if let Some(collection) = disallowed {
            self.audit_query_fail(query_name, "collection_not_allowed");
            return Ok((
                json!({
                    "ok": false,
                    "query": query_name,
                    "denial": "collection_not_allowed",
                    "detail": { "collection": collection },
                }),
                true,
            ));
        }

        let req = QueryRequest {
            query: query_name,
            arguments: &decoded_args,
            cursor,
            max_rows: MAX_QUERY_ROWS,
        };
        let page = match self.host.query(&req) {
            Ok(p) => p,
            Err(msg) => {
                self.audit_query_fail(query_name, "query_error");
                return Ok((
                    json!({
                        "ok": false,
                        "error": "query_error",
                        "query": query_name,
                        "message": msg,
                    }),
                    true,
                ));
            }
        };

        // Defense-in-depth fail-closed host verification (LLP 1216.001 D2).
        let mut violation: Option<String> = if page.rows.len() > MAX_QUERY_ROWS {
            Some(format!(
                "host returned {} rows (limit {MAX_QUERY_ROWS})",
                page.rows.len()
            ))
        } else if page
            .next_cursor
            .as_deref()
            .is_some_and(|c| !valid_cursor(c))
        {
            Some("host returned invalid next_cursor".into())
        } else {
            None
        };
        if violation.is_none() {
            let reg = self.queries.get(query_name).expect("checked above");
            for row in &page.rows {
                let declared = reg.read_collections.contains(&row.collection);
                let allowed = self
                    .policy
                    .allowed_collections
                    .as_ref()
                    .is_none_or(|list| list.contains(&row.collection));
                if !declared || !allowed {
                    violation = Some(format!(
                        "host returned row from unauthorized collection {}",
                        row.collection
                    ));
                    break;
                }
                if row.cursor.as_deref().is_some_and(|c| !valid_cursor(c)) {
                    violation = Some("host returned invalid row cursor".into());
                    break;
                }
            }
        }
        if let Some(message) = violation {
            self.audit_query_fail(query_name, "host_policy_violation");
            return Ok((
                json!({
                    "ok": false,
                    "error": "host_policy_violation",
                    "query": query_name,
                    "message": message,
                }),
                true,
            ));
        }

        // Pack complete rows lazily within max_bytes without ever silently skipping rows.
        let total_in_page = page.rows.len();
        let mut packed: Vec<Value> = Vec::new();
        let mut rows_bytes = 0usize;
        for (idx, row) in page.rows.iter().enumerate() {
            let collection_name = self.collection_names.get(&row.collection);
            let fields: Vec<Value> = row
                .fields
                .iter()
                .map(|(field, val)| {
                    let field_name = self.field_names.get(&(row.collection, *field));
                    let redacted = self.is_redacted(row.collection, *field);
                    let value_json = if redacted {
                        Value::String("[redacted]".into())
                    } else {
                        owned_value_json(val)
                    };
                    json!({
                        "field": field,
                        "field_name": field_name,
                        "value": value_json,
                        "redacted": redacted,
                    })
                })
                .collect();
            let row_json = json!({
                "collection": row.collection,
                "collection_name": collection_name,
                "key": row.key.iter().map(owned_value_json).collect::<Vec<_>>(),
                "fields": fields,
            });
            let next_bytes =
                push_json_item_len(rows_bytes, packed.is_empty(), json_encoded_len(&row_json));
            let returned = packed.len() + 1;
            let truncated = idx + 1 < total_in_page;
            let omitted = total_in_page - returned;
            let candidate_cursor = if truncated {
                row.cursor.as_deref()
            } else {
                page.next_cursor.as_deref()
            };
            let hint =
                (truncated && candidate_cursor.is_none()).then_some("retry_with_larger_max_bytes");
            let encoded_len = query_envelope_meta_len(
                query_name,
                returned,
                truncated,
                omitted,
                candidate_cursor,
                hint,
            )
            .saturating_add(next_bytes);
            if encoded_len > max_bytes {
                if packed.is_empty() {
                    return Ok(self.query_item_too_large(query_name, encoded_len, max_bytes));
                }
                break;
            }
            rows_bytes = next_bytes;
            packed.push(row_json);
        }

        let returned = packed.len();
        let truncated = returned < total_in_page;
        let omitted_in_page = total_in_page - returned;
        let next_cursor = if truncated {
            page.rows[returned - 1].cursor.as_deref()
        } else {
            page.next_cursor.as_deref()
        };
        let hint = (truncated && next_cursor.is_none()).then_some("retry_with_larger_max_bytes");
        let final_len = query_envelope_meta_len(
            query_name,
            returned,
            truncated,
            omitted_in_page,
            next_cursor,
            hint,
        )
        .saturating_add(rows_bytes);
        if final_len > max_bytes {
            return Ok(self.query_item_too_large(query_name, final_len, max_bytes));
        }
        let envelope = build_query_envelope(
            query_name,
            packed,
            truncated,
            omitted_in_page,
            next_cursor,
            hint,
        );
        self.record_audit(query_name, "query", "ok", false, None, returned, 0, 0, None);
        Ok((envelope, false))
    }

    fn audit_query_fail(&mut self, query: &str, outcome: &str) {
        self.record_audit(query, "query", outcome, false, None, 0, 0, 0, None);
    }

    fn query_item_too_large(
        &mut self,
        query: &str,
        required_bytes: usize,
        max_bytes: usize,
    ) -> (Value, bool) {
        self.audit_query_fail(query, "item_too_large");
        (
            json!({
                "ok": false,
                "error": "item_too_large",
                "query": query,
                "required_bytes": required_bytes,
                "max_bytes": max_bytes,
            }),
            true,
        )
    }
}

fn query_envelope_meta_len(
    query: &str,
    returned: usize,
    truncated: bool,
    omitted_in_page: usize,
    next_cursor: Option<&str>,
    hint: Option<&str>,
) -> usize {
    #[derive(Serialize)]
    struct Meta<'a> {
        ok: bool,
        query: &'a str,
        returned: usize,
        truncated: bool,
        omitted_in_page: usize,
        next_cursor: Option<&'a str>,
        #[serde(skip_serializing_if = "Option::is_none")]
        hint: Option<&'a str>,
        rows: &'static [u8],
    }
    json_encoded_len(&Meta {
        ok: true,
        query,
        returned,
        truncated,
        omitted_in_page,
        next_cursor,
        hint,
        rows: &[],
    })
}

fn build_query_envelope(
    query_name: &str,
    rows: Vec<Value>,
    truncated: bool,
    omitted_in_page: usize,
    next_cursor: Option<&str>,
    hint: Option<&str>,
) -> Value {
    let mut map = Map::new();
    map.insert("ok".into(), Value::Bool(true));
    map.insert("query".into(), Value::String(query_name.into()));
    map.insert("returned".into(), json!(rows.len()));
    map.insert("truncated".into(), Value::Bool(truncated));
    map.insert("omitted_in_page".into(), json!(omitted_in_page));
    map.insert(
        "next_cursor".into(),
        next_cursor.map_or(Value::Null, |c| Value::String(c.into())),
    );
    if let Some(h) = hint {
        map.insert("hint".into(), Value::String(h.into()));
    }
    map.insert("rows".into(), Value::Array(rows));
    Value::Object(map)
}

fn decode_query_args(
    reg: &RegisteredQuery,
    args: &Map<String, Value>,
) -> Result<Vec<(String, OwnedValue)>, String> {
    for key in args.keys() {
        if !reg.params.iter().any(|(p, _)| p == key) {
            return Err(format!("unexpected parameter `{key}`"));
        }
    }
    let mut out = Vec::with_capacity(reg.params.len());
    for (name, ty) in &reg.params {
        let Some(value) = args.get(name) else {
            return Err(format!("missing required parameter `{name}`"));
        };
        let decoded = decode_scalar(name, *ty, value)?;
        out.push((name.clone(), decoded.to_owned_value()));
    }
    Ok(out)
}

fn valid_cursor(cursor: &str) -> bool {
    !cursor.is_empty()
        && cursor.len() <= MAX_CURSOR_BYTES
        && !cursor.bytes().any(|b| b < 0x20 || b == 0x7f)
}
