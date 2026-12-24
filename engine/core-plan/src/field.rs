use crate::{catalog::ROLES, support::Field, vocab::StyleId};
use alloc::{
    format,
    string::{String, ToString},
    vec::Vec,
};
use exact_core::{CoreFault, SlotId, Turn};
use exact_plan::{BindingsId, Plan, Value};

/// Publish a bound field's value on a node. A value of another kind refuses its own write
/// and nothing else: the property is unset, as the current engine unsets it, and the
/// journal given has its line. A carried column is written by the columns' link, which
/// only a product whose plan sets one gives, and its line is read from the turn's writes.
#[inline(never)]
pub(super) fn publish<const SELECT: u32>(
    plan: &Plan,
    columns: Option<&'static crate::ColumnLink>,
    field: Field,
    turn: &mut Turn<'_>,
    names: &mut exact_core::scene_names::Names,
    id: SlotId,
    value: Option<&Value>,
    journal: Option<&mut Vec<String>>,
) -> Result<(), CoreFault> {
    use exact_core::scene_delta::{Operand, StringProperty};
    if let Field::Column(column, kind) = field {
        if SELECT & crate::CARRIED == 0 {
            return Err(CoreFault::InvalidPlan);
        }
        let link = columns.ok_or(CoreFault::InvalidPlan)?;
        return (link.publish)(link.store, turn, id, column, kind, value).map(drop);
    }
    let formatted;
    let string = matches!(field, Field::String(_) | Field::Role);
    let scalar = |v: &Value| matches!(v, Value::Number(_)) || v.as_str().is_some();
    // A whole heading outside the scene's range must still refuse the turn.
    let invalid = |v: &Value| (string && !scalar(v)) || (field == Field::Heading && !whole(v));
    let value = match value {
        Some(Value::Number(n)) if field == Field::Heading && valid_level(*n) => {
            Some(Operand::Level(*n as u32))
        }
        Some(v) if invalid(v) => {
            if let Some(journal) = journal {
                let name = crate::support::named(field).unwrap_or("property");
                journal.push(format!("invalid {name} value; unset"));
            }
            None
        }
        Some(Value::Option(None)) if matches!(field, Field::Style(..) | Field::Border { .. }) => {
            None
        }
        Some(Value::Bool(b)) => Some(Operand::Bool(*b)),
        Some(Value::Number(n)) if field == Field::String(StringProperty::Value) => {
            formatted = if *n == 0.0 { "0".into() } else { n.to_string() };
            Some(Operand::Text(&formatted))
        }
        Some(Value::Number(n)) => Some(Operand::Number(*n)),
        Some(v) => Some(Operand::Text(v.as_str().ok_or(CoreFault::TypeMismatch)?)),
        None => None,
    };
    // A literal arrives resolved. A computed token still names a plan row.
    let symbol = match (field, value) {
        (Field::String(StringProperty::ImageSource), Some(Operand::Text(src)))
            if crate::IMAGE_NODES || SELECT & crate::IMAGES != 0 =>
        {
            crate::icons::resolve_source(plan, src)
        }
        _ => None,
    };
    let value = symbol.as_deref().map(Operand::Text).or(value);
    if SELECT & crate::STYLE_MASK != 0 {
        field.publish(turn, names, id, value, ROLES)
    } else {
        field.publish_selected::<false>(turn, names, id, value, ROLES)
    }?;
    #[cfg(exact_native)]
    if field == Field::String(StringProperty::SemanticTag) {
        turn.dialog_block(id, matches!(value, Some(Operand::Text("dialog"))))?;
    }
    Ok(())
}

fn whole(value: &Value) -> bool {
    let in_bits = |n: f64| n >= i64::MIN as f64 && n < -(i64::MIN as f64);
    matches!(value, Value::Number(n) if n.is_finite() && crate::vocab::f64_fract_is_zero(*n) && in_bits(*n))
}

/// Whether a literal level is one the scene's row holds.
pub(super) fn valid_level(n: f64) -> bool {
    let [min, max] = crate::catalog::HEADING_LEVEL;
    crate::vocab::f64_fract_is_zero(n) && (f64::from(min)..=f64::from(max)).contains(&n)
}

/// The row and its slot can disappear on rollback. Keep only the binding in the immutable plan.
pub(super) type RefusedStyle = core::cell::Cell<Option<BindingsId>>;

