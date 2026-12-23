//! Stationary, stateless leaves with one translation expression. The stored
//! fields remain the materialized base until an ordinary render replaces them.
use super::*;
use crate::vocab::StyleId;
use exact_core::scene_delta::Positions;
use exact_core_regions::template::{LeafBinding, LeafBindingPlan};
use exact_scene::Host;

pub(super) struct Column {
    plan: LeafBindingPlan,
    pub(super) base: Positions,
    charges: Vec<usize>,
}

fn pixels(value: &Value) -> Option<[f32; 2]> {
    let (offset, percent, z) = crate::computed::parse_translate_parts_open(value.as_str()?)?;
    (percent == [0.; 2] && z == 0.).then_some(offset)
}

impl<const DATA: bool, const SELECT: u32> Session<DATA, SELECT> {
    pub fn settle_positions(&mut self) {
        self.core.settle_positions();
    }

    pub fn mount_positions(&mut self, scene: &exact_scene::Snapshot) -> Option<()> {
        let region = self.state.as_mut()?.region.as_mut()?;
        let rows = region.rows.as_ref()?.1.downcast_ref::<Rows>()?;
        if rows.column.is_some()
            || rows.width != Some(1)
            || rows.duplicates
            || region.windows().is_some()
        {
            return None;
        }
        let first = rows.kept.first()?.slots.first()?.slot;
        let decl = self.core.declaration(SlotId::initial(first))?;
        let forest = crate::links::forest(region.program::<SELECT>()).ok()?;
        let plan = forest.prepare_leaf_plan(rows.region, decl, &self.plan)?;
        let binding = plan
            .bindings
            .iter()
            .find(|b| b.field == Field::HostStyle(StyleId::Translate as u16))?;
        let translation = |b: &LeafBinding| matches!(b.field, Field::HostStyle(o) if crate::paint::translate_kind(o).is_some());
        if plan.primary_count != 1 || !plan.bindings.iter().all(translation) {
            return None;
        }
        let mut base = Vec::with_capacity(rows.kept.len());
        let mut charges = Vec::with_capacity(rows.kept.len());
        for (i, k) in rows.kept.iter().enumerate() {
            let slot = SlotId::initial(first + i as u32);
            let node = slot.slot + 1;
            if k.slots != [slot]
                || !k.nested.is_empty()
                || self.core.declaration(slot) != Some(decl)
            {
                return None;
            }
            let fields = region.live.fields(slot);
            let (field, value) = fields.get(binding.field_index)?;
            if fields.len() != plan.stored_len || *field != binding.field {
                return None;
            }
            let value = value.as_ref()?;
            let offset = pixels(value)?;
            if !scene.plain_leaf(node, Host::Uikit, offset) {
                return None;
            }
            base.push(offset);
            charges.push(
                k.bytes
                    .checked_sub(k.key_bytes)?
                    .checked_sub(value.text_len())?,
            );
        }
        let rows = region.rows.as_mut()?.1.downcast_mut::<Rows>()?;
        rows.column = Some(Box::new(Column {
            plan,
            base: Positions {
                first,
                values: Rc::new(base),
            },
            charges,
        }));
        Some(())
    }
}

impl State {
    pub(in crate::state) fn moving_region(
        &self,
    ) -> Option<(&State, &MountedRegion, crate::KeptLinks, &Positions)> {
        let region = self.region.as_ref()?;
        let (links, rows) = region.rows.as_ref()?;
        let column = rows.downcast_ref::<Rows>()?.column.as_ref()?;
        Some((self, region, *links, &column.base))
    }
}

impl Column {
    pub(super) fn refresh(
        &self,
        rows: &Rows,
        program: &Program<'_>,
        p: &Plan,
        scope: &mut dyn Scope,
    ) -> Option<Vec<[f32; 2]>> {
        let forest = crate::links::forest(program.program).ok()?;
        let mut next = Vec::with_capacity(rows.kept.len());
        let mut scratch = exact_core_eval::Scratch::default();
        let mut values = Vec::with_capacity(1);
        let mut empty = BTreeSet::new();
        let mut bytes = 0usize;
        for (i, kept) in rows.kept.iter().enumerate() {
            let (charge, mut reads) = reading_with(scope, empty, |scope| {
                forest.run_leaf_plan(
                    rows.region,
                    &self.plan,
                    &rows.context,
                    p,
                    scope,
                    &mut scratch,
                    &kept.item,
                    i,
                    self.charges[i],
                    &mut values,
                )
            })
            .ok()?;
            if reads != *kept.reads {
                return None;
            }
            while reads.pop_first().is_some() {}
            empty = reads;
            bytes = bytes.checked_add(charge?)?.checked_add(kept.key_bytes)?;
            next.push(pixels(&values.pop()?)?);
        }
        (bytes <= rows.limit).then_some(next)
    }
}
