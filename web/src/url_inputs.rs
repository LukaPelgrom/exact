use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

use crate::{plan::Plan, projection::frame_region};
use exact_diag::Diagnostic;
use exact_plan::bytecode::{instructions, Instruction};
use exact_plan::{
    ArmsId, Code, NodesId, Opcode, Operand, RegionKind, RegionsId, Stdlib, TypeKind, TypesId,
};

use crate::{
    diagnostic::{refusal, STATIC},
    provenance,
};

pub(crate) fn admit(
    plan: &Plan,
    map: &contract::SourceMap,
    app: &Path,
    query_snapshot: bool,
) -> Result<(), Box<Diagnostic>> {
    match first_read(plan, query_snapshot) {
        Some((input, site)) => Err(reject(input, site, map, app).into()),
        None => Ok(()),
    }
}

pub(crate) type Input = (&'static str, Option<usize>);

pub(crate) fn first_read(plan: &Plan, query_snapshot: bool) -> Option<Input> {
    *plan.facts.url_input[usize::from(query_snapshot)]
        .get_or_init(|| first_read_in(plan, query_snapshot, false))
}

/// Whether a row or region that this document can show reads its URL, query or fragment.
pub(crate) fn in_view(plan: &Plan) -> bool {
    needed(plan) && first_read_in(plan, false, true).is_some()
}

fn first_read_in(plan: &Plan, query_snapshot: bool, selected: bool) -> Option<Input> {
    let shown = |parent, arm| !selected || crate::regions::included(plan, parent, arm);
    let mut analyzer = Analyzer::new(plan, query_snapshot);
    for (site, node) in plan.nodes.iter().enumerate() {
        if !shown(node.parent, node.arm) {
            continue;
        }
        for binding in node.bindings.iter() {
            if let Some(input) = analyzer.reads(plan.binding(binding).expr, node.arm) {
                return Some((input, Some(site)));
            }
        }
    }
    for site in &plan.component_uses {
        if !shown(site.parent, site.arm) {
            continue;
        }
        for a in site.args.iter() {
            if let Some(input) = analyzer.reads(plan.arg(a).expr, plan.caller_arm(site)) {
                return Some((input, site.parent.map(|id| id.0 as usize)));
            }
        }
    }
    for (index, region) in plan.regions.iter().enumerate() {
        if !shown(region.parent, region.arm) {
            continue;
        }
        for code in [region.subject, region.key] {
            if let Some(input) = analyzer.reads(code, region.arm) {
                let dependent = plan.nodes.iter().position(|node| {
                    node.arm
                        .is_some_and(|arm| plan.arms[arm.0 as usize].region.0 as usize == index)
                });
                return Some((input, dependent));
            }
        }
    }
    None
}

fn reject(input: &str, site: Option<usize>, map: &contract::SourceMap, app: &Path) -> Diagnostic {
    let owner = site.map_or_else(|| "A region".into(), |site| format!("Node {site}"));
    let mut d = refusal(
        STATIC,
        format!("{owner} needs URL {input} binding lowering"),
        "Remove the URL-dependent binding, or use an emitter with query and fragment lowering",
    );
    if let Some(site) = site {
        match provenance::range(map, site, app) {
            Ok(range) => d.range = Some(range),
            Err(e) => d.message.push_str(&format!("; {e}")),
        }
    }
    d
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum AbsTy {
    Known(TypesId),
    OptKnown(TypesId),
    NonEntry,
    Unknown,
}

impl AbsTy {
    fn known(self) -> Option<TypesId> {
        let Self::Known(ty) = self else { return None };
        Some(ty)
    }

    fn element(self, plan: &Plan, kind: TypeKind) -> Option<TypesId> {
        if let Self::OptKnown(ty) = self {
            return (kind == TypeKind::Option).then_some(ty);
        }
        let row = plan.type_(self.known()?);
        row.elem.filter(|_| row.kind == kind)
    }
}

fn join_ty(a: AbsTy, b: AbsTy) -> AbsTy {
    if a == b {
        a
    } else {
        AbsTy::Unknown
    }
}

fn location(name: &str, query_snapshot: bool) -> Option<&'static str> {
    match name {
        "fragment" => Some("fragment"),
        "url" if !query_snapshot => Some("url"),
        _ => None,
    }
}

struct Analyzer<'a, 'b> {
    plan: &'a Plan<'b>,
    unique_entry: Option<TypesId>,
    location_fields: BTreeSet<u16>,
    query_snapshot: bool,
    pending: Vec<(Code, Option<ArmsId>)>,
    visited: BTreeSet<(u32, u32, Option<ArmsId>)>,
    frame_types: BTreeMap<RegionsId, AbsTy>,
}

impl<'a, 'b> Analyzer<'a, 'b> {
    fn new(plan: &'a Plan<'b>, query_snapshot: bool) -> Self {
        let mut entries = Vec::new();
        let mut location_fields = BTreeSet::new();
        for (id, ty) in plan.types.iter().enumerate() {
            if plan.str(ty.name) != "Entry" {
                continue;
            }
            entries.push(TypesId(id as u32));
            for (index, field) in ty.fields.iter().enumerate() {
                if location(plan.str(plan.field(field).name), query_snapshot).is_some() {
                    location_fields.insert(index as u16);
                }
            }
        }
        let unique_entry = (entries.len() == 1).then(|| entries[0]);
        Self {
            plan,
            unique_entry,
            location_fields,
            query_snapshot,
            pending: Vec::new(),
            visited: BTreeSet::new(),
            frame_types: BTreeMap::new(),
        }
    }

    fn resolve_frame(&mut self, arm: Option<ArmsId>, depth: u64, expected: RegionKind) -> AbsTy {
        let Some((_, id)) = self.plan.arm_path(arm).nth(depth as usize) else {
            return AbsTy::Unknown;
        };
        let region = self.plan.region(id);
        if region.kind != expected {
            return AbsTy::Unknown;
        }
        if let Some(&ty) = self.frame_types.get(&id) {
            return ty;
        }
        let kind = match expected {
            RegionKind::Each => TypeKind::List,
            RegionKind::Match => TypeKind::Option,
            _ => return AbsTy::Unknown,
        };
        #[cfg(test)]
        crate::census::record_visit(&self.plan.facts.publication_work.url_subject_visits);
        // A type probe leaves the subject's URL reads for the normal visit.
        let ty = self
            .analyze_body(region.subject, region.arm, false)
            .ok()
            .and_then(|ty| ty.element(self.plan, kind))
            .map_or(AbsTy::Unknown, AbsTy::Known);
        self.frame_types.insert(id, ty);
        ty
    }

    // Stop at the first refusal. A fully visited body is safe to skip in the same arm.
    fn reads(&mut self, code: Code, arm: Option<ArmsId>) -> Option<&'static str> {
        self.pending.push((code, arm));
        while let Some((body, arm)) = self.pending.pop() {
            if self.visited.insert((body.offset, body.len, arm)) {
                if let Err(input) = self.analyze_body(body, arm, true) {
                    return Some(input);
                }
            }
        }
        None
    }

    fn analyze_body(
        &mut self,
        code: Code,
        arm: Option<ArmsId>,
        check_reads: bool,
    ) -> Result<AbsTy, &'static str> {
        let insns = crate::plan::decode(self.plan, code).map_err(|_| "query or fragment")?;
        self.analyze_range(&insns, 0, insns.len(), &[], arm, check_reads)
    }

    fn analyze_range(
        &mut self,
        insns: &[Instruction],
        start: usize,
        end: usize,
        init_locals: &[AbsTy],
        arm: Option<ArmsId>,
        check_reads: bool,
    ) -> Result<AbsTy, &'static str> {
        if start >= end {
            return Ok(AbsTy::Unknown);
        }
        let target = |pc: u64| insns.binary_search_by_key(&(pc as usize), |i| i.pc);
        let len = end - start;
        let mut states: Vec<Option<(Vec<AbsTy>, Vec<AbsTy>)>> = vec![None; len];
        states[0] = Some((Vec::new(), init_locals.to_vec()));
        // Each work item carries the lowest pending instruction index through that item.
        let mut worklist = vec![(start, start)];
        let mut result: Option<AbsTy> = None;

        while let Some((idx, _)) = worklist.pop() {
            // Validated jumps go forward. Only pending predecessors can revisit this state.
            let state = &mut states[idx - start];
            let (mut stack, mut locals) =
                if worklist.last().is_some_and(|&(_, first)| first <= idx) {
                    state.clone()
                } else {
                    state.take()
                }
                .unwrap();
            let mut join_edge = |target: usize, in_stack: Vec<AbsTy>, in_locals: Vec<AbsTy>| {
                if target < start || target >= end {
                    return;
                }
                let slot = &mut states[target - start];
                match slot {
                    None => *slot = Some((in_stack, in_locals)),
                    Some((cur_stack, cur_locals)) => {
                        let mut changed = false;
                        for (cur, incoming) in [(cur_stack, in_stack), (cur_locals, in_locals)] {
                            let aligned = cur.len() == incoming.len();
                            for (index, value) in cur.iter_mut().enumerate() {
                                if *value != AbsTy::Unknown
                                    && (!aligned || *value != incoming[index])
                                {
                                    *value = AbsTy::Unknown;
                                    changed = true;
                                }
                            }
                        }
                        if !changed {
                            return;
                        }
                    }
                }
                let first = worklist
                    .last()
                    .map_or(target, |&(_, first)| first.min(target));
                worklist.push((target, first));
            };

            let ins = insns[idx];
            let a0 = ins.args[0];
            let mut next = idx + 1;

            match ins.op {
                Opcode::Some => {
                    let v = stack.pop().unwrap_or(AbsTy::Unknown);
                    stack.push(match v {
                        AbsTy::Known(t) => AbsTy::OptKnown(t),
                        AbsTy::NonEntry => AbsTy::NonEntry,
                        _ => AbsTy::Unknown,
                    });
                }
                Opcode::Unwrap => {
                    let ty = stack.pop().unwrap_or(AbsTy::Unknown);
                    stack.push(match ty {
                        AbsTy::NonEntry => ty,
                        _ => ty
                            .element(self.plan, TypeKind::Option)
                            .map_or(AbsTy::Unknown, AbsTy::Known),
                    });
                }
                Opcode::LoadSlot => stack.push(AbsTy::Known(self.plan.slots[a0 as usize].ty)),
                Opcode::LoadDerive => {
                    let derive = &self.plan.derives[a0 as usize];
                    if check_reads {
                        self.pending.push((derive.body, derive.owner));
                    }
                    stack.push(AbsTy::Known(derive.ty));
                }
                Opcode::LoadResource => {
                    stack.push(AbsTy::Known(self.plan.resources[a0 as usize].ty));
                }
                Opcode::LoadItem => stack.push(self.resolve_frame(arm, a0, RegionKind::Each)),
                Opcode::LoadBound => stack.push(self.resolve_frame(arm, a0, RegionKind::Match)),
                Opcode::LoadParam => stack.push(AbsTy::Unknown),
                Opcode::Field => {
                    let index = a0 as u16;
                    let row = stack
                        .pop()
                        .and_then(AbsTy::known)
                        .map(|ty| self.plan.type_(ty));
                    let field = row
                        .and_then(|ty| ty.fields.iter().nth(index as usize))
                        .map(|id| self.plan.field(id));
                    if check_reads
                        && self.plan.router.is_some()
                        && row.is_none_or(|ty| self.plan.str(ty.name) == "Entry")
                    {
                        if let Some(field) = field {
                            if let Some(input) =
                                location(self.plan.str(field.name), self.query_snapshot)
                            {
                                return Err(input);
                            }
                        } else if self.location_fields.contains(&index) {
                            return Err("query or fragment");
                        }
                    }
                    stack.push(field.map_or(AbsTy::Unknown, |f| AbsTy::Known(f.ty)));
                }
                Opcode::BindLocal => {
                    locals.push(stack.pop().unwrap_or(AbsTy::Unknown));
                }
                Opcode::LoadLocal => {
                    stack.push(locals.get(a0 as usize).copied().unwrap_or(AbsTy::Unknown));
                }
                Opcode::DropLocal => {
                    locals.pop();
                }
                Opcode::Return => {
                    let top = stack.pop().unwrap_or(AbsTy::Unknown);
                    result = Some(result.map_or(top, |prev| join_ty(prev, top)));
                    continue;
                }
                Opcode::Jump => {
                    if let Ok(target) = target(a0) {
                        join_edge(target, stack, locals);
                    }
                    continue;
                }
                Opcode::JumpIfFalse | Opcode::JumpIfNone => {
                    if ins.op == Opcode::JumpIfFalse {
                        stack.pop();
                    }
                    if let Ok(target) = target(a0) {
                        join_edge(target, stack.clone(), locals.clone());
                    }
                }
                Opcode::Map | Opcode::Filter => {
                    let list_ty = stack.pop().unwrap_or(AbsTy::Unknown);
                    let item_ty = list_ty
                        .element(self.plan, TypeKind::List)
                        .map_or(AbsTy::Unknown, AbsTy::Known);
                    let cb_end = target(a0).unwrap_or(end);
                    let mut cb_locals = locals.clone();
                    cb_locals.push(item_ty);
                    cb_locals.push(AbsTy::NonEntry);
                    self.analyze_range(insns, idx + 1, cb_end, &cb_locals, arm, check_reads)?;
                    stack.push(if ins.op == Opcode::Filter {
                        list_ty
                    } else {
                        AbsTy::Unknown
                    });
                    next = cb_end;
                }
                Opcode::Call => {
                    let Some(f) = Stdlib::from_wire(a0 as u8) else {
                        if check_reads {
                            return Err("query or fragment");
                        }
                        stack.push(AbsTy::Unknown);
                        continue;
                    };
                    if check_reads {
                        match f {
                            Stdlib::SearchParam if !self.query_snapshot => return Err("query"),
                            Stdlib::Fragment => return Err("fragment"),
                            _ => {}
                        }
                    }
                    let arity = f.arity();
                    let start = stack.len().checked_sub(arity);
                    let first = start
                        .and_then(|i| stack.get(i))
                        .copied()
                        .unwrap_or(AbsTy::Unknown);
                    stack.truncate(start.unwrap_or(0));
                    let ret = match f {
                        Stdlib::Top => self.unique_entry.map_or(AbsTy::Unknown, AbsTy::Known),
                        Stdlib::First | Stdlib::At => first
                            .element(self.plan, TypeKind::List)
                            .map_or(AbsTy::Unknown, AbsTy::OptKnown),
                        Stdlib::Slice | Stdlib::Concat | Stdlib::SortBy => first
                            .known()
                            .filter(|&ty| self.plan.type_(ty).kind == TypeKind::List)
                            .map_or(AbsTy::Unknown, AbsTy::Known),
                        Stdlib::Stack
                        | Stdlib::Flat
                        | Stdlib::SharedFiles
                        | Stdlib::Map
                        | Stdlib::Filter => AbsTy::Unknown,
                        _ => AbsTy::NonEntry,
                    };
                    stack.push(ret);
                }
                _ => {
                    let (pop, produces) =
                        self.plan.stack_effect(&ins).ok_or("query or fragment")?;
                    stack.truncate(stack.len().saturating_sub(pop));
                    if ins.op == Opcode::Record {
                        stack.push(AbsTy::Known(TypesId(a0 as u32)));
                    } else if produces {
                        stack.push(AbsTy::NonEntry);
                    }
                }
            }

            if next < end {
                join_edge(next, stack, locals);
            } else if let Some(top) = stack.last().copied() {
                result = Some(result.map_or(top, |prev| join_ty(prev, top)));
            }
        }

        Ok(result.unwrap_or(AbsTy::Unknown))
    }
}

