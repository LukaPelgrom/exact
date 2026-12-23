//! UIKit popover admission for source checks, per-app builds and prebuilt hosts.
//! Only the per-app compiler can exclude sites using fixed data answers.

#[macro_use]
#[path = "src/guards.rs"]
mod guards;

use crate::classify::{node_props, node_styles, uses_any_prop};
use exact_core_plan::native_tables::{
    is_alertdialog_role, is_popover_command, is_popover_hide_action, panel_commands,
    uikit_admits_popover_close, uikit_refuses_popover_root,
};
use exact_core_plan::{closed_string_words, BindingKey, Mounts};
use exact_plan::{
    ArmsId, BindingsRow, ComponentDefsId, NodesId, NodesRow, Opcode, Plan, RegionKind, Stdlib,
    StrId,
};
use exact_schema::{NodeType, PropId};
use std::collections::{BTreeMap, BTreeSet};

pub const MESSAGE: &str = "UIKit needs an unambiguous popover target and a supported opener";
pub const GUIDANCE: &str = "Open a panel with a button or showPopover. Give the panel and any named source unique constant ids outside loops and conditions. Open a menu from a navigation bar button, a button beside it or a routed link.";

pub fn last_prop(plan: &Plan, node: &NodesRow, prop: PropId) -> Option<BindingsRow> {
    node_props(plan, node)
        .filter(|b| b.id == prop as u16)
        .last()
}

pub fn all_closed_words(
    plan: &Plan,
    binding: &BindingsRow,
    mut pred: impl FnMut(&str) -> bool,
) -> bool {
    let mut saw = false;
    let mut ok = true;
    let closed = closed_string_words(plan, binding, |word| {
        saw = true;
        ok &= pred(word);
    });
    closed && saw && ok
}

pub fn single_constant_word(plan: &Plan, binding: &BindingsRow) -> Option<String> {
    let mut first = None;
    let same = all_closed_words(plan, binding, |word| {
        !word.is_empty() && first.get_or_insert_with(|| word.to_owned()).as_str() == word
    });
    first.filter(|_| same)
}

pub fn node_scope(plan: &Plan, node: NodesId) -> Option<TargetScope> {
    let mut arms = Vec::new();
    let mut top = node;
    let (mut parent, mut arm) = (Some(node), None);
    // Each step discards one node or arm. A valid chain cannot be longer than the plan.
    for _ in 0..=plan.nodes.len() + plan.arms.len() {
        if let Some(n) = parent.take() {
            top = n;
            let row = plan.node(n);
            (parent, arm) = (row.parent, row.arm);
            continue;
        }
        let_or_return!(Some(a) = arm.take() => Some((top, arms)));
        arms.push(a);
        let region = plan.region(plan.arm(a).region);
        (parent, arm) = (region.parent, region.arm);
    }
    None
}

type TargetScope = (NodesId, Vec<ArmsId>);

#[derive(Clone, Debug, PartialEq, Eq)]
enum IdPiece {
    Lit(String),
    Any,
}

const MAX_ID_PATTERN_BYTES: usize = 4096;
const MAX_ID_PATTERN_PIECES: usize = 64;

fn concat_id_pieces(mut left: Vec<IdPiece>, right: Vec<IdPiece>) -> Vec<IdPiece> {
    for piece in right {
        match (left.last_mut(), piece) {
            (_, IdPiece::Lit(s)) if s.is_empty() => {}
            (Some(IdPiece::Lit(a)), IdPiece::Lit(b)) => a.push_str(&b),
            (Some(IdPiece::Any), IdPiece::Any) => {}
            (_, piece) => left.push(piece),
        }
    }
    left
}

