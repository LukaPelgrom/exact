use crate::control_emission::optional;
use crate::events::Template;
use crate::{expr::Scope, plan::Plan, route_scroll::entry_tabs, visit_writes};
use exact_plan::{ArmsId, Opcode, RegionKind, RegionsId, SlotsId, StrId, TypesId};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

type SlotKey<'p> = (Vec<&'p str>, &'p str, [u8; 32]);
struct OwnSlot<'p> {
    index: usize,
    depth: usize,
    key: SlotKey<'p>,
}

type Callers = BTreeMap<RegionsId, Vec<Option<ArmsId>>>;

fn callers(plan: &Plan) -> Callers {
    let mut callers = Callers::new();
    for def in &plan.component_defs {
        callers.insert(plan.arm(def.arm).region, Vec::new());
    }
    for site in &plan.component_uses {
        let arm = plan.component_def(site.def).arm;
        callers
            .entry(plan.arm(arm).region)
            .or_default()
            .push(plan.caller_arm(site));
    }
    for frame in &plan.component_use_frames {
        if let Some(arm) = frame.slot_arm {
            let site = plan.component_use(frame.use_id);
            callers
                .entry(plan.arm(arm).region)
                .or_insert_with(|| vec![plan.caller_arm(site)]);
        }
    }
    callers
}

// Every path must belong to a visit, and two uses cannot own the same route.
fn arm_frame<'p>(
    plan: &'p Plan,
    start_arm: ArmsId,
    callers: &Callers,
) -> Option<(usize, Vec<&'p str>)> {
    let mut depth = None;
    let mut routes = BTreeSet::new();
    let mut stack = vec![(Some(start_arm), Vec::new())];
    'paths: while let Some((start, mut path)) = stack.pop() {
        for (arm, region) in plan.arm_path(start) {
            path.push(arm);
            if let Some(parents) = callers.get(&region) {
                stack.extend(parents.iter().map(|&parent| (parent, path.clone())));
                continue 'paths;
            }
        }
        #[cfg(test)]
        crate::census::record_visit(&plan.facts.publication_work.owner_paths);
        let (path_depth, path_routes) = path_frame(plan, &path)?;
        (*depth.get_or_insert(path_depth) == path_depth
            && path_routes.into_iter().all(|route| routes.insert(route)))
        .then_some(())?;
    }
    Some((depth?, routes.into_iter().collect()))
}

fn path_frame<'p>(plan: &'p Plan, path: &[ArmsId]) -> Option<(usize, Vec<&'p str>)> {
    let mut loops = path
        .iter()
        .map(|&a| plan.arm(a).region)
        .enumerate()
        .filter(|&(_, id)| plan.region(id).kind == RegionKind::Each);
    let (idx, stack) = loops.next()?;
    let tabs = entry_tabs(plan, stack)?;
    let mut allowed = tabs;
    loops
        .all(|(_, id)| allowed.take() == Some(id))
        .then_some(())?;
    let depth = 1 + usize::from(tabs.is_some());
    let mut routes: Vec<_> = plan.routes.iter().map(|r| plan.str(r.name)).collect();
    for &a in &path[..idx] {
        if let Some((name, equal)) = route_guard(plan, a, stack) {
            routes.retain(|&route| (route == name) == equal);
        }
    }
    Some((depth, routes))
}

fn route_guard<'p>(plan: &'p Plan, arm: ArmsId, stack: RegionsId) -> Option<(&'p str, bool)> {
    let region = plan.region(plan.arm(arm).region);
    (region.kind == RegionKind::When).then_some(())?;
    let code = crate::plan::decode(plan, region.subject).ok()?;
    let [first, second, third, compare, end] = code.as_array()?;
    let (item, field, name) = if first.op == Opcode::Str {
        (second, third, first)
    } else {
        (first, second, third)
    };
    let scope = Scope::at_arm(plan, region.arm?);
    (item.op == Opcode::LoadItem
        && scope.frame_region(item.args[0]) == Some(stack)
        && field.op == Opcode::Field
        && field.args[0] == 1
        && name.op == Opcode::Str
        && matches!(compare.op, Opcode::Eq | Opcode::Ne)
        && end.op == Opcode::Return)
        .then(|| {
            let yes = region.arms.iter().next() == Some(arm);
            (
                plan.str(StrId(name.args[0] as u32)),
                yes == (compare.op == Opcode::Eq),
            )
        })
}

