use super::{lower_checked, Entry, Scope};
use crate::plan::Plan;
use exact_plan::{ArmsId, Code, Opcode, RegionKind, RegionsId, Value};
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
};

// Root writes already go through the turn journal. Private rows and the router write directly,
// so delay them when a later read (including an inlined let) can see the edit.
pub(super) fn defer_writes(
    plan: &Plan,
    ops: &[exact_plan::bytecode::Instruction],
    ordered: bool,
    transactional: bool,
) -> bool {
    let mut reads = false;
    let mut numeric = false;
    for i in ops.iter().rev() {
        match i.op {
            Opcode::LoadSlot | Opcode::LoadDerive | Opcode::LoadLocal => reads = true,
            Opcode::StoreSlot => {
                let slot = &plan.slots[i.args[0] as usize];
                if transactional
                    && reads
                    && (slot.owner.is_some()
                        || plan.router.is_some_and(|r| r.0 == i.args[0] as u32))
                {
                    return true;
                }
                numeric |= crate::active::numeric(plan, slot.ty);
            }
            _ => {}
        }
    }
    ordered
        && numeric
        && super::guarded(plan, None)
        && ops.iter().any(|i| super::printer::can_refuse(plan, i))
}

pub(crate) fn capture_thunk(plan: &Plan, derive: &exact_plan::DerivesRow) -> bool {
    derive.unsettled
        && crate::active::numeric(plan, derive.ty)
        && plan.str(derive.name).starts_with("@argument:")
}

/// Each region is a frame, including branches that bind no row index.
pub(crate) fn indexed(plan: &Plan) -> bool {
    *plan.facts.indexed.get_or_init(|| {
        let bindings = plan.bindings.iter().map(|b| b.expr);
        let regions = plan.regions.iter().flat_map(|r| [r.subject, r.key]);
        let handlers = plan
            .handlers
            .iter()
            .flat_map(|h| crate::active::handler_codes(plan, &h));
        let args = crate::active::component_args(plan);
        let codes = bindings.chain(regions).chain(handlers).chain(args);
        crate::active::walk(plan, codes.collect())
            .iter()
            .any(|i| i.op == Opcode::LoadIndex)
    })
}

pub(super) struct Navigation<'a> {
    pub(super) carried: u32,
    pub(super) hints: &'a mut BTreeSet<String>,
    pub(super) forwards: Option<bool>,
}

pub(crate) fn navigation_hints(
    plan: &Plan,
    code: Code,
    carried: u32,
    hints: &mut BTreeSet<String>,
) -> bool {
    let mut navigation = Navigation {
        carried,
        hints,
        forwards: None,
    };
    let mut errors = Vec::new();
    let result = lower_checked(
        plan,
        code,
        &Scope::default().probe(),
        Some(&mut errors),
        &mut false,
        Some(&mut navigation),
    );
    result.is_ok() && errors.is_empty() && navigation.forwards == Some(true)
}

pub(super) fn hint_values(entry: &Entry, hints: &mut BTreeSet<String>) {
    if let Some((_, yes, no)) = entry.choice.as_deref() {
        hint_values(yes, hints);
        hint_values(no, hints);
    } else if let Some(address) = entry.value.as_ref().and_then(Value::as_str) {
        hints.insert(address.into());
    }
}

// Function arguments and lexical values are strict, kept values. A use inside
// a callback is repeated even when it occurs only once in the bytecode.
pub(super) fn reused(ops: &[exact_plan::bytecode::Instruction], id: usize) -> bool {
    let (mut depth, mut reads) = (0, 0);
    let mut callbacks = Vec::new();
    for i in ops {
        callbacks.retain(|end| *end > i.pc);
        match i.op {
            Opcode::BindLocal => depth += 1,
            Opcode::DropLocal if depth == 0 => break,
            Opcode::DropLocal => depth -= 1,
            Opcode::Map | Opcode::Filter => callbacks.push(i.args[0] as usize),
            Opcode::LoadLocal if i.args[0] as usize == id => {
                reads += 1;
                if reads > 1 || !callbacks.is_empty() {
                    return true;
                }
            }
            _ => {}
        }
    }
    false
}

// Only constants fold fixed rows and select known arms. ID proofs keep both arms.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum ProofKind {
    Constant,
    IdText,
}

// Each derive and each list has a lexical owner. Share only the answers
// within a scan. The script and choice tree belong to the calling scope.
type Proof = (Option<Value>, Option<Box<super::IdText>>);
#[derive(Default)]
pub(super) struct ProofCache {
    derives: RefCell<BTreeMap<(u32, ProofKind), Proof>>,
    subjects: RefCell<BTreeMap<RegionsId, Option<Value>>>,
}

