//! Multi-file `contract check` and machine-applicable `exact_diag::Fix` edit harvesting
//! (`LLP 1223.003` D2).
//!
//! Produces one canonical edit schema aligned with `exact_diag::Fix` (`"sha256:<64-hex>"`
//! revisions, `"text"` replacements, and kebab-case `"machine-applicable" | "possibly-wrong" | "none"`
//! applicability) consumable directly by both `contract check --fix` and `exact fix`.

mod slate_legacy;
pub(crate) use slate_legacy::record_copy_replacement;

use crate::CompileError;
use contract_syntax::Span;
use sha2::{Digest, Sha256};
use std::cell::OnceCell;
use std::collections::BTreeMap;
use std::path::Path;

/// Fix applicability aligned with `exact_diag::Applicability` (`LLP 1223.003` D2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FixApplicability {
    /// Safe to apply mechanically without user confirmation.
    MachineApplicable,
    /// Plausible repair that needs author review; never auto-applied.
    PossiblyWrong,
    /// Guidance only.
    None,
}

impl FixApplicability {
    /// Kebab-case wire string matching `exact_diag::Applicability`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::MachineApplicable => "machine-applicable",
            Self::PossiblyWrong => "possibly-wrong",
            Self::None => "none",
        }
    }
}

/// Single UTF-8 byte replacement aligned with `exact_diag::Replacement`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextReplacement {
    /// Inclusive start UTF-8 byte offset.
    pub start: usize,
    /// Exclusive end UTF-8 byte offset.
    pub end: usize,
    /// Replacement text.
    pub text: String,
}

/// Per-file edit bundle carrying `"sha256:<64-hex>"` revision aligned with `exact_diag::FileEdit`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileReplacement {
    /// File path as authored/resolved.
    pub file: String,
    /// `"sha256:<64-hex>"` digest of the file content this edit targets.
    pub revision: String,
    /// Non-overlapping replacements in UTF-8 byte order.
    pub replacements: Vec<TextReplacement>,
}

/// Structured diagnostic fix aligned with `exact_diag::Fix`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiagnosticFix {
    /// Human-readable title describing the repair.
    pub title: String,
    /// Safety classification.
    pub applicability: FixApplicability,
    /// Per-file byte replacements.
    pub files: Vec<FileReplacement>,
}

impl DiagnosticFix {
    /// Serialize into `exact_diag::Fix`-compatible JSON (`action.kind = "edit"`).
    pub fn to_json_value(&self) -> serde_json::Value {
        serde_json::json!({
            "title": self.title,
            "applicability": self.applicability.as_str(),
            "action": {
                "kind": "edit",
                "files": self.files.iter().map(|f| serde_json::json!({
                    "file": f.file,
                    "revision": f.revision,
                    "replacements": f.replacements.iter().map(|r| serde_json::json!({
                        "start": r.start,
                        "end": r.end,
                        "text": r.text,
                    })).collect::<Vec<_>>(),
                })).collect::<Vec<_>>(),
            }
        })
    }
}

/// One diagnostic from `check_path` / `check_path_source` together with harvested fixes
/// and typed `?` hole metadata when `error.id == "type-hole"`.
#[derive(Debug, Clone, PartialEq)]
pub struct CheckDiagnostic {
    /// Compiler diagnostic (error or warning).
    pub error: CompileError,
    /// Structured typed-hole metadata directly from `contract_types` (never prose-parsed).
    pub hole: Option<contract_types::HoleInfo>,
    /// Harvested structured edits (may be empty).
    pub fixes: Vec<DiagnosticFix>,
}

impl CheckDiagnostic {
    /// Serialize the diagnostic, hole metadata and fixes captured by this check.
    pub fn to_json_value(&self) -> serde_json::Value {
        self.error.json_with_edits(self.hole.as_ref(), &self.fixes)
    }
}

/// Serialize a [`contract_types::HoleInfo`] into canonical structured JSON.
pub fn hole_info_json(info: &contract_types::HoleInfo) -> serde_json::Value {
    serde_json::json!({
        "context": info.context,
        "expected": info.expected,
        "inScope": info.in_scope.iter().map(|(n, t)| serde_json::json!({
            "name": n,
            "type": t,
        })).collect::<Vec<_>>(),
        "candidates": info.candidates,
    })
}

/// Multi-file check report produced by [`check_path`] and [`check_path_source`].
#[derive(Debug, Clone)]
pub struct CheckReport {
    /// Entry file display path.
    pub file: String,
    /// True iff no error-severity diagnostic was emitted (warnings alone keep `ok = true`).
    pub ok: bool,
    /// All diagnostics in compiler order (uncapped for `type-hole` and `analyze-read-after-assign`).
    pub diagnostics: Vec<CheckDiagnostic>,
    /// Exact source texts observed for every file referenced in diagnostics.
    pub files: BTreeMap<String, String>,
}

impl CheckReport {
    /// Count of error-severity (non-warning) diagnostics.
    pub fn error_count(&self) -> usize {
        self.diagnostics
            .iter()
            .filter(|d| !d.error.is_warning())
            .count()
    }

    /// Serialize to JSON for `contract check --json`.
    pub fn to_json_value(&self) -> serde_json::Value {
        serde_json::json!({
            "file": self.file,
            "ok": self.ok,
            "errors": self.error_count(),
            "diagnostics": self.diagnostics.iter().map(CheckDiagnostic::to_json_value).collect::<Vec<_>>(),
        })
    }
}

/// Compute `"sha256:<64-hex>"` matching `exact_diag::revision`.
pub fn sha256_revision(text: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let digest = Sha256::digest(text.as_bytes());
    let mut out = String::with_capacity(7 + 64);
    out.push_str("sha256:");
    for byte in digest {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0xf) as usize] as char);
    }
    out
}

/// Convert a 1-based `(line, col, end_col)` [`Span`] into clamped UTF-8 byte offsets `[start, end)`.
pub fn span_byte_range(text: &str, span: Span) -> Option<(usize, usize)> {
    let start = match span.line {
        0 => return None,
        1 => 0,
        n => text.match_indices('\n').nth(n as usize - 2)?.0 + 1,
    };
    let line = text[start..].split('\n').next()?;
    Some(on_line(line, start, span))
}

