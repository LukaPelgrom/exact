use crate::sites::{node_bindings, BindingKey};
use crate::support::{VISIBILITY_ID, VISIBILITY_KEY};
use crate::vocab::{NodeType, PropId, StyleId};
use exact_plan::{BindingKind, BindingsRow, NodesId, NodesRow, Plan};

pub fn selected(used: &crate::Counts) -> bool {
    used.contains_key(VISIBILITY_KEY)
}

pub fn declaration(b: &BindingsRow) -> bool {
    b.kind == BindingKind::Style && b.id == VISIBILITY_ID
}

/// Scene projection of an admitted declaration. Admission checked the value and its owner.
pub fn at(p: &Plan, id: NodesId) -> bool {
    let node = p.node(id);
    let declared = |n: &NodesRow| node_bindings(p, n).any(|b| declaration(&b));
    declared(&node)
        || node.node_type == NodeType::Text as u8
            && node.parent.is_some_and(|parent| declared(&p.node(parent)))
}

/// This checks the declaration. Callers check for children and admission
/// verifies that the label owns its frame at every mount.
pub fn passive_hidden_text(p: &Plan, n: &NodesRow) -> bool {
    n.node_type == NodeType::Text as u8 && passive(p, n, false)
}

impl<const SELECT: u32> crate::Mounts<'_, SELECT> {
    /// A native caption or paragraph may draw its descendants as a single string.
    pub fn hidden_content(&self, id: NodesId, leaf: &dyn Fn(NodesId) -> bool) -> bool {
        let p = self.plan;
        let node = p.node(id);
        ((passive_hidden_text(p, &node) && leaf(id)) || measurement_box(p, id, leaf))
            && self.independent(&node)
    }
}

fn measurement_box(p: &Plan, id: NodesId, leaf: &dyn Fn(NodesId) -> bool) -> bool {
    let node = p.node(id);
    node.node_type == NodeType::View as u8
        && passive(p, &node, false)
        && !crate::sites::mount_parents(p).any(|parent| parent == id)
        && p.nodes
            .iter()
            .enumerate()
            .filter(|(_, n)| n.parent == Some(id))
            .all(|(i, n)| {
                n.node_type == NodeType::Text as u8
                    && leaf(NodesId(i as u32))
                    && passive(p, &n, true)
            })
}

fn passive(p: &Plan, n: &NodesRow, inherited: bool) -> bool {
    if n.handlers.len != 0 {
        return false;
    }
    let (mut hidden, mut text) = (false, false);
    for b in node_bindings(p, n) {
        if declaration(&b) {
            if hidden || b.direct_text(p) != Some("hidden") {
                return false;
            }
            hidden = true;
        } else if (inherited || n.node_type == NodeType::View as u8)
            && (b.is_style(StyleId::UserSelect) || b.is_style(StyleId::LayoutTransition))
        {
            return false;
        } else if b.kind == BindingKind::Prop {
            match PropId::from_wire(b.id) {
                Some(PropId::Text) => text = true,
                Some(PropId::TestId | PropId::AccessibilityLabel) => {}
                _ => return false,
            }
        }
    }
    (inherited || hidden) && (text || n.node_type == NodeType::View as u8)
}
