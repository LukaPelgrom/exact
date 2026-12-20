//! Total `(origin × position × guard)` JS/TS static admission pass
//! (LLP 1192 D3.1, amending LLP 1172.005 E17).
//!
//! Static admission pairs with execution-realm defense in depth (disabling
//! string code generation / CSP without `'unsafe-eval'`).
#![forbid(unsafe_code)]

mod analysis;
mod lex;
mod locals;
use analysis::{
    brace_opens_object_literal, eval_const_string_expr, find_matching_rparen, inspect_bracket_key,
    is_assignment_target, is_computed_member_bracket, is_continuation,
    is_forbidden_builtin_specifier, is_foreign_global, is_nondeterministic_global,
    is_provably_numeric_bracket, is_safe_math_member, static_member_after, ConstStrEval,
};
use lex::{import_meta_at, is_member_op, tokenize, Tok, TokKind};
pub use locals::check_actor_globals;
use std::{borrow::Cow, cell::OnceCell, ops::Range};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModuleOrigin {
    AppAuthored,
    NodeModules,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GrantedCapabilities {
    pub clock: bool,
    pub timers: bool,
    pub crypto_random: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Disposition {
    AdmittedGuardedProbe,
    AdmittedBridgedE14,
    AdmittedLazyTrap,
    Refused,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finding {
    pub symbol: String,
    pub line: usize,
    pub byte_start: usize,
    pub byte_end: usize,
    pub in_function: bool,
    /// When `true`, the finding is an object-literal shorthand property (`{ window }`)
    /// so trap rewriting emits `window: (()=>{throw ...})()` to preserve valid JS syntax.
    pub shorthand_key: bool,
    pub disposition: Disposition,
    pub reason: &'static str,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AdmissionReport {
    pub findings: Vec<Finding>,
    pub admitted_traps: Vec<Finding>,
    pub bridged_e14: Vec<Finding>,
    pub guarded_probes: Vec<Finding>,
}

impl AdmissionReport {
    /// Strict admission passes ONLY when zero refusals AND zero unwrapped lazy
    /// traps exist (fail-closed when no trap-rewriting pass has run).
    pub fn passed(&self) -> bool {
        self.findings.is_empty() && self.admitted_traps.is_empty()
    }

    /// Passes once the bundler's lazy-trap rewriter wraps every site in `admitted_traps`.
    pub fn passed_after_trap_rewrite(&self) -> bool {
        self.findings.is_empty()
    }
}

/// Origin boundaries in an emitted module can separate a binding from its uses.
pub struct Bundle<'a> {
    src: &'a str,
    locals: OnceCell<locals::Locals>,
}

impl<'a> Bundle<'a> {
    pub fn new(src: &'a str) -> Self {
        Self {
            src,
            locals: OnceCell::new(),
        }
    }

    fn locals(&self) -> &locals::Locals {
        self.locals
            .get_or_init(|| locals::analyze(self.src, locals::Scope::Module))
    }

    /// Return the bundle manifest flag and the first use that needs a native formatter.
    pub fn intl(&self) -> (bool, Option<&Finding>) {
        if let Some(locals) = self.locals.get() {
            return (locals.uses_intl, locals.native_intl.as_ref());
        }
        if !locals::might_use_intl(self.src) {
            return (false, None);
        }
        let locals = self.locals();
        (locals.uses_intl, locals.native_intl.as_ref())
    }

    /// Findings and trap offsets are relative to the segment.
    pub fn admit_segment(
        &self,
        range: Range<usize>,
        origin: ModuleOrigin,
        grants: GrantedCapabilities,
    ) -> Result<(Cow<'a, str>, AdmissionReport), AdmissionReport> {
        let report = inspect(self, range.clone(), origin, grants);
        if !report.passed_after_trap_rewrite() {
            return Err(report);
        }
        Ok((rewrite(&self.src[range], &report), report))
    }
}

const INTL_UNAVAILABLE: &str = "Native app.ts calls have no Intl provider. Return the raw value \
    and use formatNumber or formatDate in Contract, or format it with an app helper.";

/// Standalone app entries have neither a trap rewriter nor an Intl provider.
pub fn check_standalone(src: &str, grants: GrantedCapabilities) -> Result<(), Finding> {
    let bundle = Bundle::new(src);
    let report = inspect(&bundle, 0..src.len(), ModuleOrigin::AppAuthored, grants);
    match report
        .findings
        .first()
        .or(report.admitted_traps.first())
        .or_else(|| bundle.intl().1)
    {
        Some(finding) => Err(finding.clone()),
        None => Ok(()),
    }
}

/// Inspects JS/TS source under the total `(origin × position × guard)` table.
pub fn admit_source(
    src: &str,
    origin: ModuleOrigin,
    grants: GrantedCapabilities,
) -> AdmissionReport {
    inspect(&Bundle::new(src), 0..src.len(), origin, grants)
}

fn inspect(
    bundle: &Bundle<'_>,
    range: Range<usize>,
    origin: ModuleOrigin,
    grants: GrantedCapabilities,
) -> AdmissionReport {
    let base = range.start;
    let src = &bundle.src[range];
    let segment = OnceCell::new();
    let locals = || {
        if src.len() == bundle.src.len() {
            bundle.locals()
        } else {
            segment.get_or_init(|| locals::analyze(src, locals::Scope::Segment))
        }
    };
    let mut report = AdmissionReport {
        findings: Vec::new(),
        admitted_traps: Vec::new(),
        bridged_e14: Vec::new(),
        guarded_probes: Vec::new(),
    };
    let mut tokens = match tokenize(src) {
        Ok(t) => t,
        Err(err) => {
            report.findings.push(err);
            return report;
        }
    };

    if src.len() == bundle.src.len() && may_have_ts_type_annotation(&tokens) {
        if bundle.locals.get().is_none() {
            if let Some(ts_locals) = locals::parses_as_js_or_analyze_ts(src) {
                let _ = bundle.locals.set(ts_locals);
            }
        }
        if let Some(locals) = bundle.locals.get() {
            let annotations = &locals.annotations;
            if !annotations.is_empty() {
                let mut cursor = 0usize;
                let mut end = 0usize;
                tokens.retain(|tok| {
                    while cursor < annotations.len() && annotations[cursor].0 < tok.start {
                        cursor += 1;
                    }
                    while cursor < annotations.len() && annotations[cursor].0 == tok.start {
                        end = end.max(annotations[cursor].1);
                        cursor += 1;
                    }
                    tok.start >= end
                });
            }
        }
    }

    const BRACE_FN: u8 = 1 << 0;
    const BRACE_ASYNC: u8 = 1 << 1;
    const BRACE_OBJ: u8 = 1 << 2;
    const BRACE_EXPR: u8 = 1 << 3;
    const BRACE_CLASS: u8 = 1 << 4;
    let mut brace_flags: Vec<u8> = Vec::with_capacity(16);
    let mut paren_for_state: Vec<Option<bool>> = Vec::with_capacity(8); // Some(saw_semi) when `for (...)`
    let mut fn_depth = 0usize;
    let mut pending_fn_paren_depth: Option<usize> = None;
    let mut pending_fn_is_expr = false;
    let mut pending_async = false;
    let mut pending_class_braces: Vec<(bool, usize)> = Vec::new();
    let mut paren_depth = 0usize;
    let mut last_rbrace_was_expr = false;

    let mut i = 0usize;
    while i < tokens.len() {
        let tok = &tokens[i];
        let is_expr_pos = i > 0
            && !matches!(
                &tokens[i - 1].kind,
                TokKind::Other(';') | TokKind::LBrace | TokKind::RBrace | TokKind::ControlRParen
            )
            && !matches!(
                &tokens[i - 1].kind,
                TokKind::Ident(id) if matches!(id.as_ref(), "export" | "default" | "async")
            );
        match &tok.kind {
            TokKind::Ident(id) if id == "async" => {
                pending_async = true;
            }
            TokKind::Ident(id) if id == "function" => {
                pending_fn_paren_depth = Some(paren_depth);
                let prev_async_expr = i >= 2
                    && matches!(&tokens[i - 1].kind, TokKind::Ident(a) if a == "async")
                    && !matches!(
                        &tokens[i - 2].kind,
                        TokKind::Other(';')
                            | TokKind::LBrace
                            | TokKind::RBrace
                            | TokKind::ControlRParen
                    )
                    && !matches!(
                        &tokens[i - 2].kind,
                        TokKind::Ident(id) if matches!(id.as_ref(), "export" | "default")
                    );
                pending_fn_is_expr = is_expr_pos || prev_async_expr;
            }
            TokKind::Ident(id) if id == "class" => {
                pending_class_braces.push((is_expr_pos, paren_depth));
                pending_async = false;
            }
            TokKind::Other('=')
                if matches!(
                    tokens.get(i + 1).map(|t| &t.kind),
                    Some(TokKind::Other('>'))
                ) =>
            {
                if matches!(tokens.get(i + 2).map(|t| &t.kind), Some(TokKind::LBrace)) {
                    pending_fn_paren_depth = Some(paren_depth);
                    pending_fn_is_expr = true;
                }
            }
            TokKind::LParen => {
                let is_for = i > 0
                    && ((matches!(&tokens[i - 1].kind, TokKind::Ident(id) if id == "for")
                        && (i < 2 || !is_member_op(&tokens[i - 2].kind)))
                        || (i >= 2
                            && matches!(&tokens[i - 1].kind, TokKind::Ident(id) if id == "await")
                            && matches!(&tokens[i - 2].kind, TokKind::Ident(id) if id == "for")
                            && (i < 3 || !is_member_op(&tokens[i - 3].kind))));
                paren_for_state.push(is_for.then_some(false));
                paren_depth += 1;
            }
            TokKind::RParen | TokKind::ControlRParen => {
                let _ = paren_for_state.pop();
                paren_depth = paren_depth.saturating_sub(1);
            }
            TokKind::LBrace => {
                let class_expr = if pending_class_braces
                    .last()
                    .is_some_and(|&(_, pd)| pd == paren_depth)
                {
                    pending_class_braces.pop().map(|(is_e, _)| is_e)
                } else {
                    None
                };
                let is_class = class_expr.is_some();
                let is_fn = !is_class && pending_fn_paren_depth == Some(paren_depth);
                let is_async = is_fn && pending_async;
                let is_obj = !is_class
                    && brace_opens_object_literal(&tokens, i, pending_fn_paren_depth.is_some());
                let is_expr = is_obj || class_expr == Some(true) || (is_fn && pending_fn_is_expr);
                if is_fn {
                    pending_fn_paren_depth = None;
                    pending_fn_is_expr = false;
                    pending_async = false;
                    fn_depth += 1;
                }
                let mut flags = 0u8;
                if is_fn {
                    flags |= BRACE_FN;
                }
                if is_async {
                    flags |= BRACE_ASYNC;
                }
                if is_obj {
                    flags |= BRACE_OBJ;
                }
                if is_expr {
                    flags |= BRACE_EXPR;
                }
                if is_class {
                    flags |= BRACE_CLASS;
                }
                brace_flags.push(flags);
            }
            TokKind::RBrace => {
                if let Some(flags) = brace_flags.pop() {
                    if flags & BRACE_FN != 0 {
                        fn_depth = fn_depth.saturating_sub(1);
                    }
                    last_rbrace_was_expr = flags & BRACE_EXPR != 0;
                } else {
                    last_rbrace_was_expr = false;
                }
            }
            TokKind::Other(';') => {
                pending_async = false;
                if let Some(Some(saw_semi)) = paren_for_state.last_mut() {
                    *saw_semi = true;
                }
            }
            _ => {}
        }

        let in_fn = fn_depth > 0;
        let top_brace = brace_flags.last().copied().unwrap_or(0);
        let in_obj_literal = top_brace & BRACE_OBJ != 0;
        let in_class_body = top_brace & BRACE_CLASS != 0;
        let prev_is_member = i > 0 && is_member_op(&tokens[i - 1].kind);
        let prev_is_typeof =
            i > 0 && matches!(&tokens[i - 1].kind, TokKind::Ident(id) if id == "typeof");
        let in_prop_key_pos =
            i > 0 && matches!(tokens[i - 1].kind, TokKind::LBrace | TokKind::Other(','));

        // Dynamic code / require via computed property `[<const-str>]`, overly nested
        // constant expressions, or unresolved non-numeric computed member/property keys
        // (`Math.abs[k]`, `f[k]`, `function(){}[k]`, `/a/[k]`, `{[k]: make}`) — build-refused!
        if matches!(tok.kind, TokKind::LBracket) {
            if let Some((eval, close)) = inspect_bracket_key(&tokens, i) {
                let is_computed_prop_key = in_prop_key_pos
                    && matches!(
                        tokens.get(close + 1).map(|t| &t.kind),
                        Some(TokKind::Other(':'))
                    );
                match eval {
                    ConstStrEval::TooDeep => {
                        report.findings.push(Finding {
                            symbol: "[<deep>]".into(),
                            line: tok.line,
                            byte_start: tok.start,
                            byte_end: tokens[close].end,
                            in_function: in_fn,
                            shorthand_key: false,
                            disposition: Disposition::Refused,
                            reason: "computed property expression nesting exceeds limit",
                        });
                        i = close + 1;
                        continue;
                    }
                    ConstStrEval::Value(key) => {
                        if matches!(
                            key.as_ref(),
                            "eval" | "Function" | "constructor" | "require"
                        ) {
                            report.findings.push(Finding {
                                symbol: format!("[\"{key}\"]"),
                                line: tok.line,
                                byte_start: tok.start,
                                byte_end: tokens[close].end,
                                in_function: in_fn,
                                shorthand_key: false,
                                disposition: Disposition::Refused,
                                reason: "computed dynamic code/require property access is build-refused",
                            });
                            i = close + 1;
                            continue;
                        }
                    }
                    ConstStrEval::Dynamic => {
                        let in_for_of_lhs =
                            paren_for_state.last().copied().flatten() == Some(false);
                        let in_async_context = !in_fn
                            || pending_async
                            || brace_flags
                                .iter()
                                .rev()
                                .find(|&&f| f & BRACE_FN != 0)
                                .is_some_and(|&f| f & BRACE_ASYNC != 0);
                        if (is_computed_member_bracket(
                            &tokens,
                            i,
                            in_for_of_lhs,
                            in_async_context,
                            last_rbrace_was_expr,
                        ) || is_computed_prop_key)
                            && !is_provably_numeric_bracket(&tokens, i, close)
                            && !locals().numeric_members.contains(&tokens[close].end)
                        {
                            report.findings.push(Finding {
                                symbol: "[<dynamic>]".into(),
                                line: tok.line,
                                byte_start: tok.start,
                                byte_end: tokens[close].end,
                                in_function: in_fn,
                                shorthand_key: false,
                                disposition: Disposition::Refused,
                                reason:
                                    "unresolved dynamic computed member/property key is build-refused",
                            });
                        }
                    }
                }
            }
        }

        // Quoted destructuring / object property key naming dynamic code or require
        // (e.g. `const {"constructor": make} = Math.abs`) — ALWAYS build-refused!
        if let TokKind::Str(key) = &tok.kind {
            if in_prop_key_pos
                && matches!(
                    key.as_ref(),
                    "constructor" | "eval" | "Function" | "require"
                )
                && matches!(
                    tokens.get(i + 1).map(|t| &t.kind),
                    Some(TokKind::Other(':'))
                )
            {
                report.findings.push(Finding {
                    symbol: format!("\"{key}\":"),
                    line: tok.line,
                    byte_start: tok.start,
                    byte_end: tokens[i + 1].end,
                    in_function: in_fn,
                    shorthand_key: false,
                    disposition: Disposition::Refused,
                    reason: "quoted dynamic code/require property key is build-refused",
                });
                i += 2;
                continue;
            }
        }

        // Member `.constructor` / `.eval` / `.Function` / `.require` (and optional `?.`)
        // — ALWAYS build-refused across all origins!
        if prev_is_member {
            if let TokKind::Ident(prop) = &tok.kind {
                if matches!(
                    prop.as_ref(),
                    "constructor" | "eval" | "Function" | "require"
                ) {
                    report.findings.push(Finding {
                        symbol: format!(".{prop}"),
                        line: tok.line,
                        byte_start: tokens[i - 1].start,
                        byte_end: tok.end,
                        in_function: in_fn,
                        shorthand_key: false,
                        disposition: Disposition::Refused,
                        reason: "member dynamic code/require access (.constructor/.eval/.Function/.require) is build-refused",
                    });
                }
            }
            i += 1;
            continue;
        }

        // Guarded probe 1: ONLY exact non-evaluating `"prop" in globalThis`
        // (must NOT be followed by `.`, `?.`, `[`, `(`, or `` ` ``).
        if let TokKind::Str(prop) = &tok.kind {
            if matches!(tokens.get(i + 1).map(|t| &t.kind), Some(TokKind::Ident(id)) if id == "in")
                && matches!(tokens.get(i + 2).map(|t| &t.kind), Some(TokKind::Ident(id)) if id == "globalThis")
                && tokens.get(i + 3).is_none_or(|t| !is_continuation(&t.kind))
            {
                report.guarded_probes.push(Finding {
                    symbol: format!("\"{prop}\" in globalThis"),
                    line: tok.line,
                    byte_start: tok.start,
                    byte_end: tokens[i + 2].end,
                    in_function: in_fn,
                    shorthand_key: false,
                    disposition: Disposition::AdmittedGuardedProbe,
                    reason: "recognized feature-detection probe",
                });
                i += 3;
                continue;
            }
        }

        // Dynamic code identifiers — ALWAYS build-refused across all origins!
        if matches!(&tok.kind, TokKind::Ident(id) if id == "eval") {
            report.findings.push(Finding {
                symbol: "eval".into(),
                line: tok.line,
                byte_start: tok.start,
                byte_end: tok.end,
                in_function: in_fn,
                shorthand_key: false,
                disposition: Disposition::Refused,
                reason: "eval is build-refused across all origins",
            });
            i += 1;
            continue;
        }
        if matches!(&tok.kind, TokKind::Ident(id) if id == "new")
            && matches!(tokens.get(i + 1).map(|t| &t.kind), Some(TokKind::Ident(f)) if f == "Function")
        {
            report.findings.push(Finding {
                symbol: "new Function".into(),
                line: tok.line,
                byte_start: tok.start,
                byte_end: tokens[i + 1].end,
                in_function: in_fn,
                shorthand_key: false,
                disposition: Disposition::Refused,
                reason: "dynamic Function constructor is build-refused",
            });
            i += 2;
            continue;
        }
        if matches!(&tok.kind, TokKind::Ident(id) if id == "Function") {
            report.findings.push(Finding {
                symbol: "Function".into(),
                line: tok.line,
                byte_start: tok.start,
                byte_end: tok.end,
                in_function: in_fn,
                shorthand_key: false,
                disposition: Disposition::Refused,
                reason: "dynamic Function invocation is build-refused",
            });
            i += 1;
            continue;
        }
        let import_refusal = if import_meta_at(&tokens, i) {
            let reason = if static_member_after(&tokens, i + 2)
                .is_some_and(|(key, _, _)| key == "env")
            {
                "Declare the public setting in app.json env and bundle the read as import.meta.env.NAME."
            } else {
                "App logic has no module URL. Pass the URL as an argument or use an explicit configured URL."
            };
            Some(("import.meta", i + 2, reason))
        } else if matches!(&tok.kind, TokKind::Ident(id) if id == "import")
            && matches!(tokens.get(i + 1).map(|t| &t.kind), Some(TokKind::LParen))
        {
            Some(("import(...)", i + 1, "dynamic import() is build-refused"))
        } else {
            None
        };
        if let Some((symbol, last, reason)) = import_refusal {
            report.findings.push(Finding {
                symbol: symbol.into(),
                line: tok.line,
                byte_start: tok.start,
                byte_end: tokens[last].end,
                in_function: in_fn,
                shorthand_key: false,
                disposition: Disposition::Refused,
                reason,
            });
            i = last + 1;
            continue;
        }
        // `with (...)` creates dynamic object environments and is forbidden in ES modules.
        if matches!(&tok.kind, TokKind::Ident(id) if id == "with")
            && matches!(tokens.get(i + 1).map(|t| &t.kind), Some(TokKind::LParen))
        {
            report.findings.push(Finding {
                symbol: "with".into(),
                line: tok.line,
                byte_start: tok.start,
                byte_end: tok.end,
                in_function: in_fn,
                shorthand_key: false,
                disposition: Disposition::Refused,
                reason: "with statement creates dynamic object scope and is build-refused",
            });
            i += 1;
            continue;
        }
        // Destructured or bare `constructor` identifier is build-refused everywhere except
        // a class-element `constructor(...)` method definition (including ASI-separated elements
        // and `static`/`async`, while refusing `=`, `(`, `,`, `:`, `.`, `?.` expression positions).
        if matches!(&tok.kind, TokKind::Ident(id) if id == "constructor") {
            let prev_is_expr_op = i > 0
                && matches!(
                    &tokens[i - 1].kind,
                    TokKind::LParen
                        | TokKind::LBracket
                        | TokKind::Dot
                        | TokKind::OptDot
                        | TokKind::Other(
                            '=' | ',' | ':' | '?' | '!' | '+' | '-' | '*' | '/' | '&' | '|' | '^'
                        )
                );
            let is_class_ctor = in_class_body
                && !prev_is_expr_op
                && matches!(tokens.get(i + 1).map(|t| &t.kind), Some(TokKind::LParen));
            if !is_class_ctor {
                report.findings.push(Finding {
                    symbol: "constructor".into(),
                    line: tok.line,
                    byte_start: tok.start,
                    byte_end: tok.end,
                    in_function: in_fn,
                    shorthand_key: false,
                    disposition: Disposition::Refused,
                    reason: "constructor identifier/destructuring access is build-refused",
                });
                i += 1;
                continue;
            }
        }
        if matches!(&tok.kind, TokKind::Ident(id) if id == "require") {
            if matches!(tokens.get(i + 1).map(|t| &t.kind), Some(TokKind::LParen)) {
                if let Some(close) = find_matching_rparen(&tokens, i + 1) {
                    let mut at = i + 2;
                    match eval_const_string_expr(&tokens, &mut at, 0) {
                        ConstStrEval::TooDeep => {
                            report.findings.push(Finding {
                                symbol: "require(<deep>)".into(),
                                line: tok.line,
                                byte_start: tok.start,
                                byte_end: tokens[close].end,
                                in_function: in_fn,
                                shorthand_key: false,
                                disposition: Disposition::Refused,
                                reason: "require() specifier nesting exceeds limit",
                            });
                            i = close + 1;
                            continue;
                        }
                        ConstStrEval::Value(spec) if at == close => {
                            if is_forbidden_builtin_specifier(&spec) {
                                report.findings.push(Finding {
                                    symbol: spec.into_owned(),
                                    line: tok.line,
                                    byte_start: tok.start,
                                    byte_end: tokens[close].end,
                                    in_function: in_fn,
                                    shorthand_key: false,
                                    disposition: Disposition::Refused,
                                    reason: "builtin host module require() is build-refused",
                                });
                            }
                            i = close + 1;
                            continue;
                        }
                        _ => {
                            report.findings.push(Finding {
                                symbol: "require(<dynamic>)".into(),
                                line: tok.line,
                                byte_start: tok.start,
                                byte_end: tokens[close].end,
                                in_function: in_fn,
                                shorthand_key: false,
                                disposition: Disposition::Refused,
                                reason: "dynamic require() specifier is build-refused",
                            });
                        }
                    }
                }
            } else {
                // Any non-direct `require` reference (`const load = require`, `(require)(...)`,
                // `require?.(...)`) escapes static specifier validation and is build-refused.
                report.findings.push(Finding {
                    symbol: "require".into(),
                    line: tok.line,
                    byte_start: tok.start,
                    byte_end: tok.end,
                    in_function: in_fn,
                    shorthand_key: false,
                    disposition: Disposition::Refused,
                    reason: "aliased or indirect require reference is build-refused",
                });
                i += 1;
                continue;
            }
        }
        if matches!(&tok.kind, TokKind::Ident(id) if id == "from" || id == "import") {
            if let Some(TokKind::Str(spec)) = tokens.get(i + 1).map(|t| &t.kind) {
                if is_forbidden_builtin_specifier(spec) {
                    report.findings.push(Finding {
                        symbol: spec.as_ref().to_owned(),
                        line: tok.line,
                        byte_start: tok.start,
                        byte_end: tokens[i + 1].end,
                        in_function: in_fn,
                        shorthand_key: false,
                        disposition: Disposition::Refused,
                        reason: "builtin host module import is build-refused",
                    });
                    i += 2;
                    continue;
                }
            }
        }

        if let TokKind::Ident(name) = &tok.kind {
            // Skip explicit object-literal property keys (`{ window: 1 }`).
            let is_object_key = matches!(
                tokens.get(i + 1).map(|t| &t.kind),
                Some(TokKind::Other(':'))
            ) && (i == 0
                || matches!(tokens[i - 1].kind, TokKind::LBrace | TokKind::Other(',')));
            if is_object_key {
                i += 1;
                continue;
            }

            // Guarded probe 2: ONLY non-evaluating `typeof <ident>` or `typeof <ident>.<prop>`
            // (must NOT be followed by `.`, `?.`, `(`, `[`, or `` ` ``).
            let mut absent_member = false;
            if prev_is_typeof {
                let dot_member = if matches!(tokens.get(i + 1).map(|t| &t.kind), Some(TokKind::Dot))
                {
                    match tokens.get(i + 2) {
                        Some(Tok {
                            kind: TokKind::Ident(m),
                            end,
                            ..
                        }) => Some((m.as_ref(), i + 3, *end)),
                        _ => None,
                    }
                } else {
                    None
                };
                let (sym, after_idx, end) = match dot_member {
                    Some((m, next_i, e)) if !matches!(m, "constructor" | "eval" | "Function") => {
                        (format!("typeof {name}.{m}"), next_i, e)
                    }
                    Some(_) => (String::new(), 0, 0),
                    None => (format!("typeof {name}"), i + 1, tok.end),
                };
                let probe = !sym.is_empty()
                    && tokens
                        .get(after_idx)
                        .is_none_or(|t| !is_continuation(&t.kind));
                // The member form evaluates `<ident>` and throws where no native realm
                // defines it, so a name this pass knows to be absent is checked below as
                // a read. A package may hold the probe behind a guard this pass does not
                // recognize, so there the read is trapped at the top level too.
                absent_member = probe
                    && dot_member.is_some()
                    && (is_foreign_global(name)
                        || is_nondeterministic_global(name)
                        || name == "setTimeout");
                if probe && !absent_member {
                    report.guarded_probes.push(Finding {
                        symbol: sym,
                        line: tok.line,
                        byte_start: tok.start,
                        byte_end: end,
                        in_function: in_fn,
                        shorthand_key: false,
                        disposition: Disposition::AdmittedGuardedProbe,
                        reason: "recognized non-evaluating typeof feature-detection probe",
                    });
                    i = after_idx;
                    if dot_member.is_none() && is_foreign_global(name) {
                        if let Some(read) = guarded_read(&tokens, after_idx, name) {
                            report.guarded_probes.push(Finding {
                                symbol: format!("{name}.{}", read.0),
                                line: tokens[read.1].line,
                                byte_start: tokens[read.1].start,
                                byte_end: read.2,
                                in_function: in_fn,
                                shorthand_key: false,
                                disposition: Disposition::AdmittedGuardedProbe,
                                reason: "read guarded by its own typeof probe; the guard is false in every native realm",
                            });
                            i = read.3;
                        }
                    }
                    continue;
                }
            }

            let name_str = name.as_ref();
            if name_str == "globalThis" {
                let (sym, end) = match static_member_after(&tokens, i) {
                    Some((m, _, e)) => (format!("globalThis.{m}"), e),
                    None => ("globalThis".into(), tok.end),
                };
                let reason = if sym == "globalThis.Intl" {
                    INTL_UNAVAILABLE
                } else {
                    "unguarded globalThis access is build-refused"
                };
                report.findings.push(Finding {
                    symbol: sym,
                    line: tok.line,
                    byte_start: tok.start,
                    byte_end: end,
                    in_function: in_fn,
                    shorthand_key: false,
                    disposition: Disposition::Refused,
                    reason,
                });
                i += 1;
                continue;
            }

            let is_special = matches!(name_str, "crypto" | "Date" | "Math" | "setTimeout")
                || is_foreign_global(name_str)
                || is_nondeterministic_global(name_str);
            if !is_special {
                i += 1;
                continue;
            }

            // Detect object-literal shorthand property (`{ window }` or `{ a: 1, window }`)
            // so lazy-trap rewriting preserves the property key as `window: <trap>`.
            let is_shorthand = in_obj_literal
                && i > 0
                && matches!(tokens[i - 1].kind, TokKind::LBrace | TokKind::Other(','))
                && matches!(
                    tokens.get(i + 1).map(|t| &t.kind),
                    Some(TokKind::RBrace | TokKind::Other(','))
                );

            if name_str == "crypto"
                && !bundle
                    .locals()
                    .names
                    .contains(&(base + tok.start, base + tok.end))
            {
                let static_mem = static_member_after(&tokens, i);
                let digest = static_mem
                    .as_ref()
                    .filter(|(m, _, _)| m == "subtle")
                    .and_then(|(_, ni, _)| static_member_after(&tokens, ni - 1))
                    .filter(|(m, ni, _)| {
                        m == "digest"
                            && matches!(
                                (
                                    tokens.get(*ni).map(|t| &t.kind),
                                    tokens.get(ni + 1).map(|t| &t.kind),
                                ),
                                (Some(TokKind::LParen), _)
                                    | (Some(TokKind::OptDot), Some(TokKind::LParen))
                            )
                    });
                let (sym, next_i, end) = match (&digest, &static_mem) {
                    (Some((_, ni, e)), _) => ("crypto.subtle.digest".into(), *ni, *e),
                    (None, Some((m, ni, e))) => (format!("crypto.{m}"), *ni, *e),
                    (None, None) => ("crypto".into(), i + 1, tok.end),
                };
                let assign_lhs = is_assignment_target(&tokens, i, next_i);
                if !assign_lhs
                    && grants.crypto_random
                    && (digest.is_some()
                        || matches!(sym.as_str(), "crypto.getRandomValues" | "crypto.randomUUID"))
                {
                    report.bridged_e14.push(Finding {
                        symbol: sym,
                        line: tok.line,
                        byte_start: tok.start,
                        byte_end: end,
                        in_function: in_fn,
                        shorthand_key: false,
                        disposition: Disposition::AdmittedBridgedE14,
                        reason: "bridged E14 deterministic crypto under grant",
                    });
                } else {
                    record_ungranted(
                        &mut report,
                        sym,
                        tok.line,
                        tok.start,
                        end,
                        origin,
                        in_fn && !assign_lhs,
                        is_shorthand,
                        "crypto grant missing or unresolved crypto alias/access",
                    );
                }
                i = next_i;
                continue;
            }

            if name_str == "Date" {
                let static_mem = static_member_after(&tokens, i);
                if let Some((ref prop, ni, _)) = static_mem {
                    if !is_assignment_target(&tokens, i, ni)
                        && matches!(prop.as_ref(), "UTC" | "parse")
                    {
                        i = ni;
                        continue;
                    }
                }
                let (sym, next_i, end) = match &static_mem {
                    Some((m, ni, e)) if m == "now" => ("Date.now".into(), *ni, *e),
                    _ => ("Date".into(), i + 1, tok.end),
                };
                let assign_lhs = is_assignment_target(&tokens, i, next_i);
                if !assign_lhs && grants.clock {
                    report.bridged_e14.push(Finding {
                        symbol: sym,
                        line: tok.line,
                        byte_start: tok.start,
                        byte_end: end,
                        in_function: in_fn,
                        shorthand_key: false,
                        disposition: Disposition::AdmittedBridgedE14,
                        reason: "bridged E14 deterministic clock under grant",
                    });
                } else {
                    record_ungranted(
                        &mut report,
                        sym,
                        tok.line,
                        tok.start,
                        end,
                        origin,
                        in_fn && !assign_lhs,
                        is_shorthand,
                        "ungranted Date clock access or alias",
                    );
                }
                i = next_i;
                continue;
            }

            // `Math`: ONLY explicit deterministic ECMA-262 members are allowed;
            // `Math.random`, `Math.valueOf`, `Math.toString`, dynamic `Math[k]`, and bare `Math`
            // are refused (or trapped in `node_modules` functions, never `.constructor`).
            if name_str == "Math" {
                let static_mem = static_member_after(&tokens, i);
                match static_mem {
                    Some((ref prop, ni, _))
                        if !is_assignment_target(&tokens, i, ni) && is_safe_math_member(prop) =>
                    {
                        i = ni;
                        continue;
                    }
                    Some((ref prop, ni, e)) if prop == "constructor" => {
                        report.findings.push(Finding {
                            symbol: "Math.constructor".into(),
                            line: tok.line,
                            byte_start: tok.start,
                            byte_end: e,
                            in_function: in_fn,
                            shorthand_key: false,
                            disposition: Disposition::Refused,
                            reason: "member dynamic code access (.constructor) is build-refused",
                        });
                        i = ni;
                        continue;
                    }
                    Some((prop, ni, e)) => {
                        let assign_lhs = is_assignment_target(&tokens, i, ni);
                        record_ungranted(
                            &mut report,
                            format!("Math.{prop}"),
                            tok.line,
                            tok.start,
                            e,
                            origin,
                            in_fn && !assign_lhs,
                            false,
                            "non-allowlisted Math member (random or alias-exposing inherited method)",
                        );
                        i = ni;
                        continue;
                    }
                    None => {
                        let bare_assign_lhs = is_assignment_target(&tokens, i, i + 1);
                        record_ungranted(
                            &mut report,
                            "Math".into(),
                            tok.line,
                            tok.start,
                            tok.end,
                            origin,
                            in_fn && !bare_assign_lhs,
                            is_shorthand,
                            "unresolved Math alias or dynamic computed access",
                        );
                        i += 1;
                        continue;
                    }
                }
            }

            if name_str == "setTimeout" {
                let bare_assign_lhs = is_assignment_target(&tokens, i, i + 1);
                if !bare_assign_lhs && grants.timers {
                    report.bridged_e14.push(Finding {
                        symbol: "setTimeout".into(),
                        line: tok.line,
                        byte_start: tok.start,
                        byte_end: tok.end,
                        in_function: in_fn,
                        shorthand_key: false,
                        disposition: Disposition::AdmittedBridgedE14,
                        reason: "bridged E14 deterministic timer under grant",
                    });
                } else {
                    record_ungranted(
                        &mut report,
                        "setTimeout".into(),
                        tok.line,
                        tok.start,
                        tok.end,
                        origin,
                        (in_fn || absent_member) && !bare_assign_lhs,
                        is_shorthand,
                        "ungranted setTimeout",
                    );
                }
                i += 1;
                continue;
            }

            if (is_foreign_global(name_str) && !locals().names.contains(&(tok.start, tok.end)))
                || is_nondeterministic_global(name_str)
            {
                let bare_assign_lhs = is_assignment_target(&tokens, i, i + 1);
                record_ungranted(
                    &mut report,
                    name_str.to_owned(),
                    tok.line,
                    tok.start,
                    tok.end,
                    origin,
                    (in_fn || absent_member) && !bare_assign_lhs,
                    is_shorthand,
                    "foreign host or nondeterministic global",
                );
                i += 1;
                continue;
            }
        }
        i += 1;
    }
    report
}

/// Runs admission and rewrites any admitted `node_modules` lazy-trap sites to explicit
/// throws so emitted bundles never retain unrewritten forbidden globals, preserving
/// valid syntax for shorthand object properties. A trap throws the `ReferenceError`
/// that a read of an absent global raises, with a message that names the global.
pub fn admit_and_rewrite_traps(
    src: &str,
    origin: ModuleOrigin,
    grants: GrantedCapabilities,
) -> Result<(String, AdmissionReport), AdmissionReport> {
    Bundle::new(src)
        .admit_segment(0..src.len(), origin, grants)
        .map(|(text, report)| (text.into_owned(), report))
}

fn rewrite<'a>(src: &'a str, report: &AdmissionReport) -> Cow<'a, str> {
    if report.admitted_traps.is_empty() {
        return Cow::Borrowed(src);
    }
    let traps = &report.admitted_traps;
    let mut rewritten = String::with_capacity(src.len() + traps.len() * 72);
    let mut cursor = 0usize;
    // Inspection consumes each trap's tokens before it records the next site.
    for trap in traps {
        rewritten.push_str(&src[cursor..trap.byte_start]);
        if trap.shorthand_key {
            rewritten.push_str(&src[trap.byte_start..trap.byte_end]);
            rewritten.push_str(": ");
        }
        rewritten.push_str("(()=>{throw new ReferenceError(\"Native code may not read `");
        for ch in trap.symbol.chars() {
            match ch {
                '\\' => rewritten.push_str("\\\\"),
                '"' => rewritten.push_str("\\\""),
                _ => rewritten.push(ch),
            }
        }
        rewritten.push_str("`\");})()");
        cursor = trap.byte_end;
    }
    rewritten.push_str(&src[cursor..]);
    Cow::Owned(rewritten)
}

