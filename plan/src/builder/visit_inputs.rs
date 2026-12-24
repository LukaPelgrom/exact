use super::*;

impl PlanBuilder {
    /// Link a request to one slot of its visit, in initialization order.
    pub fn visit_input(&mut self, resource: ResourcesId, slot: SlotsId, initial_only: bool) {
        self.plan.visit_inputs.push(VisitInputsRow {
            resource,
            slot,
            initial_only,
        });
    }
}