pub(crate) fn reads(plan: &Plan, code: Code, query_snapshot: bool) -> Option<&'static str> {
    reads_in(plan, code, None, query_snapshot)
}

pub(crate) fn reads_in(
    plan: &Plan,
    code: Code,
    arm: Option<ArmsId>,
    query_snapshot: bool,
) -> Option<&'static str> {
    Analyzer::new(plan, query_snapshot).reads(code, arm)
}

pub(crate) fn needed(plan: &Plan) -> bool {
    first_read(plan, false).is_some()
}

/// A cold shared shell cannot expose a href based on its sample URL.
pub(crate) fn shared_hrefs(plan: &Plan) -> BTreeSet<exact_plan::NodesId> {
    use crate::projection::props;
    plan.view_nodes()
        .filter_map(|(site, node)| {
            let href = props::binding(plan, site, exact_kernel_style::PropId::Href)?;
            let site = NodesId(site as u32);
            shared_href(plan, href.expr, node.arm).then_some(site)
        })
        .collect()
}

fn shared_href(plan: &Plan, expression: Code, arm: Option<ArmsId>) -> bool {
    let mut pending = vec![(expression, arm)];
    let mut visited = BTreeSet::new();
    while let Some((code, arm)) = pending.pop() {
        if !visited.insert((code.offset, code.len, arm)) {
            continue;
        }
        for op in instructions(plan.code(code)).map(Result::unwrap) {
            let id = op.args[0];
            match op.op {
                Opcode::LoadSlot if plan.router.is_some_and(|slot| u64::from(slot.0) == id) => {
                    return true;
                }
                Opcode::LoadItem | Opcode::LoadIndex => {
                    let Some(region) = frame_region(plan, arm, id)
                        .filter(|region| region.kind == RegionKind::Each)
                    else {
                        return true;
                    };
                    pending.push((region.subject, region.arm));
                }
                Opcode::LoadDerive => {
                    let derive = &plan.derives[id as usize];
                    pending.push((derive.body, derive.owner));
                }
                Opcode::LoadParam | Opcode::LoadBound => return true,
                Opcode::Call
                    if matches!(
                        Stdlib::from_wire(id as u8),
                        Some(Stdlib::SearchParam | Stdlib::Fragment)
                    ) =>
                {
                    return true;
                }
                _ => {}
            }
            for (operand, id) in op.op.operands().iter().zip(op.args) {
                if matches!(operand, Operand::Idx("resources")) {
                    pending.extend(
                        crate::active::resource_inputs(plan, &plan.resources[id as usize])
                            .map(|code| (code, None)),
                    );
                }
            }
        }
    }
    false
}
