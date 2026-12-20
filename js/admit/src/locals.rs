use oxc_allocator::Allocator;
use oxc_ast::{
    ast::{
        AssignmentOperator, AssignmentTarget, BinaryOperator, BindingPattern, Expression,
        ForStatementInit, Statement, UnaryOperator, VariableDeclarationKind,
    },
    AstKind,
};
use oxc_parser::{Parser, ParserReturn};
use oxc_semantic::{NodeId, ReferenceId, Semantic, SemanticBuilder};
use oxc_span::{GetSpan, SourceType};
use std::collections::HashSet;

#[derive(Default)]
pub(crate) struct Locals {
    pub uses_intl: bool,
    pub native_intl: Option<super::Finding>,
    pub names: HashSet<(usize, usize)>,
    // Each computed member ends at its own closing bracket.
    pub numeric_members: HashSet<usize>,
    /// Sorted `(start, end)` spans of TypeScript type annotations.
    pub annotations: Vec<(usize, usize)>,
}

pub(crate) enum Scope {
    Module,
    Segment,
}

/// Conservative byte-level prefilter for `intl_usage`: every identifier or property
/// inspected by `intl_usage` contains one of these ASCII substrings unless escaped with `\`.
pub(crate) fn might_use_intl(src: &str) -> bool {
    src.contains("Intl")
        || src.contains("Locale")
        || src.contains("locale")
        || src.contains("format")
        || src.as_bytes().contains(&b'\\')
}

// Plain object literals also contain colons. They need no scope analysis
// until a caller asks about a binding or a computed key. When JS parsing
// fails on a module, reuse the same arena to analyze it as TypeScript once.
pub(crate) fn parses_as_js_or_analyze_ts(src: &str) -> Option<Locals> {
    let mut allocator = Allocator::default();
    let parsed = Parser::new(&allocator, src, SourceType::mjs()).parse();
    if parsed.diagnostics.is_empty() {
        return None;
    }
    drop(parsed);
    allocator.reset();
    let mut parsed = Parser::new(&allocator, src, SourceType::ts()).parse();
    Some(build_locals(src, Scope::Module, &mut parsed))
}

// Origin segments can be incomplete JavaScript. Require a complete parse
// before exempting any reference or member site in the segment.
pub(crate) fn analyze(src: &str, scope: Scope) -> Locals {
    let mut allocator = Allocator::default();
    let mut parsed = Parser::new(&allocator, src, SourceType::mjs()).parse();
    if !parsed.diagnostics.is_empty() && matches!(scope, Scope::Module) {
        drop(parsed);
        allocator.reset();
        parsed = Parser::new(&allocator, src, SourceType::ts()).parse();
    }
    build_locals(src, scope, &mut parsed)
}

fn build_locals(src: &str, scope: Scope, parsed: &mut ParserReturn<'_>) -> Locals {
    if !parsed.diagnostics.is_empty() {
        return Locals::default();
    }
    // An export can refer to a declaration outside this segment. Only
    // browser names need a binding proof within the segment itself.
    if matches!(scope, Scope::Segment) {
        for statement in &mut parsed.program.body {
            if let Statement::ExportNamedDeclaration(export) = statement {
                export
                    .specifiers
                    .retain(|spec| super::is_foreign_global(&spec.local.name()));
            }
        }
    }
    let built = SemanticBuilder::new()
        .with_build_nodes(true)
        .with_check_syntax_error(true)
        .build(&parsed.program);
    if !built.diagnostics.is_empty() {
        return Locals::default();
    }
    let mut locals = Locals::default();
    if matches!(scope, Scope::Module) && might_use_intl(src) {
        intl_usage(src, &built.semantic, &mut locals);
    }
    if parsed.program.source_type.is_typescript() {
        // A type-only declaration cannot establish a runtime binding.
        for node in built.semantic.nodes().iter() {
            if let AstKind::TSTypeAnnotation(annotation) = node.kind() {
                locals
                    .annotations
                    .push((annotation.span.start as usize, annotation.span.end as usize));
            }
        }
        locals.annotations.sort_unstable_by_key(|&(start, _)| start);
        return locals;
    }
    let scoping = built.semantic.scoping();
    let mut numbers: Option<HashSet<ReferenceId>> = None;
    let checked_name = |name: &str| name == "crypto" || super::is_foreign_global(name);
    for node in built.semantic.nodes().iter() {
        let span = match node.kind() {
            AstKind::ComputedMemberExpression(member) => {
                let nums = numbers.get_or_insert_with(|| numeric_references(&built.semantic));
                if numeric(&member.expression, Some(nums), 0) {
                    locals.numeric_members.insert(member.span.end as usize);
                }
                continue;
            }
            AstKind::ExportSpecifier(spec) if spec.exported.name() == "crypto" => {
                spec.exported.span()
            }
            AstKind::BindingIdentifier(id) if checked_name(&id.name) => id.span,
            AstKind::IdentifierReference(id)
                if checked_name(&id.name)
                    && id
                        .reference_id
                        .get()
                        .is_some_and(|r| scoping.has_binding(r)) =>
            {
                id.span
            }
            _ => continue,
        };
        locals
            .names
            .insert((span.start as usize, span.end as usize));
    }
    locals
}

