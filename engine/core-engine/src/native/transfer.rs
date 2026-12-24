//! The rows of what a control offers to a drag and what it accepts from a drop.
use super::{insert, EventKind, Properties, Sides, Site};
use crate::transfer::{drop_policy, offer, Offer};

pub(crate) fn publish_drop(node: u32, props: &Properties, sides: &mut Sides, preview: [u32; 3]) {
    let (mut kind, rejected) = match drop_policy(props) {
        Some(policy) => policy,
        None if preview != [0; 3] => Default::default(),
        None => return,
    };
    let [enter, over, leave] = preview;
    let row = exact_scene::DropTarget::new(node, kind.len() as u32, enter, over, leave);
    kind.push_str(&rejected);
    insert(sides, row, kind);
}

// Each native side owns one string. Byte boundaries keep fields independent
// even when a combining character starts the next representation.
pub(crate) fn publish_drag_offer(
    node: u32,
    props: &Properties,
    sides: &mut Sides,
    plan: &exact_core_plan::PlanRef,
    site: Site,
) -> Result<(), String> {
    if let Some(Offer {
        payload,
        plain_end,
        html_end,
        type_end,
        data_end,
        assets_end,
        pictures,
        ..
    }) = offer(props)?
    {
        let (mut start, mut end) = (0, 0);
        if site.declaration != exact_core_plan::lists::VIEW {
            let declaration = plan.node(exact_plan::NodesId(site.declaration));
            for id in declaration.handlers.iter() {
                match plan.handler(id).event {
                    EventKind::Dragstart => start = 1,
                    EventKind::Dragend => end = 1,
                    _ => {}
                }
            }
        }
        let lift = crate::transfer::lift(props).unwrap_or_default();
        let (inset, radius) = lift.shape.unwrap_or_default();
        insert(
            sides,
            exact_scene::DragOffer::new(
                node,
                plain_end,
                html_end,
                type_end,
                data_end,
                assets_end,
                u32::from(pictures),
                start,
                end,
                u32::from(lift.shape.is_some()),
                inset,
                radius,
                lift.background as u32,
            ),
            payload,
        );
    }
    Ok(())
}
