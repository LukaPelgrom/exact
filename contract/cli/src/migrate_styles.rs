//! Rewrite retired syntax, scoped CSS values and type-checked record copies.
mod css;

use contract_syntax::lex_raw::{scan_raw, RawKind};
use contract_syntax::migrate::{converted, is_retired, migrate_checked, press_property};
use contract_syntax::{Attr, Expr, File, Node, Span, SyntaxError, TemplatePart};
use css::Scope;
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::path::{Path, PathBuf};

/// Migrate retired syntax and scoped style values in one file.
pub fn migrate_source(source: &str) -> Result<String, Vec<SyntaxError>> {
    let (migrated, edits) = migrate_checked(source, scoped_edits)?;
    if edits.is_empty() {
        return Ok(migrated);
    }
    let mut out = String::with_capacity(migrated.len());
    let mut copied = 0;
    for (range, text) in edits {
        out.push_str(&migrated[copied..range.start]);
        out.push_str(&text);
        copied = range.end;
    }
    out.push_str(&migrated[copied..]);
    contract_syntax::parse(&out).map_err(|e| vec![converted(&out, e)])?;
    Ok(out)
}

/// Render refusals with the same character columns as the structured findings.
pub fn migration_refusals(file: &str, source: &str, errors: Vec<SyntaxError>) -> Vec<String> {
    let mut locate = crate::edits::diagnostic_ranges(file.into(), source);
    errors
        .into_iter()
        .map(|error| {
            let site = match locate(error.span) {
                Some(r) => format!("{file}:{}:{}", r.line, r.column),
                None => format!("{file}:"),
            };
            format!("{site} [{}] {}", error.id, error.message)
        })
        .collect()
}

impl crate::CompileSession {
    /// Locate child tasks that need a root timer. Resolve imports
    /// against the proposed (path, original, migrated) edits for this walk only.
    pub fn migration_task_warnings(
        &mut self,
        input: &Path,
        edits: impl IntoIterator<Item = (PathBuf, String, String)>,
    ) -> Vec<String> {
        let input = crate::cx::contract_key(input);
        let (root, selected) = if input.is_dir() {
            (input, None)
        } else {
            let Ok(root) = crate::app_root(&input) else {
                return Vec::new();
            };
            (root, Some(input))
        };
        let entry = root.join("app.contract");
        let selected = selected.as_deref();
        let entry = selected.filter(|_| !entry.exists()).unwrap_or(&entry);
        self.with_cx(|cx| {
            let mut originals = BTreeMap::new();
            for (path, before, after) in edits {
                let path = crate::cx::contract_key(&path);
                if before != after {
                    originals.insert(path.clone(), before);
                }
                cx.contract_overlays.insert(path, after.into());
            }
            let Ok(source) = crate::sources::read_entry_source(cx, &root, entry) else {
                return Vec::new();
            };
            let Ok((mut file, sources)) = crate::sources::load_partial_in(
                cx,
                entry,
                &source.text,
                &root,
                &mut Default::default(),
            ) else {
                return Vec::new();
            };
            // Resources and mutations share the task placement diagnostic.
            // Omit them here so a refusal cannot flag a valid task or hide nested uses.
            for child in file.components.iter_mut().skip(1) {
                child.mutations.clear();
                child.resources.clear();
            }
            let Some((app, children)) = file.components.split_first() else {
                return Vec::new();
            };
            if children.iter().all(|c| c.tasks.is_empty()) {
                return Vec::new();
            }
            // Use the inliner's placement decision, including regions around slot fills.
            // Several refused uses still require just one edit per declaration.
            let (expanded, errors) = contract_syntax::inline::expand_checked(&file, true);
            let sites: BTreeSet<_> = errors
                .iter()
                .filter(|e| e.id == "syntax-child-request-place")
                .map(|e| e.span)
                .collect();
            let misplaced: BTreeSet<_> = expanded
                .instances
                .iter()
                .filter(|i| i.span.is_some_and(|span| sites.contains(&span)))
                .map(|i| &i.component)
                .collect();
            let mut warnings = Vec::new();
            for child in children.iter().filter(|c| misplaced.contains(&c.name)) {
                for task in &child.tasks {
                    let id = task.span.source_id as usize;
                    let path = sources.path(task.span);
                    if sources.origins[id] != crate::resolve::Origin::App
                        || selected.is_some_and(|file| file != path)
                    {
                        continue;
                    }
                    let Ok(relative) = path.strip_prefix(&root) else {
                        continue;
                    };
                    let mut warning =
                        task_warning(app.declared_name(), child.declared_name(), task);
                    if let Some(before) = originals.get(path) {
                        match authored_task(before, &sources.texts[id], task) {
                            Some(span) => warning.span = span,
                            None => warning = converted(&sources.texts[id], warning),
                        }
                    }
                    let file = relative.to_string_lossy().replace('\\', "/");
                    let site = if warning.span.line == 0 {
                        file
                    } else {
                        format!("{file}:{}", warning.span)
                    };
                    warnings.push(format!(
                        "{site}: warning [{}] {}",
                        warning.id, warning.message
                    ));
                }
            }
            warnings
        })
    }

