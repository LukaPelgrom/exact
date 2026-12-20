//! Separated offline developer workspace preflight MCP (`2025-03-26`) session (`LLP 1238.001`).
//!
//! Keeps [`McpSession`](crate::McpSession), `mcp_progressive_tools()`, and
//! `exact-agent-mcp manifest` untouched (`D1`). All filesystem access and compilation run under
//! [`contract::WorkspacePolicy`] (`D3`, `P11`, `P13`). Zero globals (`P12`); zero app bytes (`P9`).

use std::io::{self, BufRead, Write};
use std::path::Path;

use contract::edits::{hole_info_json, CheckDiagnostic, CheckReport};
use contract::{CompileSession, WorkspacePolicy};
use serde::Serialize;
use serde_json::{json, Map, Value};

use crate::{
    json_encoded_len, jsonrpc_error, jsonrpc_result, parse_rpc_frame, push_json_item_len,
    serve_jsonl_stdio, RpcFrame, SessionBudget, SessionBudgetUsage, MCP_PROTOCOL_VERSION,
};

/// Maximum decoded UTF-8 bytes accepted for a single source file or `check_source` buffer.
pub const MAX_SOURCE_BYTES: usize = 16_384;
/// Maximum cumulative bytes read across one multi-file compile under `WorkspacePolicy`.
pub const MAX_COMPILE_READ_BYTES: usize = 262_144;
/// Maximum directory nesting walked by `list_contract_files`.
pub const MAX_WALK_DEPTH: usize = 8;
/// Maximum total directory entries visited by one `list_contract_files` call.
pub const MAX_WALK_ENTRIES: usize = 2_048;
/// Maximum number of `.contract` files returned by `list_contract_files`.
pub const MAX_LIST_FILES: usize = 128;
/// Default number of `.contract` files returned by `list_contract_files`.
pub const DEFAULT_LIST_FILES: usize = 64;
/// Minimum allowed serialized payload byte budget for `check` / `check_source`.
pub const MIN_RESPONSE_BYTES: usize = 256;
/// Default serialized payload byte budget for `check` / `check_source`.
pub const DEFAULT_RESPONSE_BYTES: usize = 8_192;
/// Maximum allowed serialized payload byte budget for `check` / `check_source`.
pub const MAX_RESPONSE_BYTES: usize = 32_768;

const LOCAL_FILE_CHECK: &str = "exact check web <entry> --json";
const LOCAL_BUFFER_CHECK: &str = "exact check web <entry> --overlays-stdin --json";

/// Offline read-only developer preflight MCP session scoped to one workspace root (`LLP 1238.001`).
pub struct DevPreflightSession {
    policy: WorkspacePolicy,
    compiler: CompileSession,
    budget: SessionBudget,
    usage: SessionBudgetUsage,
    initialized: bool,
}

impl DevPreflightSession {
    /// Creates a new preflight session rooted at `workspace_root` with default session budgets.
    pub fn new(workspace_root: impl AsRef<Path>) -> io::Result<Self> {
        Self::with_budget(workspace_root, SessionBudget::default())
    }

    /// Creates a new preflight session with an explicit [`SessionBudget`].
    pub fn with_budget(
        workspace_root: impl AsRef<Path>,
        budget: SessionBudget,
    ) -> io::Result<Self> {
        let policy =
            WorkspacePolicy::new(workspace_root, MAX_SOURCE_BYTES, MAX_COMPILE_READ_BYTES)?;
        let compiler = CompileSession::with_workspace_policy(policy.clone());
        Ok(Self {
            policy,
            compiler,
            budget,
            usage: SessionBudgetUsage::default(),
            initialized: false,
        })
    }

    /// Layer 1 compiler cache statistics for this session (`LLP 1243.003` D3).
    pub fn cache_stats(&self) -> contract::CacheStats {
        self.compiler.cache_stats()
    }

    /// Canonicalized workspace root directory governed by this session.
    pub fn workspace_root(&self) -> &Path {
        self.policy.root()
    }

    /// Current cumulative call usage tracked by this session (`P12`).
    pub fn usage(&self) -> SessionBudgetUsage {
        self.usage
    }

