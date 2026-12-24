//! Identity ranges have one frame per number and no duplicate keys.
//! A fixed text range shares its cache entry. When each read of a selector
//! compares it with the item, only the old and new keys can change.
use super::{slots, Census, Checked, Plan, Scope};
use crate::control_emission::pick;
use crate::events::Template;
use exact_kernel_style::{NodeType, StyleId};
use exact_plan::bytecode::{instructions, Instruction};
use exact_plan::{
    ArmsId, BindingKind, BindingsId, Code, EventKind, NodesId, Opcode, RegionKind, Stdlib,
};

fn single_read(plan: &Plan) -> bool {
    // A single always-enabled read can start only on first use or refresh.
    // One newest-write row has at most one active entry, already in send order.
    !plan.facts.development
        && plan.router.is_none()
        && plan.timers.is_empty()
        && !super::sources::platforms(plan)
        && !crate::commands::enabled(plan)
        && plan
            .mutations
            .iter()
            .all(|m| m.mode == exact_plan::MutationMode::Newest && m.then.is_none())
        && plan.mutation_failures.is_empty()
        && plan.mutations.len() == 1
        && plan.resources.len() == 1
        && plan.resources[0].gate.is_empty()
        && !super::sources::keyed(plan)
}

pub(crate) fn each_runtime(plan: &Plan, source: &str, flat: bool) -> Checked<String> {
    let mut each = source.to_owned();
    let mut emit = "return emit(v,id+':'+ordinal);";
    if flat {
        each.patch("rows,key,emit)", "rows,key,emit,site)")?;
        each.patch("key(v)", "key(v,site)")?;
        let named = "return emit(v,id+':'+ordinal,site);";
        each.patch(emit, named)?;
        emit = named;
    } else if plan.facts.each_prefix.get() {
        each.patch("function each(rows", "function each(p,rows")?;
        let prefixed = "return emit(v,p+id+':'+ordinal);";
        each.patch(emit, prefixed)?;
        emit = prefixed;
    }
    if crate::projection::nodes::scoped_ids(plan) {
        each.before("function each(", "const $ids=[];")?;
        each.patch(
            emit,
            &format!("$ids.push(id+':'+ordinal);try{{{emit}}}finally{{$ids.pop();}}"),
        )?;
    }
    if plan.facts.development && super::sources::platforms(plan) {
        each = crate::turn_work::rows(&each)?;
    }
    Ok(each)
}

fn ops(plan: &Plan, code: Code) -> Option<Vec<Instruction>> {
    crate::plan::decode(plan, code).ok()
}

fn item_value(op: &Instruction) -> bool {
    use Opcode::*;
    match op.op {
        LoadItem => op.args[0] == 0,
        Call => op.args[0] == Stdlib::ToString as u64,
        Str | Number | Bool | Concat | Return => true,
        _ => false,
    }
}

fn dependencies(plan: &Plan, code: Code, selected: &mut Option<u32>) -> Option<()> {
    use Opcode::{Eq, Ge, Gt, Jump, JumpIfFalse, Le, LoadItem, LoadSlot, Lt, Ne};
    let ops = ops(plan, code)?;
    let mut rest = ops.as_slice();
    if let [a, b, eq, tail @ ..] = rest {
        if matches!(eq.op, Eq | Ne)
            && matches!((a.op, b.op), (LoadSlot, LoadItem) | (LoadItem, LoadSlot))
        {
            let (slot, item) = if a.op == LoadSlot { (a, b) } else { (b, a) };
            let id = slot.args[0] as u32;
            (item.args[0] == 0 && selected.is_none_or(|old| old == id)).then_some(())?;
            *selected = Some(id);
            rest = tail;
        }
    }
    rest.iter()
        .all(|i| item_value(i) || matches!(i.op, JumpIfFalse | Jump | Lt | Le | Gt | Ge))
        .then_some(())
}

fn selector(plan: &Plan, slot: u32) -> Option<usize> {
    let source = &plan.slots[slot as usize];
    (source.owner.is_none() && plan.type_(source.ty).kind == exact_plan::TypeKind::Number)
        .then_some(())?;
    slots(plan).binary_search(&slot).ok()
}

enum Rows {
    Selection(usize),
    Text(Vec<Code>),
    Buttons(bool),
    Filtered,
    Compared(Vec<usize>),
    Display,
}

// A filter over a short literal list bounds the work of regenerating the group.
// Keep the general key encoder and duplicate ordinals for string keys.
fn filtered_strings(plan: &Plan, subject: &[Instruction]) -> Option<()> {
    let [load, end] = subject.as_array()?;
    (load.op == Opcode::LoadDerive && end.op == Opcode::Return).then_some(())?;
    let derive = &plan.derives[load.args[0] as usize];
    let body = ops(plan, derive.body)?;
    let n = body.iter().take_while(|i| i.op == Opcode::Str).count();
    let [list, filter, .., done] = &body[n..] else {
        return None;
    };
    (derive.owner.is_none()
        && (1..=64).contains(&n)
        && list.op == Opcode::List
        && list.args[0] == n as u64
        && filter.op == Opcode::Filter
        && filter.args[0] == done.pc as u64
        && done.op == Opcode::Return)
        .then_some(())
}

