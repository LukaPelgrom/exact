//! Build-time selection of the optional browser role keys (LLP 1172.011 E6).
use crate::events::Template;
use crate::{expr, plan::Plan, projection::props};
use exact_kernel_style::{NodeType, PropId, RoleAxis, ROLE_KEYS};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Default)]
pub(crate) struct Selection {
    pub(crate) script: Option<Script>,
    pub(crate) authored: BTreeSet<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Keys {
    Tabs,
    Guarded,
    Roving,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Script {
    pub(crate) keys: Option<Keys>,
    /// Close an automatic menu popover when Tab leaves it.
    pub(crate) menu: bool,
}

impl Selection {
    /// The groups with authored keys that the arrow keys of `script` must leave alone.
    pub(crate) fn marks(&self, script: Option<Script>) -> BTreeSet<u32> {
        script
            .and_then(|script| script.keys)
            .map(|_| self.authored.clone())
            .unwrap_or_default()
    }
}

pub(crate) fn select(plan: &Plan) -> Selection {
    let mut all = select_arms(plan, plan.facts.route_arms.clone().unwrap_or_default());
    all.authored = all.marks(all.script);
    all
}

pub(crate) fn select_arms(plan: &Plan, mut arms: BTreeMap<u32, usize>) -> Selection {
    if !crate::plan::has_prop(plan.bindings.iter(), PropId::AccessibilityRole) {
        return Selection::default();
    }
    let mut lists = BTreeMap::new();
    let mut members = Vec::new();
    let mut authored = BTreeSet::new();
    for &(id, arm) in expr::constant_guards(plan) {
        arms.entry(id).or_insert(arm);
    }
    let mut guarded = plan.unselected();
    guarded.facts.route_arms = (!arms.is_empty()).then_some(arms);
    for (id, node) in plan.nodes.iter().enumerate() {
        let role = props::binding(plan, id, PropId::AccessibilityRole);
        let button = node.node_type == NodeType::Control as u8
            || node.node_type == NodeType::Pressable as u8;
        let focusable = button
            || node.node_type == NodeType::TextInput as u8
            || node.node_type == NodeType::Text as u8 && props::has_prop(plan, id, PropId::Href);
        if (role.is_none() && !focusable)
            || !crate::regions::included(&guarded, node.parent, node.arm)
        {
            continue;
        }
        let mut roles = BTreeSet::new();
        if let Some(binding) = role {
            let mut scope = crate::expr::Scope::at_arm(&guarded, node.arm);
            scope.finite_items = true;
            let _ = expr::finite(&guarded, binding.expr, &scope, &mut |value| {
                if let Some(role) = value.as_str() {
                    roles.insert(role.to_owned());
                }
                Ok(String::new())
            });
        }
        let handles_keys = node.handlers.iter().any(|h| {
            crate::active::events::admit(plan.handler(h).event)
                .is_ok_and(|row| matches!(row.dom, "keydown" | "keyup" | "keypress"))
        });
        if roles
            .iter()
            .any(|r| r == "toolbar" || ROLE_KEYS.iter().any(|k| k.role == r))
        {
            if handles_keys && !roles.contains("toolbar") {
                authored.insert(id as u32);
            }
            lists.insert(id as u32, roles);
        } else if focusable {
            members.push((id, roles, handles_keys, button));
        }
    }
    let mut roving = BTreeSet::new();
    let mut held = BTreeSet::new();
    // A single fixed menu item has no arrow destination.
    let mut seen_menus = BTreeSet::new();
    for (id, roles, handles_keys, button) in members {
        // The nearest group owns the arrow keys. Every menu around it holds the focus.
        let mut owned = !button;
        let has = |prop| props::binding(plan, id, prop).is_some();
        let indexed = has(PropId::TabIndex);
        let mut changing = indexed || has(PropId::Disabled) || has(PropId::AccessibilityDisabled);
        let mut node = plan.node(exact_plan::NodesId(id as u32));
        while let Some(parent) = crate::mode::parent(plan, &node) {
            let child = node;
            node = plan.node(parent);
            changing |= child.arm != node.arm;
            let Some(groups) = lists.get(&parent.0) else {
                continue;
            };
            let tab = groups.contains("tablist") && roles.contains("tab");
            let radio = groups.contains("radiogroup") && roles.contains("radio");
            let menu = groups.contains("menu");
            held.insert(parent.0);
            if owned {
                continue;
            }
            if handles_keys && (tab || radio || menu) {
                authored.insert(parent.0);
            }
            if tab && changing
                || radio
                || groups.contains("toolbar") && indexed
                || menu && (changing || !seen_menus.insert(parent.0))
            {
                roving.insert(parent.0);
            }
            owned = groups.len() == 1;
        }
    }
    let mut keys = None;
    let mut menu = false;
    for (id, groups) in lists {
        // A menu without a control or link never holds the focus. A shared component can hold one.
        menu |= groups.contains("menu")
            && (held.contains(&id) || !plan.component_uses.is_empty())
            && props::binding(plan, id as usize, PropId::Popover).is_some()
            && !props::literal(plan, id as usize, PropId::Popover)
                .is_some_and(|kind| ["manual", "hint"].contains(&&*kind.to_ascii_lowercase()));
        if authored.contains(&id) {
            continue;
        }
        if roving.contains(&id) {
            keys = Some(Keys::Roving);
        } else if groups.contains("tablist") && keys != Some(Keys::Roving) {
            keys = Some(if authored.is_empty() {
                Keys::Tabs
            } else {
                Keys::Guarded
            });
        }
    }
    let script = (keys.is_some() || menu).then_some(Script { keys, menu });
    Selection { script, authored }
}

pub(crate) fn emit(html: &mut Vec<u8>, root: Option<&str>, script: Script) {
    let keys = install(script, root.is_some());
    if root.is_none() {
        let end = "<script></script>".len() + crate::output::DOCUMENT_END.len();
        html.reserve_exact(keys.len() + end);
    }
    html.extend_from_slice(b"<script>");
    if let Some(root) = root {
        // A script inside a shadow tree has no currentScript.
        html.extend_from_slice(b"(()=>{const h=document.getElementById(");
        html.extend_from_slice(crate::resource::quote(root).as_bytes());
        html.extend_from_slice(b");const r=document.currentScript?h:h?.shadowRoot;if(!r||h.hasAttribute('data-exact-tabs'))return;h.setAttribute('data-exact-tabs','');");
    }
    html.extend_from_slice(keys.as_bytes());
    if root.is_some() {
        html.extend_from_slice(b"})();");
    }
    html.extend_from_slice(b"</script>");
}

// The web projects only focusable button and link members. Plain toolbars
// keep authored keys. An explicit index identifies their roving buttons.
fn rules() -> String {
    let mut rules = serde_json::json!({"toolbar": {"selector": "[tabindex]"}});
    for row in ROLE_KEYS {
        let mut selectors = row.member_tags.join(",");
        if selectors.is_empty() {
            selectors =
                crate::resource::comma(row.member_roles.iter().map(|r| format!("[role={r}]")));
        }
        let axis = match row.axis {
            RoleAxis::Both => "both",
            RoleAxis::Horizontal => "horizontal",
            RoleAxis::Vertical => "vertical",
        };
        rules[row.role] = serde_json::json!({
            "selector": selectors, "direct": !row.descendants, "axis": axis,
            "orient": row.orientation, "press": row.press,
        });
    }
    rules.to_string()
}

fn install(script: Script, fragment: bool) -> String {
    let root = if fragment { "r" } else { "document" };
    let mut out = String::new();
    if script.menu {
        // The browser moves focus once the key's dispatch is over, when the event has no phase.
        // Alt+Tab switches windows, where the focus goes nowhere, but reaches buttons in Safari.
        // The lowest menu between the popover that lost focus and the one that gained it closes.
        out.push_str("(root=>{");
        out.extend(include_str!("menu-tab.js").lines().map(str::trim));
        out.push_str(&format!("}})({root});"));
    }
    let Some(selected) = script.keys else {
        return out;
    };
    let roving = selected == Keys::Roving;
    if roving {
        out.push_str(&format!("(()=>{{const root={root},rules={};", rules()));
        out.extend(include_str!("tab-recovery.js").lines().map(str::trim));
    }
    let mut keys = include_str!("tab-keys.js").to_owned();
    for (part, selected) in [
        ("fragment", fragment),
        ("guarded", selected != Keys::Tabs),
        ("roving", roving),
    ] {
        keys = crate::routes::select_template(&keys, part, selected);
    }
    out.extend(keys.lines().map(str::trim));
    out.push_if(roving, "})();");
    out
}

pub(crate) fn idempotent_inline_install(script: Script) -> String {
    format!(
        "if(!r._exactTabs){{r._exactTabs=1;{}}}",
        install(script, false)
    )
}

#[cfg(test)]
#[path = "tab_keys_tests.rs"]
mod tests;