fn type_key(
    plan: &Plan,
    id: TypesId,
    depth: usize,
    seen: &mut BTreeMap<u32, [u8; 32]>,
) -> Result<[u8; 32], String> {
    if let Some(key) = seen.get(&id.0) {
        return Ok(*key);
    }
    if depth > 64 {
        return Err("kept state type exceeds 64 levels; simplify the state type".into());
    }
    let ty = plan.type_(id);
    let element = ty
        .elem
        .map(|id| type_key(plan, id, depth + 1, seen))
        .transpose()?;
    let fields = ty
        .fields
        .iter()
        .map(|id| {
            let field = plan.field(id);
            Ok((
                plan.str(field.name),
                type_key(plan, field.ty, depth + 1, seen)?,
            ))
        })
        .collect::<Result<Vec<_>, String>>()?;
    let key = Sha256::digest(
        json!([
            ty.kind as u8,
            plan.str(ty.name),
            plan.list_maximum(id),
            element,
            fields
        ])
        .to_string(),
    )
    .into();
    seen.insert(id.0, key);
    Ok(key)
}

fn eligible<'p>(plan: &'p Plan, check_sensitive: bool) -> Result<Vec<OwnSlot<'p>>, String> {
    if plan.router.is_none() || crate::admission::auth::declared(plan) {
        return Ok(Vec::new());
    }
    let reached = crate::resource::slots(plan);
    let mut owners = BTreeMap::new();
    let callers = std::cell::LazyCell::new(|| callers(plan));
    let slots: Vec<_> = reached
        .iter()
        .enumerate()
        .filter_map(|(i, &id)| {
            let owner = plan.slot(SlotsId(id)).owner?;
            let (depth, routes) = owners
                .entry(owner)
                .or_insert_with(|| arm_frame(plan, owner, &callers))
                .as_ref()?;
            Some((i, SlotsId(id), *depth, routes.clone()))
        })
        .collect();
    if slots.is_empty() || check_sensitive && visit_writes::first_sensitive_field(plan).is_some() {
        return Ok(Vec::new());
    }
    let mut keys = BTreeMap::new();
    let mut types = BTreeMap::new();
    for (index, id, depth, routes) in slots {
        let slot = plan.slot(id);
        let name = plan.str(slot.name);
        // Lifted states append the expansion number to the authored identifier.
        let name = name.split_once('#').map_or(name, |(name, _)| name);
        let key = (routes, name, type_key(plan, slot.ty, 0, &mut types)?);
        // Equal declarations on disjoint routes remain distinct. Ambiguous
        // declarations within a route retain their instance keys.
        keys.entry(key)
            .and_modify(|entry| *entry = None)
            .or_insert(Some((index, depth)));
    }
    Ok(keys
        .into_iter()
        .filter_map(|(key, entry)| {
            let (index, depth) = entry?;
            Some(OwnSlot { index, depth, key })
        })
        .collect())
}

