//! Resolve admitted calls and return the waiters their completion wakes.
use super::{
    validate_json_value_with_index, DoorError, DoorTraceEvent, ModuleDoor, PROTOCOL_VIOLATION,
};
use crate::lease::{HostCoordinatorRegistry, LeaseId};
use exact_module_schema::{
    effective_resources, evaluate_response_predicate, ModuleSchema, ResourceKey, ResponsePredicate,
};
use serde_json::Value as Json;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

pub(super) struct PrecomputedOp {
    pub(super) op_idx: usize,
    pub(super) slice_idx: Option<usize>,
    pub(super) resources: Arc<[Arc<ResourceKey>]>,
    pub(super) allowed_reentrant_ops: Arc<BTreeSet<String>>,
}

pub(super) struct SchemaIndex {
    pub(super) ops: HashMap<String, PrecomputedOp>,
    pub(super) enums: HashMap<String, usize>,
    pub(super) shapes: HashMap<String, usize>,
}

impl SchemaIndex {
    pub(super) fn build(schema: &ModuleSchema) -> Self {
        let slice_map: HashMap<&str, usize> = schema
            .slices
            .iter()
            .enumerate()
            .map(|(i, s)| (s.name.as_str(), i))
            .collect();
        let mut ops = HashMap::with_capacity(schema.operations.len());
        for (op_idx, op) in schema.operations.iter().enumerate() {
            let eff = effective_resources(schema, op);
            let resources = eff.into_iter().map(Arc::new).collect();
            let allowed_reentrant_ops = Arc::new(
                op.callbacks
                    .iter()
                    .flat_map(|cb| cb.allowed_reentrant_ops.iter().cloned())
                    .collect(),
            );
            ops.insert(
                op.name.clone(),
                PrecomputedOp {
                    op_idx,
                    slice_idx: slice_map.get(op.slice.as_str()).copied(),
                    resources,
                    allowed_reentrant_ops,
                },
            );
        }
        let enums = schema
            .enums
            .iter()
            .enumerate()
            .map(|(i, e)| (e.name.clone(), i))
            .collect();
        let shapes = schema
            .shapes
            .iter()
            .enumerate()
            .map(|(i, s)| (s.name.clone(), i))
            .collect();
        Self { ops, enums, shapes }
    }
}

/// Inclusive runs of resolved requests. A refusal or cancellation leaves a gap,
/// so the next run must compact even if that gap never closes.
#[derive(Default)]
pub(super) struct CompactIdSet {
    runs: BTreeMap<u64, u64>,
}

impl CompactIdSet {
    fn contains(&self, id: u64) -> bool {
        self.runs
            .range(..=id)
            .next_back()
            .is_some_and(|(_, &end)| id <= end)
    }

    pub(super) fn insert(&mut self, id: u64) {
        let end = id
            .checked_add(1)
            .and_then(|next| self.runs.remove(&next))
            .unwrap_or(id);
        if let Some((_, previous)) = self.runs.range_mut(..=id).next_back() {
            if previous.saturating_add(1) >= id {
                *previous = (*previous).max(end);
                return;
            }
        }
        self.runs.insert(id, end);
    }
}

impl ModuleDoor {
    /// Registers optional relational `response_predicates` for `(package_id, operation)` (`LLP 1196` D4).
    pub fn register_response_predicates(
        &mut self,
        package_id: impl Into<String>,
        predicates: Vec<ResponsePredicate>,
    ) {
        let pkg_map = self
            .response_predicates
            .entry(package_id.into())
            .or_default();
        for pred in predicates {
            pkg_map
                .entry(pred.operation.clone())
                .or_default()
                .push(pred);
        }
    }

    /// Delivers a reply through the door, enforcing all `admission` relational `response_predicates`
    /// fail-closed with `protocol.violation` before committing completion (`LLP 1196` D4).
    pub fn deliver_reply(
        &mut self,
        coordinators: &mut HostCoordinatorRegistry,
        request_id: u64,
        reply: &Result<Json, String>,
    ) -> Result<Vec<(u64, LeaseId)>, DoorError> {
        let (result, woken) = self.deliver_reply_waking(coordinators, request_id, reply);
        result.map(|()| woken)
    }