/// Extract the alternating literal/wildcard pattern of a straight-line template `id`
/// binding, returning `None` (unconstrained wildcard) for branches, unsupported flow,
/// or expressions exceeding the allocation budget
fn id_pattern_with_budget(
    plan: &Plan,
    binding: &BindingsRow,
    mut rem_bytes: usize,
    mut rem_pieces: usize,
) -> Option<Vec<IdPiece>> {
    use exact_plan::bytecode::instructions_of;
    use Opcode as Op;
    let (mut stack, mut locals): (Vec<Vec<IdPiece>>, Vec<Vec<IdPiece>>) = (Vec::new(), Vec::new());
    let mut code = instructions_of(plan.code_at(binding.expr));
    let charge = |rem_bytes: &mut usize, rem_pieces: &mut usize, bytes: usize, pieces: usize| {
        *rem_bytes = rem_bytes.checked_sub(bytes)?;
        *rem_pieces = rem_pieces.checked_sub(pieces)?;
        Some(())
    };
    while let Some(ins) = code.next() {
        let ins = ins.ok()?;
        match ins.op {
            Op::Str => {
                let text = plan.str(StrId(u32::try_from(ins.args[0]).ok()?));
                if text.is_empty() {
                    stack.push(Vec::new());
                } else {
                    charge(&mut rem_bytes, &mut rem_pieces, text.len(), 1)?;
                    stack.push(vec![IdPiece::Lit(text.to_owned())]);
                }
            }
            Op::Concat => {
                let (right, left) = (stack.pop()?, stack.pop()?);
                let merge_bytes = match (left.last(), right.first()) {
                    (Some(IdPiece::Lit(a)), Some(IdPiece::Lit(b))) => {
                        a.len().saturating_add(b.len())
                    }
                    _ => 0,
                };
                charge(&mut rem_bytes, &mut rem_pieces, merge_bytes, right.len())?;
                stack.push(concat_id_pieces(left, right));
            }
            Op::BindLocal => locals.push(stack.pop()?),
            Op::LoadLocal => {
                let local = locals.get(usize::try_from(ins.args[0]).ok()?)?;
                let bytes = local
                    .iter()
                    .map(|p| if let IdPiece::Lit(s) = p { s.len() } else { 0 })
                    .sum();
                charge(&mut rem_bytes, &mut rem_pieces, bytes, local.len())?;
                stack.push(local.clone());
            }
            Op::DropLocal => _ = locals.pop()?,
            Op::Pop => _ = stack.pop()?,
            Op::Return if stack.len() == 1 && code.next().is_none() => return stack.pop(),
            op => {
                let arity = match op {
                    Op::Number
                    | Op::Bool
                    | Op::Unit
                    | Op::None
                    | Op::LoadSlot
                    | Op::LoadDerive
                    | Op::LoadResource
                    | Op::LoadParam
                    | Op::LoadItem
                    | Op::LoadIndex
                    | Op::LoadBound => 0,
                    Op::Field | Op::Neg | Op::Not | Op::Some => 1,
                    Op::Add
                    | Op::Sub
                    | Op::Mul
                    | Op::Div
                    | Op::Rem
                    | Op::Eq
                    | Op::Ne
                    | Op::Lt
                    | Op::Le
                    | Op::Gt
                    | Op::Ge => 2,
                    Op::Call => u8::try_from(ins.args[0])
                        .ok()
                        .and_then(Stdlib::from_wire)?
                        .arity(),
                    _ => return None,
                };
                stack.truncate(stack.len().checked_sub(arity)?);
                charge(&mut rem_bytes, &mut rem_pieces, 0, 1)?;
                stack.push(vec![IdPiece::Any]);
            }
        }
    }
    None
}

fn open_id_pattern(plan: &Plan, binding: &BindingsRow) -> Vec<IdPiece> {
    id_pattern_with_budget(plan, binding, MAX_ID_PATTERN_BYTES, MAX_ID_PATTERN_PIECES)
        .unwrap_or_else(|| vec![IdPiece::Any])
}

/// Sound match check for strictly alternating non-empty `Lit` and `Any` segments
fn pattern_may_match(pieces: &[IdPiece], mut word: &str) -> bool {
    let mut slice = pieces;
    if let Some((IdPiece::Lit(first), rest)) = slice.split_first() {
        let_or_return!(Some(tail) = word.strip_prefix(first.as_str()) => false);
        (word, slice) = (tail, rest);
    }
    if let Some((IdPiece::Lit(last), rest)) = slice.split_last() {
        let_or_return!(Some(head) = word.strip_suffix(last.as_str()) => false);
        (word, slice) = (head, rest);
    }
    return_if!(slice.is_empty() => word.is_empty());
    slice.iter().all(|piece| match piece {
        IdPiece::Any => true,
        IdPiece::Lit(lit) => word.find(lit.as_str()).is_some_and(|pos| {
            word = &word[pos + lit.len()..];
            true
        }),
    })
}

fn exactly_one<T>(mut iter: impl Iterator<Item = T>) -> Option<T> {
    iter.next().filter(|_| iter.next().is_none())
}

enum ArmOwner<'a> {
    Slot(&'a exact_plan::ComponentUseFramesRow),
    Def(ComponentDefsId),
}

fn unique_arm_owner(plan: &Plan, arm: ArmsId) -> Option<ArmOwner<'_>> {
    let mut frames = plan
        .component_use_frames
        .iter()
        .filter(|f| f.slot_arm == Some(arm));
    let mut defs = plan
        .component_defs
        .iter()
        .enumerate()
        .filter(|(_, d)| d.arm == arm);
    match (frames.next(), frames.next(), defs.next(), defs.next()) {
        (Some(f), None, None, _) => Some(ArmOwner::Slot(f)),
        (None, _, Some((i, _)), None) => Some(ArmOwner::Def(ComponentDefsId(i as u32))),
        _ => None,
    }
}

fn single_outlet(plan: &Plan, comp_regions: &[bool], def: ComponentDefsId) -> bool {
    let def_arm = plan.component_def(def).arm;
    return_if!(!matches!(unique_arm_owner(plan, def_arm), Some(ArmOwner::Def(d)) if d == def) =>
        false);
    let_or_return!(Some(s) = exactly_one(plan.component_slots.iter().filter(|s| s.def == def)) =>
        false);
    let (mut parent, mut arm) = (s.parent, s.arm);
    for _ in 0..=plan.nodes.len() + plan.arms.len() {
        if let Some(n) = parent.take() {
            let row = plan.node(n);
            (parent, arm) = (row.parent, row.arm);
        } else if let Some(a) = arm.take() {
            return_if!(a == def_arm => true);
            let r_id = plan.arm(a).region;
            let r = plan.region(r_id);
            return_if!(r.kind == RegionKind::Each || comp_regions[r_id.0 as usize] => false);
            (parent, arm) = (r.parent, r.arm);
        } else {
            return false;
        }
    }
    false
}