/// Resolve spans against one immutable source, indexing lines as they are requested.
pub fn span_ranges(text: &str) -> impl FnMut(Span) -> Option<(usize, usize)> + '_ {
    let mut breaks = Vec::new();
    move |span| indexed_range(text, &mut breaks, span)
}

/// Resolve a file's byte spans to diagnostic ranges with character columns.
pub fn diagnostic_ranges(
    file: String,
    text: &str,
) -> impl FnMut(Span) -> Option<exact_diag::Range> + '_ {
    let mut lookup = span_ranges(text);
    move |span| {
        let Some((start, end)) = lookup(span) else {
            // The lexer places EOF on the next line even without a final newline.
            return (span.col == 1
                && span.end_col == 1
                && span.line as usize == text.lines().count() + 1)
                .then(|| exact_diag::Range::in_text(&file, text, text.len(), text.len()));
        };
        let prefix = text[..start].rsplit('\n').next().unwrap();
        Some(exact_diag::Range {
            file: file.clone(),
            start,
            end,
            line: span.line as usize,
            column: prefix.chars().count() + 1,
        })
    }
}

fn indexed_range(text: &str, breaks: &mut Vec<usize>, span: Span) -> Option<(usize, usize)> {
    let line = span.line.checked_sub(1)? as usize;
    while breaks.len() <= line {
        let start = breaks.last().map_or(0, |at| at + 1);
        let rest = text.get(start..)?;
        breaks.push(start + rest.find('\n').unwrap_or(rest.len()));
    }
    let start = line.checked_sub(1).map_or(0, |i| breaks[i] + 1);
    Some(on_line(&text[start..breaks[line]], start, span))
}

fn on_line(line: &str, start: usize, span: Span) -> (usize, usize) {
    let at = |col: u32| start + line.floor_char_boundary(col.saturating_sub(1) as usize);
    (at(span.col), at(span.end_col.max(span.col)))
}

/// Unambiguous non-Contract tag aliases harvested as `MachineApplicable` renames.
fn unambiguous_tag_rename(tag: &str) -> Option<&'static str> {
    Some(match tag {
        "hstack" => "row",
        "vstack" => "column",
        "divider" => "hr",
        "span" => "text",
        "img" => "image",
        _ => return None,
    })
}

fn single_edit_fix(
    title: impl Into<String>,
    applicability: FixApplicability,
    file: &str,
    revision: String,
    span: (usize, usize),
    replacement: impl Into<String>,
) -> DiagnosticFix {
    DiagnosticFix {
        title: title.into(),
        applicability,
        files: vec![FileReplacement {
            file: file.to_string(),
            revision,
            replacements: vec![TextReplacement {
                start: span.0,
                end: span.1,
                text: replacement.into(),
            }],
        }],
    }
}

#[derive(Default)]
struct FileFixCache {
    breaks: Vec<usize>,
    revision: OnceCell<String>,
    retired: OnceCell<Vec<(usize, usize, String)>>,
}

impl FileFixCache {
    fn revision(&self, text: &str) -> String {
        self.revision.get_or_init(|| sha256_revision(text)).clone()
    }
    fn retired(&self, text: &str) -> &[(usize, usize, String)] {
        self.retired
            .get_or_init(|| contract_syntax::migrate::retired_edits(text))
    }
}

/// Harvest structured edits for a single `CompileError` given its exact file text.
pub fn fixes_for_error(error: &CompileError, file_display: &str, text: &str) -> Vec<DiagnosticFix> {
    let range = span_byte_range(text, error.span);
    fixes_for_error_with_hole(
        error,
        None,
        file_display,
        text,
        range,
        &FileFixCache::default(),
    )
}