/// Skip the TypeScript parse only for colons that look like object properties.
/// A preceding `<` can turn an object into a type argument or assertion.
fn may_have_ts_type_annotation(tokens: &[Tok<'_>]) -> bool {
    #[derive(Clone, Copy, Default)]
    struct Context {
        object: bool,
        saw_lt: bool,
    }

    if !tokens.iter().any(|t| t.kind == TokKind::Other(':')) {
        return false;
    }
    let mut stack = [Context::default(); 65];
    let mut depth = 0usize;
    for (i, tok) in tokens.iter().enumerate() {
        match &tok.kind {
            TokKind::Ident(id)
                if matches!(
                    id.as_ref(),
                    "interface"
                        | "type"
                        | "declare"
                        | "as"
                        | "satisfies"
                        | "class"
                        | "implements"
                        | "abstract"
                        | "namespace"
                ) =>
            {
                return true;
            }
            TokKind::Other('<') => stack[depth].saw_lt = true,
            TokKind::Other(';') => stack[depth].saw_lt = false,
            TokKind::LParen | TokKind::LBracket | TokKind::LBrace => {
                if depth + 1 == stack.len() {
                    return true;
                }
                let saw_lt = stack[depth].saw_lt;
                let object = tok.kind == TokKind::LBrace
                    && !saw_lt
                    && i > 0
                    && match &tokens[i - 1].kind {
                        TokKind::LParen | TokKind::LBracket | TokKind::Other('=' | ':') => true,
                        TokKind::Other(',') => depth > 0,
                        TokKind::Ident(id) => matches!(
                            id.as_ref(),
                            "return" | "throw" | "yield" | "await" | "default"
                        ),
                        _ => false,
                    };
                depth += 1;
                stack[depth] = Context { object, saw_lt };
            }
            TokKind::RParen | TokKind::ControlRParen | TokKind::RBracket | TokKind::RBrace => {
                if depth == 0 {
                    return true;
                }
                depth -= 1;
            }
            TokKind::Other(':') => {
                let prop_key = stack[depth].object
                    && i >= 2
                    && matches!(
                        tokens[i - 1].kind,
                        TokKind::Ident(_) | TokKind::Str(_) | TokKind::Num
                    )
                    && matches!(tokens[i - 2].kind, TokKind::LBrace | TokKind::Other(','));
                if !prop_key {
                    return true;
                }
            }
            _ => {}
        }
    }
    false
}

/// `typeof X !== "undefined" && X.p` (or `? X.p`, `&& typeof X.p`, `=== "object"`, or
/// the bundler's `typeof X < "u"`): a foreign global no native realm defines, read only
/// behind a check that it exists, so the read never runs. Returns the property, the
/// read's first token, its end byte and the index after it.
fn guarded_read<'a>(
    tokens: &'a [Tok<'a>],
    at: usize,
    name: &str,
) -> Option<(Cow<'a, str>, usize, usize, usize)> {
    use TokKind::{ControlRParen, Ident, LBrace, LBracket, LParen, Other, RBrace};
    // The comparison must be the whole test. An operator on its left that binds tighter
    // than `&&` takes the `typeof` or the comparison as an operand, and the read can run:
    // `flag || typeof X !== "undefined" ? X.p : 0`, `!typeof X !== "undefined" && X.p`.
    let before = |back: usize| (at - 2).checked_sub(back).map(|i| &tokens[i].kind);
    let whole_test = match (before(2), before(1)) {
        (_, None) => true,
        (_, Some(LParen | LBracket | LBrace | RBrace | ControlRParen)) => true,
        (_, Some(Other(',' | ';' | ':'))) => true,
        (_, Some(Ident(word))) => word == "return",
        (Some(Other('&')), Some(Other('&'))) | (Some(Other('=')), Some(Other('>'))) => true,
        (left, Some(Other('='))) => !matches!(left, Some(Other('=' | '!' | '<' | '>'))),
        (left, Some(Other('?'))) => !matches!(left, Some(Other('?'))),
        _ => false,
    };
    if !whole_test {
        return None;
    }
    let other = |i: usize, c: char| tokens.get(i).is_some_and(|t| t.kind == TokKind::Other(c));
    let (op, mut i) = match (other(at, '!'), other(at, '='), other(at, '<')) {
        (true, _, _) => ('!', at + 1),
        (_, true, _) => ('=', at + 1),
        (_, _, true) => ('<', at + 1),
        _ => return None,
    };
    if op != '<' {
        if !other(i, '=') {
            return None;
        }
        i += if other(i + 1, '=') { 2 } else { 1 };
    }
    let Some(TokKind::Str(kind)) = tokens.get(i).map(|t| &t.kind) else {
        return None;
    };
    let exists = match op {
        '!' => kind == "undefined",
        '=' => matches!(kind.as_ref(), "object" | "function"),
        _ => kind == "u",
    };
    if !exists {
        return None;
    }
    i += 1;
    i += if other(i, '&') && other(i + 1, '&') {
        2
    } else if other(i, '?') {
        1
    } else {
        return None;
    };
    // `typeof X.p` behind the guard is the same read of `X`.
    if matches!(tokens.get(i).map(|t| &t.kind), Some(Ident(word)) if word == "typeof") {
        i += 1;
    }
    if !matches!(tokens.get(i).map(|t| &t.kind), Some(TokKind::Ident(n)) if n == name) {
        return None;
    }
    let (prop, next, end) = static_member_after(tokens, i)?;
    if matches!(
        prop.as_ref(),
        "constructor" | "eval" | "Function" | "require"
    ) || is_assignment_target(tokens, i, next)
        || tokens.get(next).is_some_and(|t| is_continuation(&t.kind))
    {
        return None;
    }
    Some((prop, i, end, next))
}

