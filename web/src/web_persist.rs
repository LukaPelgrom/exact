//! Opt-in Web Storage persistence for root `state ... persist` slots (`LLP 1116` D5).
//!
//! Emits zero bytes on plans with no `slot.persist` (`P9`), decodes stored values fail-closed
//! against each slot's declared scalar/option/list type (falling back to the slot initializer on
//! malformed or type-mismatched storage), and writes only after a turn commits (`P13`).
use crate::{census::Census, plan::Plan};
use exact_kernel_style::PropId;
use exact_plan::{TypeKind, TypesId};

#[path = "web_settings.rs"]
mod settings;
pub(crate) use settings::{runtime, Settings};

/// Root persisted slot `(reached_index, plan_slot_id)` pairs eligible for Web Storage.
pub(crate) fn eligible_slots(plan: &Plan, census: &Census, reached: &[u32]) -> Vec<(usize, u32)> {
    if !standalone(plan, census) {
        return Vec::new();
    }
    reached
        .iter()
        .enumerate()
        .filter_map(|(i, &id)| persisted_root(plan, id).then_some((i, id)))
        .collect()
}

fn standalone(plan: &Plan, census: &Census) -> bool {
    census.embed.is_none() && census.fragment.is_none() && plan.facts.cold_region.is_none()
}

fn persisted_root(plan: &Plan, id: u32) -> bool {
    let slot = &plan.slots[id as usize];
    slot.persist && slot.owner.is_none()
}

pub(crate) fn persisted_field(plan: &Plan, census: &Census, site: usize) -> bool {
    standalone(plan, census)
        && crate::projection::props::binding(plan, site, PropId::Value).is_some_and(|binding| {
            crate::derive::dependencies(plan, binding.expr)
                .into_iter()
                .any(|id| persisted_root(plan, id))
        })
}

/// Whether `plan` declares any root `state ... persist` slot.
pub(crate) fn has_persisted_slots(plan: &Plan) -> bool {
    plan.slots.iter().any(|s| s.persist && s.owner.is_none())
}

fn scalar_decoder(plan: &Plan, ty: TypesId) -> Option<String> {
    let row = plan.type_(ty);
    match row.kind {
        TypeKind::Bool => Some("(v=>typeof v==='boolean'?v:undefined)".into()),
        TypeKind::Number => Some("(v=>typeof v==='number'&&Number.isFinite(v)?v:undefined)".into()),
        TypeKind::String => {
            if !row.fields.is_empty() {
                let variants: Vec<String> = row
                    .fields
                    .iter()
                    .map(|fid| serde_json::to_string(plan.str(plan.field(fid).name)).unwrap())
                    .collect();
                Some(format!(
                    "(v=>typeof v==='string'&&[{}].includes(v)?v:undefined)",
                    variants.join(",")
                ))
            } else {
                Some("(v=>typeof v==='string'?v:undefined)".into())
            }
        }
        _ => None,
    }
}

fn slot_decoder(plan: &Plan, ty: TypesId) -> Option<String> {
    if let Some(d) = scalar_decoder(plan, ty) {
        return Some(d);
    }
    let row = plan.type_(ty);
    match row.kind {
        TypeKind::Option => {
            let inner = scalar_decoder(plan, row.elem?)?;
            Some(format!("(v=>v===null?null:{inner}(v))"))
        }
        TypeKind::List => {
            let inner = scalar_decoder(plan, row.elem?)?;
            let bound = plan
                .list_maximum(ty)
                .map(|n| format!("v.length<={n}&&"))
                .unwrap_or_default();
            Some(format!(
                "(v=>Array.isArray(v)&&{bound}v.every(x=>{inner}(x)!==undefined)?v:undefined)"
            ))
        }
        _ => None,
    }
}

/// Wrap a slot initializer expression with `persistHydrate(...)` when `reached_i` is persisted.
pub(crate) fn wrap_init(persisted: &[(usize, u32)], reached_i: usize, init: String) -> String {
    if persisted.iter().any(|&(ri, _)| ri == reached_i) {
        format!("persistHydrate({reached_i},{init})")
    } else {
        init
    }
}

/// Save persisted slots at the outer commit marker. A nested blur can still roll back
/// if the browser refuses the enclosing history write.
pub(crate) fn wire_commit(has_persisted: bool, template: &str) -> Result<String, String> {
    let save = if has_persisted { "persistSave();" } else { "" };
    crate::active::events::replace_once(template, "/*persist.commit*/", save)
}
