//! Project the scene's sibling ranks from the same stacking rules the current engine uses.
use alloc::collections::BTreeMap;
use exact_core::scene_delta::{StringProperty, TextNode};
use exact_core::style_ir::Display;
use exact_core_plan::{
    paint::{Reader, Rotation},
    Site,
};
use exact_scene::{PaintOrder, Side, Tables};
use exact_schema::{
    paint_order::{contribution, decide, rank, Child, Own, Potentials, Z_MAX},
    NodeType,
};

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

#[derive(Default)]
pub(super) struct Stacking(Vec<(Own, Potentials)>);

/// The row's contribution to its parent's stacking and whether its children are items.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Inputs(Own, bool);

impl Inputs {
    pub fn has_effect(self) -> bool {
        self.0 != Own::default()
    }

    pub fn own_eq(self, other: Self) -> bool {
        self.0 == other.0
    }

    /// True if a direct child's stacking depends on whether its parent is a flex/grid container.
    pub fn child_reads_item(core: &Reader<'_>, row: &TextNode, site: Site) -> bool {
        !row.layout.is_some_and(|l| l.relative)
            && core
                .paint(site.declaration, row, [0.; 2])
                .is_some_and(|p| p.z_index.is_some())
    }

    pub fn read(core: &Reader<'_>, row: &TextNode, site: Site, button: bool) -> Self {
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
            || paint
                .as_ref()
                .and_then(|p| p.opacity)
                .is_some_and(|v| v < 1.)
            || paint.as_ref().is_some_and(|p| {
                p.translate.is_some()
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
        let outside = kind.is_some_and(|k| k.is_metadata() || k.is_svg_element())
            || row
                .properties
                .string(StringProperty::SemanticTag)
                .is_some_and(|s| s == "dialog")
            || carried.is_some_and(|c| c.get(exact_schema::PropId::Popover as u16).is_some());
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
        Self(
            own,
            layout.is_some_and(|l| matches!(l.display, Display::Flex | Display::Grid)),
        )
    }
}

impl Stacking {
    pub fn with_capacity(cap: usize) -> Self {
        Self(Vec::with_capacity(cap))
    }

    pub fn visit(&mut self, inputs: Inputs) {
        self.0.push((inputs.0, Potentials::default()));
    }

    pub fn publish(mut self, tables: &mut Tables, core: &Reader<'_>) {
        let rows = PaintOrder::of_mut(&mut tables.sides);
        rows.clear();
        debug_assert_eq!(self.0.len(), tables.items.len());
        // In reverse preorder, each finished subtree leaves one record at the
        // front of the processed suffix. The next parent's children are contiguous
        // in sibling order, even when their host numbers are sparse or reused.
        let mut first = self.0.len();
        for (index, item) in tables.items.iter().enumerate().rev() {
            if item.children.is_empty() {
                first -= 1;
                self.0[first] = self.0[index];
                continue;
            }
            let end = first + item.children.len();
            let children = &self.0[first..end];
            let mut pot = Potentials::default();
            for ((&node, &(own, potentials)), isolated) in
                item.children.iter().zip(children).zip(decide(children))
            {
                let rank = rank(&own, isolated);
                if rank != 0 || isolated || own.policy {
                    let row = PaintOrder::new(node, rank, isolated.into(), own.policy.into());
                    rows.insert(row.key(), (row, String::new()));
                }
                let exports = contribution(&Child {
                    own,
                    isolated,
                    potentials,
                });
                pot.z |= exports.z;
                pot.level0 |= exports.level0;
            }
            first = end - 1;
            self.0[first] = (self.0[index].0, pot);
            core.table_work()
                .count(|c| c.entries_compared += 2 * item.children.len() as u64);
        }
    }
}

/// The development count of stacking inputs written or copied into a retained map;
/// nothing in a release build.
#[cfg(debug_assertions)]
pub(super) type Written = alloc::rc::Rc<core::cell::Cell<u64>>;
#[cfg(not(debug_assertions))]
pub(super) type Written = ();

/// The stacking inputs a projection retains for rows whose declarations can change them.
/// Each entry inserted, and each entry a clone of the map copies, is counted as written.
#[derive(PartialEq)]
pub(super) struct Retained {
    inputs: BTreeMap<exact_core::SlotId, Inputs>,
    written: Written,
}

impl Retained {
    pub fn new(written: &Written) -> Self {
        Self {
            inputs: BTreeMap::new(),
            written: written.clone(),
        }
    }

    pub fn insert(&mut self, id: exact_core::SlotId, inputs: Inputs) {
        self.count(1);
        self.inputs.insert(id, inputs);
    }

    pub fn remove(&mut self, id: &exact_core::SlotId) {
        self.inputs.remove(id);
    }

    pub fn get(&self, id: &exact_core::SlotId) -> Option<&Inputs> {
        self.inputs.get(id)
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.inputs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.inputs.is_empty()
    }

    #[cfg_attr(not(debug_assertions), allow(unused_variables))]
    fn count(&self, entries: u64) {
        #[cfg(debug_assertions)]
        self.written.set(self.written.get() + entries);
    }
}

impl Clone for Retained {
    fn clone(&self) -> Self {
        self.count(self.inputs.len() as u64);
        Self {
            inputs: self.inputs.clone(),
            written: self.written.clone(),
        }
    }
}
