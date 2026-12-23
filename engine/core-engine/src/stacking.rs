//! Read the paint facts that determine a mounted row's stacking context.
use exact_core::scene_delta::{StringProperty, TextNode};
use exact_core::style_ir::Display;
use exact_core_plan::{
    paint::{Reader, Rotation},
    Site,
};
use exact_schema::{
    paint_order::{Own, Z_MAX},
    NodeType,
};

pub(super) use exact_scene::stacking::{Inputs, Stacking, Written};
pub(super) type Retained = exact_scene::stacking::Retained<exact_core::SlotId>;

/// A value-only edit preserves stacking if its declaration cannot change a paint fact
/// or the display that makes its children flex or grid items.
pub(super) fn can_change(plan: &exact_plan::Plan, site: Site) -> bool {
    use exact_plan::{BindingKind, NodesId};
    use exact_schema::{PropId as P, StyleId as S};
    const STYLES: [u16; 8] = [
        S::PositionType as u16,
        S::Display as u16,
        S::ZIndex as u16,
        S::Opacity as u16,
        S::TintColor as u16,
        S::Translate as u16,
        S::Scale as u16,
        S::Rotate as u16,
    ];
    const PROPS: [u16; 7] = [
        P::SemanticTag as u16,
        P::ImageSource as u16,
        P::Type as u16,
        P::ButtonStyle as u16,
        P::BackgroundMaterial as u16,
        P::Disabled as u16,
        P::Popover as u16,
    ];
    if site.declaration == exact_core_plan::lists::VIEW {
        return false;
    }
    plan.node(NodesId(site.declaration))
        .bindings
        .iter()
        .any(|id| {
            let b = plan.binding(id);
            let list = match b.kind {
                BindingKind::Style => STYLES.as_slice(),
                BindingKind::Prop => PROPS.as_slice(),
            };
            list.contains(&b.id) && exact_core_plan::literal_value(plan, &b).is_none()
        })
}

/// True if a direct child's stacking depends on whether its parent is a flex/grid container.
pub(super) fn child_reads_item(core: &Reader<'_>, row: &TextNode, site: Site) -> bool {
    !row.layout.is_some_and(|l| l.relative)
        && core
            .paint(site.declaration, row, [0.; 2])
            .is_some_and(|p| p.z_index.is_some())
}

pub(super) fn read(core: &Reader<'_>, row: &TextNode, site: Site, button: bool) -> Inputs {
    let layout = row.layout;
    let positioned = layout.is_some_and(|l| l.relative);
    let item = layout
        .and_then(|l| l.parent)
        .and_then(|p| core.reader().get(p))
        .and_then(|parent| parent.layout)
        .is_some_and(|p| matches!(p.display, Display::Flex | Display::Grid));
    let paint = core.paint(site.declaration, row, [0.; 2]);
    let kind = NodeType::from_wire(site.node_type);
    let tint = paint.as_ref().is_some_and(|p| p.tint.is_some());
    let symbol = row
        .properties
        .string(StringProperty::ImageSource)
        .is_some_and(|s| s.starts_with("symbol:"));
    let z = paint
        .as_ref()
        .and_then(|p| p.z_index)
        .filter(|_| positioned || item)
        .map(|z| z.clamp(-Z_MAX, Z_MAX));
    let authored = z.is_some()
        || layout.is_some_and(|l| l.sticky())
        || paint.as_ref().is_some_and(|p| {
            p.opacity.is_some_and(|v| v < 1.)
                || p.translate.is_some()
                || p.scale.is_some()
                || matches!(p.rotation, Some(Rotation::Axis(..)))
        });
    let carried = row.properties.carried();
    let has_material = carried.as_deref().is_some_and(|c| {
        matches!(
            c.get(exact_schema::PropId::BackgroundMaterial as u16),
            Some(exact_core::scene_delta::columns::Value::Str(s))
                if s.with_str(|w| exact_schema::MATERIALS.contains(&w))
        )
    });
    let host_policy = button
        || has_material
        || kind == Some(NodeType::Canvas)
        || kind == Some(NodeType::Image) && (tint || symbol);
    // Closing a popover leaves it outside sibling order until its binding becomes none.
    let outside = exact_schema::outside_paint_order!(
        kind,
        row.properties.string(StringProperty::SemanticTag),
        carried.is_some_and(|c| c.get(exact_schema::PropId::Popover as u16).is_some()),
    );
    let own = if outside {
        Own {
            outside: true,
            ..Own::default()
        }
    } else {
        Own {
            positioned,
            z,
            stacks: authored || host_policy,
            policy: host_policy && !authored,
            outside,
        }
    };
    Inputs(
        own,
        layout.is_some_and(|l| matches!(l.display, Display::Flex | Display::Grid)),
    )
}