    /// Returns the closed read-only tool schema advertised by `tools/list`.
    pub fn tools_schema() -> Value {
        json!([
            {
                "name": "check",
                "description": "Type-check and validate a .contract file inside workspace_root using the canonical Contract compiler.",
                "inputSchema": {
                    "type": "object",
                    "additionalProperties": false,
                    "properties": {
                        "path": { "type": "string", "description": "Workspace-relative path (default: app.contract)" },
                        "max_bytes": { "type": "integer", "minimum": MIN_RESPONSE_BYTES, "maximum": MAX_RESPONSE_BYTES }
                    }
                }
            },
            {
                "name": "check_source",
                "description": "Type-check an unsaved in-memory .contract buffer at a workspace-relative path without touching disk.",
                "inputSchema": {
                    "type": "object",
                    "additionalProperties": false,
                    "required": ["path", "source"],
                    "properties": {
                        "path": { "type": "string", "description": "Workspace-relative path for resolution and diagnostics" },
                        "source": { "type": "string", "description": "Unsaved UTF-8 Contract source (<= 16,384 bytes)" },
                        "max_bytes": { "type": "integer", "minimum": MIN_RESPONSE_BYTES, "maximum": MAX_RESPONSE_BYTES }
                    }
                }
            },
            {
                "name": "list_contract_files",
                "description": "Bounded read-only walk listing .contract files inside workspace_root.",
                "inputSchema": {
                    "type": "object",
                    "additionalProperties": false,
                    "properties": {
                        "subdir": { "type": "string", "description": "Optional workspace-relative subdirectory" },
                        "limit": { "type": "integer", "minimum": 1, "maximum": MAX_LIST_FILES }
                    }
                }
            }
        ])
    }

    /// Serves newline-delimited JSON-RPC 2.0 / MCP requests with bounded frame ingress.
    pub fn serve_stdio<R: BufRead, W: Write>(&mut self, reader: R, writer: W) -> io::Result<()> {
        serve_jsonl_stdio(reader, writer, |line| self.handle_line(line))
    }

    /// Handles one JSON-RPC 2.0 / MCP request line. Returns `None` for notifications.
    pub fn handle_line(&mut self, line: &str) -> Option<String> {
        let (id, method, params) = match parse_rpc_frame(line) {
            RpcFrame::Request(id, method, params) => (id, method, params),
            RpcFrame::Reply(reply) => return Some(reply),
            RpcFrame::Ignore => return None,
        };
        let response = match method.as_str() {
            "initialize" => {
                self.initialized = true;
                Ok(json!({
                    "protocolVersion": MCP_PROTOCOL_VERSION,
                    "capabilities": { "tools": {} },
                    "serverInfo": {
                        "name": "exact-agent-mcp-dev-preflight",
                        "version": env!("CARGO_PKG_VERSION")
                    }
                }))
            }
            "ping" => Ok(json!({})),
            _ if !self.initialized => Err((-32002, "session not initialized".to_string())),
            "tools/list" => Ok(json!({ "tools": Self::tools_schema() })),
            "tools/call" => self.handle_tool_call(&params),
            other => Err((-32601, format!("method `{other}` not found"))),
        };
        Some(match response {
            Ok(result) => jsonrpc_result(id, result),
            Err((code, msg)) => jsonrpc_error(id, code, &msg),
        })
    }

    fn handle_tool_call(&mut self, params: &Value) -> Result<Value, (i32, String)> {
        if self.usage.calls >= self.budget.max_calls {
            let payload = json!({
                "ok": false,
                "error": "session_budget_exceeded",
                "max_calls": self.budget.max_calls,
            });
            return wrap_tool_result(payload, true);
        }
        self.usage.calls += 1;

        let Some(obj) = params.as_object() else {
            return Err((-32602, "tools/call requires an object params".into()));
        };
        let Some(name) = obj.get("name").and_then(Value::as_str) else {
            return Err((-32602, "tools/call requires string `name`".into()));
        };
        let args = match obj.get("arguments") {
            Some(Value::Object(map)) => map,
            None => return Err((-32602, "tools/call requires object `arguments`".into())),
            _ => return Err((-32602, "tools/call `arguments` must be an object".into())),
        };
        let (payload, is_error) = match name {
            "check" => self.tool_check(args)?,
            "check_source" => self.tool_check_source(args)?,
            "list_contract_files" => self.tool_list_contract_files(args)?,
            other => return Err((-32602, format!("unknown preflight tool `{other}`"))),
        };
        wrap_tool_result(payload, is_error)
    }