pub(super) fn proof_read(
    plan: &Plan,
    scope: &Scope,
    kind: ProofKind,
    id: u32,
    option: bool,
) -> super::Checked<Entry> {
    let d = &plan.derives[id as usize];
    let owner = scope.owner(plan, d.owner)?;
    let cache = &scope.proofs.as_ref().expect("proof scope").derives;
    let key = (id, kind);
    if !cache.borrow().contains_key(&key) {
        let entry = lower_checked(plan, d.body, &owner, None, &mut false, None)?;
        cache.borrow_mut().insert(key, (entry.value, entry.id_text));
    }
    let proofs = cache.borrow();
    let (value, id_text) = &proofs[&key];
    // The short derive name hides the cost of copying its expanded ID.
    if kind == ProofKind::IdText {
        scope.spend(match id_text.as_deref() {
            Some(super::IdText::Constant(text)) => text.len(),
            Some(super::IdText::Edges { prefix, suffix }) => prefix.len() + suffix.len(),
            None => value.as_ref().and_then(Value::as_str).map_or(0, str::len),
        })?;
    }
    Ok(Entry {
        value: value.clone(),
        id_text: id_text.clone(),
        option,
        ..super::entry(format!("d{id}"), false)
    })
}

fn proof(plan: &Plan, code: Code, mut scope: Scope, kind: ProofKind) -> Option<Entry> {
    scope.proof_kind = Some(kind);
    scope.finite_items = kind == ProofKind::Constant;
    if kind == ProofKind::IdText {
        scope.string_choices = false;
    }
    lower_checked(plan, code, &scope.probe(), None, &mut false, None).ok()
}

pub(super) fn region_subject(plan: &Plan, scope: &Scope, depth: u64) -> Option<Value> {
    let id = scope.frame_region(depth)?;
    let cache = &scope.proofs.as_ref()?.subjects;
    if let Some(value) = cache.borrow().get(&id) {
        return value.clone();
    }
    let mut outer = scope.clone();
    outer.shift += depth as u32 + 1;
    // Cache dynamic subjects too, but let a later guard retry an exhausted probe.
    let value = proof(plan, plan.region(id).subject, outer, ProofKind::Constant)?.value;
    cache.borrow_mut().insert(id, value.clone());
    value
}

pub(crate) fn constant(plan: &Plan, code: Code, scope: &Scope) -> Option<Value> {
    proof(plan, code, scope.clone(), ProofKind::Constant)?.value
}

pub(crate) fn id_text(plan: &Plan, code: Code, scope: &Scope) -> Option<super::IdText> {
    proof(plan, code, scope.clone(), ProofKind::IdText)?.id_text()
}

/// Only the unselected plan can prove a guard for every document.
/// Keep lowering effects on the temporary plan and share just the answers.
pub(crate) fn constant_guards<'a>(plan: &'a Plan) -> &'a [(u32, usize)] {
    plan.facts.view.constant_guards.get_or_init(|| {
        #[cfg(all(test, debug_assertions))]
        if let Some(work) = &plan.facts.publication_work.routing {
            work.guard_scans
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
        let plan = &plan.unselected();
        let guards = Scope::proof_scan();
        plan.regions
            .iter()
            .enumerate()
            .filter(|(_, region)| region.kind == RegionKind::When)
            .filter_map(|(id, region)| {
                let scope = guards.clone().in_arms(plan, region.arm);
                let Some(Value::Bool(yes)) = constant(plan, region.subject, &scope) else {
                    return None;
                };
                Some((id as u32, usize::from(!yes)))
            })
            .collect()
    })
}

impl Scope {
    pub(crate) fn proof_scan() -> Self {
        Self {
            proofs: Some(Default::default()),
            ..Self::default()
        }
    }

    pub(crate) fn in_arm(mut self, plan: &Plan, arm: ArmsId) -> Self {
        debug_assert_eq!(self.shift, 0);
        let id = plan.arm(arm).region;
        let region = plan.region(id);
        let value = || self.next(self.uses_route_frames(plan));
        let (value, index, failure) = match region.kind {
            RegionKind::Each => {
                let v = value();
                let index = indexed(plan).then(|| format!("x{}", v.trim_start_matches('v')));
                (Some(v), index, false)
            }
            RegionKind::Match if region.arms.iter().next() == Some(arm) => {
                let failure = crate::plan::direct_source(plan, region.subject, region.arm)
                    .is_some_and(|read| {
                        matches!(read.op, Opcode::FailureResource | Opcode::FailureMutation)
                    });
                (Some(value()), None, failure)
            }
            _ => (None, None, false),
        };
        self.root_text = false;
        self.frames.push((value, index, failure, Some(id.0)));
        self
    }

