//! Decoded immutable records retain their identity and their parsed fields.
use crate::{active::events::replace_once, control_emission::choose, plan::Plan};
use exact_plan::{bytecode::is_literal, Opcode, ResourcesId, ResourcesRow, TypeKind};

/// Whether the page keeps the records of an answer that did not change. A cache compares its inputs
/// by content, and equal records compare at once only when they are the same objects.
fn retained(plan: &Plan) -> bool {
    let facts = &plan.facts;
    !plan.resources.is_empty() && crate::expr::Helper::Parsed.needed(plan)
        || (facts.binding_graph.get() || facts.derive_cache.get()) && repeats(plan, |_| true)
}

/// Whether a resource that `reads` takes can get another answer with the same records.
pub(crate) fn repeats(plan: &Plan, reads: impl Fn(&ResourcesRow) -> bool) -> bool {
    let mut refreshed = std::collections::BTreeSet::new();
    for action in plan.actions.iter() {
        refreshed.extend(crate::active::access(plan, action.body, Opcode::Refresh));
    }
    refreshed.extend(plan.mutation_refreshes.iter().map(|row| row.resource.0));
    (0..).zip(plan.resources.iter()).any(|(id, resource)| {
        reads(resource)
            && has_records(plan, resource)
            && !crate::resource::sources::platform(plan, resource)
            && !crate::world::resource(plan, resource)
            && plan.pagination(ResourcesId(id)).is_none()
            && (refreshed.contains(&id)
                || resource.keep
                || crate::active::resource_inputs(plan, resource).any(|input| {
                    !is_literal(plan, plan.code(input))
                        && crate::bindings::fixed_value(plan, input).is_none()
                }))
    })
}

/// Whether one answer is a list or a record. A resource with `each` gets an answer per item.
fn has_records(plan: &Plan, resource: &ResourcesRow) -> bool {
    crate::resource::sources::family_member(plan, resource).is_ok_and(|member| {
        let answer = plan.type_(member.ty);
        let kind = match (answer.kind, answer.elem) {
            (TypeKind::Option, Some(some)) => plan.type_(some).kind,
            (kind, _) => kind,
        };
        matches!(kind, TypeKind::List | TypeKind::Record)
    })
}

pub(crate) fn wire(plan: &Plan, source: String, transaction: bool) -> Result<String, String> {
    // The emitter of an app's own reads runs later, when more helpers are known.
    let retained = retained(plan);
    plan.facts.keeps_records.set(retained);
    if !retained {
        return Ok(source);
    }
    let (from, to) = if transaction {
        (
            "row.decode(parsed)",
            // A paginated resource would copy its pages to answer `value`.
            choose(
                plan.resource_pages.is_empty(),
                "$retain(row.value,row.decode(parsed))",
                "$retain(row.chunks?0:row.value,row.decode(parsed))",
            ),
        )
    } else {
        (
            "value=resource.decode(parsed)",
            "value=$retain(resource.value,resource.decode(parsed))",
        )
    };
    Ok(format!(
        "{}{}",
        include_str!("number-retain.js"),
        replace_once(&source, from, to)?
    ))
}
#[cfg(test)]
#[path = "number_rows_tests.rs"]
mod tests;