// A root choice between an array and a filter on it can name the
// original array without pulling a derive from an untaken branch.
pub(crate) fn filter_source(plan: &Plan, id: usize) -> Option<u32> {
    use Opcode::{Filter, Jump, JumpIfFalse, LoadDerive, Return};
    let read = crate::plan::direct(plan, plan.regions[id].subject)?;
    (read.op == LoadDerive).then_some(())?;
    let list = &plan.derives[read.args[0] as usize];
    let body = ops(plan, list.body)?;
    let (last, body) = body.split_last()?;
    (list.owner.is_none() && last.op == Return).then_some(())?;
    let split = body
        .iter()
        .rposition(|op| op.op == Jump && op.args[0] == last.pc as u64)?;
    let right = &body[split + 1..];
    let target = right.first()?.pc as u64;
    let branch = body[..split]
        .iter()
        .rposition(|op| op.op == JumpIfFalse && op.args[0] == target)?;
    let left = &body[branch + 1..split];
    let (a, b, filter, done) = match (left, right) {
        ([a], [b, f, ..]) => (a, b, f, last.pc),
        ([b, f, ..], [a]) => (a, b, f, body[split].pc),
        _ => return None,
    };
    let source = a.args[0] as u32;
    (a.op == LoadDerive
        && b.op == LoadDerive
        && a.args[0] == b.args[0]
        && filter.op == Filter
        && filter.args[0] == done as u64
        && plan.derives[source as usize].owner.is_none())
    .then_some(source)
}

// The parent can retain the array itself only when no other row shares it.
pub(crate) fn viewport_text(plan: &Plan, id: usize) -> bool {
    let r = &plan.regions[id];
    super::sources::subscription_only(plan)
        && plan.regions.len() == 1
        && plan.facts.flat_view.get()
        && !crate::expr::indexed(plan)
        && plan.children(r.parent, None) == (&[][..], &[id][..])
        && matches!(eligible(plan, id), Some((_, Rows::Text(_))))
}

fn simple_inputs(plan: &Plan, arm: ArmsId) -> Option<Vec<Code>> {
    for (_, node) in plan.view_nodes().filter(|(_, n)| n.arm == Some(arm)) {
        let simple = match NodeType::from_wire(node.node_type)? {
            NodeType::View | NodeType::Text | NodeType::Pressable => true,
            NodeType::Control => {
                crate::projection::nodes::plan_element(plan, &node).ok()?.0 == "button"
            }
            _ => false,
        };
        (simple
            && node.handlers.len <= 1
            && plan.events(&node).all(|event| event == EventKind::Press)
            && !crate::plan::bindings(plan, &node).any(|b| crate::mode::pin(&b)))
        .then_some(())?;
    }
    let (inputs, nav) = crate::bindings::codes(plan, None, Some(arm));
    (!nav).then_some(inputs)
}

// Each binding may compare a different selector with its item. The row
// depends on those comparisons only if no binding also reads a raw slot.
fn compared(plan: &Plan, arm: ArmsId) -> Option<Rows> {
    let mut selectors = std::collections::BTreeSet::new();
    for code in simple_inputs(plan, arm)? {
        let mut selected = None;
        dependencies(plan, code, &mut selected)?;
        if let Some(slot) = selected {
            selectors.insert(selector(plan, slot)?);
        }
    }
    (!selectors.is_empty()).then(|| Rows::Compared(selectors.into_iter().collect()))
}

#[derive(Clone, Copy)]
pub(crate) struct ButtonLabel {
    pub(crate) text: BindingsId,
    pub(crate) native_display: bool,
    pub(crate) fixed: bool,
}

impl ButtonLabel {
    pub(super) fn omits(self, binding: &exact_plan::BindingsRow) -> bool {
        self.native_display
            && binding.kind == BindingKind::Style
            && binding.id == StyleId::Display as u16
    }
}

// The row makes this a flex item. Its single text run needs no flex container.
fn native_display(plan: &Plan, button: &exact_plan::NodesRow) -> bool {
    if button.node_type != NodeType::Control as u8
        || crate::plan::bindings(plan, button).any(|b| b.kind == BindingKind::Style && b.written)
    {
        return false;
    }
    let Some(parent) = button.parent else {
        return false;
    };
    let row = plan.node(parent);
    let is = |node, id, expected| {
        crate::mode::style(plan, node, id)
            .and_then(|b| crate::mode::literal(plan, b.expr))
            .as_deref()
            == Some(expected)
    };
    is(button, StyleId::Display, "flex")
        && is(&row, StyleId::Display, "flex")
        && is(&row, StyleId::FlexDirection, "row")
        && is(&row, StyleId::AlignItems, "center")
}

// The fixed height preserves the button's flex box. Only flatten text
// with a visible item and no change to bidirectional isolation.
fn fixed_label(plan: &Plan, node: &exact_plan::NodesRow, text: BindingsId) -> Option<()> {
    let height = crate::mode::style_binding(plan, node, StyleId::Height)?;
    let expr = crate::plan::direct(plan, plan.binding(height).expr)?;
    (node.node_type == NodeType::Control as u8 && expr.op == Opcode::Number && expr.number > 0.0)
        .then_some(())?;
    for id in node.bindings.iter().filter(|id| *id != height) {
        let b = plan.binding(id);
        (b.kind != BindingKind::Style || !b.written || b.id == StyleId::FlexShrink as u16)
            .then_some(())?;
    }
    let body = ops(plan, plan.binding(text).expr)?;
    let printable = |s: &str| s.bytes().all(|b| (b' '..=b'~').contains(&b));
    (body.iter().any(|i| i.op == Opcode::LoadItem)
        && body.iter().all(|i| match i.op {
            Opcode::Number | Opcode::Bool => false,
            Opcode::Str => printable(plan.str(exact_plan::StrId(i.args[0] as u32))),
            _ => item_value(i),
        }))
    .then_some(())
}