/// Resolve the outer mount scope of a node, returning `None` if it crosses an `Each` loop,
/// a multi-use or shared component body, a multi-outlet slot, or a forwarded component slot
fn single_mount_scope(plan: &Plan, comp_regions: &[bool], node: NodesId) -> Option<TargetScope> {
    let (mut visited, mut out_arms, mut top) = (BTreeSet::new(), Vec::new(), node);
    let (mut parent, mut arm) = (Some(node), None);
    for _ in 0..=plan.nodes.len() + plan.arms.len() + plan.component_uses.len() + 1 {
        if let Some(n) = parent.take() {
            top = n;
            let row = plan.node(n);
            (parent, arm) = (row.parent, row.arm);
            continue;
        }
        let_or_return!(Some(a) = arm.take() => Some((top, out_arms)));
        let r_id = plan.arm(a).region;
        let r = plan.region(r_id);
        return_if!(!visited.insert(a) || r.kind == RegionKind::Each => None);
        if !comp_regions[r_id.0 as usize] {
            out_arms.push(a);
            (parent, arm) = (r.parent, r.arm);
            continue;
        }
        let u = match unique_arm_owner(plan, a)? {
            ArmOwner::Slot(f) => {
                let u = plan.component_use(f.use_id);
                single_outlet(plan, comp_regions, u.def).then_some(u)?
            }
            ArmOwner::Def(def) => exactly_one(plan.component_uses.iter().filter(|u| u.def == def))?,
        };
        (parent, arm) = (u.parent, u.arm);
    }
    None
}

fn scopes_mutually_exclusive(plan: &Plan, a: &TargetScope, b: &TargetScope) -> bool {
    a.0 == b.0
        && a.1.iter().any(|&arm_a| {
            let region = plan.arm(arm_a).region;
            matches!(
                plan.region(region).kind,
                RegionKind::When | RegionKind::Match
            ) && b
                .1
                .iter()
                .any(|&arm_b| arm_b != arm_a && plan.arm(arm_b).region == region)
        })
}

fn collect_alertdialog_popover_targets(plan: &Plan) -> Vec<(String, TargetScope)> {
    let comp_regions = plan.component_regions();
    let (mut candidates, mut shadowed, mut open_ids) = (Vec::new(), BTreeSet::new(), Vec::new());
    for (idx, node) in plan.nodes.iter().enumerate() {
        let node_id = NodesId(idx as u32);
        let prop = |key| last_prop(plan, &node, key);
        let Some(id) = prop(PropId::Id) else { continue };
        let alert_popover = prop(PropId::Popover)
            .is_some_and(|b| all_closed_words(plan, &b, |_| true))
            && prop(PropId::AccessibilityRole)
                .is_some_and(|b| all_closed_words(plan, &b, is_alertdialog_role));
        if alert_popover {
            if let Some((name, raw)) =
                single_constant_word(plan, &id).zip(node_scope(plan, node_id))
            {
                match single_mount_scope(plan, &comp_regions, node_id) {
                    Some(mount) => candidates.push((node_id, name, raw, mount)),
                    None => _ = shadowed.insert(name),
                }
                continue;
            }
        }
        if !closed_string_words(plan, &id, |name| _ = shadowed.insert(name.to_owned())) {
            open_ids.push(open_id_pattern(plan, &id));
        }
    }
    candidates
        .iter()
        .filter(|(id, name, _, mount)| {
            !shadowed.contains(name)
                && !open_ids.iter().any(|p| pattern_may_match(p, name))
                && !candidates
                    .iter()
                    .any(|(other, other_name, _, other_mount)| {
                        other != id
                            && other_name == name
                            && !scopes_mutually_exclusive(plan, mount, other_mount)
                    })
        })
        .map(|(_, name, raw, _)| (name.clone(), raw.clone()))
        .collect()
}

// A declaration can mount more than once. The earliest possible attachment
// decides whether it can precede the header. At equal orders the renderer
// visits regions, calls and outlets before direct nodes.
fn menu_children(mounts: &Mounts<'_>) -> (Vec<Vec<NodesId>>, BTreeSet<NodesId>) {
    let plan = mounts.plan();
    let mut children = vec![Vec::<(u32, bool, NodesId)>::new(); plan.nodes.len()];
    let mut shared = BTreeSet::new();
    let mut previous = None;
    mounts.visit_child_sites(|child, parent, order| {
        if previous.is_some_and(|(id, site)| id == child && site != parent) {
            shared.insert(child);
        }
        previous = Some((child, parent));
        let siblings = &mut children[parent.0 as usize];
        if let Some(last) = siblings.last_mut().filter(|last| last.2 == child) {
            last.0 = last.0.min(order);
        } else {
            siblings.push((order, plan.node(child).parent.is_some(), child));
        }
    });
    let children = children
        .into_iter()
        .map(|mut siblings| {
            siblings.sort_unstable();
            siblings.into_iter().map(|(_, _, child)| child).collect()
        })
        .collect();
    (children, shared)
}

fn standalone(plan: &Plan, node: &NodesRow) -> bool {
    use PropId::*;
    let actions = [Commandfor, Command, ContextPopover, Popover, Href];
    node_props(plan, node).all(|b| actions.iter().all(|&key| key as u16 != b.id))
}

fn standalone_button(plan: &Plan, node: &NodesRow) -> bool {
    node.node_type == NodeType::Control as u8
        && last_prop(plan, node, PropId::Type)
            .is_some_and(|b| all_closed_words(plan, &b, |s| s == "button"))
        && standalone(plan, node)
}