/// The manifest records possible uses. Only a runtime dependency on the
/// missing provider prevents the native app carrier from running a bundle.
fn intl_usage(src: &str, semantic: &Semantic<'_>, locals: &mut Locals) {
    let nodes = semantic.nodes();
    let scopes = semantic.scoping();
    for node in nodes.iter() {
        let parent = || {
            nodes
                .ancestor_kinds(node.id())
                .find(|kind| !matches!(kind, AstKind::ParenthesizedExpression(_)))
        };
        let symbol = match node.kind() {
            AstKind::IdentifierReference(id) if id.name == "Intl" => {
                let Some(reference) = id.reference_id.get() else {
                    continue;
                };
                let reference = scopes.get_reference(reference);
                if !reference.is_value()
                    || reference
                        .symbol_id()
                        .is_some_and(|symbol| !scopes.symbol_flags(symbol).is_ambient())
                {
                    continue;
                }
                locals.uses_intl = true;
                let parent = parent();
                if matches!(parent, Some(AstKind::UnaryExpression(op)) if op.operator == UnaryOperator::Typeof)
                {
                    continue;
                }
                let member = parent.and_then(|kind| kind.as_member_expression_kind());
                match member.and_then(|m| m.static_property_name()?.as_str()) {
                    Some(name) => format!("Intl.{name}"),
                    None => "Intl".to_owned(),
                }
            }
            kind => {
                let Some(member) = kind.as_member_expression_kind() else {
                    continue;
                };
                let Some(name) = member.static_property_name().and_then(|name| name.as_str())
                else {
                    continue;
                };
                match name {
                    "toLocaleString" | "toLocaleDateString" | "toLocaleTimeString" => {
                        locals.uses_intl = true;
                        let Some(AstKind::CallExpression(call)) = parent() else {
                            continue;
                        };
                        if call.callee.get_inner_expression().span() != node.span() {
                            continue;
                        }
                        name.to_owned()
                    }
                    "Intl" if member.object().is_specific_id("globalThis") => {
                        locals.uses_intl = true;
                        continue;
                    }
                    "localeCompare" | "toLocaleLowerCase" | "toLocaleUpperCase"
                    | "formatToParts" | "formatRangeToParts" => {
                        locals.uses_intl = true;
                        continue;
                    }
                    _ => continue,
                }
            }
        };
        let start = node.span().start as usize;
        locals.native_intl = Some(super::Finding {
            symbol,
            line: 1 + src.as_bytes()[..start]
                .iter()
                .filter(|&&b| b == b'\n')
                .count(),
            byte_start: start,
            byte_end: node.span().end as usize,
            in_function: nodes
                .ancestor_kinds(node.id())
                .any(|kind| kind.is_function_like()),
            shorthand_key: false,
            disposition: super::Disposition::Refused,
            reason: super::INTL_UNAVAILABLE,
        });
        break;
    }
}

// LLP 1192.000 D1. Check initializers and stores with an empty set so a
// binding can never supply the proof of its own numeric type.
fn numeric(expr: &Expression<'_>, numbers: Option<&HashSet<ReferenceId>>, depth: usize) -> bool {
    if depth > 16 {
        return false;
    }
    let known =
        |id: Option<ReferenceId>| numbers.is_some_and(|set| id.is_some_and(|r| set.contains(&r)));
    let operand = |expr| numeric(expr, numbers, depth + 1);
    match expr.without_parentheses() {
        Expression::NumericLiteral(_) => true,
        Expression::Identifier(id) => known(id.reference_id.get()),
        Expression::UpdateExpression(_) => true,
        Expression::UnaryExpression(unary) => matches!(
            unary.operator,
            UnaryOperator::UnaryPlus | UnaryOperator::UnaryNegation | UnaryOperator::BitwiseNot
        ),
        Expression::BinaryExpression(binary) => match binary.operator {
            // Only binary `+` can concatenate strings.
            BinaryOperator::Addition => operand(&binary.left) && operand(&binary.right),
            operator => operator.is_arithmetic() || operator.is_bitwise(),
        },
        Expression::ConditionalExpression(cond) => {
            operand(&cond.consequent) && operand(&cond.alternate)
        }
        _ => false,
    }
}