    fn tool_check(&mut self, args: &Map<String, Value>) -> Result<(Value, bool), (i32, String)> {
        reject_unknown_keys(args, &["path", "max_bytes"])?;
        let raw_path = match args.get("path") {
            Some(Value::String(s)) => s.as_str(),
            None => "app.contract",
            _ => return Err((-32602, "`path` must be a string".into())),
        };
        let max_bytes = parse_max_bytes(args)?;
        let (canonical, rel_file, source) =
            match self.policy.read_relative_file(raw_path, MAX_SOURCE_BYTES) {
                Ok(ok) => ok,
                Err(err) => {
                    let detail = self.policy.scrub_message(&err.to_string());
                    let mut refusal = json!({
                        "ok": false, "error": "workspace_read_refused", "detail": detail,
                    });
                    if err.kind() == io::ErrorKind::Other && detail.ends_with("-byte read limit") {
                        refusal["local_check"] = json!(LOCAL_FILE_CHECK);
                        if json_encoded_len(&refusal) > max_bytes {
                            refusal["detail"] =
                                json!(format!("File exceeds {MAX_SOURCE_BYTES}-byte read limit"));
                        }
                    }
                    return Ok((refusal, true));
                }
            };
        let report = self.compiler.check_path_source(&canonical, &source);
        Ok(self.format_report(&rel_file, &report, max_bytes, LOCAL_FILE_CHECK))
    }

    fn tool_check_source(
        &mut self,
        args: &Map<String, Value>,
    ) -> Result<(Value, bool), (i32, String)> {
        reject_unknown_keys(args, &["path", "source", "max_bytes"])?;
        let Some(raw_path) = args.get("path").and_then(Value::as_str) else {
            return Err((-32602, "`path` must be a string".into()));
        };
        let Some(source) = args.get("source").and_then(Value::as_str) else {
            return Err((-32602, "`source` must be a string".into()));
        };
        if source.len() > MAX_SOURCE_BYTES {
            return Ok((
                json!({
                    "ok": false,
                    "error": "source_exceeds_max_bytes",
                    "max_source_bytes": MAX_SOURCE_BYTES,
                    "local_check": LOCAL_BUFFER_CHECK,
                }),
                true,
            ));
        }
        let max_bytes = parse_max_bytes(args)?;
        let (resolved, rel_file) = match self.policy.resolve_relative_path(raw_path) {
            Ok(ok) => ok,
            Err(err) => {
                return Ok((
                    json!({
                        "ok": false,
                        "error": "workspace_path_refused",
                        "detail": self.policy.scrub_message(&err.to_string()),
                    }),
                    true,
                ));
            }
        };
        let report = self.compiler.check_path_source(&resolved, source);
        Ok(self.format_report(&rel_file, &report, max_bytes, LOCAL_BUFFER_CHECK))
    }

    fn tool_list_contract_files(
        &self,
        args: &Map<String, Value>,
    ) -> Result<(Value, bool), (i32, String)> {
        reject_unknown_keys(args, &["subdir", "limit"])?;
        let subdir = match args.get("subdir") {
            Some(Value::String(s)) => Some(s.as_str()),
            None => None,
            _ => return Err((-32602, "`subdir` must be a string".into())),
        };
        let limit = match args.get("limit") {
            Some(Value::Number(n)) => {
                let raw = n
                    .as_u64()
                    .ok_or_else(|| (-32602, "`limit` must be a positive integer".into()))?;
                let v = usize::try_from(raw)
                    .ok()
                    .filter(|v| (1..=MAX_LIST_FILES).contains(v))
                    .ok_or_else(|| {
                        (
                            -32602,
                            format!("`limit` must be within 1..={MAX_LIST_FILES}"),
                        )
                    })?;
                v
            }
            None => DEFAULT_LIST_FILES,
            _ => return Err((-32602, "`limit` must be an integer".into())),
        };
        match self
            .policy
            .list_contract_files(subdir, limit, MAX_WALK_DEPTH, MAX_WALK_ENTRIES)
        {
            Ok((root_relative, files, truncated)) => Ok((
                json!({
                    "root_relative": root_relative,
                    "files": files,
                    "truncated": truncated,
                }),
                false,
            )),
            Err(err) => Ok((
                json!({
                    "ok": false,
                    "error": "workspace_walk_refused",
                    "detail": self.policy.scrub_message(&err.to_string()),
                }),
                true,
            )),
        }
    }

    fn normalize_or_redact(&self, raw: &str, fallback: &str) -> String {
        if raw.is_empty() {
            return fallback.to_owned();
        }
        self.policy
            .normalize_path_str(raw)
            .unwrap_or_else(|| "<outside-workspace>".to_owned())
    }

