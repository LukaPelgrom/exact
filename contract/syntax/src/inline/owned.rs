//! Component-owned requests (LLP 1172.013 E9, LLP 1191 S4b).
//!
//! A child's data `resource`s, `mutation`s and `task`s are lifted into the root, a
//! row of each for each use, renamed apart as its states are (`feed#3`), so
//! two uses of one component never share a request, an answer or a pending
//! send. A resource whose use sits under `if` arms or view `match` arms is
//! gated on what shows them: hiding an arm unmounts the instance and lets
//! its request go, and a reply to a request let go lands nowhere; showing
//! the arm again asks afresh. Mutations use root rows only where the
//! instance lives for the whole session. A task under `if` and view
//! `match` arms is gated on what shows them, as a resource is. Its timer
//! fires outside every arm's frame, so the use's state lives in root slots
//! the timer can write, and keeps its value while the arm is hidden.
//!
//! Boot settlement asks a resource before the states of instances outside
//! every region start (they may read what it settles): the states a
//! component-owned resource reads start with the root's instead
//! ([`early_states`]).

use super::*;
use crate::ast::BinOp;

/// The root's name for each of `c`'s owned requests at use `n`: its data
/// resources and its mutations.
pub(super) fn names(c: &Component, n: u32) -> BTreeMap<String, String> {
    c.resources
        .iter()
        .filter(|r| !reads_device(r))
        .map(|r| &r.name)
        .chain(c.mutations.iter().map(|m| &m.name))
        .map(|name| (name.clone(), lifted(name, n)))
        .collect()
}

/// What shows the current site, read in the root's scope: `Some(None)`
/// outside every region arm, `Some(Some(gate))` under `if` and view `match`
/// arms only, and `None` under a row, an optional `match` arm or a tab
/// panel.
fn placement(ctx: &Ctx<'_>, span: crate::Span) -> Option<Option<Expr>> {
    ctx.gates
        .iter()
        .try_fold(None, |shown: Option<Expr>, gate| {
            let gate = gate.clone()?;
            Some(Some(match shown {
                None => gate,
                Some(outer) => Expr::Binary(BinOp::And, Box::new(outer), Box::new(gate), span),
            }))
        })
}

fn gated(shown: &Option<Expr>, own: Option<Expr>, span: crate::Span) -> Option<Expr> {
    match (shown.clone(), own) {
        (Some(s), Some(g)) => Some(Expr::Binary(BinOp::And, Box::new(s), Box::new(g), span)),
        (s, g) => s.or(g),
    }
}