    /// Migrate one file in memory, resolving record shapes under this session's import policy.
    pub fn migrate_path_source(
        &mut self,
        path: &Path,
        source: &str,
    ) -> Result<String, Vec<SyntaxError>> {
        let mut after = migrate_source(source)?;
        if !after.contains('(') {
            return Ok(after);
        }
        let Ok(mut root) = crate::app_root(path) else {
            return Ok(after);
        };
        if let Some(policy) = self.workspace_policy() {
            if !root.starts_with(policy.root()) {
                root = policy.root().to_owned();
            }
        }
        // A repaired inner copy lets the type checker validate its enclosing call.
        self.with_cx(|cx| {
            let mut tables = None;
            let mut tried_tables = false;
            while let Ok((file, _)) = crate::sources::load_in(cx, path, &after, &root) {
                let Err(errors) = crate::sources::check_source_types(&file, tables.clone()) else {
                    break;
                };
                if !tried_tables && errors.iter().any(|e| e.id == "type-strings-missing") {
                    tried_tables = true;
                    tables = crate::strings::load_in(&root, path, cx.policy.as_mut())
                        .ok()
                        .flatten();
                    if tables.is_some() {
                        continue;
                    }
                }
                let edits = errors
                    .into_iter()
                    .filter(|e| e.id == "type-legacy-record-copy" && e.span.source_id == 0)
                    .filter_map(|e| crate::edits::record_copy_replacement(&after, e.span))
                    .collect();
                if crate::edits::apply_replacements(&mut after, edits) == 0 {
                    break;
                }
            }
        });
        Ok(after)
    }
}

fn task_warning(root: &str, child: &str, task: &contract_syntax::Task) -> SyntaxError {
    let name = &task.name;
    SyntaxError {
        id: "syntax-child-request-place",
        span: task.span,
        message: format!(
            "Move `task {name}`, its action and state from `{child}` to the root `{root}`. \
             Gate it on the condition that shows `{child}` (`task {name} when visible:`). \
             Combine visibility with any existing condition using `&&` and keep the key. \
             Pass values and actions as props. Independent timers need separate state and a root task per instance."
        ),
    }
}

type Edits = Vec<(Range<usize>, String)>;

/// The edits that replace a file's scoped properties with their values, in source order.
fn scoped_edits(source: &str) -> Result<Edits, Vec<SyntaxError>> {
    if !source.contains("--")
        || !scan_raw(source)
            .iter()
            .any(|t| t.kind == RawKind::Ident && t.text(source).starts_with("--"))
    {
        return Ok(Vec::new());
    }
    // The parser keeps the original call and its extent beside a method repair.
    let file = match contract_syntax::parse_source_partial_raw(source, 0) {
        Ok(file) => file,
        Err(partial) => match partial.file {
            Some(file) if partial.errors.iter().all(|e| is_retired(e.id)) => *file,
            _ => return Err(partial.errors),
        },
    };
    let mut editor = Editor::new(source, &file);
    let mut errors = Vec::new();
    match editor.file(&mut errors) {
        Err(error) if errors.len() < crate::MAX_DIAGNOSTICS => errors.push(error),
        _ => {}
    }
    if errors.is_empty() {
        return Ok(editor.edits);
    }
    errors.sort_by_key(|e| (e.span.line, e.span.col));
    Err(errors)
}

/// The authored place of a declaration found in converted text. Conversion keeps
/// the file's task declarations in order.
fn authored_task(before: &str, after: &str, task: &contract_syntax::Task) -> Option<Span> {
    let declarations = |text: &str| -> Vec<Span> {
        let raw = scan_raw(text);
        let tokens: Vec<_> = raw.iter().filter(|t| !t.is_trivia()).collect();
        tokens
            .windows(2)
            .filter(|pair| pair[0].text(text) == "task" && pair[1].text(text) == task.name)
            .map(|pair| Span::at(pair[0].line, pair[0].col, pair[0].col + 4, 0))
            .collect()
    };
    let index = declarations(after)
        .iter()
        .position(|at| (at.line, at.col) == (task.span.line, task.span.col))?;
    declarations(before).get(index).copied()
}

fn manual(span: Span, reason: impl AsRef<str>) -> SyntaxError {
    SyntaxError {
        id: "migrate-scoped-property",
        message: reason.as_ref().to_owned(),
        span,
    }
}