/// Harvest structured edits for a single `CompileError`, preferring typed [`HoleInfo`]
/// over prose fallback when available.
fn fixes_for_error_with_hole(
    error: &CompileError,
    hole: Option<&contract_types::HoleInfo>,
    file_display: &str,
    text: &str,
    range: Option<(usize, usize)>,
    cache: &FileFixCache,
) -> Vec<DiagnosticFix> {
    let mut fixes = Vec::new();
    let mut push = |title: String, app, span, rep: String| {
        fixes.push(single_edit_fix(
            title,
            app,
            file_display,
            cache.revision(text),
            span,
            rep,
        ));
    };

    // Only a complete method rewrite is safe. A nearby edit can remove the name alone.
    // `syntax-method-form`: `length(xs)` -> `xs.length`, `method(recv, args)` -> `recv.method(args)`.
    if error.id == "syntax-method-form" {
        if let Some((start, _)) = range {
            if let Some((call_end, replacement)) = rewrite_method_form_call(text, start) {
                push(
                    format!("Rewrite as method call `{replacement}`"),
                    FixApplicability::MachineApplicable,
                    (start, call_end),
                    replacement,
                );
                return fixes;
            }
        }
    } else if contract_syntax::migrate::is_retired(&error.id) {
        if let Some((start, end)) = range {
            let retired = cache.retired(text);
            let first = retired.partition_point(|(s, ..)| *s < start.saturating_sub(2));
            let matching: Vec<TextReplacement> = retired[first..]
                .iter()
                .take_while(|(s, ..)| *s <= end + 2)
                .map(|(s, e, t)| TextReplacement {
                    start: *s,
                    end: *e,
                    text: t.clone(),
                })
                .collect();
            if !matching.is_empty() {
                return vec![DiagnosticFix {
                    title: format!("Rewrite retired spelling ({})", error.id),
                    applicability: FixApplicability::MachineApplicable,
                    files: vec![FileReplacement {
                        file: file_display.to_string(),
                        revision: cache.revision(text),
                        replacements: matching,
                    }],
                }];
            }
        }
    }

    // `syntax-brace-call-parens`: `text "hi"` inside `{ ... }` -> `text("hi")`.
    if error.id == "syntax-brace-call-parens" {
        if let Some((start, _)) = range {
            if let Some((rs, re, rep)) = rewrite_brace_call_parens(text, start) {
                push(
                    "Wrap element arguments in parentheses".into(),
                    FixApplicability::MachineApplicable,
                    (rs, re),
                    rep,
                );
                return fixes;
            }
        }
    }

    // `syntax-nested-optional`: `T??` -> `option<option<T>>`.
    if error.id == "syntax-nested-optional" {
        if let Some((start, end)) = range {
            if let Some((rs, re, base)) = find_nested_optional(text, start, end) {
                let rep = format!("option<option<{base}>>");
                push(
                    format!("Replace `{base}??` with `{rep}`"),
                    FixApplicability::MachineApplicable,
                    (rs, re),
                    rep,
                );
                return fixes;
            }
        }
    }

    // Renamed element / style / event attributes via canonical `contract_lower::tags::renamed`.
    if matches!(
        error.id.as_str(),
        "lower-unknown-attr" | "lower-renamed-attr" | "type-unknown-prop" | "syntax-renamed-attr"
    ) {
        if let Some((start, end)) = range {
            let (ts, te, tok) = ident_at(text, start, end);
            if let Some(new_name) = contract_lower::tags::renamed(tok).filter(|n| !n.contains(' '))
            {
                push(
                    format!("Rename `{tok}` to `{new_name}`"),
                    FixApplicability::MachineApplicable,
                    (ts, te),
                    new_name.into(),
                );
                return fixes;
            }
        }
    }

    // Unambiguous tag renames (`hstack` -> `row`, `vstack` -> `column`, `divider` -> `hr`, `span` -> `text`, `img` -> `image`).
    if error.id == "lower-unknown-tag" {
        if let Some((start, end)) = range {
            let (ts, te, tok) = ident_at(text, start, end);
            if let Some(new_tag) = unambiguous_tag_rename(tok) {
                push(
                    format!("Rename tag `{tok}` to `{new_tag}`"),
                    FixApplicability::MachineApplicable,
                    (ts, te),
                    new_tag.into(),
                );
                return fixes;
            }
        }
    }

    // Exact-equivalent method/Math idiom rewrites (`contains` -> `includes`, `replace` -> `replaceAll`,
    //    `substring` -> `slice`, `Math.floor/ceil/round` -> `floor/ceil/round`).
    if matches!(
        error.id.as_str(),
        "type-unknown-method"
            | "type-refused-idiom"
            | "type-unknown-name"
            | "type-unknown-field"
            | "type-member-non-record"
            | "syntax-refused-idiom"
            | "syntax-method-call"
    ) {
        if let Some((start, end)) = range {
            if let Some((rs, re, rep, title)) = rewrite_exact_idiom(text, start, end) {
                push(title, FixApplicability::MachineApplicable, (rs, re), rep);
                return fixes;
            }
        }
    }

    if error.id == "lower-level-without-heading" {
        if let Some((at, _)) = range.filter(|&(start, end)| &text[start..end] == "aria-level") {
            let role = if needs_argument_comma(&text[..at]) {
                "role=\"heading\", "
            } else {
                "role=\"heading\" "
            };
            push(
                "Mark this element as a heading".into(),
                FixApplicability::PossiblyWrong,
                (at, at),
                role.into(),
            );
            return fixes;
        }
    }

    // `lower-list-virtualized`: insert `virtualized=true` on `list`.
    if error.id == "lower-list-virtualized" {
        if let Some((start, end)) = range {
            if let Some((ins, ins_text)) = insert_virtualized_attr(text, start, end) {
                push(
                    "Add `virtualized=true` to `list`".into(),
                    FixApplicability::MachineApplicable,
                    (ins, ins),
                    ins_text,
                );
                return fixes;
            }
        }
    }

    // Contract Slate v1 / LLP 1249 local retired spellings (`exact fix`).
    if let Some(fix) = slate_legacy::slate_legacy_fix(error, file_display, text, range, cache) {
        fixes.push(fix);
        return fixes;
    }

    // `PossiblyWrong` suggestions (never auto-applied).
    if error.id == "syntax-no-out-member" {
        if let Some((start, end)) = range {
            let (ts, te, tok) = ident_at(text, start, end);
            if tok == "out" {
                push(
                    "Replace `out` with `derive`".into(),
                    FixApplicability::PossiblyWrong,
                    (ts, te),
                    "derive".into(),
                );
            }
        }
    } else if error.id == "type-hole" {
        if let Some((start, end)) = range {
            let owned_fallback;
            let info = match hole {
                Some(h) => Some(h),
                None => {
                    owned_fallback = contract_types::HoleInfo::from_message(&error.message);
                    owned_fallback.as_ref()
                }
            };
            if let Some(cand) = info
                .filter(|i| i.candidates.len() == 1)
                .map(|i| &i.candidates[0])
            {
                push(
                    format!("Fill typed hole `?` with `{cand}`"),
                    FixApplicability::PossiblyWrong,
                    (start, end.max(start + 1).min(text.len())),
                    cand.clone(),
                );
            }
        }
    } else if error.id == "type-refinement-unproved" {
        if let Some((start, end)) = range {
            if let Some((lo, hi)) = parse_refinement_bounds(&error.message) {
                let expr_src = text[start..end].trim();
                if !expr_src.is_empty() {
                    let rep = format!("max({lo}, min({hi}, {expr_src}))");
                    push(
                        format!("Clamp expression with `{rep}`"),
                        FixApplicability::PossiblyWrong,
                        (start, end),
                        rep,
                    );
                }
            }
        }
    } else if error.id == "analyze-undeclared-capability" {
        if let Some(cap) = extract_backticked_after(&error.message, "declare `")
            .or_else(|| extract_backticked_after(&error.message, "add `"))
        {
            if let Some(close) = find_app_uses_close_bracket(text) {
                let sep = if text[..close].trim_end().ends_with('[') {
                    ""
                } else {
                    ", "
                };
                push(
                    format!("Add `{cap}` to `app ... uses [...]`"),
                    FixApplicability::PossiblyWrong,
                    (close, close),
                    format!("{sep}{cap}"),
                );
            }
        }
    } else if error.id == "type-match-nonexhaustive" {
        let missing = extract_missing_match_arms(&error.message);
        if !missing.is_empty() {
            if let Some((start, _)) = range {
                if let Some((insert_at, braced)) = find_match_insert_point(text, start) {
                    let match_line_start = text[..start].rfind('\n').map_or(0, |i| i + 1);
                    let base_indent = text[match_line_start..start]
                        .chars()
                        .take_while(|c| *c == ' ')
                        .count();
                    let arm_indent = " ".repeat(base_indent + 2);
                    let body_indent = " ".repeat(base_indent + 4);
                    let is_expr_match = braced && text[start..insert_at].contains("=>");
                    let inserted: String = missing
                        .iter()
                        .map(|m| {
                            if is_expr_match {
                                format!("{arm_indent}case {m} => ?\n")
                            } else if braced {
                                format!("{arm_indent}case {m} {{ ? }}\n")
                            } else {
                                format!("{arm_indent}{m}:\n{body_indent}?\n")
                            }
                        })
                        .collect();
                    let title = if missing.len() == 1 {
                        if is_expr_match {
                            format!("Insert missing arm `case {} => ?`", missing[0])
                        } else if braced {
                            format!("Insert missing arm `case {} {{ ? }}`", missing[0])
                        } else {
                            format!("Insert missing arm `{}: ?`", missing[0])
                        }
                    } else {
                        format!("Insert {} missing match arms", missing.len())
                    };
                    push(
                        title,
                        FixApplicability::PossiblyWrong,
                        (insert_at, insert_at),
                        inserted,
                    );
                }
            }
        }
    }

    fixes
}