    pub fn at_arm(plan: &Plan, arm: impl Into<Option<ArmsId>>) -> Self {
        Self::default().in_arms(plan, arm.into())
    }

    pub(crate) fn in_arms(self, plan: &Plan, arm: Option<ArmsId>) -> Self {
        self.with_arms(plan, plan.lexical_arms(arm))
    }

    // Only component carriers can lead back to unconditional calls. A loop or
    // branch on any path leaves the declaration to the ordinary row checks.
    pub(crate) fn id_calls<'a>(plan: &'a Plan) -> impl Fn(ArmsId) -> Option<Vec<Self>> + 'a {
        fn calls(plan: &Plan, arm: Option<ArmsId>, root: &Scope) -> Option<Vec<Scope>> {
            let Some(arm) = arm else {
                return Some(vec![root.clone()]);
            };
            root.spend(plan.component_uses.len()).ok()?;
            let mut scopes = Vec::new();
            for call in &plan.component_uses {
                let def = plan.component_def(call.def);
                if def.arm != arm {
                    continue;
                }
                for caller in calls(plan, plan.caller_arm(call), root)? {
                    root.spend(
                        std::mem::size_of::<Scope>()
                            + def.props.len as usize * std::mem::size_of::<Proof>(),
                    )
                    .ok()?;
                    let mut body = Scope::at_arm(plan, arm);
                    body.budget.clone_from(&root.budget);
                    let mut proofs = ProofCache::default();
                    // Prop text can complete an ID template without making the
                    // prop a general constant for string operations.
                    for (prop, arg) in def.props.iter().zip(call.args.iter()) {
                        let text = id_text(plan, plan.arg(arg).expr, &caller);
                        proofs
                            .derives
                            .get_mut()
                            .insert((prop.0, ProofKind::IdText), (None, text.map(Box::new)));
                    }
                    body.proofs = Some(proofs.into());
                    scopes.push(body);
                }
            }
            (!scopes.is_empty()).then_some(scopes)
        }
        let root = Self::proof_scan().probe();
        move |arm| calls(plan, Some(arm), &root)
    }

    pub(crate) fn at_use(plan: &Plan, caller: &exact_plan::ComponentUsesRow) -> Self {
        let arms = plan.lexical_arms(plan.caller_arm(caller));
        let mut scope = Self::default();
        if let Some(&(arm, id)) = arms.last() {
            if let Some((i, d)) =
                (plan.component_defs.iter().enumerate()).find(|(_, d)| d.arm == arm)
            {
                scope.component_def = Some((i as u32, d.props.start, d.props.len, id.0));
            }
        }
        scope.with_arms(plan, arms)
    }

    fn with_arms(
        mut self,
        plan: &Plan,
        arms: Vec<(exact_plan::ArmsId, exact_plan::RegionsId)>,
    ) -> Self {
        for (arm, _) in arms.into_iter().rev() {
            self = self.in_arm(plan, arm);
        }
        self
    }
    pub(crate) fn frame_region(&self, depth: u64) -> Option<exact_plan::RegionsId> {
        self.frame(depth)?.3.map(exact_plan::RegionsId)
    }
    pub(crate) fn only_item_frame(&self, region: exact_plan::RegionsId) -> bool {
        self.shift == 0
            && self
                .frames
                .iter()
                .filter(|frame| frame.0.is_some())
                .map(|frame| frame.3)
                .eq([Some(region.0)])
    }
    pub(crate) fn in_region_scope(&self, region: exact_plan::RegionsId) -> bool {
        self.visible_frames()
            .iter()
            .any(|frame| frame.3 == Some(region.0))
    }
    pub(super) fn record_outer_item_read(&self, plan: &Plan, depth: u64) {
        if !plan.facts.flat_view.get() {
            return;
        }
        let Some(frame) = self.frame_region(depth) else {
            return;
        };
        plan.facts.outer_item_reads.borrow_mut().extend(
            self.frames
                .iter()
                .rev()
                .take(depth as usize + self.shift as usize)
                .filter_map(|child| Some((frame, exact_plan::RegionsId(child.3?)))),
        );
    }
    pub(crate) fn row_item(&self, plan: &Plan, depth: u64) -> Option<String> {
        self.record_outer_item_read(plan, depth);
        self.item(depth, self.uses_route_frames(plan))
    }
    pub(crate) fn item(&self, depth: u64, joined: bool) -> Option<String> {
        if joined && !self.fixed_fields {
            Some(format!("items[{}]", depth + u64::from(self.shift)))
        } else {
            self.frame(depth)?.0.clone()
        }
    }
}