pub(crate) fn build_note(
    plan: &Plan,
    map: &contract::SourceMap,
    app: &Path,
) -> Option<exact_diag::Diagnostic> {
    (plan.router.is_some() && plan.slots.iter().any(|slot| slot.owner.is_some())).then_some(())?;
    let site = visit_writes::first_sensitive_field(plan)?;
    (!eligible(plan, false).ok()?.is_empty()).then_some(())?;
    let id = exact_diag::Id {
        name: "web.kept-values-disabled",
        class: exact_diag::Class::Finding,
        severity: exact_diag::Severity::Warning,
        title: "Kept values are off",
    };
    let mut message = String::from(
        "Kept values are off for this publication because it contains a sensitive field (LLP 1172.007.000 D1).",
    );
    message.push_if(crate::route_scroll::path_rules(plan).is_some(), " A focus or scroll path is kept only for the document's life when an enclosing repetition belongs to neither the router's stack nor its tabs.");
    let mut note = exact_diag::Diagnostic::new(id, message);
    note.range = crate::provenance::range(map, site, app).ok();
    note.doc = "llp/1172.007.000-the-web-route-session.spec.md#9-decisions".into();
    Some(note)
}

fn restore_bounds(plan: &Plan, slots: &[OwnSlot<'_>]) -> String {
    let reached = crate::resource::slots(plan);
    slots
        .iter()
        .enumerate()
        .filter_map(|(position, slot)| {
            let ty = plan.slot(SlotsId(reached[slot.index])).ty;
            let value = format!("row[{position}]");
            let guard = match plan.type_(ty).kind {
                exact_plan::TypeKind::Number => Some(format!(
                    "typeof {value}!=='number'||!Number.isFinite({value})"
                )),
                exact_plan::TypeKind::Bool => Some(format!("typeof {value}!=='boolean'")),
                _ => None,
            };
            if let Some(bad) = guard {
                return Some(format!("if({position} in row&&({bad}))delete {value};"));
            }
            crate::list_maximum::contains(plan, ty).then_some(())?;
            let check = crate::list_maximum::admit(plan, ty, value.clone(), "kept value");
            Some(format!(
                "if({position} in row)try{{{check};}}catch{{delete {value};}}"
            ))
        })
        .collect()
}

pub(crate) fn scope_key(plan: &Plan) -> Result<(String, bool), String> {
    let fingerprint = |key: serde_json::Value| {
        let hash = Sha256::digest(key.to_string());
        format!("{hash:x}")[..16].to_owned()
    };
    let slots = eligible(plan, true)?;
    if slots.is_empty() {
        let key = plan
            .facts
            .view
            .unowned_scope
            .get_or_init(|| fingerprint(super::record_key(plan)));
        return Ok((key.clone(), false));
    }
    let mut key = super::record_key(plan);
    let layout = slots.iter().map(|slot| &slot.key).collect::<Vec<_>>();
    key.as_array_mut()
        .expect("route scope key")
        .push(json!(layout));
    Ok((fingerprint(key), true))
}

pub(super) fn session(plan: &Plan, source: &str, dev: bool) -> Result<String, String> {
    let (fingerprint, own) = scope_key(plan)?;
    let source = super::select_template(source, "kept-prune", dev && own);
    let source = super::select_template(&source, "owner-kept", own);
    let app_key = crate::route_window::app_id_hash(plan, plan.facts.app_id.as_deref());
    let source = source.replace("/*app.key*/", &app_key);
    Ok(format!(
        "const scopeKey=\"{}\";{}",
        fingerprint,
        super::select_template(&source, "kept-work", dev && own)
    ))
}

#[derive(Default)]
pub(crate) struct InstanceSlots<'p> {
    kept: Vec<OwnSlot<'p>>,
    pub(crate) ordinary: bool,
}

impl<'p> InstanceSlots<'p> {
    pub(crate) fn select(plan: &'p Plan, dev: bool, instances: bool) -> Result<Self, String> {
        if !instances || plan.facts.cold_region.is_some() {
            return Ok(Self::default());
        }
        let kept = if dev || super::enabled(plan) {
            eligible(plan, true)?
        } else {
            Vec::new()
        };
        let owned = crate::resource::slots(plan)
            .iter()
            .filter(|&&id| plan.slots[id as usize].owner.is_some())
            .count();
        let ordinary = owned != kept.len();
        Ok(Self { kept, ordinary })
    }