// The first document and the live view must agree before the first patch.
// A viewport supplies a binding graph, even before script emission sets its flag.
pub(crate) fn plain_label(plan: &Plan, site: NodesId, tag: &str) -> Option<ButtonLabel> {
    (tag == "button"
        && plan.node(site).arm.is_some()
        && (plan.router.is_some() || super::sources::platforms(plan))
        && !super::sources::subscription_only(plan))
    .then_some(())?;
    let labels = plan.facts.view.row_labels.get_or_init(|| {
        #[cfg(test)]
        plan.facts
            .publication_work
            .row_label_scans
            .update(|n| n + 1);
        let routed = plan.router.is_some() && !crate::web_persist::has_persisted_slots(plan);
        let mut labels = std::collections::BTreeMap::new();
        for id in 0..plan.regions.len() {
            let (arm, fixed) = match classify(plan, id) {
                Some((arm, Rows::Compared(_))) => (arm, false),
                Some((arm, Rows::Buttons(false))) if routed => (arm, true),
                _ => continue,
            };
            for (index, node) in plan.view_nodes().filter(|(_, n)| n.arm == Some(arm)) {
                let button = NodesId(index as u32);
                if let Some(text) = sole_text(plan, button, &node) {
                    if fixed && fixed_label(plan, &node, text).is_none() {
                        continue;
                    }
                    labels.insert(
                        button,
                        ButtonLabel {
                            text,
                            fixed,
                            native_display: native_display(plan, &node),
                        },
                    );
                }
            }
        }
        labels
    });
    labels.get(&site).copied()
}

fn sole_text(plan: &Plan, site: NodesId, node: &exact_plan::NodesRow) -> Option<BindingsId> {
    let text = |id| {
        let b = plan.binding(id);
        b.kind == BindingKind::Prop && b.id == exact_kernel_style::PropId::Text as u16
    };
    let kind = NodeType::from_wire(node.node_type)?;
    (matches!(kind, NodeType::Pressable | NodeType::Control) && !node.bindings.iter().any(text))
        .then_some(())?;
    let (children, regions) = plan.children(Some(site), node.arm);
    regions.is_empty().then_some(())?;
    let [child] = children.as_array()?;
    let child = NodesId(*child as u32);
    let label = plan.node(child);
    (label.node_type == NodeType::Text as u8
        && label.handlers.len == 0
        && label.bindings.len == 1
        && matches!(plan.children(Some(child), node.arm), ([], [])))
    .then_some(())?;
    label.bindings.iter().find(|&id| text(id))
}

// A fixed range under conditions has no enclosing item. The viewport
// group can own the inputs and lifetime of all of its passive children.
fn display(plan: &Plan, arm: ArmsId) -> Option<Rows> {
    use exact_kernel_style::PropId;
    for (_, node) in plan.view_nodes().filter(|(_, n)| n.arm == Some(arm)) {
        let kind = NodeType::from_wire(node.node_type)?;
        (matches!(kind, NodeType::View | NodeType::Text | NodeType::Image)
            && node.handlers.len == 0
            && !plan.facts.drawings.admits(plan, &node))
        .then_some(())?;
        for b in crate::plan::bindings(plan, &node) {
            (!crate::mode::pin(&b)).then_some(())?;
            let body = ops(plan, b.expr)?;
            if b.kind == BindingKind::Prop {
                match PropId::from_wire(b.id)? {
                    PropId::TestId | PropId::Text | PropId::AccessibilityLabel => {}
                    // Cloning must never start a different image request.
                    // Keep the default lazy loading and a literal HTML source.
                    PropId::ImageSource
                        if kind == NodeType::Image
                            && matches!(body.as_slice(), [a, b] if a.op == Opcode::Str && b.op == Opcode::Return)
                            && crate::projection::nodes::plan_element(plan, &node).ok()?.0
                                == "img" => {}
                    _ => return None,
                }
            }
            body.iter()
                .all(|op| op.op == Opcode::LoadSlot || item_value(op))
                .then_some(())?;
        }
    }
    Some(Rows::Display)
}

// A direct text mapper binds its own item. The surrounding view has
// no other loop, branch or index to capture.
pub(super) fn root_text(plan: &Plan) -> bool {
    plan.regions.len() == 1
        && plan.regions[0].arm.is_none()
        && crate::routes::joined(plan)
        && !crate::expr::indexed(plan)
        && crate::routes::standalone(plan)
        && matches!(eligible(plan, 0), Some((_, Rows::Text(_))))
}

/// Whether this page can print a range that has its own patch. Such a patch reads every row in
/// full. `view_arms` prints these ranges when each row names its route.
pub(crate) fn own_patch(plan: &Plan) -> bool {
    crate::routes::joined(plan)
        && plan.regions.iter().enumerate().any(|(id, region)| {
            crate::regions::included(plan, region.parent, region.arm)
                && matches!(
                    eligible(plan, id),
                    Some((_, Rows::Selection(_) | Rows::Text(_) | Rows::Filtered))
                )
        })
}

/// The opening document supplies the renderer and cache keys for every route.
/// A compiled component uses its own frames even when its caller uses route frames.
pub(crate) fn split_ranges_only(app: &Plan) -> bool {
    *app.facts.view.split_ranges_only.get_or_init(|| {
        if !crate::routes::joined(app) || crate::expr::indexed(app) {
            return false;
        }
        let dead = crate::bindings::dead_length_arms(app);
        let compiled = |(arm, _)| app.component_defs.iter().any(|def| def.arm == arm);
        app.regions
            .iter()
            .enumerate()
            .filter(|(_, r)| {
                r.kind == RegionKind::Each
                    && crate::regions::included(app, r.parent, r.arm)
                    && !app.arm_path(r.arm).any(|(arm, _)| dead.contains(&arm))
            })
            .all(|(id, r)| {
                classify(app, id).is_some()
                    && (app.component_defs.is_empty()
                        || !app.lexical_arms(r.arm).into_iter().any(compiled))
            })
    })
}

pub(crate) fn root_cache(plan: &Plan) -> bool {
    // Qualified DOM keys still name the rows. If every cache entry belongs
    // to the root, the turn has no per-instance state to snapshot or retire.
    !plan.facts.view_each.get() && root_data(plan)
}