/// Compute a `MachineApplicable` fix for a single file's `UseFix` lines via `sources::uses::apply`.
fn use_fix_to_diagnostic_fix(
    file_display: &str,
    orig_text: &str,
    lines: &[crate::sources::UseLine],
    cache: &FileFixCache,
) -> Option<DiagnosticFix> {
    if lines.is_empty() {
        return None;
    }
    let updated = crate::sources::apply_use_lines(orig_text, lines);
    if updated == orig_text {
        return None;
    }
    let (start, end, rep) = minimal_diff_range(orig_text, &updated);
    let title = if lines.len() == 1 {
        format!("Add `{}`", lines[0].text)
    } else {
        format!("Update {} `use` lines", lines.len())
    };
    Some(single_edit_fix(
        title,
        FixApplicability::MachineApplicable,
        file_display,
        cache.revision(orig_text),
        (start, end),
        rep,
    ))
}

fn minimal_diff_range(old: &str, new: &str) -> (usize, usize, String) {
    let ob = old.as_bytes();
    let nb = new.as_bytes();
    let mut prefix = 0usize;
    let max_pre = ob.len().min(nb.len());
    while prefix < max_pre && ob[prefix] == nb[prefix] {
        prefix += 1;
    }
    while prefix > 0 && (!old.is_char_boundary(prefix) || !new.is_char_boundary(prefix)) {
        prefix -= 1;
    }
    let mut old_end = ob.len();
    let mut new_end = nb.len();
    while old_end > prefix && new_end > prefix && ob[old_end - 1] == nb[new_end - 1] {
        old_end -= 1;
        new_end -= 1;
    }
    while old_end < ob.len() && !old.is_char_boundary(old_end) {
        old_end += 1;
        new_end += 1;
    }
    (prefix, old_end, new[prefix..new_end].to_string())
}

/// Multi-file check entrypoint reading `path` from disk (and all `use` targets).
pub fn check_path(path: &Path) -> CheckReport {
    let display = path.to_string_lossy().to_string();
    let src = match std::fs::read_to_string(path) {
        Ok(s) => s,
        Err(e) => {
            return CheckReport {
                file: display,
                ok: false,
                diagnostics: vec![CheckDiagnostic {
                    error: CompileError {
                        pass: "use",
                        id: "contract-unreadable".into(),
                        message: format!("{}: {e}", path.display()),
                        span: Span::default(),
                        file: Some(path.into()),
                        related: Box::new([]),
                    },
                    hole: None,
                    fixes: Vec::new(),
                }],
                files: BTreeMap::new(),
            };
        }
    };
    check_path_source(path, &src)
}

/// Multi-file check entrypoint over an in-memory root snapshot `src` at `path` scoped by a
/// compiler-wide [`WorkspacePolicy`](crate::WorkspacePolicy) (`LLP 1238.001` D3).
pub fn check_path_source_with_policy(
    path: &Path,
    src: &str,
    policy: &crate::WorkspacePolicy,
) -> CheckReport {
    let mut cx = crate::cx::CompileCx::empty();
    cx.policy = Some(crate::workspace_policy::ActivePolicy::from_policy(policy));
    check_path_source_in(&mut cx, path, src)
}

/// Multi-file check entrypoint over an in-memory root snapshot `src` at `path` (supports `--stdin`).
pub fn check_path_source(path: &Path, src: &str) -> CheckReport {
    let mut cx = crate::cx::CompileCx::empty();
    check_path_source_in(&mut cx, path, src)
}

