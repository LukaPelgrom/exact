//! A field owns its value while mounted. Check every branch before launch.
use exact_core_plan::{
    direct,
    native_tables::node_has,
    vocab::{NodeType, PropId, StyleId},
    Links, StyleColumn,
};
use exact_plan::{BindingKind, EventKind, NodesRow, Opcode, Plan};
use std::collections::BTreeSet;

pub(super) const LINKS: Links = Links {
    data: None,
    fetches: None,
    regions: if cfg!(feature = "apps") {
        exact_core_link::dynamic(StyleColumn::Neutral).regions
    } else {
        None
    },
    routes: if cfg!(feature = "apps") {
        Some(exact_core_plan::ROUTES)
    } else {
        None
    },
    ..exact_core_link::dynamic(StyleColumn::Neutral)
};

pub(super) use exact_windows::field::admit::check_input;
use exact_windows::field::admit::{check_writers, field_slot};

pub enum AppPlan {
    Display(exact_windows::Program),
    Form(Box<FormPlan>),
}

impl AppPlan {
    pub fn decode(bytes: &[u8], url: &str) -> Result<Self, String> {
        let plan = decode_plan(bytes)?;
        // Inspect inactive branches too. A rejected form cannot fall
        // through to a display with no editor.
        let fields = plan
            .nodes
            .iter()
            .any(|node| node.node_type == NodeType::TextInput as u8);
        if fields || has_menu(&plan) {
            match FormPlan::check(&plan, Entry::App(url)) {
                Ok(form) => return Ok(Self::Form(Box::new(form(plan)))),
                Err(error) if fields => return Err(error),
                // Without a field the page still opens on the display.
                Err(_) => (),
            }
        }
        exact_windows::Program::admit(plan, url).map(Self::Display)
    }
}

fn decode_plan(bytes: &[u8]) -> Result<Plan, String> {
    Plan::decode_admitted::<{ LINKS.admitted_tables_mask() }>(bytes)
        .map_err(|e| format!("rebuild with contract build --target windows: {e:?}"))
}

const MENUS: [&str; 6] = ["file", "app", "edit", "view", "help", "about"];

fn has_menu(plan: &Plan) -> bool {
    cfg!(feature = "apps")
        && plan.regions.is_empty()
        && node_has(plan, NodeType::Control, PropId::MenuPlacement)
}

/// The letter of a `Mod+S` shortcut. Windows spells `Mod` as Control.
pub(super) fn shortcut(chord: &str) -> Option<u8> {
    let (modifier, key) = chord.split_once('+')?;
    let [letter] = key.as_bytes() else {
        return None;
    };
    (matches!(modifier, "Mod" | "Ctrl" | "Control") && letter.is_ascii_alphabetic())
        .then(|| letter.to_ascii_uppercase())
}

enum Entry<'a> {
    Profile,
    Fixed,
    App(&'a str),
}

pub struct FormPlan {
    pub(super) url: Option<String>,
    pub(super) plan: Plan,
    pub(super) fields: usize,
    pub(super) buttons: usize,
    pub(super) computed_inputs: Vec<String>,
    #[cfg(feature = "apps")]
    pub(super) menu: bool,
}