/// A page button presents flat actions. Bars and links can also open submenus.
/// A repeated route can have several live instances, each with the same local menu id.
fn menu_nodes(mounts: &Mounts<'_>, inactive_site: fn(&Plan, NodesId) -> bool) -> BTreeSet<NodesId> {
    use exact_plan::{EventKind, Opcode};
    use exact_schema::StyleId;
    use PropId::*;
    let plan = mounts.plan();
    let mut accepted = BTreeSet::new();
    return_if!(!uses_any_prop(plan, &[Popover]) => accepted);
    let prop = |n, key| last_prop(plan, &plan.node(n), key);
    let word = |n, key| prop(n, key).and_then(|b| single_constant_word(plan, &b));
    let has = |n, key| prop(n, key).is_some();
    let button = |id| standalone_button(plan, &plan.node(id));
    let ids = || (0..plan.nodes.len()).map(|i| NodesId(i as u32));
    let (by_parent, shared) = menu_children(mounts);
    let child_ids = |id: NodesId| by_parent[id.0 as usize].as_slice();
    let children = |id| child_ids(id).iter().copied();
    let visible = |id, check_appearance: bool| {
        let n = plan.node(id);
        node_styles(plan, &n).all(|b| {
            let hides = b.id == StyleId::Display as u16
                || (check_appearance && b.id == StyleId::Appearance as u16);
            !hides || all_closed_words(plan, &b, |s| s != "none")
        })
    };
    let handles = |n: &NodesRow, event| n.handlers.iter().any(|h| plan.handler(h).event == event);
    let text_label = |id, label| {
        let child = plan.node(label);
        child.node_type == NodeType::Text as u8 && child.parent == Some(id)
    };
    // Each link uses the menu in its nearest navigation entry. A loop can
    // have no links, or several links sharing one data-dependent menu.
    let route_of = |id| {
        plan.router.as_ref()?;
        mounts
            .ancestors(&plan.node(id))
            .into_iter()
            .find(|&id| has(id, NavigationKey))
    };
    let contextual = |id: NodesId| {
        let n = plan.node(id);
        n.node_type == NodeType::Pressable as u8
            && has(id, Href)
            && !has(id, Popovertarget)
            && !has(id, Popover)
            && word(id, AccessibilityRole).as_deref() == Some("link")
            && handles(&n, EventKind::Contextmenu)
    };
    let contexts: Vec<_> = ids()
        .filter(|&id| {
            prop(id, ContextPopover).is_some_and(|b| !all_closed_words(plan, &b, str::is_empty))
                && !inactive_site(plan, id)
        })
        .map(|id| (id, route_of(id)))
        .collect();
    let menu = |id| {
        plan.node(id).node_type == NodeType::View as u8
            && has(id, Id)
            && word(id, Popover).as_deref() == Some("auto")
            && word(id, AccessibilityRole).as_deref() == Some("menu")
    };
    let expr = |id, key| prop(id, key).map(|p| plan.read_code_at(p.expr).0);
    // A forwarded binding can retain the outer expression. A reference
    // written inside a repeat reads the same item through extra scopes.
    // In either case, check the evaluated target again at publication.
    let points_to = |id, prop, root| -> Option<bool> {
        let (_, invoker) = node_scope(plan, id)?;
        let (_, owner) = node_scope(plan, root)?;
        return_if!(!invoker.ends_with(&owner) => Some(false));
        let distance = (invoker.len() - owner.len()) as u64;
        let from = expr(id, prop)?;
        let to = expr(root, Id)?;
        return_if!(from == to => Some(true));
        return_if!(from.len() != to.len() => Some(false));
        use exact_plan::bytecode::instructions_of;
        for (a, b) in instructions_of(from).zip(instructions_of(to)) {
            let mut a = a.ok()?;
            let b = b.ok()?;
            if a.op == exact_plan::Opcode::LoadItem {
                a.args[0] = a.args[0].checked_sub(distance)?;
            }
            return_if!(a != b => Some(false));
        }
        Some(true)
    };
    // A menu and its header buttons may have separate "if" sites reading
    // the same guard. They must mount on the same branch of the same visit.
    let same_guard = |id: NodesId, root: NodesId| {
        let a = plan.node(id).arm;
        let b = plan.node(root).arm;
        return_if!(a == b => true);
        let_or_return!((Some(a), Some(b)) = (a, b) => false);
        let left = plan.region(plan.arm(a).region);
        let right = plan.region(plan.arm(b).region);
        left.kind == exact_plan::RegionKind::When
            && right.kind == left.kind
            && left.arm == right.arm
            && a.0 - left.arms.start == b.0 - right.arms.start
            && plan.code_at(left.subject) == plan.code_at(right.subject)
    };
    let names = |id, root| same_guard(id, root) && expr(id, Popovertarget) == expr(root, Id);
    let separator = |id| {
        let node = plan.node(id);
        node.node_type == NodeType::View as u8
            && node.handlers.len == 0
            && standalone(plan, &node)
            && !has(id, Popovertarget)
            && child_ids(id).is_empty()
            && (word(id, AccessibilityRole).as_deref() == Some("separator")
                || (!has(id, AccessibilityRole) && word(id, SemanticTag).as_deref() == Some("hr")))
    };
    // Check the definition. A conditional list can have no mounted actions later.
    let has_items = |menu| children(menu).any(|id| !separator(id));
    let choice = |id: NodesId, root| {
        return_if!(separator(id) => true);
        let labels = match child_ids(id) {
            [image, rest @ ..] if plan.node(*image).node_type == NodeType::Image as u8 => {
                return_if!(plan.node(*image).parent != Some(id)
                    || !prop(*image, ImageSource).is_some_and(|b| {
                        all_closed_words(plan, &b, |s| exact_core_plan::button_symbol(s).is_some())
                    }) => false);
                rest
            }
            labels => labels,
        };
        return_if!(!(1..=2).contains(&labels.len()) => false);
        button(id)
            && match word(id, AccessibilityRole).as_deref() {
                Some("menuitemradio") => has(id, AccessibilityChecked),
                Some("button" | "menuitem" | "menuitemcheckbox") => true,
                _ => false,
            }
            && (points_to(id, Popovertarget, root) == Some(true)
                || word(root, Id).is_some_and(|s| word(id, Popovertarget) == Some(s)))
            && word(id, Popovertargetaction).is_some_and(|s| is_popover_hide_action(&s))
            && handles(&plan.node(id), EventKind::Press)
            && labels.iter().all(|&label| text_label(id, label))
    };
    let opener = |id, root| {
        button(id)
            && names(id, root)
            && !has(id, Popovertargetaction)
            && plan.node(id).handlers.len == 0
    };
    let page_opener = |root| {
        let node = plan.node(root);
        let parent = node
            .parent
            .or_else(|| mounts.ancestors(&node).first().copied())?;
        let name = word(root, Id)?;
        let mut openers = children(parent).filter(|&id| opener(id, root));
        let opener = openers.next()?;
        // A repeat may mount several actions, but only one menu per visit.
        let visit = route_of(root).and_then(|id| plan.node(id).arm);
        let repeated = node_scope(plan, root)?
            .1
            .into_iter()
            .take_while(|&a| Some(a) != visit)
            .any(|a| plan.region(plan.arm(a).region).kind == exact_plan::RegionKind::Each);
        (openers.next().is_none()
            && !repeated
            && children(parent).all(|id| {
                id == root || prop(id, Id).is_none_or(|b| all_closed_words(plan, &b, |s| s != name))
            })
            && has_items(root)
            && children(root).all(|id| choice(id, root)))
        .then_some(opener)
    };
    let group_opener = |id| {
        let n = plan.node(id);
        let mut labels = children(id);
        // A pressable has no native button appearance. UIKit supplies its menu row.
        (button(id) || (n.node_type == NodeType::Pressable as u8 && standalone(plan, &n)))
            && visible(id, false)
            && word(id, AccessibilityRole).as_deref() == Some("menuitem")
            && n.handlers.len == 0
            && !has(id, Popovertargetaction)
            && labels.next().is_some_and(|label| text_label(id, label))
            && labels.all(|label| {
                let hidden = [Opcode::Bool as u8, 1, Opcode::Return as u8];
                plan.node(label).node_type == NodeType::Text as u8
                    && expr(label, AccessibilityElementsHidden).as_deref()
                        == Some(hidden.as_slice())
            })
    };
    let mut context_routes = BTreeMap::new();
    for node in ids() {
        if menu(node) && children(node).any(menu) {
            *context_routes.entry(route_of(node)).or_insert(0usize) += 1;
        }
    }
    let context_items = |root: NodesId, inner: NodesId| -> Option<Vec<NodesId>> {
        let mut items = vec![root, inner];
        let mut opened = false;
        for parent in [root, inner] {
            let mut count = 0;
            for id in children(parent) {
                if id == inner {
                    continue;
                }
                if !button(id)
                    || !visible(id, true)
                    || !matches!(
                        word(id, AccessibilityRole).as_deref(),
                        Some("button" | "menuitem" | "menuitemcheckbox")
                    )
                {
                    return None;
                }
                let mut labels = children(id);
                let mut label = labels.next()?;
                if plan.node(label).node_type == NodeType::Image as u8 {
                    return_if!(plan.node(label).parent != Some(id) => None);
                    label = labels.next()?;
                }
                return_if!(!text_label(id, label) || labels.next().is_some() => None);
                let n = plan.node(id);
                if n.handlers.len == 0 {
                    if opened
                        || parent != root
                        || n.parent != Some(root)
                        || has(id, Popovertargetaction)
                        || word(id, AccessibilityRole).as_deref() != Some("button")
                        || !points_to(id, Popovertarget, inner)?
                    {
                        return None;
                    }
                    opened = true;
                } else if !handles(&n, EventKind::Press)
                    || !word(id, Popovertargetaction).is_some_and(|s| is_popover_hide_action(&s))
                    || !points_to(id, Popovertarget, parent)?
                {
                    return None;
                }
                items.push(id);
                count += 1;
            }
            return_if!(count == 0 => None);
        }
        opened.then_some(items)
    };
    // Run the same placement rule as the mounted navigation bar. A button
    // inside a header that cannot be projected has no native anchor.
    struct Header<'a> {
        route: NodesId,
        tree: &'a [Vec<NodesId>],
        shared: &'a BTreeSet<NodesId>,
        read: &'a dyn Fn(NodesId) -> u32,
    }
    impl exact_schema::bars::Tree for Header<'_> {
        // None starts the walk at the route, even when several parents
        // mount it. A nested call can revisit the same declaration.
        type Node = Option<NodesId>;
        fn children(&self, node: Self::Node) -> Vec<Self::Node> {
            return_if!(node.is_some_and(|id| id == self.route || self.shared.contains(&id)) =>
                Vec::new());
            self.tree[node.unwrap_or(self.route).0 as usize]
                .iter()
                .copied()
                .map(Some)
                .collect()
        }
        fn facts(&self, node: Self::Node) -> u32 {
            (self.read)(node.unwrap_or(self.route))
        }
    }
    use exact_schema::bars::fact::{self, BarAttrs};
    let leaf = crate::classify::leaf_test(plan);
    let read = |n| {
        let node = plan.node(n);
        return_if!(exact_core_plan::visibility::passive_hidden_text(plan, &node) && leaf(n) =>
            fact::HIDDEN);
        fact::from_attrs(BarAttrs {
            node_type: NodeType::from_wire(node.node_type),
            role: word(n, AccessibilityRole).as_deref(),
            semantic_tag: word(n, SemanticTag).as_deref(),
            control_type: word(n, Type).as_deref(),
            has_href: last_prop(plan, &node, Href)
                .is_some_and(|b| all_closed_words(plan, &b, |s| !s.is_empty())),
            has_popover: has(n, Popover),
            press: handles(&node, EventKind::Press),
            opens: has(n, Popovertarget) || has(n, Commandfor),
            ..Default::default()
        })
    };
    'menus: for (at, node) in plan.nodes.iter().enumerate() {
        let root = NodesId(at as u32);
        if !menu(root) || inactive_site(plan, root) {
            continue;
        }
        if let Some(opener) = page_opener(root) {
            accepted.insert(opener);
            accepted.extend(children(root));
            accepted.insert(root);
            continue;
        }
        let (Some(route), Some(id_code)) = (route_of(root), expr(root, Id)) else {
            continue;
        };
        let mut nested = children(root).filter(|&id| menu(id));
        if let Some(inner) = nested.next() {
            let local = contexts
                .iter()
                .filter_map(|&(id, r)| (r == Some(route)).then_some(id));
            let linked = |id| contextual(id) && points_to(id, ContextPopover, root) == Some(true);
            if nested.next().is_none()
                && plan.node(inner).parent == Some(root)
                && local.clone().next().is_some()
                && local.clone().all(linked)
                && context_routes.get(&Some(route)) == Some(&1)
                && Some(id_code) != expr(inner, Id)
            {
                if let Some(items) = context_items(root, inner) {
                    accepted.extend(local);
                    accepted.extend(items);
                }
            }
            continue;
        }
        if !child_ids(route).contains(&root)
            || last_prop(plan, &node, Id).is_some_and(|b| all_closed_words(plan, &b, str::is_empty))
            || prop(route, NavigationBar)
                .is_some_and(|b| !all_closed_words(plan, &b, |s| s != "none"))
            || children(route)
                .filter(|&child| expr(child, Id).as_ref() == Some(&id_code))
                .count()
                != 1
        {
            continue;
        }
        let tree = Header {
            route,
            tree: &by_parent,
            shared: &shared,
            read: &read,
        };
        let Some(shape) = exact_schema::bars::header_bar(&tree, None, true) else {
            continue;
        };
        let Some(header) = shape.header else {
            continue;
        };
        // The header shape above must hold for every mount. A conditional
        // or repeated heading can change which controls have a native slot.
        enum Visit {
            Check(NodesId, Option<NodesId>),
            Finish(NodesId),
        }
        let mut header_nodes = vec![Visit::Check(header, None)];
        let mut link_groups = BTreeSet::new();
        let mut visiting = BTreeSet::new();
        let mut checked = BTreeSet::new();
        while let Some(visit) = header_nodes.pop() {
            let (id, spacer_parent) = match visit {
                Visit::Check(id, parent) => (id, parent),
                Visit::Finish(id) => {
                    visiting.remove(&id);
                    checked.insert(id);
                    continue;
                }
            };
            let facts = read(id);
            if facts & (fact::METADATA | fact::HIDDEN) != 0 {
                continue;
            }
            // A page can nest the same component in its own slot. Check the
            // attachment to this parent before treating it as a header cycle.
            let node = plan.node(id);
            if node.parent.is_none()
                && spacer_parent.is_some_and(|parent| !mounts.mounts_under(&node, parent, header))
            {
                continue;
            }
            if id == route {
                continue 'menus;
            }
            // The shape assumes an uncertain destination is empty. A nonempty
            // one can absorb its own children unless the group wraps a heading.
            if id != header
                && facts & fact::LINK == 0
                && last_prop(plan, &node, Href)
                    .is_some_and(|b| !all_closed_words(plan, &b, str::is_empty))
                && !exact_schema::bars::holds_heading(&tree, Some(id))
            {
                link_groups.insert(id);
            }
            // A single optional search field has its own native slot. Showing it
            // does not move the menu button or change the heading.
            let optional_search = shape.search.flatten() == Some(id)
                && node.arm.is_some_and(|arm| {
                    let region = plan.region(plan.arm(arm).region);
                    region.kind == exact_plan::RegionKind::When
                        && region.parent == Some(header)
                        && region.arm == plan.node(route).arm
                });
            let variable = node.arm != plan.node(route).arm;
            let guarded_button = variable
                && same_guard(id, root)
                && (has(id, Popovertarget) || node.parent.is_some_and(|p| has(p, Popovertarget)));
            // A retained box can appear or disappear without moving an item
            // only if the whole subtree contributes no bar content.
            let common = shared.contains(&id);
            if common {
                if checked.contains(&id) {
                    continue;
                }
                if !visiting.insert(id) {
                    continue 'menus;
                }
                header_nodes.push(Visit::Finish(id));
            }
            let spacer = spacer_parent.is_some()
                || common
                || (variable && !optional_search && !guarded_button);
            if (spacer
                && (facts != fact::BOX
                    || !standalone(plan, &node)
                    || node.handlers.len != 0
                    || exact_core_plan::binds_focus_or_link(plan, &node)))
                || !visible(id, true)
                || [Type, SemanticTag, AccessibilityRole, Commandfor]
                    .into_iter()
                    .any(|prop| has(id, prop) && word(id, prop).is_none())
            {
                continue 'menus;
            }
            header_nodes
                .extend(children(id).map(|child| Visit::Check(child, spacer.then_some(id))));
        }
        if contexts.iter().any(|&(id, owner)| {
            (owner == Some(route) || owner.is_none() || !contextual(id))
                && word(id, ContextPopover)
                    .is_none_or(|target| word(root, Id).is_none_or(|s| s == target))
        }) {
            continue;
        }
        if !has_items(root) {
            continue;
        }
        let mut actions = Vec::new();
        let mut groups = BTreeSet::new();
        if !children(root).all(|id| {
            actions.push(id);
            return_if!(choice(id, root) => true);
            return_if!(!group_opener(id) || plan.node(id).arm != node.arm => false);
            let mut targets = children(route).filter(|&n| menu(n) && names(id, n));
            let_or_return!(Some(group) = targets.next() => false);
            return_if!(group == root
                || targets.next().is_some()
                || !groups.insert(group)
                || !has_items(group) => false);
            actions.push(group);
            children(group).all(|child| {
                actions.push(child);
                choice(child, root)
            })
        }) {
            continue;
        }
        let is_back = |id| {
            has(id, Id)
                && plan.bindings.iter().any(|b| {
                    b.is_prop(NavigationBack)
                        && !all_closed_words(plan, &b, |name| {
                            word(id, Id).is_some_and(|s| s != name)
                        })
                })
        };
        let openers = shape
            .leading
            .into_iter()
            .chain(shape.trailing)
            .flatten()
            .filter(|&id| {
                opener(id, root)
                    && word(id, AccessibilityRole).as_deref() == Some("button")
                    && (link_groups.is_empty()
                        || !mounts
                            .ancestors(&plan.node(id))
                            .iter()
                            .any(|p| link_groups.contains(p)))
                    && !is_back(id)
            })
            .collect::<Vec<_>>();
        if !openers.is_empty() {
            accepted.extend(openers);
            accepted.extend(actions);
            accepted.insert(root);
        }
    }
    accepted
}