    fn project_diagnostic(&self, diag: &CheckDiagnostic, default_file: &str) -> Value {
        let file = diag
            .error
            .file
            .as_deref()
            .map(|p| self.normalize_or_redact(&p.to_string_lossy(), default_file))
            .unwrap_or_else(|| default_file.to_owned());
        let related: Vec<Value> = diag
            .error
            .related
            .iter()
            .map(|r| {
                let rfile = r
                    .file
                    .as_deref()
                    .map(|p| self.normalize_or_redact(&p.to_string_lossy(), &file))
                    .unwrap_or_else(|| file.clone());
                json!({
                    "file": rfile,
                    "line": r.span.line,
                    "col": r.span.col,
                    "end_col": r.span.end_col,
                    "note": self.policy.scrub_message(&r.note),
                })
            })
            .collect();
        let hole = diag
            .hole
            .as_ref()
            .map(hole_info_json)
            .unwrap_or(Value::Null);
        let fixes: Vec<Value> = diag
            .fixes
            .iter()
            .map(|fix| {
                let mut val = fix.to_json_value();
                if let Some(files) = val
                    .get_mut("action")
                    .and_then(|a| a.get_mut("files"))
                    .and_then(Value::as_array_mut)
                {
                    for f in files {
                        if let Some(raw) = f.get("file").and_then(Value::as_str) {
                            let norm = self.normalize_or_redact(raw, &file);
                            f["file"] = Value::String(norm);
                        }
                    }
                }
                val
            })
            .collect();
        json!({
            "id": diag.error.id,
            "severity": if diag.error.is_warning() { "warning" } else { "error" },
            "message": self.policy.scrub_message(&diag.error.message),
            "file": file,
            "line": diag.error.span.line,
            "col": diag.error.span.col,
            "end_col": diag.error.span.end_col,
            "related": related,
            "hole": hole,
            "fixes": fixes,
        })
    }

    fn format_report(
        &self,
        rel_file: &str,
        report: &CheckReport,
        max_bytes: usize,
        local_check: &str,
    ) -> (Value, bool) {
        let errors = report.error_count();
        let warnings = report.diagnostics.len().saturating_sub(errors);
        let total = report.diagnostics.len();

        let read_limit = report.diagnostics.iter().any(|d| {
            (d.error.id == "contract-use-unreadable"
                && d.error.message.ends_with("-byte read limit"))
                || (d.error.id == "data-file-too-large"
                    && d.error.message.contains("active workspace read limit"))
        });
        let with_local_check = |mut payload: Value| {
            if read_limit {
                payload["local_check"] = json!(local_check);
            }
            payload
        };
        let make_envelope = |truncated: bool, diags: Vec<Value>, holes: Vec<Value>| {
            with_local_check(json!({
                "ok": report.ok,
                "file": rel_file,
                "errors": errors,
                "warnings": warnings,
                "total_diagnostics": total,
                "truncated": truncated,
                "diagnostics": diags,
                "holes": holes,
            }))
        };

        #[derive(Serialize)]
        struct ReportMeta<'a> {
            ok: bool,
            file: &'a str,
            errors: usize,
            warnings: usize,
            total_diagnostics: usize,
            truncated: bool,
            diagnostics: &'static [u8],
            holes: &'static [u8],
            #[serde(skip_serializing_if = "Option::is_none")]
            local_check: Option<&'a str>,
        }
        let meta_len = |truncated: bool| {
            json_encoded_len(&ReportMeta {
                ok: report.ok,
                file: rel_file,
                errors,
                warnings,
                total_diagnostics: total,
                truncated,
                diagnostics: &[],
                holes: &[],
                local_check: read_limit.then_some(local_check),
            })
        };
        let base_trunc = meta_len(true);
        if base_trunc > max_bytes {
            let refusal = with_local_check(json!({
                "ok": false,
                "error": "base_envelope_exceeds_max_bytes",
                "max_bytes": max_bytes,
            }));
            return (refusal, true);
        }