pub(crate) fn check_path_source_in(
    cx: &mut crate::cx::CompileCx<'_>,
    path: &Path,
    src: &str,
) -> CheckReport {
    let display = path.to_string_lossy().to_string();
    let mut files = BTreeMap::new();
    files.insert(display.clone(), src.to_string());

    let canonical = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let prev_canon = cx
        .contract_overlays
        .insert(canonical.clone(), std::sync::Arc::<str>::from(src));
    let prev_raw = (canonical != path)
        .then(|| {
            cx.contract_overlays
                .insert(path.to_path_buf(), std::sync::Arc::<str>::from(src))
        })
        .flatten();

    let mut warnings = Vec::new();
    let (compiled, checked) = crate::lowered::check_path_with_holes(cx, path, src, &mut warnings);
    warnings.sort_by_key(crate::warning_rank);

    // Harvest multi-file missing-`use` fixes when any `contract-use-missing` fired.
    let mut fix_caches: BTreeMap<String, FileFixCache> = BTreeMap::new();
    let mut use_fixes_by_file: BTreeMap<String, Vec<DiagnosticFix>> = BTreeMap::new();
    if let Err(ref errs) = compiled {
        if errs.iter().any(|e| e.id == "contract-use-missing") {
            let app_root = path
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or_else(|| Path::new("."))
                .canonicalize()
                .unwrap_or_else(|_| {
                    path.parent()
                        .filter(|p| !p.as_os_str().is_empty())
                        .unwrap_or_else(|| Path::new("."))
                        .to_path_buf()
                });
            if let Ok(ufixes) = crate::sources::collect_use_fixes(cx, path, src, &app_root) {
                for uf in ufixes {
                    let fdisp = display_for_target(&display, &canonical, &uf.path);
                    let ftext = if uf.path == canonical || uf.path == path {
                        src.to_string()
                    } else {
                        crate::workspace_policy::diagnostic_source(
                            cx.policy.as_mut(),
                            &uf.path,
                            checked.texts.get(&uf.path),
                        )
                        .unwrap_or_default()
                    };
                    let ftext = files.entry(fdisp.clone()).or_insert(ftext);
                    let cache = fix_caches.entry(fdisp.clone()).or_default();
                    if let Some(df) = use_fix_to_diagnostic_fix(&fdisp, ftext, &uf.lines, cache) {
                        use_fixes_by_file.entry(fdisp).or_default().push(df);
                    }
                }
            }
        }
    }

    let mut diagnostics = Vec::new();
    let ok = compiled.is_ok();
    let mut display_cache: BTreeMap<std::path::PathBuf, String> = BTreeMap::new();
    for err in compiled.err().into_iter().flatten().chain(warnings) {
        let p = err.file.as_deref().unwrap_or(path);
        let fdisp = if p == path || p == canonical {
            display.clone()
        } else {
            display_cache
                .entry(p.to_path_buf())
                .or_insert_with(|| display_for_target(&display, &canonical, p))
                .clone()
        };
        let ftext = files.entry(fdisp.clone()).or_insert_with(|| {
            if p == canonical {
                src.to_string()
            } else {
                crate::workspace_policy::diagnostic_source(
                    cx.policy.as_mut(),
                    p,
                    checked.texts.get(p),
                )
                .unwrap_or_default()
            }
        });
        let hole = if err.id == "type-hole" {
            checked
                .holes
                .get(&(
                    err.span.source_id,
                    err.span.line,
                    err.span.col,
                    err.span.end_col,
                ))
                .cloned()
                .or_else(|| {
                    let mut matches = checked.holes.iter().filter(|((_, l, c, ec), _)| {
                        *l == err.span.line && *c == err.span.col && *ec == err.span.end_col
                    });
                    match (matches.next(), matches.next()) {
                        (Some((_, info)), None) => Some(info.clone()),
                        _ => None,
                    }
                })
        } else {
            None
        };
        let mut fixes = if err.id == "contract-use-missing" {
            use_fixes_by_file.remove(&fdisp).unwrap_or_default()
        } else {
            Vec::new()
        };
        if fixes.is_empty() && !ftext.is_empty() {
            let cache = fix_caches.entry(fdisp.clone()).or_default();
            let range = indexed_range(ftext, &mut cache.breaks, err.span);
            fixes = fixes_for_error_with_hole(&err, hole.as_ref(), &fdisp, ftext, range, cache);
            if fixes.is_empty() {
                fixes.extend(sibling_use_fix(
                    cx.policy.as_mut(),
                    &err,
                    p,
                    &fdisp,
                    ftext,
                    cache,
                ));
            }
        }
        diagnostics.push(CheckDiagnostic {
            error: err,
            hole,
            fixes,
        });
    }

    if let Some(prev) = prev_canon {
        cx.contract_overlays.insert(canonical.clone(), prev);
    } else {
        cx.contract_overlays.remove(&canonical);
    }
    if canonical != path {
        if let Some(prev) = prev_raw {
            cx.contract_overlays.insert(path.to_path_buf(), prev);
        } else {
            cx.contract_overlays.remove(path);
        }
    }

    CheckReport {
        file: display,
        ok,
        diagnostics,
        files,
    }
}

/// Apply all non-overlapping `MachineApplicable` fixes in `report` to disk.
/// Returns the number of replacements applied.
pub fn apply_machine_fixes(report: &CheckReport) -> Result<usize, String> {
    let mut by_file: BTreeMap<String, (String, Vec<TextReplacement>)> = BTreeMap::new();
    for diag in &report.diagnostics {
        for fix in &diag.fixes {
            if fix.applicability != FixApplicability::MachineApplicable {
                continue;
            }
            for f in &fix.files {
                let entry = by_file
                    .entry(f.file.clone())
                    .or_insert_with(|| (f.revision.clone(), Vec::new()));
                entry.1.extend(f.replacements.clone());
            }
        }
    }
    let mut applied = 0usize;
    for (file, (rev, reps)) in by_file {
        let current =
            std::fs::read_to_string(&file).map_err(|e| format!("cannot read `{file}`: {e}"))?;
        if sha256_revision(&current) != rev {
            return Err(format!("`{file}` changed since diagnostics were produced"));
        }
        let mut next = current;
        let count = apply_replacements(&mut next, reps);
        if count > 0 {
            std::fs::write(&file, next).map_err(|e| format!("cannot write `{file}`: {e}"))?;
            applied += count;
        }
    }
    Ok(applied)
}

/// Apply disjoint UTF-8 edits against the same source snapshot.
pub(crate) fn apply_replacements(current: &mut String, mut edits: Vec<TextReplacement>) -> usize {
    edits.sort_by_key(|r| (r.start, r.end));
    edits.dedup();
    let mut next = String::new();
    let mut cursor = 0;
    let mut count = 0;
    for r in edits {
        if r.start > r.end || !current.is_char_boundary(r.end) {
            continue;
        }
        if let Some(prefix) = current.get(cursor..r.start) {
            next.push_str(prefix);
            next.push_str(&r.text);
            cursor = r.end;
            count += 1;
        }
    }
    if count > 0 {
        next.push_str(&current[cursor..]);
        *current = next;
    }
    count
}