#[allow(clippy::too_many_arguments)]
fn record_ungranted(
    report: &mut AdmissionReport,
    symbol: String,
    line: usize,
    byte_start: usize,
    byte_end: usize,
    origin: ModuleOrigin,
    trappable: bool,
    shorthand_key: bool,
    reason: &'static str,
) {
    match (origin, trappable) {
        (ModuleOrigin::NodeModules, true) => {
            report.admitted_traps.push(Finding {
                symbol,
                line,
                byte_start,
                byte_end,
                in_function: true,
                shorthand_key,
                disposition: Disposition::AdmittedLazyTrap,
                reason: "replaced by a throw that names the global",
            });
        }
        _ => {
            report.findings.push(Finding {
                symbol,
                line,
                byte_start,
                byte_end,
                in_function: trappable,
                shorthand_key: false,
                disposition: Disposition::Refused,
                reason,
            });
        }
    }
}

const STATELESS_TIMER_ERROR: &str = "The `timers` grant is unavailable in stateless app calls. \
    Remove `timers` and replace `setTimeout` with `after(ms, action)` in a Contract task.";

/// Check grants for a stateless app entry. Keep the grant record available
/// to app code while removing it from the named source exports.
pub fn entry_source(
    path: &std::path::Path,
    text: &str,
    mut grants: GrantedCapabilities,
) -> Result<(String, GrantedCapabilities), &'static str> {
    if grants.timers {
        return Err(STATELESS_TIMER_ERROR);
    }
    let export = grant_export(path, text, &mut grants).map_err(|e| e.message)?;
    let mut source = text.to_owned();
    if let Some(start) = export.map(|e| e.range.start) {
        source.replace_range(start..start + "export".len(), "      ");
    }
    Ok((source, grants))
}