/// Resolve targets only for views that declare a placement. The sets also include invokers.
pub fn anchored<'p>(
    mounts: &'p Mounts<'p>,
    inactive_site: fn(&Plan, NodesId) -> bool,
) -> impl Fn(NodesId) -> bool + 'p {
    let plan = mounts.plan();
    let menus = std::cell::LazyCell::new(move || menu_nodes(mounts, inactive_site));
    let panels = std::cell::LazyCell::new(move || panel_nodes(plan));
    move |site| {
        plan.node(site).node_type == NodeType::View as u8
            && (menus.contains(&site) || panels.as_ref().is_some_and(|ids| ids.contains(&site)))
    }
}

pub fn has_panel(plan: &Plan) -> bool {
    panel_nodes(plan).is_some_and(|nodes| !nodes.is_empty())
}

/// The engine resolves ordinary invocations by id. A repeated route or a
/// second matching name needs the visit-aware menu resolver instead.
fn panel_nodes(plan: &Plan) -> Option<BTreeSet<NodesId>> {
    use exact_core_plan::native_tables::{uikit_panel_mode, uikit_panel_role};
    use PropId::*;
    let commands = panel_commands(plan, false)?;
    let mut names = BTreeMap::new();
    let mut open_ids = Vec::new();
    let mut panels = BTreeMap::new();
    let mut buttons = Vec::new();
    for (index, node) in plan.nodes.iter().enumerate() {
        let id = NodesId(index as u32);
        let prop = |key| last_prop(plan, &node, key);
        if let Some(binding) = prop(Id) {
            if !closed_string_words(plan, &binding, |word| {
                names
                    .entry(word.to_owned())
                    .or_insert_with(BTreeSet::new)
                    .insert(id);
            }) {
                open_ids.push(open_id_pattern(plan, &binding));
            } else if prop(Popover)
                .is_some_and(|mode| all_closed_words(plan, &mode, uikit_panel_mode))
                && prop(AccessibilityRole)
                    .is_none_or(|role| all_closed_words(plan, &role, uikit_panel_role))
                && prop(Popovertarget).is_none()
            {
                if let Some((name, (root, _))) = single_constant_word(plan, &binding)
                    .zip(node_scope(plan, id))
                    .filter(|(_, (_, arms))| arms.is_empty())
                {
                    panels.insert(name, (id, root));
                }
            }
        }
        let button = node.node_type == NodeType::Control as u8
            && prop(Type).is_some_and(|b| all_closed_words(plan, &b, |s| s == "button"));
        if prop(ContextPopover).is_some() || prop(Popover).is_some() || prop(Href).is_some() {
            continue;
        }
        let action = prop(Popovertargetaction);
        let add = |buttons: &mut Vec<_>, key, opens| {
            if let Some(target) = prop(key).and_then(|b| single_constant_word(plan, &b)) {
                buttons.push((id, target, opens));
            }
        };
        if let Some(command) = prop(Command) {
            // A custom button lowers to a pressable.
            if (button || node.node_type == NodeType::Pressable as u8)
                && prop(Popovertarget).is_none()
                && action.is_none()
                && all_closed_words(plan, &command, is_popover_command)
            {
                let opens =
                    all_closed_words(plan, &command, |s| !s.eq_ignore_ascii_case("hide-popover"));
                add(&mut buttons, Commandfor, opens);
            }
        } else if button
            && prop(Commandfor).is_none()
            && action.is_none_or(|a| {
                all_closed_words(plan, &a, |v| matches!(v, "hide" | "show" | "toggle"))
            })
        {
            let opens = action.is_none_or(|a| all_closed_words(plan, &a, |v| v != "hide"));
            add(&mut buttons, Popovertarget, opens);
        }
    }
    let mut accepted = BTreeSet::new();
    let open_shadows = |name: &str| open_ids.iter().any(|pat| pattern_may_match(pat, name));
    let unique_panel = |name: &str| {
        panels
            .get(name)
            .filter(|_| names[name].len() == 1 && !open_shadows(name))
    };
    for command in commands {
        let &(panel, owner) = unique_panel(command.target)?;
        if let Some(source) = command.source {
            let sites = names.get(source)?;
            let id = *sites.first()?;
            let binding = last_prop(plan, &plan.node(id), Id)?;
            let (root, arms) = node_scope(plan, id)?;
            if sites.len() != 1
                || open_shadows(source)
                || panel == id
                || root != owner
                || !arms.is_empty()
                || single_constant_word(plan, &binding).as_deref() != Some(source)
            {
                return None;
            }
        }
        if command.opens {
            accepted.insert(panel);
        }
    }
    let mut controls = Vec::new();
    for (id, target, opens) in buttons {
        let Some(&(panel, owner)) = unique_panel(&target) else {
            continue;
        };
        if node_scope(plan, id).is_some_and(|(root, _)| root == owner) {
            if opens {
                accepted.insert(panel);
            }
            controls.push((id, panel));
        }
    }
    for (button, panel) in controls {
        if accepted.contains(&panel) {
            accepted.insert(button);
        }
    }
    Some(accepted)
}