/// Run `check_path`, apply `MachineApplicable` fixes, and recheck in at most 2 bounded passes.
pub fn check_and_fix_path(path: &Path) -> Result<(CheckReport, usize), String> {
    let mut total_applied = 0usize;
    for _pass in 0..2 {
        let report = check_path(path);
        if report.ok {
            return Ok((report, total_applied));
        }
        let n = apply_machine_fixes(&report)?;
        if n == 0 {
            return Ok((report, total_applied));
        }
        total_applied += n;
    }
    Ok((check_path(path), total_applied))
}

/// Helper used by `CompileError::to_json()` to attach harvested fixes when the file text is known.
pub(crate) fn fixes_for_compile_error(error: &CompileError) -> Vec<DiagnosticFix> {
    let Some(path) = error.file.as_deref() else {
        return Vec::new();
    };
    let Some(text) = std::fs::read_to_string(path).ok() else {
        return Vec::new();
    };
    fixes_for_error(error, &path.to_string_lossy(), &text)
}

fn display_for_target(entry_display: &str, entry_canon: &Path, candidate: &Path) -> String {
    let cand_canon = candidate
        .canonicalize()
        .unwrap_or_else(|_| candidate.to_path_buf());
    if cand_canon == entry_canon {
        entry_display.to_string()
    } else {
        candidate.to_string_lossy().to_string()
    }
}

fn ident_at(text: &str, start: usize, end: usize) -> (usize, usize, &str) {
    let bytes = text.as_bytes();
    let is_id = |b: u8| b.is_ascii_alphanumeric() || b == b'_' || b == b'-';
    let mut s = start.min(bytes.len());
    let mut e = end.max(s).min(bytes.len());
    if s == e || !bytes[s..e].iter().all(|&b| is_id(b)) {
        while s < bytes.len() && !is_id(bytes[s]) {
            s += 1;
        }
        e = s;
        while e < bytes.len() && is_id(bytes[e]) {
            e += 1;
        }
    }
    (s, e, &text[s..e])
}

fn find_matching_paren(text: &str, open: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    if bytes.get(open) != Some(&b'(') {
        return None;
    }
    let mut depth = 0usize;
    let mut in_str = false;
    let mut esc = false;
    let mut i = open;
    while i < bytes.len() {
        let b = bytes[i];
        if in_str {
            if esc {
                esc = false;
            } else if b == b'\\' {
                esc = true;
            } else if b == b'"' {
                in_str = false;
            }
        } else {
            match b {
                b'"' => in_str = true,
                b'(' => depth += 1,
                b')' => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        return Some(i);
                    }
                }
                _ => {}
            }
        }
        i += 1;
    }
    None
}

fn split_args_top(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut depth = 0usize;
    let mut in_str = false;
    let mut esc = false;
    let mut start = 0usize;
    for (i, b) in s.bytes().enumerate() {
        if in_str {
            if esc {
                esc = false;
            } else if b == b'\\' {
                esc = true;
            } else if b == b'"' {
                in_str = false;
            }
        } else {
            match b {
                b'"' => in_str = true,
                b'(' | b'[' | b'{' => depth += 1,
                b')' | b']' | b'}' => depth = depth.saturating_sub(1),
                b',' if depth == 0 => {
                    out.push(s[start..i].trim());
                    start = i + 1;
                }
                _ => {}
            }
        }
    }
    let tail = s[start..].trim();
    if !tail.is_empty() {
        out.push(tail);
    }
    out
}

fn rewrite_method_form_call(text: &str, start: usize) -> Option<(usize, String)> {
    let (_, name_end, name) = ident_at(text, start, start);
    let mut call = text[name_end..].trim_start();
    while let Some(comment) = call.strip_prefix("//") {
        call = comment.split_once('\n')?.1.trim_start();
    }
    let open = text.len() - call.len();
    let trivia = &text[name_end..open];
    let close = find_matching_paren(text, open)?;
    let args = split_args_top(&text[open + 1..close]);
    let recv = *args.first()?;
    let needs_parens = recv.contains(' ') && !(recv.starts_with('(') && recv.ends_with(')'));
    let recv_fmt = if !trivia.trim().is_empty() {
        format!("({trivia}{recv})")
    } else if needs_parens {
        format!("({recv})")
    } else {
        recv.to_string()
    };
    let rep = if name == "length" && args.len() == 1 {
        format!("{recv_fmt}.length")
    } else if contract_syntax::idioms::is_method(name) {
        let rest = args[1..].join(", ");
        format!("{recv_fmt}.{name}({rest})")
    } else {
        return None;
    };
    Some((close + 1, rep))
}

fn rewrite_brace_call_parens(text: &str, start: usize) -> Option<(usize, usize, String)> {
    let line_end = text[start..].find('\n').map_or(text.len(), |r| start + r);
    // Find tag identifier start on the line (backing up to the tag name before `start`).
    let line_start = text[..start].rfind('\n').map_or(0, |i| i + 1);
    let mut tag_start = line_start;
    while tag_start < line_end && text.as_bytes()[tag_start].is_ascii_whitespace() {
        tag_start += 1;
    }
    let (_, tag_end, _) = ident_at(text, tag_start, tag_start);
    if tag_end >= line_end {
        return None;
    }
    let mut args_end = line_end;
    // Strip trailing `{` or `// comment`.
    let tail = &text[tag_end..line_end];
    let mut in_str = false;
    let mut esc = false;
    let tb = tail.as_bytes();
    let mut suffix = String::new();
    for i in 0..tb.len() {
        let b = tb[i];
        if in_str {
            if esc {
                esc = false;
            } else if b == b'\\' {
                esc = true;
            } else if b == b'"' {
                in_str = false;
            }
        } else if b == b'"' {
            in_str = true;
        } else if b == b'{' || (b == b'/' && tb.get(i + 1) == Some(&b'/')) {
            args_end = tag_end + i;
            suffix = format!(" {}", tail[i..].trim_end());
            break;
        }
    }
    let raw_args = text[tag_end..args_end].trim();
    if raw_args.is_empty() {
        return None;
    }
    // Insert commas between space-separated top-level arguments (`text "hi" testId="x"` -> `text("hi", testId="x")`).
    let comma_args = split_space_attrs(raw_args).join(", ");
    Some((tag_end, line_end, format!("({comma_args}){suffix}")))
}