/// Lift `c`'s owned requests for use `n`. Return `None` when placement
/// rules refuse the use, so its body cannot read an unbound request.
/// `subst` maps the child's names to expressions at this use. `owned`
/// comes from [`names`]. A `routed` use mounts once per route visit.
#[allow(clippy::too_many_arguments)]
pub(super) fn lift(
    c: &Component,
    n: u32,
    owned: &BTreeMap<String, String>,
    subst: &BTreeMap<String, Expr>,
    value_names: &BTreeSet<String>,
    span: crate::Span,
    routed: bool,
    state_owner: Owner,
    ctx: &mut Ctx<'_>,
) -> Option<Vec<Action>> {
    let name = &c.name;
    if let (Some(m), true) = (c.mutations.first(), routed) {
        ctx.refuse(
            "syntax-child-request-place",
            format!(
                "`{name}` is mounted per route visit and owns mutation `{}`; a screen is unmounted when its route leaves the stack, while a send may be out: declare the mutation in the root and pass `{name}` the action that sends it",
                m.name
            ),
            span,
        );
        return None;
    }
    let Some(shown) = placement(ctx, span) else {
        ctx.refuse(
            "syntax-child-request-place",
            format!(
                "`{name}` owns a request (a `resource` or `mutation`), and this use sits in a `for` row, an optional `match` arm or a tab panel, whose instances no root row can own yet: use `{name}` outside them or under an `if` or a view `match` arm, or declare the request in the root and pass its value and the actions that send it as props"
            ),
            span,
        );
        return None;
    };
    if let (Some(m), Some(_)) = (c.mutations.first(), &shown) {
        ctx.refuse(
            "syntax-child-request-place",
            format!(
                "`{name}` owns mutation `{}`, and this use sits under an `if` or a `match` arm, which unmounts it while a send may be out: use `{name}` outside every `if`, `for` and `match`, or declare the mutation in the root and pass `{name}` the action that sends it",
                m.name
            ),
            span,
        );
        return None;
    }
    // Check every list before lifting any request. An earlier request
    // can read state that a refused use will never lift.
    let mut has_list = false;
    for r in c.resources.iter().filter(|r| r.each.is_some()) {
        has_list = true;
        ctx.refuse(
            "syntax-child-request-place",
            format!(
                "Declare the list resource `{}` and its input list in the root component `{}`. Pass the results to `{}` as a prop.",
                r.name,
                ctx.file.components[0].declared_name(),
                c.declared_name()
            ),
            r.span,
        );
    }
    if has_list {
        return None;
    }
    // A state an arm instance owns, and a name a `match` arm binds, has no
    // value at the root, where a resource's arguments and gate are read.
    let mut framed: BTreeSet<String> = ctx
        .extra_states
        .iter()
        .filter(|(_, owner, _)| matches!(owner, Owner::Arm { .. }))
        .map(|(b, _, _)| b.name.clone())
        .chain(ctx.binders.iter().cloned())
        .collect();
    if matches!(state_owner, Owner::Arm { .. }) {
        framed.extend(c.states.iter().map(|s| lifted(&s.name, n)));
    }
    let mut renamed = Subst::new(subst, ctx.records).with_value_only(value_names);
    for r in c.resources.iter().filter(|r| owned.contains_key(&r.name)) {
        let (args, pages) = super::subst::subst_request(r, &mut renamed);
        let own = r.gate.as_ref().map(|g| subst_expr(g, &mut renamed));
        let gate = gated(&shown, own, span);
        let lifted = ResourceDecl {
            name: owned[&r.name].clone(),
            args,
            pages,
            gate,
            ..r.clone()
        };
        let read = lifted
            .request_reads()
            .into_iter()
            .find(|id| framed.contains(id));
        if let Some(state) = read {
            let state = state.split('#').next().unwrap_or(&state).to_string();
            ctx.refuse(
                "syntax-child-request-state",
                format!(
                    "`{name}`'s resource `{}` reads `{state}`, which this use's arm owns or binds and the root cannot read: pass the value as a prop from a component outside the arm, or use `{name}` outside every region",
                    r.name
                ),
                r.span,
            );
            continue;
        }
        ctx.owned.push(OwnedRow {
            name: owned[&r.name].clone(),
            component: name.clone(),
            span,
            shown: shown.clone(),
        });
        ctx.extra_resources.push(lifted);
    }
    let mut wrappers = Vec::new();
    for m in &c.mutations {
        let refreshes = (m.refreshes.iter())
            .map(|(r, at)| {
                let device = || hoisted(name, r);
                let root = owned.get(r).cloned().unwrap_or_else(device);
                (root, *at)
            })
            .collect();
        let mut continuation = |(a, at): &(String, crate::Span), failed: bool| {
            let kind = if failed { "failedWrapper" } else { "then" };
            let wrapper = || lifted(&format!("@{kind}:{}", m.name), n);
            (callback(a, *at, subst, wrapper, failed, &mut wrappers), *at)
        };
        ctx.extra_mutations.push(MutationDecl {
            name: owned[&m.name].clone(),
            refreshes,
            then: m.then.as_ref().map(|a| continuation(a, false)),
            failed: m.failed.as_ref().map(|a| continuation(a, true)),
            ..m.clone()
        });
    }
    Some(wrappers)
}

/// A lifted action takes its captured props before any argument from the
/// scheduler. Only actions with captures need a wrapper to supply them.
fn callback(
    action: &str,
    at: crate::Span,
    subst: &BTreeMap<String, Expr>,
    wrapper: impl FnOnce() -> String,
    failed: bool,
    wrappers: &mut Vec<Action>,
) -> String {
    let Some(Expr::Call(f, held, _)) = subst.get(action) else {
        return action.to_owned();
    };
    if held.is_empty() {
        return f.clone();
    }
    let name = wrapper();
    let mut args = held.clone();
    let mut params = Vec::new();
    if failed {
        params.push(Param {
            name: "@error".into(),
            ty: Some(crate::TypeExpr::Named("Failure".into(), at)),
            span: at,
        });
        args.push(Expr::Ident("@error".into(), at));
    }
    wrappers.push(Action {
        name: name.clone(),
        params,
        requires: Vec::new(),
        body: vec![Stmt::Call {
            action: format!("{}{f}", calls::MARK),
            args,
            body: Vec::new(),
            authored: usize::from(failed),
            curried: 0,
            binding: None,
            span: at,
        }],
        span: at,
    });
    name
}