impl FormPlan {
    pub fn profile() -> Result<Self, String> {
        Self::admit(
            decode_plan(include_bytes!(concat!(env!("OUT_DIR"), "/profile.plan")))?,
            Entry::Profile,
        )
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, String> {
        Self::admit(decode_plan(bytes)?, Entry::Fixed)
    }

    pub fn routed(&self) -> bool {
        self.url.is_some()
    }

    #[cfg(feature = "documents")]
    pub fn uses_markdown(&self) -> bool {
        self.plan
            .bindings
            .iter()
            .any(|binding| binding.kind == BindingKind::Prop && binding.id == PropId::Markup as u16)
    }

    fn admit(plan: Plan, entry: Entry<'_>) -> Result<Self, String> {
        Self::check(&plan, entry).map(|form| form(plan))
    }

    fn check(plan: &Plan, entry: Entry<'_>) -> Result<impl FnOnce(Plan) -> Self, String> {
        if !plan.component_uses.is_empty() || !plan.surfaces.is_empty() {
            return Err("use a form without embedded components".into());
        }
        let apps = cfg!(feature = "apps") && matches!(entry, Entry::App(_));
        if !plan.regions.is_empty() {
            if !apps {
                return Err("use a fixed form or enable apps for conditional regions".into());
            }
            if plan
                .regions
                .iter()
                .any(|r| r.kind != exact_plan::RegionKind::When)
            {
                return Err("form regions support only if and else".into());
            }
        }
        let embedded = matches!(entry, Entry::Profile);
        let url = match entry {
            Entry::App(url) if cfg!(feature = "apps") && plan.router.is_some() => Some(url.into()),
            _ if plan.router.is_some() || !plan.routes.is_empty() => {
                return Err("open a routed form with the apps feature".into());
            }
            Entry::App(url) if url != "/" => {
                return Err("a Windows form without routes opens only at /".into())
            }
            _ => None,
        };
        if !plan.sources.is_empty()
            || !plan.resources.is_empty()
            || !plan.fetches.is_empty()
            || !plan.modules.is_empty()
            || !plan.timers.is_empty()
            || !plan.sequences.is_empty()
            || plan.slots.iter().any(|s| s.persist)
            || exact_core_plan::any_command(plan, |_, _| true)
        {
            return Err("use local state without services, commands, timers or persistence".into());
        }
        let mut slots = BTreeSet::new();
        let mut actions = BTreeSet::new();
        let mut fields = 0;
        let mut buttons = 0;
        let mut listed = 0;
        let mut captions = BTreeSet::new();
        let mut computed_inputs = Vec::new();
        for node in plan.nodes.iter() {
            if node.node_type == NodeType::TextInput as u8 {
                fields += 1;
            }
            if let Some(parent) = node
                .parent
                .filter(|&p| plan.node(p).node_type == NodeType::Control as u8)
            {
                if !captions.insert(parent) || !plain_caption(plan, node) {
                    return Err("give each button one constant text caption".into());
                }
            } else if node.node_type == NodeType::Control as u8 && !embedded {
                let (action, in_menu) = button_action(plan, node, apps)?;
                actions.insert(action);
                buttons += 1;
                listed += usize::from(in_menu);
            } else if let Some(slot) = field_slot(
                plan,
                node,
                embedded,
                cfg!(feature = "markdown"),
                &mut actions,
                &mut computed_inputs,
            )? {
                if !slots.insert(slot) {
                    return Err("use a distinct state slot for each field".into());
                }
            }
        }
        // Without a field, only a page that keeps every button in the menu is a form. The
        // display scrolls and fades, which the labels of a form do not.
        let display_only = |node: NodesRow| {
            node.node_type == NodeType::ScrollView as u8
                || node.bindings.iter().any(|id| {
                    let b = plan.binding(id);
                    b.kind == BindingKind::Style && b.id == StyleId::Opacity as u16
                })
        };
        if fields == 0
            && (buttons == 0
                || listed != buttons
                || !plan.keyframes.is_empty()
                || plan.nodes.iter().any(display_only))
        {
            return Err("include an input or textarea in the form".into());
        }
        if captions.len() != buttons {
            return Err("give each button one constant text caption".into());
        }
        // An earlier action can write the slot of a later field.
        check_writers(plan, actions, &slots)?;
        LINKS.admit_selected::<false>(plan)?.require_supported()?;
        Ok(move |plan| Self {
            url,
            plan,
            fields,
            buttons,
            computed_inputs,
            #[cfg(feature = "apps")]
            menu: listed != 0,
        })
    }
}

fn plain_caption(plan: &Plan, node: NodesRow) -> bool {
    if node.node_type != NodeType::Text as u8 || !node.handlers.is_empty() || node.bindings.len != 1
    {
        return false;
    }
    let b = plan.binding(node.bindings.iter().next().unwrap());
    b.kind == BindingKind::Prop
        && b.id == PropId::Text as u16
        && direct(plan.code(b.expr), Opcode::Str)
            .map(|i| plan.str(exact_plan::StrId(i)))
            .is_some_and(|s| !s.trim().is_empty() && !s.contains(['\0', '\n', '\r']))
}

/// The press action of a button, and whether the button belongs in the menu bar.
fn button_action(
    plan: &Plan,
    node: NodesRow,
    apps: bool,
) -> Result<(exact_plan::ActionsId, bool), String> {
    let mut button = false;
    let mut placement = None;
    let mut key = None;
    for id in node.bindings.iter() {
        let b = plan.binding(id);
        let code = plan.code(b.expr);
        let literal = direct(code, Opcode::Str).map(|i| plan.str(exact_plan::StrId(i)));
        if b.kind == BindingKind::Style {
            let is = |style: StyleId| b.id == style as u16;
            if (is(StyleId::Appearance) && literal == Some("auto"))
                || (is(StyleId::Display) && literal == Some("flex"))
                || (is(StyleId::BoxSizing) && literal == Some("border-box"))
                || ((is(StyleId::Width) || is(StyleId::Height))
                    && exact_plan::is_literal(plan, code))
            {
                continue;
            }
            return Err("use a native button with constant dimensions and default styling".into());
        }
        match PropId::from_wire(b.id) {
            Some(PropId::Type) if literal == Some("button") => button = true,
            Some(PropId::AccessibilityRole) if literal == Some("button") => (),
            // A document window has its own menus.
            Some(PropId::MenuPlacement | PropId::AccessibilityKeyShortcuts) if !apps => {
                return Err("use the apps runner for fixed form menus".into());
            }
            Some(PropId::MenuPlacement) if plan.regions.is_empty() => placement = Some(literal),
            Some(PropId::AccessibilityKeyShortcuts) => key = Some(literal.and_then(shortcut)),
            Some(PropId::Id | PropId::TestId) if literal.is_some() => (),
            _ => return Err("use a plain button with its caption as the accessible name".into()),
        }
    }
    let menu = placement
        .flatten()
        .is_some_and(|name| MENUS.contains(&name));
    if (placement.is_some() || key.is_some()) && (!menu || key == Some(None)) {
        return Err("use a standard Windows menu button with an optional Mod+letter".into());
    }
    if !button || node.handlers.len != 1 {
        return Err("use a button with one press action".into());
    }
    let handler = plan.handler(node.handlers.iter().next().unwrap());
    if handler.event != EventKind::Press
        || !handler.args.is_empty()
        || plan.action(handler.action).params.len != 0
    {
        return Err("use a button press action without arguments".into());
    }
    Ok((handler.action, menu))
}