fn split_space_attrs(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut depth = 0usize;
    let mut in_str = false;
    let mut in_tpl = false;
    let mut esc = false;
    let mut start = None;
    for (i, b) in s.bytes().enumerate() {
        if in_str || in_tpl {
            if esc {
                esc = false;
            } else if b == b'\\' {
                esc = true;
            } else if (in_str && b == b'"') || (in_tpl && b == b'`') {
                in_str = false;
                in_tpl = false;
            }
            continue;
        }
        match b {
            b'"' => {
                in_str = true;
                start.get_or_insert(i);
            }
            b'`' => {
                in_tpl = true;
                start.get_or_insert(i);
            }
            b'(' | b'[' | b'{' => {
                depth += 1;
                start.get_or_insert(i);
            }
            b')' | b']' | b'}' => {
                depth = depth.saturating_sub(1);
            }
            b' ' | b'\t' if depth == 0 => {
                if let Some(st) = start.take() {
                    out.push(&s[st..i]);
                }
            }
            _ => {
                start.get_or_insert(i);
            }
        }
    }
    if let Some(st) = start {
        out.push(&s[st..]);
    }
    out
}

fn find_nested_optional(text: &str, start: usize, end: usize) -> Option<(usize, usize, String)> {
    let line_start = text[..start].rfind('\n').map_or(0, |i| i + 1);
    let line_end = text[end..].find('\n').map_or(text.len(), |r| end + r);
    let line = &text[line_start..line_end];
    let qq = line.find("??")?;
    let mut base_start = qq;
    let lb = line.as_bytes();
    while base_start > 0 {
        let b = lb[base_start - 1];
        if b.is_ascii_alphanumeric() || matches!(b, b'_' | b'[' | b']' | b'<' | b'>') {
            base_start -= 1;
        } else {
            break;
        }
    }
    let base = line[base_start..qq].trim();
    if base.is_empty() {
        return None;
    }
    Some((
        line_start + base_start,
        line_start + qq + 2,
        base.to_string(),
    ))
}

fn rewrite_exact_idiom(
    text: &str,
    start: usize,
    end: usize,
) -> Option<(usize, usize, String, String)> {
    // Only rename the diagnosed call. A name elsewhere on the line may
    // belong to an argument or a string. An optional call needs a match.
    let receiver = text[..start].strip_suffix('.')?;
    if receiver.ends_with('?') || !text[end..].starts_with('(') {
        return None;
    }
    let name = &text[start..end];
    if matches!(name, "floor" | "ceil" | "round") {
        let prefix = receiver.strip_suffix("Math")?;
        if prefix.ends_with(|c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
            || prefix.trim_end().ends_with('.')
        {
            return None;
        }
        return Some((
            prefix.len(),
            end,
            name.into(),
            format!("Replace `Math.{name}` with `{name}`"),
        ));
    }
    let new = contract_syntax::idioms::method_replacement(name)?;
    Some((
        start,
        end,
        new.into(),
        format!("Replace `.{name}` with `.{new}`"),
    ))
}

fn needs_argument_comma(prefix: &str) -> bool {
    use contract_syntax::lex_raw::scan_raw;

    // A line comment can hide the delimiter only across a line break.
    let prev = prefix.trim_end_matches([' ', '\t']);
    if !prev.ends_with(['\n', '\r']) {
        return prev.ends_with([',', '(']);
    }
    scan_raw(prefix)
        .into_iter()
        .rfind(|t| !t.is_trivia())
        .is_some_and(|t| matches!(t.text(prefix), "," | "("))
}

fn insert_virtualized_attr(text: &str, start: usize, end: usize) -> Option<(usize, String)> {
    let line_end = text[start..].find('\n').map_or(text.len(), |r| start + r);
    let slice = &text[start..line_end];
    if let Some(open) = slice.find('(') {
        let abs_open = start + open;
        if let Some(close) = find_matching_paren(text, abs_open) {
            let inside = text[abs_open + 1..close].trim();
            let sep = if inside.is_empty() { "" } else { ", " };
            return Some((close, format!("{sep}virtualized=true")));
        }
    }
    let (_, tag_end, _) = ident_at(text, start, end);
    Some((tag_end, "(virtualized=true)".to_string()))
}

fn parse_refinement_bounds(msg: &str) -> Option<(String, String)> {
    let rest = msg.split("satisfies `").nth(1)?;
    let range = rest.split('`').next()?;
    let (lo, hi) = range.split_once("..")?;
    Some((lo.to_string(), hi.to_string()))
}

fn extract_backticked_after(msg: &str, prefix: &str) -> Option<String> {
    let rest = msg.split(prefix).nth(1)?;
    let tok = rest.split('`').next()?;
    (!tok.is_empty()).then(|| tok.to_string())
}

/// Extract all backticked missing arm names after `"): "` from `type-match-nonexhaustive`
/// messages (`missing outcome arm(s): \`Failed\`, \`Pending\``, `missing variant(s): \`Done\``,
/// `missing value(s): \`"b"\``).
fn extract_missing_match_arms(msg: &str) -> Vec<String> {
    let Some(rest) = msg.split("): ").nth(1) else {
        return Vec::new();
    };
    let mut arms = Vec::new();
    let mut parts = rest.split('`');
    let _ = parts.next();
    while let Some(arm) = parts.next() {
        if !arm.is_empty() {
            arms.push(arm.to_string());
        }
        let _ = parts.next();
    }
    arms
}

fn find_app_uses_close_bracket(text: &str) -> Option<usize> {
    let uses_pos = text.find("uses [")?;
    let open = uses_pos + 5;
    let rel_close = text[open..].find(']')?;
    Some(open + rel_close)
}

/// Locate the insertion byte offset for a missing `match` arm, supporting both braced
/// inline `match x { ... }` expressions and Slate indented `match x:` blocks (`LLP 1248`).
fn find_match_insert_point(text: &str, start: usize) -> Option<(usize, bool)> {
    let line_end = text[start..].find('\n').map_or(text.len(), |r| start + r);
    let head = &text[start..line_end];
    if let Some(rel) = head.find('{') {
        let open = start + rel;
        let mut depth = 0usize;
        for (off, b) in text[open..].bytes().enumerate() {
            match b {
                b'{' => depth += 1,
                b'}' => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        return Some((open + off, true));
                    }
                }
                _ => {}
            }
        }
        return None;
    }
    let line_start = text[..start].rfind('\n').map_or(0, |i| i + 1);
    let base_indent = text[line_start..start]
        .chars()
        .take_while(|c| *c == ' ')
        .count();
    let mut pos = (line_end + 1).min(text.len());
    let mut last_end = pos;
    while pos < text.len() {
        let next_nl = text[pos..].find('\n').map_or(text.len(), |r| pos + r);
        let line = &text[pos..next_nl];
        let trimmed = line.trim();
        if !trimmed.is_empty() {
            let ind = line.chars().take_while(|c| *c == ' ').count();
            if ind <= base_indent {
                break;
            }
            last_end = if next_nl < text.len() {
                next_nl + 1
            } else {
                next_nl
            };
        }
        if next_nl >= text.len() {
            break;
        }
        pos = next_nl + 1;
    }
    Some((last_end, false))
}