pub(super) fn lift_tasks(
    c: &Component,
    n: u32,
    child: &mut Subst<'_, Expr>,
    span: crate::Span,
    routed: bool,
    ctx: &mut Ctx<'_>,
) -> Option<Vec<Action>> {
    let shown = placement(ctx, span).filter(|_| !routed);
    let Some(shown) = shown else {
        let name = c.declared_name();
        let task = &c.tasks[0].name;
        ctx.refuse(
            "syntax-child-request-place",
            format!(
                "`{name}` owns task `{task}`. A root timer cannot reach state in a `for` row, an optional `match` arm, a tab panel or a route screen. Move `{name}` outside these regions or declare the task in the root and pass state as props."
            ),
            span,
        );
        return None;
    };
    let mut wrappers = Vec::new();
    for t in &c.tasks {
        let (delay, action, at) = &t.timer;
        let own = t.gate.as_ref().map(|g| subst_expr(g, child));
        let gate = gated(&shown, own, t.span);
        let key = t.key.as_ref().map(|k| subst_expr(k, child));
        let delay = subst_expr(delay, child);
        // The action's substitution is a call with its captured props.
        let exprs = gate
            .iter()
            .chain(&key)
            .chain([&delay])
            .chain(child.map().get(action));
        if let Some(read) = framed_read(ctx, exprs) {
            let name = c.declared_name();
            ctx.refuse(
                "syntax-child-request-state",
                format!(
                    "Task `{}` in `{name}` reads `{read}`, which belongs to an enclosing arm. Pass a value from outside the arm so the root timer can read it.",
                    t.name
                ),
                t.span,
            );
            continue;
        }
        let wrapper = || lifted(&format!("@task:{}", t.name), n);
        let action = callback(action, *at, child.map(), wrapper, false, &mut wrappers);
        ctx.extra_tasks.push(crate::ast::Task {
            name: lifted(&t.name, n),
            kind: t.kind,
            gate,
            key,
            timer: (delay, action, *at),
            // Scheduling options are literals. A prop named `idle` cannot bind `wait=idle`.
            options: t.options.clone(),
            span: t.span,
        });
    }
    Some(wrappers)
}

/// The first name in `exprs` that an arm instance owns or a `match` arm
/// binds, which a root timer cannot read, as its author wrote it.
fn framed_read<'e>(ctx: &Ctx<'_>, exprs: impl IntoIterator<Item = &'e Expr>) -> Option<String> {
    if ctx.gates.is_empty() {
        return None;
    }
    let mut reads = BTreeSet::new();
    for e in exprs {
        super::routes::collect_expr_idents(e, &mut BTreeSet::new(), &mut reads);
    }
    let framed = |id: &&String| {
        ctx.binders.contains(*id)
            || (ctx.extra_states.iter())
                .any(|(b, owner, _)| matches!(owner, Owner::Arm { .. }) && &b.name == *id)
    };
    let id = reads.iter().find(framed)?;
    Some(id.split('#').next().unwrap_or(id).to_string())
}

/// Refuse a task-owning use's state that starts from what its arm owns or
/// binds: the state lives in a root slot, which the root initializes.
pub(super) fn refuse_framed_state(c: &Component, expr: &Expr, st: &Binding, ctx: &mut Ctx<'_>) {
    if let Some(read) = framed_read(ctx, [expr]) {
        let name = c.declared_name();
        ctx.refuse(
            "syntax-child-request-state",
            format!(
                "State `{}` in `{name}` starts from `{read}`, which belongs to an enclosing arm. A child with a task initializes its state at launch. Pass the initial value from outside the arm.",
                st.name
            ),
            st.span,
        );
    }
}

/// A callback passed as an action prop can reach its parent's state
/// without capturing a value. Its body is available only after call expansion.
pub(super) fn check_task_actions(
    root: &Component,
    owners: &[Owner],
    tasks: &[crate::ast::Task],
    errors: &mut Vec<SyntaxError>,
) {
    if tasks.is_empty() {
        return;
    }
    let framed: BTreeSet<_> = root
        .states
        .iter()
        .zip(owners)
        .filter(|(_, owner)| matches!(owner, Owner::Arm { .. }))
        .map(|(s, _)| s.name.as_str())
        .collect();
    if framed.is_empty() {
        return;
    }
    let actions: HashMap<_, _> = root.actions.iter().map(|a| (&a.name, a)).collect();
    for task in tasks {
        let Some(action) = actions.get(&task.timer.1) else {
            continue;
        };
        let mut names = BTreeSet::new();
        derives::stmt_reads(&action.body, &mut names);
        names.extend(action.effects().iter().map(|effect| effect.target));
        if let Some(state) = names.intersection(&framed).next() {
            let state = state.split('#').next().unwrap();
            let task_name = task.name.split('#').next().unwrap();
            errors.push(SyntaxError {
                id: "syntax-child-request-state",
                message: format!(
                    "The action for task `{task_name}` uses `{state}` from an enclosing arm. Move `{state}` and the action outside the arm so the timer can reach them."
                ),
                span: task.span,
            });
        }
    }
}