        let mut projected: Vec<(Value, usize)> = Vec::with_capacity(report.diagnostics.len());
        let mut total_diags_bytes = 0usize;
        for d in &report.diagnostics {
            let v = self.project_diagnostic(d, rel_file);
            let len = json_encoded_len(&v);
            total_diags_bytes = push_json_item_len(total_diags_bytes, projected.is_empty(), len);
            projected.push((v, len));
        }
        let mut projected_holes: Vec<(Value, usize)> = Vec::new();
        let mut total_holes_bytes = 0usize;
        for d in &report.diagnostics {
            let Some(info) = d.hole.as_ref() else {
                continue;
            };
            let file = d
                .error
                .file
                .as_deref()
                .map(|p| self.normalize_or_redact(&p.to_string_lossy(), rel_file))
                .unwrap_or_else(|| rel_file.to_owned());
            let v = json!({
                "file": file,
                "line": d.error.span.line,
                "col": d.error.span.col,
                "end_col": d.error.span.end_col,
                "info": hole_info_json(info),
            });
            let len = json_encoded_len(&v);
            total_holes_bytes =
                push_json_item_len(total_holes_bytes, projected_holes.is_empty(), len);
            projected_holes.push((v, len));
        }

        if meta_len(false)
            .saturating_add(total_diags_bytes)
            .saturating_add(total_holes_bytes)
            <= max_bytes
        {
            let diags = projected.into_iter().map(|(v, _)| v).collect();
            let holes = projected_holes.into_iter().map(|(v, _)| v).collect();
            return (make_envelope(false, diags, holes), false);
        }

        // Pack holes first, then diagnostics, always verifying complete payload fits with `truncated: true`.
        let mut kept_holes = Vec::new();
        let mut holes_bytes = 0usize;
        for (hole, len) in projected_holes {
            let next_bytes = push_json_item_len(holes_bytes, kept_holes.is_empty(), len);
            if base_trunc.saturating_add(next_bytes) <= max_bytes {
                holes_bytes = next_bytes;
                kept_holes.push(hole);
            } else {
                break;
            }
        }
        let mut kept_diags = Vec::new();
        let mut diags_bytes = 0usize;
        let mut first_unfit = None;
        for (diag, len) in projected {
            let next_bytes = push_json_item_len(diags_bytes, kept_diags.is_empty(), len);
            if base_trunc
                .saturating_add(holes_bytes)
                .saturating_add(next_bytes)
                <= max_bytes
            {
                diags_bytes = next_bytes;
                kept_diags.push(diag);
            } else {
                if kept_diags.is_empty() {
                    first_unfit = Some(diag);
                }
                break;
            }
        }
        if let Some(mut summary) = first_unfit {
            if let Some(obj) = summary.as_object_mut() {
                obj.insert("fixes".into(), json!([]));
                obj.insert("related".into(), json!([]));
                obj.insert("hole".into(), Value::Null);
                if let Some(msg) = obj.get("message").and_then(Value::as_str) {
                    let capped: String = msg.chars().take(64).collect();
                    obj.insert("message".into(), Value::String(capped));
                }
            }
            if base_trunc
                .saturating_add(holes_bytes)
                .saturating_add(json_encoded_len(&summary))
                <= max_bytes
            {
                kept_diags.push(summary);
            }
        }
        (make_envelope(true, kept_diags, kept_holes), false)
    }
}

fn wrap_tool_result(payload: Value, is_error: bool) -> Result<Value, (i32, String)> {
    let text = serde_json::to_string(&payload)
        .map_err(|e| (-32603, format!("serialize tool result: {e}")))?;
    Ok(json!({
        "content": [{ "type": "text", "text": text }],
        "structuredContent": payload,
        "isError": is_error,
    }))
}

fn reject_unknown_keys(map: &Map<String, Value>, allowed: &[&str]) -> Result<(), (i32, String)> {
    for key in map.keys() {
        if !allowed.contains(&key.as_str()) {
            return Err((-32602, format!("unexpected argument `{key}`")));
        }
    }
    Ok(())
}

fn parse_max_bytes(args: &Map<String, Value>) -> Result<usize, (i32, String)> {
    match args.get("max_bytes") {
        Some(Value::Number(n)) => {
            let raw = n
                .as_u64()
                .ok_or_else(|| (-32602, "`max_bytes` must be a positive integer".into()))?;
            let v = usize::try_from(raw)
                .ok()
                .filter(|v| (MIN_RESPONSE_BYTES..=MAX_RESPONSE_BYTES).contains(v))
                .ok_or_else(|| {
                    (
                        -32602,
                        format!(
                            "`max_bytes` must be within {MIN_RESPONSE_BYTES}..={MAX_RESPONSE_BYTES}"
                        ),
                    )
                })?;
            Ok(v)
        }
        None => Ok(DEFAULT_RESPONSE_BYTES),
        _ => Err((-32602, "`max_bytes` must be an integer".into())),
    }
}