fn root_data(plan: &Plan) -> bool {
    !plan.facts.covered_regions.get()
        && !crate::commands::enabled(plan)
        && plan
            .regions
            .iter()
            .all(|r| matches!(r.kind, RegionKind::Each | RegionKind::When))
        && plan.slots.iter().all(|s| s.owner.is_none())
        && plan.derives.iter().all(|d| d.owner.is_none())
}

fn eligible(plan: &Plan, id: usize) -> Option<(ArmsId, Rows)> {
    plan.facts.binding_graph.get().then_some(())?;
    classify(plan, id)
}

fn classify(plan: &Plan, id: usize) -> Option<(ArmsId, Rows)> {
    let r = &plan.regions[id];
    let parent = r.parent?;
    let (arm, index, node) = crate::list_window::single_row(plan, r)?;
    if r.kind != RegionKind::Each
        || plan.regions.iter().any(|r| r.arm == Some(arm))
        || plan.slots.iter().any(|s| s.owner == Some(arm))
        || plan.derives.iter().any(|d| d.owner == Some(arm))
        || crate::list_window::enabled(plan)
        || !crate::leaf_updates::slots(plan).is_empty()
        || crate::mode::retained(plan)
        || crate::projection::nodes::scoped_ids(plan)
        || plan.facts.development
    {
        return None;
    }
    let item = crate::plan::direct(plan, r.key)?;
    let subject = ops(plan, r.subject)?;
    if r.arm.is_some() {
        // A condition contributes neither a key segment nor an item. The
        // shared descriptor can therefore use only its own item and root data.
        if !matches!(subject.first(), Some(i) if i.op == Opcode::Number)
            || plan.slots.iter().any(|s| s.owner.is_some())
            || plan.derives.iter().any(|d| d.owner.is_some())
            || plan
                .arm_path(r.arm)
                .any(|(_, id)| plan.region(id).kind != RegionKind::When)
        {
            return None;
        }
    }
    (item.op == Opcode::LoadItem && item.args[0] == 0).then_some(())?;
    let platform = super::sources::platforms(plan) && !super::sources::subscription_only(plan);
    if platform {
        crate::routes::joined(plan).then_some(())?;
        if r.arm.is_none() {
            return Some((arm, compared(plan, arm)?));
        }
    }
    let text = node.node_type == NodeType::Text as u8 && node.handlers.len == 0;
    let [count, call, end] = subject.as_slice() else {
        (text && !platform).then_some(())?;
        filtered_strings(plan, &subject)?;
        for binding in crate::plan::bindings(plan, &node) {
            (!crate::mode::pin(&binding)).then_some(())?;
            let value = crate::plan::direct(plan, binding.expr)?;
            (matches!(value.op, Opcode::Str | Opcode::Number | Opcode::Bool)
                || value.op == Opcode::LoadItem && value.args[0] == 0)
                .then_some(())?;
        }
        return Some((arm, Rows::Filtered));
    };
    (call.op == Opcode::Call && call.args[0] == Stdlib::Range as u64 && end.op == Opcode::Return)
        .then_some(())?;
    if platform {
        // Nested platform rows already required a numeric first instruction.
        return Some((arm, display(plan, arm)?));
    }
    let inputs = simple_inputs(plan, arm)?;
    if count.op == Opcode::Number {
        if node.handlers.len == 1 && r.arm.is_none() {
            sole_text(plan, NodesId(index as u32), &node)?;
            let h = plan.handler(node.handlers.iter().next()?);
            return (crate::list_hint::literal_range_count(plan, r.subject) >= Some(48)
                && h.args.len == 0
                && plan.action(h.action).params.len == 0
                && plan.view_event_name(&h).is_none()
                && !plan.facts.modules.enabled()
                && root_data(plan)
                && plan.component_uses.is_empty()
                && plan.children(Some(parent), None) == (&[][..], &[id][..]))
                .then(|| {
                    let live = inputs
                        .iter()
                        .flat_map(|&c| instructions(plan.code(c)).flatten())
                        .any(|i| matches!(i.op, Opcode::LoadSlot | Opcode::LoadDerive));
                    (arm, Rows::Buttons(live))
                });
        }
        return text.then_some((arm, Rows::Text(inputs)));
    }
    (count.op == Opcode::LoadSlot
        && plan.node(parent).node_type == NodeType::View as u8
        && plan.children(Some(parent), None) == (&[][..], &[id][..])
        && !crate::projection::nodes::controlled(plan))
    .then_some(())?;
    let mut selected = None;
    for code in inputs {
        dependencies(plan, code, &mut selected)?;
    }
    Some((arm, Rows::Selection(selector(plan, selected?)?)))
}

// The previous descriptor belongs to this same fixed index. Its metadata
// can survive a new text value if only the item and literals determine it.
fn fixed_fields(plan: &Plan, arm: ArmsId) -> bool {
    use exact_kernel_style::PropId;
    let Some((site, node)) = plan.nodes_at(None, Some(arm)).next() else {
        return false;
    };
    if !plan
        .children(Some(NodesId(site as u32)), Some(arm))
        .0
        .is_empty()
    {
        return false;
    }
    node.bindings.iter().all(|id| {
        let binding = plan.binding(id);
        if binding.kind == BindingKind::Prop {
            match PropId::from_wire(binding.id) {
                Some(PropId::Text) => {
                    return instructions(plan.code(binding.expr)).all(|op| {
                        op.is_ok_and(|i| match i.op {
                            Opcode::LoadItem => i.args[0] == 0,
                            Opcode::LoadBound | Opcode::LoadIndex => false,
                            _ => true,
                        })
                    });
                }
                Some(PropId::TestId | PropId::AccessibilityLabel) => {}
                _ => return false,
            }
        } else if binding.kind != BindingKind::Style {
            return false;
        }
        ops(plan, binding.expr).is_some_and(|body| body.iter().all(item_value))
    })
}