    // Cache entries have lifetimes even when the page has no instance state.
    pub(crate) fn snapshot(&self, plan: &Plan) -> bool {
        !plan.facts.binding_graph.get()
            || self.ordinary
            || self.keeps()
            || plan.slots.iter().any(|s| s.owner.is_some())
            || plan.component_def_frames.iter().any(|df| df.slots.len > 0)
    }

    pub(crate) fn keeps(&self) -> bool {
        !self.kept.is_empty()
    }

    pub(crate) fn kept_depth(&self, reached_index: usize) -> Option<usize> {
        self.kept
            .iter()
            .find(|slot| slot.index == reached_index)
            .map(|slot| slot.depth)
    }
}

pub(super) fn instances(
    plan: &Plan,
    dev: bool,
    delayed: bool,
    startup: bool,
    slots: &InstanceSlots<'_>,
) -> String {
    let positions = slots
        .kept
        .iter()
        .enumerate()
        .map(|(position, slot)| (slot.index, position))
        .collect::<BTreeMap<_, _>>();
    let source = super::select_template(
        include_str!("route-instances.js"),
        "mixed-kept",
        slots.ordinary,
    );
    let source = super::select_template(&source, "owner-kept", slots.keeps());
    if !slots.keeps() {
        return source;
    }
    let runtime = super::select_template(include_str!("route-kept.js"), "kept-work", dev);
    let runtime = super::select_template(&runtime, "startup", startup);
    let runtime = super::select_template(&runtime, "kept-initializer", delayed);
    let runtime = super::select_template(&runtime, "kept-bindings", plan.facts.binding_graph.get());
    let bounds = restore_bounds(plan, &slots.kept);
    let runtime = super::select_template(&runtime, "kept-bounds", !bounds.is_empty());
    let bounds = optional(!bounds.is_empty(), || {
        format!("function keptBounds(row){{{bounds}return row;}}")
    });
    format!(
        "{}const routeOwn={},keptWidth={};{bounds}{}",
        source.lines().map(str::trim).collect::<String>(),
        serde_json::json!(positions),
        slots.kept.len(),
        runtime.lines().map(str::trim).collect::<String>()
    )
}

pub(super) fn wire(tail: String, commit: &str, own: bool) -> Result<String, String> {
    let finish = if own { "keptFinish();" } else { "" };
    let accepted = format!(
        "{commit}{finish}for(const key of routeLocals.keys())if(!routeSeen.has(key))routeLocals.delete(key);"
    );
    super::replace_once(&tail, commit, &accepted)
}

pub(crate) fn standalone(plan: &Plan) -> bool {
    super::joined(plan)
        && !super::input(plan)
        && !super::split::selected(plan)
        && !crate::route_window::enabled(plan)
        && plan.route_guards.is_empty()
        && plan.route_splits.is_empty()
        && !crate::commands::enabled(plan)
        && !crate::window_mode::enabled(plan)
        && plan.timers.is_empty()
        && plan.resources.is_empty()
        && plan.fetches.is_empty()
        && plan.mutations.is_empty()
        && plan.query_params.is_empty()
        && plan
            .routes
            .iter()
            .all(|r| !plan.str(r.pattern).contains(':'))
        && plan.slots.iter().all(|s| s.owner.is_none())
        && plan.derives.iter().all(|d| d.owner.is_none())
        && !crate::plan::has_prop(
            plan.bindings.iter(),
            exact_kernel_style::PropId::NavigationKey,
        )
        && plan
            .router
            .is_some_and(|router| crate::mutation::unread_router(plan, router))
}

pub(crate) fn opening_address() -> String {
    format!("try{{const d=routeURL(location.pathname+location.search,true);if(location.pathname+location.search!==d.url)history.replaceState(history.state,'',d.url+location.hash);}}catch(refusal){{r.textContent=JSON.stringify(refusal);return;}}")
}
