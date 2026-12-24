use super::{BindingKind, Plan};
use crate::sites::{node_bindings, BindingKey};
use exact_core::scene_delta::{columns::Value, Properties};
use exact_core::{style_ir::literal, CoreSession, SlotId};
use exact_core_eval::native_props::string_property;
use exact_scene::{
    field_capitalization as capitalization, field_keyboard as keyboard,
    field_returnkey as return_key, ControllerMargins, FieldHints, ScrollPolicy, Side, Sides,
    SnapArea, SnapPort, SystemBars, ViewMargins, ViewportFit,
};
use exact_schema::{NodeType, PropId};

pub(super) fn check<const MASK: u8, const POPOVERS: bool>(
    plan: &Plan,
    sheet_host: crate::AdmissionHost,
    admission: &mut crate::Admission,
) {
    let mut targets = None;
    for node in plan.nodes.iter() {
        for binding in node_bindings(plan, &node).filter(|b| b.kind == BindingKind::Prop) {
            let validate: fn(&str) -> bool = match PropId::from_wire(binding.id) {
                Some(prop @ (PropId::Command | PropId::Commandfor))
                    if MASK & super::DIALOG_PART != 0 =>
                {
                    let valid = if prop == PropId::Command {
                        crate::code::word_domain::<true>(plan, &binding, |s| {
                            (POPOVERS || cfg!(exact_host_appkit) || !super::is_popover_command(s))
                                && exact_scene::native_command(s).is_ok()
                        })
                    } else {
                        let resolved = targets.get_or_insert_with(|| DeclaredTargets::new(plan));
                        resolved.accepts(plan, &binding)
                    };
                    if !valid {
                        *admission
                            .missing
                            .entry(crate::binding_name(&binding))
                            .or_default() += 1;
                    }
                    continue;
                }
                Some(PropId::ViewportFit) if MASK & super::VIEWPORT != 0 => {
                    |s| viewport_cover(s).is_ok()
                }
                Some(PropId::NavigationDetent | PropId::NavigationGrabber)
                    if MASK & super::DIALOG != 0 =>
                {
                    super::check_sheet(plan, &node, &binding, sheet_host, admission);
                    continue;
                }
                Some(PropId::Closedby) if MASK & super::DIALOG != 0 => {
                    |s| closedby_value(s).is_ok()
                }
                Some(PropId::AlertPart) if MASK & super::DIALOG_PART != 0 => {
                    |s| part_value(s).is_ok()
                }
                _ if MASK & super::FIELD == 0 || node.node_type != NodeType::TextInput as u8 => {
                    continue;
                }
                Some(PropId::InputMode) => |s| keyboard(&s.to_ascii_lowercase()).is_ok(),
                Some(PropId::EnterKeyHint) => |s| return_key(&s.to_ascii_lowercase()).is_ok(),
                Some(PropId::Autocapitalize)
                    if crate::sites::literal_prop(plan, &node, PropId::Type).is_some_and(
                        |id| ignores_capitalization(&plan.str(id).to_ascii_lowercase()),
                    ) =>
                {
                    // Special fields ignore the spelling, but numbers are not keywords.
                    |_| true
                }
                Some(PropId::Autocapitalize) => |s| capitalization(&s.to_ascii_lowercase()).is_ok(),
                Some(PropId::Autocomplete) => |s| autocomplete(s).is_ok(),
                _ => continue,
            };
            if !crate::code::word_domain::<true>(plan, &binding, validate) {
                admission.count(format!("value.{}", crate::binding_name(&binding)), 1, false);
            }
        }
    }
}

#[derive(Default)]
struct DeclaredTargets {
    literal: super::CommandTargets,
    dynamic: Vec<exact_plan::BindingsRow>,
}

impl DeclaredTargets {
    fn new(plan: &Plan) -> Self {
        let mut targets = Self::default();
        for (index, node) in plan.nodes.iter().enumerate() {
            let binding = node_bindings(plan, &node)
                .filter(|b| b.is_prop(PropId::Id))
                .last();
            let Some(binding) = binding else { continue };
            if let Some(id) = crate::direct(&plan.code_at(binding.expr), super::Opcode::Str) {
                targets
                    .literal
                    .record(plan.str(exact_plan::StrId(id)).to_owned(), index as u32);
            } else {
                targets.dynamic.push(binding);
            }
        }
        targets
    }

    fn accepts(&self, plan: &Plan, binding: &exact_plan::BindingsRow) -> bool {
        let mut valid = true;
        if crate::code::closed_words(plan, binding, |target| {
            valid &= !target.is_empty() && self.has_target(plan, target);
        }) {
            valid
        } else {
            !self.dynamic.is_empty() || !self.literal.is_empty()
        }
    }