    /// `deliver_reply`, returning the calls woken by the released lease whether the reply
    /// was accepted or refused by a response predicate, so a host runs them either way.
    pub fn deliver_reply_waking(
        &mut self,
        coordinators: &mut HostCoordinatorRegistry,
        request_id: u64,
        reply: &Result<Json, String>,
    ) -> (Result<(), DoorError>, Vec<(u64, LeaseId)>) {
        self.resolve_call(coordinators, request_id, reply.is_ok(), reply.as_ref().ok())
    }

    /// Completes a pending call once, releasing its lease and waking queued contenders (E2, E9, E12).
    pub fn complete_call(
        &mut self,
        coordinators: &mut HostCoordinatorRegistry,
        request_id: u64,
        mutated: bool,
    ) -> Result<Vec<(u64, LeaseId)>, DoorError> {
        let (result, woken) = self.resolve_call(coordinators, request_id, mutated, None);
        result.map(|()| woken)
    }

    fn resolve_call(
        &mut self,
        coordinators: &mut HostCoordinatorRegistry,
        request_id: u64,
        mutated: bool,
        value: Option<&Json>,
    ) -> (Result<(), DoorError>, Vec<(u64, LeaseId)>) {
        if self.resolved_calls.contains(request_id) {
            return (
                Err(DoorError::DuplicateResolution { request_id }),
                Vec::new(),
            );
        }
        if self.leases.is_cancelled(request_id) {
            self.pending_calls.remove(&request_id);
            return (Err(DoorError::Cancelled { request_id }), Vec::new());
        }
        let Some(call) = self.pending_calls.get(&request_id) else {
            return (
                Err(DoorError::DuplicateResolution { request_id }),
                Vec::new(),
            );
        };
        let Some(lease) = call.lease else {
            return (Err(DoorError::LeasePending { request_id }), Vec::new());
        };
        let mut result = Ok(());
        if let Some(value) = value {
            let schema = &self.schemas[&call.package_id];
            let index = &self.schema_indices[&call.package_id];
            let op_idx = index
                .ops
                .get(&call.operation)
                .expect("admitted operation")
                .op_idx;
            let op = &schema.operations[op_idx];
            if let Err(error) =
                validate_json_value_with_index(schema, Some(index), "result", &op.result, value)
            {
                return (Err(error), Vec::new());
            }
            if let Some(pred) = self
                .response_predicates
                .get(&call.package_id)
                .and_then(|ops| ops.get(&call.operation))
                .and_then(|preds| {
                    preds.iter().find(|pred| {
                        pred.admission && !evaluate_response_predicate(pred, &call.args, value)
                    })
                })
            {
                let reason = format!(
                    "{PROTOCOL_VIOLATION}: response predicate `{}` failed for `{}.{}`",
                    pred.name, call.package_id, call.operation
                );
                result = Err(DoorError::ProtocolViolation {
                    code: PROTOCOL_VIOLATION.into(),
                    package_id: call.package_id.clone(),
                    operation: call.operation.clone(),
                    predicate: pred.name.clone(),
                    reason,
                });
            }
        }
        let call = self
            .pending_calls
            .remove(&request_id)
            .expect("pending call");
        self.resolved_calls.insert(request_id);
        let woken = self.release_lease(coordinators, lease, mutated && result.is_ok());
        self.trace.push(match &result {
            Err(DoorError::ProtocolViolation { reason, .. }) => DoorTraceEvent::CallRefused {
                request_id,
                package_id: call.package_id,
                operation: call.operation,
                error: reason.clone(),
            },
            _ => DoorTraceEvent::CallCompleted {
                request_id,
                package_id: call.package_id,
                operation: call.operation,
            },
        });
        (result, woken)
    }
}

#[test]
fn resolved_ids_compact_runs_across_gaps_and_late_replies() {
    let mut ids = CompactIdSet::default();
    for id in [2, 3, 5, 6, 4, 6] {
        ids.insert(id);
    }
    assert!(!ids.contains(1));
    assert!((2..=6).all(|id| ids.contains(id)));
    assert!(!ids.contains(7));
    assert_eq!(ids.runs.len(), 1);
}