pub(super) fn fields(
    census: &mut Census,
    scope: &Scope,
    id: usize,
    level: Option<usize>,
    attrs: &[String],
) -> String {
    let key = level.map_or_else(|| format!("'n{id}'+k"), |i| format!("'n'+s[{i}]+k"));
    let attrs = attrs.join(",");
    let mut fields = if scope.shared_press && attrs.is_empty() {
        let empty = census.view_functions.constant("Object.freeze({})", None);
        format!("key:{key},attrs:{empty}")
    } else if scope.fixed_fields {
        format!("path:k,key:$prior?.key??{key},attrs:$prior?.attrs??{{{attrs}}}")
    } else {
        format!("key:{key},attrs:{{{attrs}}}")
    };
    if let Some(exit) = census.motion.exits.get(&id) {
        fields.push_str(",exit:");
        fields.push_str(&crate::resource::quote(exit));
    }
    fields
}

pub(super) enum Output {
    Children(String),
    Entry(String),
}

pub(super) fn emit(
    plan: &Plan,
    census: &mut Census,
    scope: &Scope,
    id: usize,
    subject: &str,
) -> Checked<Option<Output>> {
    let Some((arm, range)) = eligible(plan, id) else {
        return Ok(None);
    };
    let mut inner = scope
        .with(Some(scope.next(true)), None, false)
        .in_region(id as u32);
    inner.direct_rows = true;
    // The numeric cases have a single frame and occurrence zero.
    let numeric = |census: &mut Census, inner: &Scope| -> Checked<String> {
        let body = super::nested(plan, None, Some(arm), census, inner, false)?;
        let path = format!(r#"'[[{id},"'+v+':0"]]'"#);
        let frame = if inner.fixed_fields {
            format!("const $prior=prior?.[v],k=$prior?.path??{path};")
        } else {
            format!("const k={path},items=[v];")
        };
        Ok(format!("{frame}return {body}[0]"))
    };
    let helpers = &plan.facts.expr_helpers;
    let count = subject
        .strip_prefix("$range(")
        .and_then(|s| s.strip_suffix(')'));
    let (key, inputs, body) = match range {
        Rows::Selection(_) | Rows::Buttons(_) => {
            let Some(count) = count else {
                return Ok(None);
            };
            inner.shared_press = matches!(range, Rows::Buttons(_));
            let body = numeric(census, &inner)?;
            let render = census.view_functions.declare("v", &body);
            let rows = if let Rows::Selection(selected) = range {
                plan.facts.range_selection.set(true);
                format!("pickRange({count},s{selected},{render})")
            } else {
                let fixed = &plan.facts.fixed_buttons;
                let live = matches!(range, Rows::Buttons(true));
                fixed.set(Some(live || fixed.get() == Some(true)));
                helpers.set(helpers.get().with_mapped_range());
                format!("$range({count},{render})")
            };
            return Ok(Some(Output::Children(rows)));
        }
        Rows::Display => {
            let body = numeric(census, &inner)?;
            let render = census.view_functions.declare("v", &body);
            plan.facts.display_rows.borrow_mut().insert(id);
            let rows = format!("...{subject}.map({render})");
            let entry = crate::viewport_list::region(plan, id, scope, rows, census)?;
            return Ok(Some(Output::Entry(entry)));
        }
        Rows::Text(codes) => {
            let Some(count) = count else {
                return Ok(None);
            };
            let inputs = crate::bindings::inputs(plan, codes, scope)?;
            inner.fixed_fields = !inputs.is_empty() && fixed_fields(plan, arm);
            let reads = crate::expr::RangeReads::default();
            inner.range_reads = Some(reads.clone());
            let body = numeric(census, &inner)?;
            plan.facts.fixed_text_range.set(true);
            helpers.set(helpers.get().with_mapped_range());
            let mut setup = String::new();
            // The first taken read fills its local for this mapping only.
            for read in reads.borrow().iter() {
                setup.push_str(&format!("let $d{read};"));
            }
            let mapped = if setup.is_empty() && !inner.fixed_fields {
                let render = census.view_functions.declare("v", &body);
                format!("$range({count},{render})")
            } else {
                let group = format!("{setup}return $range({count},v=>{{{body}}})");
                if inner.fixed_fields {
                    // No outer item. The cache already found the previous
                    // group while checking the changed inputs.
                    plan.facts.range_prior.set(true);
                    let map = census.view_functions.declare("_,k,env,prior", &group);
                    let deps = crate::shapes::inputs(plan, scope, inputs);
                    let rows = format!("kept('range:{id}',k,{deps},{map})");
                    return Ok(Some(output(plan, id, rows)));
                }
                let map = census.view_functions.declare("k", &group);
                format!("{map}(k)")
            };
            (format!("'range:{id}'"), inputs, mapped)
        }
        Rows::Filtered | Rows::Compared(_) => {
            let body = super::nested(plan, None, Some(arm), census, &inner, false)?;
            if let Rows::Compared(selectors) = &range {
                plan.facts
                    .compared_rows
                    .borrow_mut()
                    .insert(id, selectors.clone());
            }
            let region = &plan.regions[id];
            let rows = super::view_arms::emit(
                plan,
                census,
                scope,
                id,
                region.kind,
                subject,
                |inner| super::key_expr(plan, region.key, inner),
                &scope.next(true),
                None,
                &[(Some(body), inner)],
                None,
            )?;
            if matches!(range, Rows::Compared(_)) {
                let entry = crate::viewport_list::region(plan, id, scope, rows, census)?;
                return Ok(Some(Output::Entry(entry)));
            }
            plan.facts.filtered_text.set(true);
            let body = rows
                .strip_prefix("...")
                .ok_or("expected a spread for a keyed list")?;
            (
                format!("'filter:{id}'"),
                crate::bindings::inputs(plan, vec![region.subject], scope)?,
                body.to_owned(),
            )
        }
    };
    let rows = crate::bindings::keep(plan, scope, &key, inputs, &body, census);
    Ok(Some(output(plan, id, rows)))
}

fn output(plan: &Plan, id: usize, rows: String) -> Output {
    if viewport_text(plan, id) {
        Output::Children(rows)
    } else {
        Output::Entry(format!("...{rows}"))
    }
}

pub(crate) const OWN_ATTRIBUTES: &str =
    "for(const name in row.attrs){if(!Object.hasOwn(row.attrs,name))continue;const value=row.attrs[name];";

pub(crate) const ATTRIBUTE_KEYS: (&str, &str) = (
    "for(const [name,value]of Object.entries(row.attrs)){",
    "for(const name of Object.keys(row.attrs)){const value=row.attrs[name];",
);
pub(crate) const PRESS: &str =
    "node._door=e=>r.contains(node)&&node._press?node._press(e):'Dropped';";
pub(crate) const WRITE_KEY: (&str, &str) = (
    "node.dataset.k=row.key;",
    "node.setAttribute('data-k',row.key);",
);

// While the next node has the requested key, placement only advances the
// cursor. The first mismatch needs the original keyed lookup on the suffix.
// A single-row patch passes a stand-in parent. Stop before the real next
// sibling, even when the placement cursor already points at it.
pub(crate) fn ordered_dom(
    plan: &Plan,
    js: &mut String,
    mut source: String,
    plain: bool,
) -> Result<String, String> {
    let remaining = include_str!("remaining-rows.js");
    js.extend(remaining.lines().map(str::trim_start));
    if plain {
        // Fresh text has no listeners or attributes to reconcile. Later edits
        // still use the same descriptor and the normal lazy text-node writer.
        let anchor = "node.dataset.k=row.key;";
        source.patch(
            anchor,
            &format!("node.setAttribute('data-k',row.key);if(row.tag==='div'&&row.text!==undefined&&!row.press&&row.inert===undefined&&!Object.keys(row.attrs).length){{node.textContent=String(row.text);node._row=row;parent.insertBefore(node,cursor);continue;}}"),
        )?;
    }
    // A fixed text row has no handlers or children. Once its text node
    // exists, change it in place and let the normal cursor step run.
    let matched = pick(plan.facts.range_prior.get() && !crate::leaf_updates::text_preview(plan), "else if(node?._text&&node._row?.attrs===row.attrs&&Object.hasOwn(row,'path')){const value=String(row.text);if(node._text.data!==value)node._text.data=value;node._row=row;}");
    source.patch_all(&[
        (
            "const old=new Map();for(const n of parent.children)old.set(old.has(n.dataset.k)?Symbol():n.dataset.k,n);",
            "let old;",
        ),
        (
            "let node=old.get(row.key);const fresh=!node;old.delete(row.key);",
            &format!("let node=cursor;if(old||node&&node._row?.key!==row.key){{old??=remainingRows(parent,node);node=old.get(row.key);old.delete(row.key);}}{matched}const fresh=!node;"),
        ),
        (
            "for(const node of old.values())",
            "if(cursor)old??=remainingRows(parent,cursor,true);if(old)for(const node of old.values())",
        ),
        ATTRIBUTE_KEYS,
    ])?;
    if plan.facts.fixed_text_range.get() {
        let attrs = ATTRIBUTE_KEYS.1;
        source.patch(
            attrs,
            &format!("if(node._row?.attrs!==row.attrs){OWN_ATTRIBUTES}"),
        )?;
    }
    Ok(source)
}

// Without binding records, index the existing siblings directly. The last
// occurrence of a duplicate still wins, as in the general map constructor.
pub(crate) fn unbound_dom(plan: &Plan, mut source: String) -> Checked<String> {
    if !single_read(plan) || plan.facts.binding_graph.get() || crate::list_window::enabled(plan) {
        return Ok(source);
    }
    source.patch_all(&[
        ("const old=new Map(Array.from(parent.children,n=>[n.dataset.k,n]));",
         "const old=new Map();for(let n=parent.firstElementChild;n;n=n.nextElementSibling)old.set(n.getAttribute('data-k')??undefined,n);"),
        ATTRIBUTE_KEYS,
        WRITE_KEY,
    ])?;
    // Other door templates can install input or component listeners even
    // when the row has no press action.
    let door = format!("if(!node._door){{{PRESS}}}");
    if source.contains(&door) {
        let guarded = door.replacen("if(!node._door)", "if(row.press&&!node._door)", 1);
        source.patch(&door, &guarded)?;
    }
    Ok(source)
}

// Direct rows never recur by descriptor identity. Keep the normal attribute,
// event and placement writers, without pinning the prepared subtree on the DOM.
pub(crate) fn dom(mut source: String) -> Result<String, String> {
    source.patch_all(&[
        ("function patch(parent,rows){", "function patch(parent,rows,direct){"),
        ("parent._rows=rows;", "if(!direct)parent._rows=rows;"),
        ("node._row=row;node._press=row.press;", "if(!direct)node._row=row;node._press=row.press;"),
        ("if(!node._door){", "if(!node._door&&(!direct||row.press)){"),
        ("else patch(node,row.children);",
         "else if(row.children.pick)commitPick(node,row.children);else patch(node,row.children,direct);"),
    ])?;
    // Only the ordered template compares the cursor key. A direct node
    // keeps the key on the element and has no retained row description.
    let key = "(direct?node.getAttribute('data-k'):node._row?.key)";
    Ok(source
        .replace(WRITE_KEY.0, WRITE_KEY.1)
        .replace("node._row?.key", key))
}

#[cfg(test)]
mod tests {
    use super::*;
    const SOURCE: &str = include_str!("../tests/workloads/board.contract");

    #[test]
    fn only_undecorated_button_labels_in_compared_rows_share_the_button() {
        let source = include_str!("../tests/workloads/pressure.contract");
        let count = |source: &str, development| {
            let compiled = contract::compile(source).unwrap();
            let mut plan = Plan::new(&compiled);
            plan.facts.development = development;
            let labels = || {
                plan.view_nodes()
                    .filter_map(|(i, n)| {
                        let tag = crate::projection::nodes::plan_element(&plan, &n).ok()?.0;
                        plain_label(&plan, NodesId(i as u32), &tag)
                    })
                    .count()
            };
            let cold = labels();
            plan.facts.binding_graph.set(true);
            assert_eq!(cold, labels());
            cold
        };
        assert_eq!(count(source, false), 2);
        assert_eq!(count(source, true), 0);
        assert_eq!(count(&source.replace("key=i", "key=i + 1"), false), 0);
        let label = "text `Thread ${i}`";
        for suffix in [
            " testId=`label-${i}`",
            " font-weight=700",
            " aria-label=\"Message\"",
            "\n                text \"Second\"",
        ] {
            let changed = source.replace(label, &format!("{label}{suffix}"));
            assert_eq!(count(&changed, false), 1, "{suffix}");
        }
    }

    #[test]
    fn native_display_needs_a_plain_unsized_button_in_a_centered_row() {
        let source = include_str!("../tests/workloads/pressure.contract");
        let count = |text: &str| {
            let compiled = contract::compile(text).unwrap();
            let plan = Plan::new(&compiled);
            plan.view_nodes()
                .filter(|(i, _)| {
                    plain_label(&plan, NodesId(*i as u32), "button")
                        .is_some_and(|label| label.native_display)
                })
                .count()
        };
        assert_eq!(count(source), 1);
        for (from, to) in [
            ("button press=expand", "button width=74 press=expand"),
            (
                "button press=expand",
                "button display=\"flex\" press=expand",
            ),
            ("row height=(i", "column height=(i"),
            ("align-items=\"center\"", "align-items=\"stretch\""),
            ("row height=(i", "row display=\"block\" height=(i"),
        ] {
            assert_eq!(count(&source.replace(from, to)), 0, "{to}");
        }
    }

    #[test]
    fn only_a_filter_and_its_own_array_share_a_source() {
        let source = include_str!("../tests/workloads/pressure.contract");
        let filter = |arms: &str| {
            let text = source.replace(
                "rows : rows.filter(i => i.toString().includes(result))",
                arms,
            );
            let compiled = contract::compile(&text).unwrap();
            filter_source(&Plan::new(&compiled), 0)
        };
        assert!(filter("rows : rows.filter(i => i < 5)").is_some());
        assert!(filter("rows.filter(i => i < 5) : rows").is_some());
        assert_eq!(filter("range(10) : rows.filter(i => i < 5)"), None);
        assert_eq!(filter("rows : rows.map(i => i + 1)"), None);
        assert_eq!(
            filter("rows : rows.filter(i => i < 5).map(i => i + 1)"),
            None
        );
        assert_eq!(filter("rows : rows"), None);
    }

    #[test]
    fn viewport_row_reuse_requires_an_identity_key_and_only_item_comparisons() {
        let source = include_str!("../tests/workloads/pressure.contract");
        let projected = |text: &str| {
            let compiled = contract::compile(text).unwrap();
            let plan = Plan::new(&compiled);
            plan.facts.binding_graph.set(true);
            plan.facts.flat_view.set(true);
            matches!(eligible(&plan, 0), Some((_, Rows::Compared(ids))) if ids.len() == 2)
        };
        assert!(projected(source));
        assert!(projected(&source.replace("i == current", "current != i")));
        for (from, to) in [
            ("key=i", "key=i + 1"),
            ("i == current", "i < current"),
            ("i == expanded", "i == expanded + 1"),
            ("Thread ${i}", "Thread ${i} / ${current}"),
        ] {
            assert!(!projected(&source.replace(from, to)), "{to}");
        }
    }

    #[test]
    fn conditional_display_needs_fixed_keys_and_passive_content() {
        let source = include_str!("../tests/workloads/pressure.contract");
        let direct = |text: &str, development| {
            let compiled = contract::compile(text).unwrap();
            let mut plan = Plan::new(&compiled);
            plan.facts.binding_graph.set(true);
            plan.facts.flat_view.set(true);
            plan.facts.development = development;
            matches!(eligible(&plan, 2), Some((_, Rows::Display)))
        };
        assert!(direct(source, false));
        assert!(!direct(source, true));
        for (from, to) in [
            ("key=m", "key=m + 1"),
            ("range(80)", "range(current)"),
            (
                "text \"See",
                "button press=toggle\n                    text \"See",
            ),
            ("image \"/note?timeline\"", "image `/note?timeline-${m}`"),
            ("width=136", "loading=\"eager\" width=136"),
            ("thread ${current}", "thread ${unread}"),
        ] {
            assert!(!direct(&source.replace(from, to), false), "{to}");
        }
    }

    fn admitted(source: &str) -> bool {
        let compiled = contract::compile(source).unwrap();
        let plan = Plan::new(&compiled);
        plan.facts.binding_graph.set(true);
        matches!(eligible(&plan, 0), Some((_, Rows::Selection(_))))
    }

    #[test]
    fn seeded_other_row_dependencies_require_the_general_patcher() {
        assert!(admitted(SOURCE));
        assert!(admitted(
            &SOURCE.replace("selected == id", "id != selected")
        ));
        for (from, to) in [
            ("selected == id", "selected > id"),
            ("selected == id", "selected == id + 1"),
            ("key=id", "key=id + 1"),
            ("${id}`", "${selected}`"),
            ("text `${id}`", "text `${offset == id ? 1 : 0}`"),
            (
                "for id in range(objects)",
                "text \"Other\"\n          for id in range(objects)",
            ),
        ] {
            assert!(!admitted(&SOURCE.replace(from, to)), "{to}");
        }
    }

    #[test]
    fn seeded_filtered_text_keeps_keys_without_instance_snapshots() {
        let editor = include_str!("../tests/workloads/editor.contract");
        for count in [8, 64] {
            let words = vec!["\"東京\""; count].join(",");
            let source = editor.replace("\"東京\", \"京都\", \"大阪\"", &words);
            for (fixture, shared) in [
                (source.clone(), true),
                (source.replace("text word", "text (word + draft)"), false),
                (source.replace("key=word", "key=draft"), false),
                (
                    source.replace(&words, &vec!["\"東京\""; 65].join(",")),
                    false,
                ),
            ] {
                let page = crate::expr_tests::build(&fixture).unwrap();
                assert!(page.contains("function each("));
                assert!(!page.contains("structuredClone(routeLocals)"), "{fixture}");
                assert_eq!(!page.contains("function scopeRetire("), shared, "{fixture}");
            }
        }
    }

    #[test]
    fn seeded_conditional_range_needs_no_row_snapshots() {
        for size in [8, 64] {
            let source = include_str!("../tests/workloads/routes.contract")
                .replace("range(32)", &format!("range({size})"));
            for (fixture, direct) in [
                (source.clone(), true),
                (source.replace("key=i", "key=i + 1"), false),
                (source.replace("key=i", "key=i % 2"), false),
                (
                    source
                        .replace(
                            "if top(nav).name == \"item\"",
                            "for parent in range(2) key=parent",
                        )
                        .replace("row ${i}", "row ${parent} ${i}"),
                    false,
                ),
            ] {
                let page = crate::expr_tests::build(&fixture).unwrap();
                assert_eq!(page.contains("'range:1'"), direct, "{fixture}");
                assert_eq!(!page.contains("function each("), direct, "{fixture}");
                assert!(!page.contains("structuredClone(routeLocals)"), "{fixture}");
                assert_eq!(!page.contains("function scopeRetire("), direct, "{fixture}");
            }
        }
    }

    #[test]
    fn seeded_root_text_turns_keep_generic_rows_separate() {
        let source = include_str!("../tests/workloads/dashboard.contract");
        for (fixture, direct) in [
            (source.to_owned(), true),
            (source.replace("key=i", "key=i + 1"), false),
            (
                format!(
                    "{source}      for j in range(2) key=j + 1\n        text `${{tick + j}}`\n"
                ),
                false,
            ),
        ] {
            let page = crate::expr_tests::build(&fixture).unwrap();
            assert_eq!(
                page.contains("const identity=id,old=bindingCache.get(identity)"),
                direct
            );
            assert_eq!(page.contains("function write(i,v){edits[i]=v;}"), direct);
            assert_eq!(page.contains("function applyWrite("), !direct);
            if direct {
                assert!(!page.contains("bindingCache.get('range:"));
                assert!(page.contains("restore(edits);"));
            }
        }
    }

    #[test]
    fn seeded_root_text_skips_only_the_unused_region_and_frame() {
        let source = include_str!("../tests/workloads/dashboard.contract");
        let generic = source.replace("key=i", "key=i + 1");
        let nested = source
            .replace("      for i", "      if clicks > 0\n        for i")
            .replace("        text `${tick + i}", "          text `${tick + i}");
        for (fixture, direct) in [
            (source, true),
            (generic.as_str(), false),
            (nested.as_str(), false),
        ] {
            let page = crate::expr_tests::build(fixture).unwrap();
            assert!(!page.contains("function region("), "{fixture}");
            for marker in ["regionCache", "items=env.at("] {
                assert_eq!(page.contains(marker), !direct, "{marker} in {fixture}");
            }
            assert!(page.contains("bindingCache.clear()") || page.contains("cacheUndo"));
        }
    }

    #[test]
    fn direct_board_writes_survive_the_next_view() {
        let source = include_str!("../tests/workloads/board.contract");
        let page = crate::expr_tests::build(source).unwrap();
        assert!(page.contains("function pickRange("));
        assert!(!page.contains("restore(edits);"));
    }

    #[test]
    fn seeded_range_validation_keeps_the_written_slot_indices() {
        let source = include_str!("../tests/workloads/dashboard.contract");
        let standalone = source
            .split_once("component App")
            .unwrap()
            .1
            .replace(" testId=`quote-${i}`", "");
        let app = format!("component App{standalone}").replace(
            "  state clicks",
            "  derive limit = range(samples).length\n  state clicks",
        );
        let page = crate::expr_tests::build(&app).unwrap();
        assert!(page.contains("validateRanges()"));
        assert!(page.contains("edits.push([i,v]);"));
        assert!(page.contains("for(const [i,v]of edits)applyWrite(i,v);"));
    }

    #[test]
    fn seeded_text_frame_reuse_requires_stable_fields() {
        let source = include_str!("../tests/workloads/dashboard.contract");
        for (fixture, stable) in [
            (source.to_owned(), true),
            (
                source.replace("testId=`quote-${i}`", "aria-label=`Price ${tick + i}`"),
                false,
            ),
            (source.replace("key=i", "key=i + 1"), false),
        ] {
            let page = crate::expr_tests::build(&fixture).unwrap();
            assert_eq!(page.contains("$prior?.path??"), stable);
            if stable {
                assert!(!page.contains("items=[v]"));
                assert!(!page.contains("items[0]"));
            }
        }
    }
}