fn property_name(name: &str) -> &str {
    name.split_once(' ').map_or(name, |(_, row)| row)
}

fn literal(expr: &Expr) -> Option<&str> {
    match expr {
        Expr::Str(s, _) => Some(s),
        Expr::Template(parts, _) => match parts.as_slice() {
            [] => Some(""),
            [TemplatePart::Text(s)] => Some(s),
            _ => None,
        },
        _ => None,
    }
}

struct Editor<'a> {
    source: &'a str,
    file: &'a File,
    lines: Vec<usize>,
    edits: Vec<(Range<usize>, String)>,
    remaining: usize,
}

impl<'a> Editor<'a> {
    fn new(source: &'a str, file: &'a File) -> Self {
        Self {
            source,
            file,
            lines: std::iter::once(0)
                .chain(source.match_indices('\n').map(|(at, _)| at + 1))
                .collect(),
            edits: Vec::new(),
            remaining: css::MAX_SUBSTITUTION_BYTES,
        }
    }

    fn file(&mut self, errors: &mut Vec<SyntaxError>) -> Result<(), SyntaxError> {
        let file = self.file;
        for style in &file.styles {
            for attr in style.attrs.iter().chain(&style.media) {
                if property_name(&attr.name).starts_with("--") {
                    return Err(manual(attr.span, "move the declaration from the reusable style to its owning element or app design"));
                }
            }
        }
        for component in file.components.iter().chain(&file.members) {
            for node in &component.view {
                self.node(node, &mut Vec::new(), errors)?;
            }
        }
        self.edits.sort_by_key(|(range, _)| range.start);
        if self.edits.windows(2).any(|e| e[0].0.end > e[1].0.start) {
            return Err(manual(
                Span::point(1, 1),
                "overlapping property edits need an explicit source edit",
            ));
        }
        Ok(())
    }

    fn range(&self, span: Span) -> Range<usize> {
        let line = self.lines[span.line as usize - 1];
        line + span.col as usize - 1..line + span.end_col as usize - 1
    }

    /// A whole expression, or its first token when it spans lines.
    fn extent(&self, e: &Expr) -> Span {
        match self.file.names.expression(e) {
            Some((first, last)) if first.line == last.line => {
                Span::at(first.line, first.col, last.end_col, first.source_id)
            }
            Some((first, _)) => first,
            None => e.span(),
        }
    }

    fn remove(&mut self, attr: &Attr) -> Result<(), SyntaxError> {
        let end = self
            .file
            .names
            .extents
            .get(&attr.span)
            .ok_or_else(|| manual(attr.span, "move this declaration onto its element"))?;
        let mut start = self.range(attr.span).start;
        let mut end = self.range(*end).end;
        let declaration = &self.source[start..end];
        if declaration.contains("//")
            && scan_raw(declaration)
                .iter()
                .any(|t| t.kind == RawKind::Comment)
        {
            return Err(manual(
                attr.span,
                "move the comment outside the declaration before inlining its value",
            ));
        }
        let leading = self.source[..start].trim_end_matches([' ', '\t']).len();
        let trailing = end + self.source[end..].len()
            - self.source[end..].trim_start_matches([' ', '\t']).len();
        if (leading == 0 || self.source[..leading].ends_with('\n'))
            && self.source[trailing..].starts_with(['\r', '\n'])
        {
            start = leading;
            end = trailing
                + if self.source[trailing..].starts_with("\r\n") {
                    2
                } else {
                    1
                };
        } else if leading > 0 && !self.source[..leading].ends_with('\n') {
            start = leading;
        }
        self.edits.push((start..end, String::new()));
        Ok(())
    }