#[derive(Debug)]
pub struct GrantError {
    pub range: Range<usize>,
    pub message: &'static str,
}

/// Check the same declaration without rewriting the entry or invoking the TypeScript tools.
pub fn check_app_grants(text: &str) -> Result<Option<GrantExport>, GrantError> {
    grant_export("app.ts".as_ref(), text, &mut GrantedCapabilities::default())
}

fn grant_export(
    path: &std::path::Path,
    text: &str,
    grants: &mut GrantedCapabilities,
) -> Result<Option<GrantExport>, GrantError> {
    if !text.contains("grants") && !text.as_bytes().contains(&b'\\') {
        return Ok(None);
    }
    use oxc_allocator::Allocator;
    use oxc_parser::Parser;
    use oxc_span::SourceType;

    let arena = Allocator::default();
    let ty = SourceType::from_path(path).unwrap_or_else(|_| SourceType::ts());
    let parsed = Parser::new(&arena, text, ty).parse();
    app_grant_export(&parsed.program, grants)
}

#[derive(Debug)]
pub struct GrantExport {
    pub range: Range<usize>,
    /// Only the app plan can say whether another consumer needs these lines.
    pub fetch: Vec<String>,
}

/// Read the same grant declaration when the compiler already parsed the entry for imports.
pub fn app_grant_export(
    program: &oxc_ast::ast::Program<'_>,
    grants: &mut GrantedCapabilities,
) -> Result<Option<GrantExport>, GrantError> {
    use oxc_ast::ast::{Declaration, Expression, Statement};

    for stmt in &program.body {
        let Statement::ExportDeclaration(export) = stmt else {
            continue;
        };
        let Declaration::VariableDeclaration(var) = &export.declaration else {
            continue;
        };
        if !var
            .declarations
            .iter()
            .any(|d| d.id.get_identifier_name().is_some_and(|id| id == "grants"))
        {
            continue;
        }
        let error = |message| GrantError {
            range: export.span.start as usize..export.span.end as usize,
            message,
        };
        let literal = match var.declarations.as_slice() {
            [d] if var.kind.is_const() => match &d.init {
                Some(Expression::StringLiteral(s)) => s.value.as_str(),
                Some(Expression::TemplateLiteral(t)) if t.expressions.is_empty() => t
                    .quasis
                    .first()
                    .and_then(|q| q.value.cooked.as_ref())
                    .and_then(|s| s.as_str()),
                _ => None,
            },
            _ => None,
        }
        .ok_or_else(|| error("declare grants as a standalone export const grants = '…'"))?;
        let mut fetch = Vec::new();
        for line in literal.lines().map(str::trim) {
            match line {
                "clock" => grants.clock = true,
                "timers" => return Err(error(STATELESS_TIMER_ERROR)),
                "crypto.random" => grants.crypto_random = true,
                _ if line.split_whitespace().next() == Some("net.fetch") => {
                    fetch.push(line.to_owned())
                }
                _ if line.split_whitespace().next() == Some("sqlite.open") => {
                    return Err(error(
                        "Named TypeScript sources receive only their Contract arguments and have no SQLite provider. Remove `sqlite.open` from `grants`.",
                    ));
                }
                _ => {}
            }
        }
        return Ok(Some(GrantExport {
            range: export.span.start as usize..export.span.end as usize,
            fetch,
        }));
    }
    Ok(None)
}

#[cfg(test)]
#[test]
fn plain_properties_borrow_source_without_resolving_locals() {
    let src = "const obj = {first: '東京', second: `two`};";
    let bundle = Bundle::new(src);
    let report = inspect(
        &bundle,
        0..src.len(),
        ModuleOrigin::AppAuthored,
        Default::default(),
    );
    assert!(report.passed());
    assert!(bundle.locals.get().is_none());
    let mut words = Vec::new();
    for token in tokenize(src).unwrap() {
        if let TokKind::Ident(word) | TokKind::Str(word) = token.kind {
            assert!(matches!(word, Cow::Borrowed(_)));
            words.push(word);
        }
    }
    assert_eq!(words, ["const", "obj", "first", "東京", "second", "two"]);
}