    fn has_target(&self, plan: &Plan, target: &str) -> bool {
        if self.literal.resolve(target).is_some() {
            return true;
        }
        self.dynamic.iter().any(|binding| {
            let mut found = false;
            let closed = crate::code::closed_words(plan, binding, |w| found |= w == target);
            found || !closed
        })
    }
}

pub type Viewport = fn(&Properties, u32, bool, &mut Sides) -> Result<(), String>;
#[cfg(exact_scene_admission)]
pub type Reader = fn(&Properties, u32, &mut Sides) -> Result<(), String>;
pub type Field = fn(&Properties, &str, &mut FieldHints) -> Result<(), String>;
pub type Effect = fn(u32, Option<f32>, Option<bool>, bool, &mut Sides);

pub type Dialog = fn(&Properties) -> Result<(u32, String, u32), String>;
pub type Part = fn(&Properties) -> Result<(Option<u32>, bool), String>;
pub type Snap =
    fn(&CoreSession, SlotId, u32, u8, [f32; 4], Option<(u32, u8, [f32; 2])>, &mut Sides);

pub(super) fn dialog(props: &Properties) -> Result<(u32, String, u32), String> {
    let closes = closedby_value(
        word(props, PropId::Closedby)?
            .as_deref()
            .unwrap_or("closerequest"),
    )?;
    let detents = word(props, PropId::NavigationDetent)?
        .filter(|s| !s.trim_matches(' ').is_empty())
        .unwrap_or_default();
    let grabber = word(props, PropId::NavigationGrabber)?;
    let grabber = super::grabber(grabber.as_deref().unwrap_or("auto"))
        .ok_or("navigationGrabber needs visible, hidden or auto")?;
    Ok((closes, detents, grabber))
}

fn closedby_value(value: &str) -> Result<u32, String> {
    match value {
        "none" => Ok(0),
        "closerequest" => Ok(1),
        "any" => Ok(2),
        other => Err(format!(
            "closedby `{other}` has no UIKit meaning; use none, closerequest or any"
        )),
    }
}

pub(super) fn part(props: &Properties) -> Result<(Option<u32>, bool), String> {
    let part = word(props, PropId::AlertPart)?
        .as_deref()
        .map(part_value)
        .transpose()?;
    Ok((part, props.flag(PropId::Destructive as u16) == Some(true)))
}

fn part_value(value: &str) -> Result<u32, String> {
    match value {
        "title" => Ok(1),
        "message" => Ok(2),
        "actions" => Ok(3),
        other => Err(format!(
            "alertPart `{other}` is unknown; use the compiler's alert parts"
        )),
    }
}

fn word(props: &Properties, key: PropId) -> Result<Option<String>, String> {
    match props.carried().and_then(|set| set.get(key as u16).cloned()) {
        Some(Value::Str(word)) => word.try_string().map(Some).map_err(|e| format!("{e:?}")),
        _ => Ok(None),
    }
}

fn ignores_capitalization(ty: &str) -> bool {
    matches!(ty, "email" | "url" | "password")
}

pub(super) fn field(props: &Properties, ty: &str, row: &mut FieldHints) -> Result<(), String> {
    let read = |id| word(props, id);
    #[cfg(any(not(exact_core_product), exact_field_length))]
    if let Some(Value::Int(n)) = props
        .carried()
        .as_ref()
        .and_then(|set| set.get(PropId::Maxlength as u16))
    {
        if let Some(limit) = exact_schema::control::text_maxlength(ty, *n) {
            row.max_length_plus_one = limit.min(i32::MAX as usize) as u32 + 1;
        }
    }
    row.markdown = if read(PropId::Markup)?.as_deref() == Some("markdown") {
        let data = read(PropId::Dataset)?.unwrap_or_default();
        let paragraphs = string_property(&data, "markdown-paragraphs");
        1 + u32::from(paragraphs.as_deref() == Some("true"))
    } else {
        0
    };
    row.multiple = u32::from(ty == "email" && props.flag(PropId::Multiple as u16) == Some(true));
    let hint = |id, current, parse: fn(&str) -> Result<u32, String>| {
        read(id)?.map_or(Ok(current), |s| parse(&s.to_ascii_lowercase()))
    };
    if !ignores_capitalization(ty) {
        row.capitalization = hint(PropId::Autocapitalize, row.capitalization, capitalization)?;
    }
    row.keyboard = hint(PropId::InputMode, row.keyboard, keyboard)?;
    row.returnkey = hint(PropId::EnterKeyHint, row.returnkey, return_key)?;
    if let Some(value) = read(PropId::Autocomplete)? {
        let (content, off) = autocomplete(&value)?;
        row.content = content.unwrap_or(row.content);
        row.spelling_off = off.into();
        row.correction_off |= u32::from(off);
    }
    row.correction_off |= u32::from(read(PropId::Autocorrect)?.as_deref() == Some("off"));
    row.spelling_off |= u32::from(read(PropId::Spellcheck)?.as_deref() == Some("false"));
    let off = |prop: PropId| u32::from(props.flag(prop as u16) == Some(false));
    row.substitutions_off = off(PropId::SmartQuotes)
        | off(PropId::SmartDashes) << 1
        | off(PropId::TextReplacement) << 2;
    Ok(())
}