/// When a symbol is unresolved (`type-unknown-component`, `type-unknown-type`, etc.)
/// and uniquely declared in a sibling `*.contract` file in the same directory, harvest a
/// `MachineApplicable` `use <Name> from "./<sibling.contract>"` edit.
fn sibling_use_fix(
    mut policy: Option<&mut crate::workspace_policy::ActivePolicy>,
    error: &CompileError,
    file_path: &Path,
    file_display: &str,
    text: &str,
    cache: &FileFixCache,
) -> Option<DiagnosticFix> {
    let want_kind = match error.id.as_str() {
        "type-unknown-component" => "component",
        "type-unknown-type" | "type-unknown-shape" => "type",
        "type-unknown-style" | "lower-unknown-style" => "style",
        // A style's row takes a parameter, which no `use` line brings.
        "type-unknown-name" if error.message.contains("` in `style ") => return None,
        "type-unknown-fn" | "type-unknown-call" | "type-unknown-ident" | "type-unknown-name" => {
            "any"
        }
        _ => return None,
    };
    let sym = extract_backticked_after(&error.message, "unknown component `")
        .or_else(|| extract_backticked_after(&error.message, "unknown type `"))
        .or_else(|| extract_backticked_after(&error.message, "unknown shape `"))
        .or_else(|| extract_backticked_after(&error.message, "unknown style `"))
        .or_else(|| extract_backticked_after(&error.message, "unknown function `"))
        .or_else(|| extract_backticked_after(&error.message, "unknown name `"))
        .or_else(|| extract_backticked_after(&error.message, "`"))?;
    let dir = file_path.parent()?;
    if let Some(pr) = policy.as_ref().map(|p| p.root.as_path()) {
        let Ok(canon_dir) = dir.canonicalize() else {
            return None;
        };
        if !canon_dir.starts_with(pr) {
            return None;
        }
    }
    let self_name = file_path.file_name()?.to_string_lossy().to_string();
    let mut matches: Vec<String> = Vec::new();
    for entry in std::fs::read_dir(dir).ok()?.flatten() {
        let p = entry.path();
        if !p.is_file() {
            continue;
        }
        let Some(fname) = p.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if fname == self_name || !fname.ends_with(".contract") || fname.ends_with(".test.contract")
        {
            continue;
        }
        let Some(sib_text) =
            crate::workspace_policy::read_for_diagnostics(policy.as_deref_mut(), &p)
        else {
            continue;
        };
        let Ok(sib_file) = contract_syntax::parse(&sib_text) else {
            continue;
        };
        // Avoid introducing a direct `use` cycle.
        if sib_file.uses.iter().any(|u| u.path.ends_with(&self_name)) {
            continue;
        }
        let declares = match want_kind {
            "component" => sib_file.components.iter().any(|c| c.name == sym),
            "type" => {
                sib_file.shapes.iter().any(|s| s.name == sym)
                    || sib_file.enums.iter().any(|e| e.name == sym)
                    || sib_file
                        .vnext()
                        .is_some_and(|vn| vn.enum_vocabs.contains_key(&sym))
            }
            "style" => sib_file.styles.iter().any(|s| s.name == sym),
            _ => {
                sib_file.fns.iter().any(|f| f.name == sym)
                    || sib_file.components.iter().any(|c| c.name == sym)
                    || sib_file.shapes.iter().any(|s| s.name == sym)
                    || sib_file.enums.iter().any(|e| e.name == sym)
                    || sib_file.styles.iter().any(|s| s.name == sym)
                    || sib_file.sources.iter().any(|s| s.name == sym)
            }
        };
        if declares {
            matches.push(fname.to_string());
        }
    }
    if matches.len() != 1 {
        return None;
    }
    let spec = format!("./{}", matches[0]);
    let parsed_self = contract_syntax::parse(text).ok();
    let use_line = match parsed_self
        .as_ref()
        .and_then(|f| f.uses.iter().find(|u| u.path == spec))
    {
        Some(existing) => {
            let mut all: Vec<String> = existing
                .names
                .iter()
                .map(|n| match &n.alias {
                    Some(alias) => format!("{} as {alias}", n.name),
                    None => n.name.clone(),
                })
                .collect();
            if !all.iter().any(|n| n == &sym) {
                all.push(sym);
            }
            crate::sources::UseLine {
                line: Some(existing.span.line),
                text: format!("use {} from \"{spec}\"", all.join(", ")),
            }
        }
        None => crate::sources::UseLine {
            line: None,
            text: format!("use {sym} from \"{spec}\""),
        },
    };
    use_fix_to_diagnostic_fix(file_display, text, &[use_line], cache)
}
