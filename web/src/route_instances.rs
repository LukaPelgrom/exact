//! Per-instance arm-local and framed-component state lowering for the static web route runtime.
use crate::events::Template;
use crate::plan::Plan;
use exact_plan::RegionKind;
use serde_json::json;

use super::{commit_body, enabled, kept, select_template, InstanceSlots};

/// A row or a repeated fill can extend the key of the component that owns the state.
fn extends_state_key(plan: &Plan) -> bool {
    let owners: std::collections::BTreeSet<_> = plan
        .component_def_frames
        .iter()
        .filter(|df| df.slots.len > 0)
        .map(|df| plan.component_def(df.def).arm)
        .collect();
    let lists = plan
        .regions
        .iter()
        .filter(|r| r.kind == RegionKind::Each)
        .map(|r| r.arm);
    let fills = plan
        .component_use_frames
        .iter()
        .filter(|frame| frame.slot_arm.is_some())
        .map(|frame| plan.component_use(frame.use_id))
        .filter(|u| plan.keyed_fills().contains(&u.def))
        .map(|u| plan.caller_arm(u));
    lists.chain(fills).any(|arm| {
        plan.lexical_arms(arm)
            .last()
            .is_some_and(|(root, _)| owners.contains(root))
    })
}

pub(crate) fn instances(
    plan: &Plan,
    (head, tail): (&mut String, &mut String),
    view: String,
    development: bool,
    startup: bool,
    routed: bool,
    slots: &InstanceSlots<'_>,
) -> Result<String, String> {
    let reached = crate::resource::slots(plan);
    let mut depths = vec![0isize; reached.len()];
    let framed = |owner| {
        plan.component_def_frames
            .iter()
            .any(|df| plan.component_def(df.def).arm == owner)
    };
    let mut framed_slots = false;
    for (i, id) in reached.iter().enumerate() {
        let arm = plan.slots[*id as usize].owner;
        depths[i] = if let Some(depth) = slots.kept_depth(i) {
            depth as isize
        } else if arm.is_some_and(framed) {
            framed_slots = true;
            -1
        } else {
            plan.repeat_regions(arm).count() as isize
        };
    }
    if plan.facts.cold_region.is_some() {
        return Ok(view);
    }
    let delayed = plan
        .slots
        .iter()
        .any(|s| s.owner.is_some() && crate::resource::sources::delayed(plan, s));
    let snapshot = slots.snapshot(plan);
    let runtime = kept::instances(plan, development, delayed, startup, slots);
    let own = slots.keeps();
    let mut runtime = if plan.facts.binding_graph.get() {
        crate::bindings::scope_runtime(plan, &runtime, snapshot.then_some(reached.len()))?
    } else {
        runtime
    };
    if framed_slots {
        runtime.patch(
            "JSON.parse(key||'[]').slice(0,routeDepth[slot])",
            // The last `u` step is the instance. Rows and shown children add steps after it.
            if extends_state_key(plan) {
                "(p=>p.slice(0,routeDepth[slot]<0?p.findLastIndex(s=>s[0]==='u')+1:routeDepth[slot]))(JSON.parse(key||'[]'))"
            } else {
                "(routeDepth[slot]<0?JSON.parse(key||'[]'):JSON.parse(key||'[]').slice(0,routeDepth[slot]))"
            },
        )?;
    }
    if delayed {
        if own {
            runtime.patch("keptValue(slot,key)", "keptValue(slot,key,init)")?;
        }
        runtime.patch_all(&[
            (
                "function routeLocal(slot,key){",
                "function routeLocal(slot,key,init){",
            ),
            ("{value:read()[slot]}", "{value:init?init():read()[slot]}"),
        ])?;
    }
    if !plan.component_def_timers.is_empty() {
        tail.patch(
            "routeLocals=saved.instances;",
            "routeLocals=saved.instances;clockDraft=new Map(clockRows);",
        )?;
        runtime.patch(
            "routeLocals.set(identity,{value:",
            "routeLocals.set(identity,{identity,value:",
        )?;
    }
    let route_enabled = enabled(plan);
    let locals = !route_enabled
        || reached
            .iter()
            .any(|&id| plan.slots[id as usize].owner.is_some());
    if snapshot && locals {
        head.push_str(&format!("const routeDepth={};", json!(depths)));
    }
    let runtime = select_template(&runtime, "ordinary-local", !own || slots.ordinary);
    head.push_str(&select_template(&runtime, "route-locals", locals));
    let commit = commit_body(plan, routed);
    if snapshot {
        *tail = kept::wire(std::mem::take(tail), commit, own)?;
    }
    let scope = if plan.facts.binding_graph.get() {
        *tail = crate::bindings::scope_wire(plan, tail, commit, snapshot)?;
        "scopeNew()"
    } else {
        "new Set()"
    };
    Ok(format!("{{routeSeen={scope};return {view}}}"))
}
