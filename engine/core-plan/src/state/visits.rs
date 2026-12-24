//! A request uses the visit's committed slots overlaid with this turn's edits.
//! A new visit has no rendered arm yet. Its inputs use the same initializers
//! and enclosing entry as the arm, in declaration order.
use super::*;
use exact_core_eval::routes::visit_id;
use exact_plan::VisitInputsRow;

#[derive(Clone, Copy)]
pub(crate) struct Edits<'a> {
    pub(super) state: &'a State,
    pub writes: &'a LocalWrites<Value>,
    pub only: Option<&'a Context<Value>>,
}

pub(crate) type Reader = for<'a> fn(
    &'a Plan,
    &'a [VisitInputsRow],
    &'a mut dyn Scope,
    Option<Edits<'a>>,
    &'a Bodies,
    crate::RunLink,
) -> Box<dyn Scope + 'a>;

pub(crate) fn frame<'a>(
    plan: &'a Plan,
    inputs: &'a [VisitInputsRow],
    root: &'a mut dyn Scope,
    edits: Option<Edits<'a>>,
    bodies: &'a Bodies,
    run: crate::RunLink,
) -> Box<dyn Scope + 'a> {
    if let Some(edit) = edits {
        watch_outlet(plan, inputs[0].slot, edit.state, root);
    }
    // A field edit already carries its visit. Avoid scanning the mounted
    // scene on each keystroke.
    let owners = edits
        .filter(|e| e.only.is_none())
        .and_then(|e| e.state.region.as_ref())
        .into_iter()
        .flat_map(|r| r.live.row_owners(inputs[0].slot.0))
        .filter_map(|(entry, owner)| Some((visit_id(entry)?, owner)))
        .collect();
    Box::new(Frame {
        plan,
        inputs,
        root,
        owners,
        edits,
        bodies,
        run,
        entry: Value::Unit,
        values: BTreeMap::new(),
    })
}

// Hiding an outlet drops the mounted drafts. Watch the conditions outside
// the visit walk so showing it again asks with the fresh initializers.
// Do not evaluate a hidden branch or make visibility a request gate.
fn watch_outlet(plan: &Plan, slot: SlotsId, state: &State, root: &mut dyn Scope) {
    let Some(reads) = root.reads() else { return };
    let parent = |arm| plan.region(plan.arm(arm).region).arm;
    let mut outer = plan.slot(slot).owner.and_then(parent).and_then(parent);
    while let Some(arm) = outer {
        let region = plan.region(plan.arm(arm).region);
        outer = region.arm;
        if region.kind == exact_plan::RegionKind::Each {
            continue;
        }
        for step in crate::code::Scan::instructions(&plan.code_at(region.subject)) {
            let id = step.args[0] as usize;
            let cell = match step.op {
                Opcode::LoadSlot => Some(id),
                Opcode::LoadDerive => state.derives[id].map(|d| d.slot.0 as usize),
                Opcode::PendingMutation | Opcode::FailedMutation | Opcode::FailureMutation => {
                    Some(data::mutation_cell(
                        state.mutation_start,
                        id,
                        step.op != Opcode::PendingMutation,
                    ))
                }
                Opcode::FailureResource => state.failure_cell(id),
                Opcode::Call if id == exact_plan::Stdlib::PerformanceNow as usize => {
                    Some(state.graph.clock_source())
                }
                op => exact_core_eval::ResourcePart::from_opcode(op)
                    .map(|part| exact_core_data::cell(plan, id, part)),
            };
            reads.extend(cell);
        }
    }
}

struct Frame<'a> {
    plan: &'a Plan,
    inputs: &'a [VisitInputsRow],
    root: &'a mut dyn Scope,
    owners: BTreeMap<u64, Context<Value>>,
    edits: Option<Edits<'a>>,
    bodies: &'a Bodies,
    run: crate::RunLink,
    entry: Value,
    values: BTreeMap<u32, Value>,
}

impl Scope for Frame<'_> {
    fn enter_visit(&mut self, entry: &Value) -> Result<bool, Trap> {
        let missing = Trap::Malformed { pc: 0 };
        let id = visit_id(entry).ok_or_else(|| missing.clone())?;
        let owner = if let Some(context) = self.edits.and_then(|e| e.only) {
            let arm = self
                .plan
                .slot(self.inputs[0].slot)
                .owner
                .ok_or_else(|| missing.clone())?;
            let edited = context
                .cut(Some(self.plan.arm(arm).region.0))
                .and_then(|depth| context.item(depth.checked_add(1)?))
                .and_then(|(row, _)| visit_id(row))
                .ok_or_else(|| missing.clone())?;
            if edited != id {
                return Ok(false);
            }
            Some(context)
        } else {
            self.owners.get(&id)
        };
        self.entry = entry.clone();
        self.values.clear();
        if let Some(owner) = owner {
            for input in self.inputs.iter().filter(|v| !v.initial_only) {
                let slot = input.slot.0;
                let (address, value) = owner.owner_slot(slot).ok_or_else(|| missing.clone())?;
                let edit = self.edits.and_then(|e| e.writes.get(address)?.get(&slot));
                self.values.insert(slot, edit.unwrap_or(&value).clone());
            }
            return Ok(true);
        }
        // Until the outlet mounts, changes to an initializer's root inputs
        // can still change the draft the visit will display.
        for input in self.inputs {
            let slot = self.plan.slot(input.slot);
            let steps = self
                .bodies
                .resolve(self.plan, slot.init)
                .map_err(|_| missing.clone())?;
            let value = (self.run)(&steps, self.plan, self)?;
            if !value.conforms(self.plan, slot.ty) {
                return Err(Trap::SlotValue {
                    slot: input.slot.0 as usize,
                    typed: value.typed(self.plan, slot.ty),
                });
            }
            self.values.insert(input.slot.0, value);
        }
        Ok(true)
    }

    fn cut(&self, region: Option<u32>) -> Option<u16> {
        let mut arm = self.plan.slot(self.inputs[0].slot).owner;
        let mut depth = 0u16;
        while arm.map(|a| self.plan.arm(a).region.0) != region {
            arm = self.plan.region(self.plan.arm(arm?).region).arm;
            depth = depth.checked_add(1)?;
        }
        Some(depth)
    }

    fn item(&self, depth: u16, pc: usize) -> Result<Value, Trap> {
        // The route arm sits immediately inside the visit walk.
        if depth == 1 {
            Ok(self.entry.clone())
        } else {
            Err(Trap::BadScope { pc, depth })
        }
    }

    fn slot(&mut self, id: SlotsId, pc: usize) -> Result<Value, Trap> {
        match self.values.get(&id.0) {
            Some(value) => Ok(value.clone()),
            None => self.root.slot(id, pc),
        }
    }

    exact_core_eval::forward_scope!(root;
        derive, resource, mutation, resource_failure, mutation_failure,
        executable, clock, routes, reads,
    );
}