fn independent_number(expr: &Expression<'_>) -> bool {
    numeric(expr, None, 0)
}

fn preserves_number(parent: AstKind<'_>) -> bool {
    use AssignmentOperator::{Addition, Assign, Subtraction};
    match parent {
        AstKind::UpdateExpression(_) => true,
        AstKind::AssignmentExpression(a) => {
            matches!(a.left, AssignmentTarget::AssignmentTargetIdentifier(_))
                && matches!(a.operator, Assign | Addition | Subtraction)
                && independent_number(&a.right)
        }
        _ => false,
    }
}

// A direct statement in a function body initializes the binding for later
// statements. A loop inside a branch can only establish it within the loop.
fn initialized_until(semantic: &Semantic<'_>, declaration: NodeId) -> Option<u32> {
    let nodes = semantic.nodes();
    let statement = nodes.parent_id(declaration);
    match nodes.kind(statement) {
        AstKind::FunctionBody(body) => Some(body.span.end),
        AstKind::ForStatement(stmt) => {
            let Some(ForStatementInit::VariableDeclaration(init)) = &stmt.init else {
                return None;
            };
            if init.node_id.get() != declaration {
                return None;
            }
            Some(match nodes.parent_kind(statement) {
                AstKind::FunctionBody(body) => body.span.end,
                _ => stmt.span.end,
            })
        }
        _ => None,
    }
}

fn numeric_references(semantic: &Semantic<'_>) -> HashSet<ReferenceId> {
    let nodes = semantic.nodes();
    let scopes = semantic.scoping();
    let mut numbers = HashSet::new();
    for symbol in scopes.symbol_ids() {
        let decl_id = scopes.symbol_declaration(symbol);
        let AstKind::VariableDeclarator(decl) = nodes.kind(decl_id) else {
            continue;
        };
        let parent = nodes.parent_id(decl_id);
        let AstKind::VariableDeclaration(vars) = nodes.kind(parent) else {
            continue;
        };
        let scope = scopes.symbol_scope_id(symbol);
        if !matches!(decl.id, BindingPattern::BindingIdentifier(_))
            || !scopes.symbol_redeclarations(symbol).is_empty()
            || !decl.init.as_ref().is_some_and(independent_number)
            // Other segments can write a mutable module binding.
            || (scope == scopes.root_scope_id() && vars.kind != VariableDeclarationKind::Const)
        {
            continue;
        }
        if scopes
            .get_resolved_references(symbol)
            .any(|r| r.is_write() && !preserves_number(nodes.parent_kind(r.node_id())))
        {
            continue;
        }

        let refs = scopes.get_resolved_reference_ids(symbol);
        if matches!(
            vars.kind,
            VariableDeclarationKind::Let | VariableDeclarationKind::Const
        ) {
            numbers.extend(refs);
        } else if vars.kind.is_var() {
            let Some(end) = initialized_until(semantic, parent) else {
                continue;
            };
            // A captured function can run before the hoisted initializer.
            for &id in refs {
                let r = scopes.get_reference(id);
                let pos = nodes.get_node(r.node_id()).span().start;
                let function = scopes
                    .scope_ancestors(r.scope_id())
                    .find(|&s| scopes.scope_flags(s).is_function());
                if (decl.span.end..end).contains(&pos) && function == Some(scope) {
                    numbers.insert(id);
                }
            }
        }
    }
    numbers
}

/// Check the complete emitted module, including code reached through imports.
/// A local function with the same name has no access to a host global.
pub fn check_actor_globals(src: &str) -> Result<(), String> {
    let arena = Allocator::default();
    let parsed = Parser::new(&arena, src, SourceType::mjs()).parse();
    let built = SemanticBuilder::new().build(&parsed.program);
    if !parsed.diagnostics.is_empty() || !built.diagnostics.is_empty() {
        return Err("Cannot resolve the dataActor bundle. Check app.ts and its imports.".into());
    }
    let globals = built.semantic.scoping().root_unresolved_references();
    for name in [
        "fetch",
        "WebSocket",
        "EventSource",
        "setTimeout",
        "setInterval",
        "clearTimeout",
        "clearInterval",
    ] {
        if globals.contains_key(name) {
            return Err(format!("dataActor cannot use the global `{name}`. Await a declared native operation instead."));
        }
    }
    Ok(())
}