fn autocomplete(value: &str) -> Result<(Option<u32>, bool), String> {
    let lower = value.to_ascii_lowercase();
    let mut tokens: Vec<_> = lower.split_ascii_whitespace().collect();
    let off = tokens == ["off"];
    if tokens.last() == Some(&"webauthn") {
        tokens.pop();
    }
    let content = tokens.pop().unwrap_or("on");
    if (matches!(content, "tel" | "email" | "impp") || content.starts_with("tel-"))
        && tokens
            .last()
            .is_some_and(|t| matches!(*t, "home" | "work" | "mobile" | "fax" | "pager"))
    {
        tokens.pop();
    }
    if tokens
        .last()
        .is_some_and(|t| matches!(*t, "shipping" | "billing"))
    {
        tokens.pop();
    }
    if tokens
        .last()
        .is_some_and(|t| t.starts_with("section-") && t.len() > 8)
    {
        tokens.pop();
    }
    if !tokens.is_empty() {
        return Err(format!(
            "autocomplete `{value}` has invalid HTML autofill tokens; use one field token after its section and address/contact qualifiers"
        ));
    }
    let content = (content != "on")
        .then(|| exact_scene::field_content(content))
        .transpose()?;
    Ok((content, off))
}

pub(super) fn viewport(
    props: &Properties,
    node: u32,
    root: bool,
    sides: &mut Sides,
) -> Result<(), String> {
    if let Some(value) = word(props, PropId::ViewportFit)? {
        let cover = viewport_cover(&value)?;
        if root {
            let row = ViewportFit::new(node, cover);
            ViewportFit::of_mut(sides).insert(row.key(), (row, String::new()));
        }
    }
    if let Some(set) = props.carried() {
        // Skip inset declarations for the common case without native inset overrides.
        let last = set.rows().last().map_or(0, |(key, _)| *key);
        if last >= PropId::ScrollInsetAdjustment as u16 {
            use exact_schema::safe_area::{
                inset_value, InsetValue, MARGIN_PROPERTIES, SCROLL_PROPERTIES,
            };
            let read = |key: PropId| {
                let Value::Str(text) = set.get(key as u16)? else {
                    return None;
                };
                text.with_str(|value| inset_value(key, value))
            };
            let choice = |value| match value {
                Some(InsetValue::Policy(n)) => n,
                _ => 0,
            };
            let edges = |value| match value {
                Some(InsetValue::Edges(edges)) => edges,
                _ => [0.; 4],
            };
            if let Some(value) = read(PropId::RespectsSystemMinimumLayoutMargins) {
                let row = ControllerMargins::new(node, choice(Some(value)));
                ControllerMargins::of_mut(sides).insert(row.key(), (row, String::new()));
            }
            if last >= PropId::LayoutMargins as u16 {
                let values = MARGIN_PROPERTIES.map(read);
                // Keep a declared unset on the view tier. UIKit's getters
                // already include the safe area after attachment.
                if values.iter().any(Option::is_some) {
                    let [physical, directional, preserve, safe] = values;
                    let (mode, margins) = match (physical, directional) {
                        (Some(InsetValue::Edges(v)), _) => (1, v),
                        (_, Some(InsetValue::Edges(v))) => (2, v),
                        _ => (0, [0.; 4]),
                    };
                    let [top, first, bottom, second] = margins;
                    let row = ViewMargins::new(
                        node,
                        mode,
                        choice(preserve),
                        choice(safe),
                        top,
                        first,
                        bottom,
                        second,
                    );
                    ViewMargins::of_mut(sides).insert(row.key(), (row, String::new()));
                }
            }
            let values = SCROLL_PROPERTIES.map(|key| read(key).filter(|v| *v != InsetValue::Unset));
            if values.iter().any(Option::is_some) {
                let [mode, indicators, content, vertical, horizontal] = values;
                let [ct, cr, cb, cl] = edges(content);
                let [vt, vr, vb, vl] = edges(vertical);
                let [ht, hr, hb, hl] = edges(horizontal);
                let row = ScrollPolicy::new(
                    node,
                    choice(mode),
                    choice(indicators),
                    ct,
                    cr,
                    cb,
                    cl,
                    vt,
                    vr,
                    vb,
                    vl,
                    ht,
                    hr,
                    hb,
                    hl,
                );
                ScrollPolicy::of_mut(sides).insert(row.key(), (row, String::new()));
            }
        }
        let code = |key: PropId, choices: &[&str]| {
            let Some(Value::Str(text)) = set.get(key as u16) else {
                return 0;
            };
            text.with_str(|s| {
                choices
                    .iter()
                    .position(|&v| s == v)
                    .map_or(0, |i| i as u32 + 1)
            })
        };
        let style = code(
            PropId::StatusBarStyle,
            &["auto", "light-content", "dark-content"],
        );
        let visibility = match set.get(PropId::SystemBarsHidden as u16) {
            Some(Value::Bool(false)) => 1,
            Some(Value::Bool(true)) => 2,
            _ => 0,
        };
        if style != 0 || visibility != 0 {
            let fade = code(PropId::StatusBarAnimation, &["fade"]);
            let row = SystemBars::new(node, style, visibility, fade);
            SystemBars::of_mut(sides).insert(row.key(), (row, String::new()));
        }
    }
    Ok(())
}