    fn node(
        &mut self,
        node: &'a Node,
        scopes: &mut Vec<Scope<'a>>,
        errors: &mut Vec<SyntaxError>,
    ) -> Result<(), SyntaxError> {
        if errors.len() >= crate::MAX_DIAGNOSTICS {
            return Ok(());
        }
        let attrs = match node {
            Node::Element { attrs, .. }
            | Node::WithStyle { attrs, .. }
            | Node::Section { attrs, .. } => attrs.as_slice(),
            Node::Use { .. } | Node::Slot { .. } | Node::Children { .. }
                if errors.is_empty() && !scopes.is_empty() =>
            {
                return Err(manual(
                    node.span(),
                    "pass the inherited value to this component or slot explicitly",
                ))
            }
            _ => &[],
        };
        for a in attrs {
            if !a.name.starts_with("--") && property_name(&a.name).starts_with("--") {
                return Err(manual(
                    a.span,
                    "make the state-dependent declaration explicit in each affected style",
                ));
            }
        }
        let declarations: Vec<_> = attrs.iter().filter(|a| a.name.starts_with("--")).collect();
        let local = !declarations.is_empty();
        if local {
            if !matches!(node, Node::Element { .. }) {
                return Err(manual(
                    declarations[0].span,
                    "declare the property on its owning element",
                ));
            }
            scopes.push(Scope::new());
            define(&declarations, scopes, &mut self.remaining, errors)?;
            if errors.is_empty() {
                for declaration in declarations {
                    self.remove(declaration)?;
                }
            }
        }
        if errors.is_empty() && !scopes.is_empty() {
            if matches!(node, Node::Element { tag, .. } if tag == "outlet") {
                return Err(manual(
                    node.span(),
                    "pass the inherited value into the routed component at this outlet",
                ));
            }
            for attr in attrs {
                if matches!(
                    attr.name.as_str(),
                    "class" | "style" | contract_syntax::ast::STYLE_LIST_ATTR
                ) {
                    return Err(manual(attr.span, "make the referenced style's inherited values explicit before migrating this element"));
                }
                // A retired press row is refused under its authored name, before it moves.
                let row = property_name(&attr.name);
                let row = press_property(row).unwrap_or(row);
                if contract_lower::tags::style(row) {
                    self.expression(&attr.value, scopes)?;
                }
            }
        }
        for child in node.children() {
            self.node(child, scopes, errors)?;
        }
        if local {
            scopes.pop();
        }
        Ok(())
    }

    fn expression(&mut self, e: &Expr, scopes: &[Scope<'_>]) -> Result<(), SyntaxError> {
        if let Some(text) = literal(e) {
            let span = e.span();
            let value = css::resolve(text, scopes, false, &mut self.remaining)
                .map_err(|why| manual(span, why))?;
            if value.changed {
                self.edits
                    .push((self.range(span), crate::gallery::literal(&value.text)));
            }
            return Ok(());
        }
        match e {
            Expr::Ternary(_, yes, no, _) | Expr::Match { some: yes, none: no, .. } => {
                self.expression(yes, scopes)?;
                self.expression(no, scopes)?;
            }
            Expr::EnumMatch { arms, .. } => {
                for arm in arms { self.expression(&arm.body, scopes)?; }
            }
            Expr::Number(..) | Expr::Bool(..) | Expr::None(_) => {}
            _ => return Err(manual(self.extent(e), "make the computed style's possible CSS values explicit before replacing inherited properties")),
        }
        Ok(())
    }
}

fn define<'a>(
    attrs: &[&'a Attr],
    scopes: &mut [Scope<'a>],
    remaining: &mut usize,
    errors: &mut Vec<SyntaxError>,
) -> Result<(), SyntaxError> {
    let mut pending = BTreeMap::new();
    for a in attrs {
        let text = match (literal(&a.value), &a.value) {
            (Some(text), _) => text.to_owned(),
            (_, Expr::Number(value, _)) => value.to_string(),
            _ => {
                return Err(manual(
                    a.span,
                    format!("pass the computed value of {} explicitly", a.name),
                ))
            }
        };
        let value =
            css::resolve(&text, &[], false, remaining).map_err(|why| manual(a.span, why))?;
        pending.insert(a.name.as_str(), (a.span, text, value.reads));
    }
    // A declaration inherits its parent's computed value. A declaration on
    // this element shadows it even when the new declaration is later in source.
    let mut dependents = BTreeMap::<String, Vec<&str>>::new();
    let names: BTreeSet<_> = pending.keys().copied().collect();
    let mut ready = Vec::new();
    for (&name, (_, _, reads)) in &mut pending {
        reads.retain(|read| names.contains(read.as_str()));
        for read in &*reads {
            dependents.entry(read.clone()).or_default().push(name);
        }
        if reads.is_empty() {
            ready.push(name);
        }
    }
    while let Some(name) = ready.pop() {
        let (span, text, _) = pending.remove(name).unwrap();
        let value = match css::resolve(&text, scopes, true, remaining) {
            Ok(value) => value,
            Err(why) => {
                // Keep this name shadowed while checking independent declarations.
                // No edits are applied when any declaration needs a decision.
                errors.push(manual(span, format!("`{name}` — {why}")));
                if errors.len() >= crate::MAX_DIAGNOSTICS {
                    return Ok(());
                }
                css::Value::default()
            }
        };
        scopes.last_mut().unwrap().insert(name, value);
        for user in dependents.remove(name).unwrap_or_default() {
            let (_, _, reads) = pending.get_mut(user).unwrap();
            reads.remove(name);
            if reads.is_empty() {
                ready.push(user);
            }
        }
    }
    if let Some((name, (span, _, _))) = pending.first_key_value() {
        return Err(manual(
            *span,
            format!("{name} depends on a property cycle; resolve its value before migration"),
        ));
    }
    Ok(())
}