impl ResourceDecl {
    /// Free value names in the request, gate, list and continuation, excluding their local binders.
    pub fn request_reads(&self) -> BTreeSet<String> {
        use super::routes::collect_expr_idents;
        let mut free = BTreeSet::new();
        let mut bound = BTreeSet::new();
        if let Some(gate) = &self.gate {
            collect_expr_idents(gate, &mut bound, &mut free);
        }
        if let Some(each) = &self.each {
            collect_expr_idents(&each.list, &mut bound, &mut free);
            bound.insert(each.item.clone());
            if let Some(key) = &each.key {
                collect_expr_idents(key, &mut bound, &mut free);
            }
        } else if let Some(pages) = &self.pages {
            bound.insert(pages.page.clone());
            bound.extend(pages.prev.iter().cloned());
            collect_expr_idents(&pages.next, &mut bound, &mut free);
            bound.clear();
            bound.insert(pages.cursor.clone());
        }
        for arg in &self.args {
            collect_expr_idents(arg, &mut bound, &mut free);
        }
        free
    }
}

/// The states of instances outside every region that a component-owned
/// resource's arguments or gate read, and the states those start from:
/// they start with the root's own, before boot settlement asks the
/// resource. One that starts from what only settlement gives (a resource,
/// a derive, a mutation's answer) is refused: the resource would be asked
/// before it has a value.
pub(super) fn early_states(
    root: &Component,
    owners: &[Owner],
    owned: &[OwnedRow],
    errors: &mut Vec<SyntaxError>,
) -> BTreeSet<usize> {
    let mut early = BTreeSet::new();
    if owned.is_empty() {
        return early;
    }
    let index: BTreeMap<&str, usize> = (root.states.iter().enumerate())
        .map(|(i, s)| (s.name.as_str(), i))
        .collect();
    let settled: BTreeSet<&str> = (root.resources.iter().map(|r| r.name.as_str()))
        .chain(root.derives.iter().map(|d| d.name.as_str()))
        .chain(root.mutations.iter().map(|m| m.name.as_str()))
        .collect();
    // The names an expression reads free: a callback's parameter, a `let`
    // or a `match` binding that shadows a root name reads its own value.
    let reads = |e: &Expr| -> Vec<String> {
        let mut free = BTreeSet::new();
        super::routes::collect_expr_idents(e, &mut BTreeSet::new(), &mut free);
        free.into_iter().collect()
    };
    let mut work: Vec<(usize, &str)> = Vec::new();
    for row in owned {
        let Some(r) = root.resources.iter().find(|r| r.name == row.name) else {
            continue;
        };
        for id in r.request_reads() {
            if let Some(&i) = index.get(id.as_str()) {
                work.push((i, &row.name));
            }
        }
    }
    let shown = |n: &str| n.split('#').next().unwrap_or(n).to_string();
    while let Some((i, resource)) = work.pop() {
        if owners.get(i) != Some(&Owner::Instance) || !early.insert(i) {
            continue;
        }
        let state = &root.states[i];
        for id in reads(&state.expr) {
            if settled.contains(id.as_str()) {
                let (resource, st, read) = (shown(resource), shown(&state.name), shown(&id));
                if !errors.iter().any(|e| e.span == state.span) {
                    errors.push(SyntaxError {
                        id: "syntax-child-request-state",
                        message: format!(
                            "resource `{resource}` reads state `{st}` when its component mounts, before anything settles, and `{st}` starts from `{read}`, which has no value until then: start `{st}` from a prop or a value that reads no resource, derive or mutation, or pass `{resource}`'s argument as a prop"
                        ),
                        span: state.span,
                    });
                }
            } else if let Some(&j) = index.get(id.as_str()) {
                work.push((j, resource));
            }
        }
    }
    early
}