#[derive(Default)]
pub struct Admission {
    pub menus: BTreeSet<NodesId>,
    pub refused: Vec<NodesId>,
    pub invalid_command: bool,
}

impl Admission {
    pub fn message(&self) -> Option<String> {
        (!self.refused.is_empty() || self.invalid_command).then(|| format!("{MESSAGE}. {GUIDANCE}"))
    }
}

pub fn inspect(plan: &Plan, inactive_site: fn(&Plan, NodesId) -> bool) -> Admission {
    use PropId::*;
    if !uses_any_prop(plan, &[Popover, Popovertarget, ContextPopover, Command]) {
        return Admission {
            invalid_command: panel_commands(plan, false).is_none_or(|c| !c.is_empty()),
            ..Admission::default()
        };
    }
    let menus = menu_nodes(&Mounts::new(plan, &mut Default::default()), inactive_site);
    let panels = panel_nodes(plan);
    let invalid_command = panels.is_none();
    let panels = panels.unwrap_or_default();
    let mut refused = Vec::new();
    let mut alert_popover_targets = None;
    for (idx, node) in plan.nodes.iter().enumerate() {
        let id = NodesId(idx as u32);
        let prop = |p| last_prop(plan, &node, p);
        let unsupported_command = prop(Command).is_some_and(|b| {
            let mut popover = false;
            !closed_string_words(plan, &b, |cmd| popover |= is_popover_command(cmd)) || popover
        });
        let context =
            prop(ContextPopover).is_some_and(|b| !all_closed_words(plan, &b, str::is_empty));
        if !context && panels.contains(&id) && (!unsupported_command || prop(Popover).is_none()) {
            continue;
        }
        if !unsupported_command && menus.contains(&id) && (!context || prop(Href).is_some()) {
            continue;
        }
        let root = uikit_refuses_popover_root(
            prop(Popover).is_some(),
            prop(AccessibilityRole)
                .is_some_and(|b| all_closed_words(plan, &b, is_alertdialog_role)),
        );
        let target = prop(Popovertarget).is_some_and(|b| {
            let hide = prop(Popovertargetaction)
                .is_some_and(|a| all_closed_words(plan, &a, is_popover_hide_action));
            let targets = alert_popover_targets
                .get_or_insert_with(|| collect_alertdialog_popover_targets(plan));
            let in_scope = node_scope(plan, id).is_some_and(|(root, arms)| {
                all_closed_words(plan, &b, |target| {
                    targets.iter().any(|(name, (owner, scope))| {
                        name == target && *owner == root && arms.ends_with(scope)
                    })
                })
            });
            !uikit_admits_popover_close(prop(Commandfor).is_some(), hide, in_scope)
        });
        if (unsupported_command || root || target || context) && !inactive_site(plan, id) {
            refused.push(id);
        }
    }
    Admission {
        menus,
        refused,
        invalid_command,
    }
}

#[cfg(test)]
#[path = "popovers_tests.rs"]
mod tests;