fn viewport_cover(value: &str) -> Result<u32, String> {
    match value {
        "cover" => Ok(1),
        "auto" | "contain" => Ok(0),
        _ => Err(format!(
            "viewport-fit `{value}` is unknown; use auto, contain or cover"
        )),
    }
}

#[cfg(exact_scene_admission)]
pub(super) fn title(props: &Properties, node: u32, sides: &mut Sides) -> Result<(), String> {
    if let Some(title) = word(props, PropId::HeadTitle)? {
        let row = exact_scene::DocumentTitle::new(node);
        exact_scene::DocumentTitle::of_mut(sides).insert(row.key(), (row, title));
    }
    Ok(())
}

pub(super) fn effect(
    node: u32,
    opacity: Option<f32>,
    interactive: Option<bool>,
    styled: bool,
    sides: &mut Sides,
) {
    if opacity.is_some() || interactive.is_some() || styled {
        let row = exact_scene::Effect::new(
            node,
            opacity.unwrap_or(1.),
            interactive.unwrap_or(true).into(),
            styled.into(),
        );
        exact_scene::Effect::of_mut(sides).insert(row.key(), (row, String::new()));
    }
}

pub(super) fn snap(
    core: &CoreSession,
    slot: SlotId,
    node: u32,
    snap: u8,
    frame: [f32; 4],
    port: Option<(u32, u8, [f32; 2])>,
    sides: &mut Sides,
) {
    let (x, y, mandatory) = literal::scroll_snap_type_axes(snap);
    if x || y {
        let [top, right, bottom, left] =
            super::scroll_edges(core, slot, false).map(|v| v as f32 / 64.);
        let row = SnapPort::new(
            node,
            u32::from(x) | u32::from(y) << 1,
            u32::from(mandatory),
            top,
            right,
            bottom,
            left,
        );
        SnapPort::of_mut(sides).insert(row.key(), (row, String::new()));
    }
    let align = snap >> 4;
    if align == 0 {
        return;
    }
    let Some((owner, owner_type, [dx, dy])) = port else {
        return;
    };
    let (px, py, _) = literal::scroll_snap_type_axes(owner_type);
    let axis = |enabled: bool, vertical: bool| {
        if enabled {
            u32::from(literal::scroll_snap_align_along(align, vertical))
        } else {
            0
        }
    };
    let (x_align, y_align) = (axis(px, false), axis(py, true));
    if x_align != 0 || y_align != 0 {
        let [top, right, bottom, left] =
            super::scroll_edges(core, slot, true).map(|v| v as f32 / 64.);
        let row = SnapArea::new(
            node,
            owner,
            u32::from(snap & literal::SNAP_STOP_ALWAYS != 0),
            x_align,
            y_align,
            dx - left,
            dy - top,
            (frame[2] + left + right).max(0.),
            (frame[3] + top + bottom).max(0.),
        );
        SnapArea::of_mut(sides).insert(row.key(), (row, String::new()));
    }
}