/// Identify the authored field without disclosing the runtime value.
#[cold]
pub fn style_refusal(plan: &Plan, binding: u32) -> String {
    let b = plan.binding(BindingsId(binding));
    let name = crate::catalog::name(crate::catalog::STYLES, b.id)
        .unwrap_or("style")
        .replace('_', "-");
    let target = plan
        .nodes
        .iter()
        .find(|n| (n.bindings.start..n.bindings.start + n.bindings.len).contains(&binding))
        .and_then(|n| crate::sites::literal_prop(plan, &n, crate::vocab::PropId::TestId))
        .map(|id| format!(" on testId {:?}", plan.str(id)))
        .unwrap_or_default();
    format!("Invalid `{name}` binding {binding}{target}. Check the computed value and its units.")
}

/// Each row uses the same selected publisher and the same column store as its parent.
pub(super) fn repeated<'a, const SELECT: u32>(
    plan: &'a Plan,
    columns: Option<&'static crate::ColumnLink>,
    styles: Option<&'a dyn crate::baked::Operands>,
    theme: Option<&'a crate::theme::SessionTheme>,
    descriptions: Option<&'static crate::regions::DescriptionMargins>,
    refused: &'a RefusedStyle,
) -> impl Fn(Field, &mut Turn<'_>, SlotId, Option<&Value>) -> Result<(), CoreFault> + Copy + 'a {
    let paint = styles.and_then(|s| s.paint());
    let sheet_headers = crate::baked::sheet_headers::<SELECT>(styles);
    let descriptions = descriptions.filter(|_| SELECT & crate::PROPERTY_WORDS != 0);
    move |field, turn, node, value| {
        if let Field::String(exact_core::scene_delta::StringProperty::SemanticTag) = field {
            if let Some(link) = descriptions {
                (link.mount)(plan, turn, node, value)?;
            }
            if let Some(headers) = sheet_headers {
                let id = turn.declaration(node).ok_or(CoreFault::InvalidPlan)?;
                if let Some(style) = headers(id) {
                    turn.set_layout_style(node, style)?;
                }
            }
        }
        #[cfg(any(test, exact_android_diagnostics))]
        let note = |decl, ordinal| {
            let ids = plan.node(exact_plan::NodesId(decl)).bindings;
            refused.set(ids.iter().find(|&id| {
                let b = plan.binding(id);
                b.kind == exact_plan::BindingKind::Style && b.id == ordinal
            }));
        };
        // Keep token names in the row so a later design can resolve the same choice.
        let resolved = theme.and_then(|t| t.resolve(plan, field, value?));
        let value = resolved.as_ref().or(value);
        if let Field::HostStyle(style_id) = field {
            let none = Value::Option(None);
            let val = value.unwrap_or(&none);
            let decl = turn.declaration(node).ok_or(CoreFault::InvalidPlan)?;
            let paint = paint.ok_or(CoreFault::InvalidPlan)?;
            let result = paint.publish_host_style(plan, decl, style_id, val, turn, node);
            #[cfg(any(test, exact_android_diagnostics))]
            if unreadable(field, result) {
                note(decl, style_id);
            }
            return result;
        }
        let mut names = Default::default();
        let result = publish::<SELECT>(plan, columns, field, turn, &mut names, node, value, None);
        if let (Err(CoreFault::MalformedStyle), Field::Style(prop, written)) = (result, field) {
            if let Some(d) = turn.declaration(node) {
                let range = plan.node(exact_plan::NodesId(d)).bindings;
                let binding = crate::baked::style_binding(plan, range, prop, written);
                refused.set(binding.map(|(id, _)| id));
            }
        }
        #[cfg(any(test, exact_android_diagnostics))]
        if let Err(CoreFault::MalformedStyle | CoreFault::InvalidPlan) = result {
            if let (Field::Border { ordinal, .. }, Some(d)) = (field, turn.declaration(node)) {
                note(d, ordinal);
            }
        }
        result
    }
}

pub(super) fn unreadable(field: Field, result: Result<(), CoreFault>) -> bool {
    use StyleId::{Animation, BackgroundImage, ZIndex};
    let host = |id: StyleId| Field::HostStyle(id as u16);
    cfg!(any(test, exact_android_diagnostics))
        && result == Err(CoreFault::InvalidPlan)
        && ([host(Animation), host(BackgroundImage), host(ZIndex)].contains(&field)
            || matches!(field, Field::Style(p, _) if p.border_width_side().is_some()))
}
