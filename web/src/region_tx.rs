//! Single-session transactional route-template splitting, validation-safe derive pruning,
//! and constant-derive folding.
use crate::control_emission::pick;
use crate::projection::nodes::LiveRows;
use crate::{
    active, census::Census, chunk_api, native_route::SplitOutcome, plan::Plan, regions, resource,
    routes, tab_keys,
};
use exact_core_engine::DevStyleSnapshot;
use exact_plan::{EventKind, Opcode, Value};
use std::collections::{BTreeMap, BTreeSet};

pub(crate) const TX_BOOT_MARK: &str = "/*tx.region.boot*/";
pub(crate) const TX_VAL_MARK: &str = "/*tx.region.val*/";

// The row writer reserves these sites before range and focus specialization.
// Record their distances from the loader so edits to the view cannot move them.
#[derive(Clone, Copy, Default)]
pub(crate) struct Writer {
    make: Option<usize>,
    paint: Option<usize>,
}

impl Writer {
    pub const MAKE: &str = "/*<tx.svg>*/";
    pub const PAINT: &str = "/*<tx.art>*/";

    pub fn record(js: &mut String) -> Self {
        let mut take = |slot: &str| {
            let at = js.find(slot)?;
            js.replace_range(at..at + slot.len(), "");
            Some(at)
        };
        Self {
            make: take(Self::MAKE),
            paint: take(Self::PAINT),
        }
    }

    pub fn relative_to(&mut self, end: usize) {
        self.make = self.make.map(|at| end - at);
        self.paint = self.paint.map(|at| end - at);
    }

    fn install(self, html: &mut String, end: usize) -> Result<(), String> {
        let paint = self.paint.ok_or("Missing deferred symbol writer")?;
        html.insert_str(end - paint, "else if(row.paint)row.paint(node);");
        if let Some(make) = self.make {
            html.insert_str(end - make, "row.make?.()??");
        }
        Ok(())
    }
}

#[derive(Clone)]
pub(crate) struct TxDoc {
    pub url: String,
    pub file: String,
    pub route_name: String,
    pub has_inline_tabs: bool,
    pub has_reactive_each: bool,
    pub has_cold_handlers: bool,
}

impl TxDoc {
    pub(crate) fn record(
        docs: &mut Vec<Self>,
        tx_route: Option<(String, bool, bool)>,
        split: bool,
        url: &str,
        file: &str,
        has_inline_tabs: bool,
    ) {
        if let Some((route_name, has_reactive_each, has_cold_handlers)) = tx_route.filter(|_| split)
        {
            let (url, file) = (url.to_owned(), file.to_owned());
            docs.push(Self {
                url,
                file,
                route_name,
                has_inline_tabs,
                has_reactive_each,
                has_cold_handlers,
            });
        }
    }

    pub(crate) fn init_plan_route(
        plan: &Plan,
        runner: &DevStyleSnapshot,
        url: &str,
        arms: &BTreeMap<u32, usize>,
        proj: &mut Plan,
        tx_cache: &mut crate::activation_cache::TxRouteCache,
    ) -> Option<(String, bool, bool)> {
        crate::control::admission::hand(plan, proj);
        proj.facts.route_arms = Some(arms.clone());
        proj.facts.name_guards.clone_from(&plan.facts.name_guards);
        proj.facts.tx_split = true;
        proj.facts.release_single_session = true;
        let f =
            tx_cache.get_or_compute(true, Some(arms), || crate::activation_cache::TxRouteFacts {
                constant_derives: constant_derives(proj, runner),
                has_reactive_each: crate::tx_opt::has_reactive_each(proj),
                has_cold_handlers: crate::tx_opt::has_cold_interactive_handlers(proj),
            });
        proj.facts.tx_constant_derives = f.constant_derives;
        let i = plan
            .route_pattern(url)
            .or_else(|| plan.route_index().fallback())?;
        Some((
            plan.str(plan.routes[i].name).to_owned(),
            f.has_reactive_each,
            f.has_cold_handlers,
        ))
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn prepare_projection_plan<'a>(
        tx_split: bool,
        release_single_session: bool,
        plan: &Plan<'a>,
        runner: &DevStyleSnapshot,
        url: &str,
        live_page: bool,
        activates: bool,
        base_live: bool,
        development: bool,
        census: &Census,
        has_region_scripts: bool,
        route_arms: &mut Option<BTreeMap<u32, usize>>,
        tx_cache: &mut crate::activation_cache::TxRouteCache,
        projection_plan: &mut Plan<'a>,
        own_selection: &mut bool,
    ) -> Option<(String, bool, bool)> {
        projection_plan.facts.release_single_session = release_single_session;
        if tx_split && !census.native && activates && base_live {
            *own_selection = true;
            let arms = route_arms.get_or_insert_with(|| regions::selection(plan, runner));
            return Self::init_plan_route(plan, runner, url, arms, projection_plan, tx_cache);
        }
        if release_single_session && !census.native && activates && base_live {
            projection_plan.facts.tx_constant_derives = tx_cache
                .get_or_compute(false, None, || crate::activation_cache::TxRouteFacts {
                    constant_derives: constant_derives(plan, runner),
                    has_reactive_each: false,
                    has_cold_handlers: false,
                })
                .constant_derives;
        }
        let arms = (census.shared_region_url && has_region_scripts)
            .then(|| regions::own_selection(plan, runner))
            .flatten()
            .or_else(|| crate::static_pages::live_route_arms(plan, runner, live_page, development));
        *own_selection = arms.is_some();
        if let Some(arms) = arms {
            crate::control::admission::hand(plan, projection_plan);
            projection_plan.facts.route_arms = Some(arms);
            projection_plan
                .facts
                .name_guards
                .clone_from(&plan.facts.name_guards);
        }
        None
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn run_splits(
        plan: &Plan,
        literal_regions: bool,
        tx_split: bool,
        routes: &[(String, String)],
        region_links: &BTreeMap<String, Vec<String>>,
        region_scripts: &BTreeMap<String, regions::Document>,
        tx_docs: &[Self],
        data_activations: &BTreeMap<String, std::ops::Range<usize>>,
        all_tabs: &crate::tab_keys::Selection,
        tabs_by_document: &mut BTreeMap<String, tab_keys::Script>,
        document_files: &mut BTreeSet<String>,
        files: &mut BTreeMap<String, Vec<u8>>,
        census: &mut Census,
        import_map: &mut crate::chunk_api::ImportMap,
    ) -> Result<crate::native_route::SplitOutcome, Box<exact_diag::Diagnostic>> {
        use crate::diagnostic::{self, refusal};
        let err = |msg: &'static str| move |why| refusal(diagnostic::STATIC, why, msg);
        let mut split = crate::native_route::SplitOutcome::default();
        if census.split_regions {
            split = regions::split(
                plan,
                literal_regions,
                routes,
                region_links,
                region_scripts,
                files,
                census,
                import_map,
            )
            .map_err(err("Restore the region emission boundary"))?;
            if let Some(script) = all_tabs.script {
                tabs_by_document
                    .extend(split.shells.iter().map(|(_, file)| (file.clone(), script)));
            }
            document_files.extend(split.shells.iter().map(|(_, file)| file.clone()));
        } else if tx_split && !tx_docs.is_empty() {
            split = split_tx(plan, routes, tx_docs, files, census, import_map, all_tabs)
                .map_err(err("Restore the transactional region split boundary"))?;
        }
        if census.data_regions {
            split = regions::data_split::split(
                plan,
                routes,
                data_activations,
                files,
                census,
                import_map,
            )
            .map_err(err("Restore the data split boundary"))?;
        }
        Ok(split)
    }
}

pub(crate) fn check_eligible(
    plan: &Plan,
    options: &crate::Build,
    census: &Census,
    snapshot: bool,
    literal_regions: bool,
    request_regions: bool,
) -> bool {
    eligible(
        plan,
        options.development,
        options.fragment.is_some(),
        census.embed.is_some(),
        snapshot,
        census.edit_only,
        literal_regions,
        request_regions,
    )
}

/// Whether `plan` qualifies for single-session transactional route-template splitting.
///
/// Refuses plans with guards, redirects, tabbed/split/windowed/drawn/visit-state routers,
/// or any non-link action (button, timer, `mutation.then`, module event, tool, sequence)
/// that writes the router slot or invokes a router navigation verb, guaranteeing that every
/// route transition enters exclusively through the async-aware `<a href>` or History handler.
pub(crate) fn eligible(
    plan: &Plan,
    development: bool,
    fragment: bool,
    embed: bool,
    snapshot: bool,
    edit_only: bool,
    literal_regions: bool,
    request_regions: bool,
) -> bool {
    let Some(router) = plan.router else {
        return false;
    };
    if plan.facts.replies.enabled()
        || development
        || fragment
        || embed
        || snapshot
        || edit_only
        || literal_regions
        || request_regions
        || plan.routes.len() < 2
        || routes::split::selected(plan)
        || plan.facts.drawings.enabled()
        || crate::window_mode::enabled(plan)
        || !plan.route_guards.is_empty()
        || !plan.redirects.is_empty()
        || plan.slots.iter().any(|s| s.owner.is_some())
        || plan.strings.iter().any(|s| {
            s.contains(TX_BOOT_MARK)
                || s.contains(TX_VAL_MARK)
                || s.contains(crate::tx_opt::TX_COLD_NAV_MARK)
        })
        || !routes::stateful(plan)
        || !routes::input(plan)
        || regions::guarded_frames(plan)
        || !regions::has_multi_route_guards(plan)
        || !worth_splitting(plan)
    {
        return false;
    }
    let mut actions = Vec::new();
    for h in &plan.handlers {
        if h.event != EventKind::Navigate {
            actions.push(h.action);
        } else if !regions::forwards_link(plan, h) {
            return false;
        }
    }
    actions.extend(plan.timers.iter().map(|t| t.action));
    actions.extend(plan.mutations.iter().filter_map(|m| m.then));
    actions.extend(plan.module_events.iter().map(|e| e.action));
    actions.extend(plan.tools.iter().map(|t| t.action));
    actions.extend(plan.sequences.iter().filter_map(|s| s.ended));
    plan.action_targets(actions).into_iter().all(|id| {
        let action = plan.action(id);
        !action.writes.iter().any(|w| plan.write(w).slot == router)
            && !active::walk(plan, vec![action.body])
                .iter()
                .any(|op| regions::changes_router(plan, op))
    })
}

fn worth_splitting(plan: &Plan) -> bool {
    let mut arm_mark = vec![0u32; plan.arms.len()];
    let mut node_mark = vec![0u32; plan.nodes.len()];
    let mut derive_mark = vec![0u32; plan.derives.len()];
    let mut guarded_nodes = Vec::new();
    let (mut total_w, mut max_w, mut max_c) = (0usize, 0usize, 0usize);
    let mut gen = 0u32;
    let str_bytes = |code: exact_plan::Code| -> usize {
        code.len as usize
            + active::walk(plan, vec![code])
                .into_iter()
                .filter(|d| d.op == Opcode::Str)
                .map(|d| plan.str(exact_plan::StrId(d.args[0] as u32)).len())
                .sum::<usize>()
    };
    let code_weight = |code: exact_plan::Code, derive_mark: &mut [u32], gen: u32| -> usize {
        let mut n = code.len as usize;
        for ins in active::walk(plan, vec![code]) {
            if ins.op == Opcode::Str {
                n += plan.str(exact_plan::StrId(ins.args[0] as u32)).len();
            } else if ins.op == Opcode::LoadDerive {
                let did = ins.args[0] as usize;
                if did < derive_mark.len() && derive_mark[did] != gen {
                    derive_mark[did] = gen;
                    n += str_bytes(plan.derives[did].body);
                }
            }
        }
        n
    };
    for rid in regions::route_guard_regions(plan) {
        gen += 1;
        guarded_nodes.clear();
        for arm in plan.region(exact_plan::RegionsId(rid)).arms.iter() {
            arm_mark[arm.0 as usize] = gen;
        }
        let mut changed = true;
        while changed {
            changed = false;
            for (nid, n) in plan.nodes.iter().enumerate() {
                if node_mark[nid] != gen
                    && (n.arm.is_some_and(|a| arm_mark[a.0 as usize] == gen)
                        || n.parent.is_some_and(|p| node_mark[p.0 as usize] == gen))
                {
                    node_mark[nid] = gen;
                    guarded_nodes.push(nid as u32);
                    changed = true;
                }
            }
            for r in &plan.regions {
                if r.arm.is_some_and(|a| arm_mark[a.0 as usize] == gen)
                    || r.parent.is_some_and(|p| node_mark[p.0 as usize] == gen)
                {
                    for arm in r.arms.iter() {
                        if arm_mark[arm.0 as usize] != gen {
                            arm_mark[arm.0 as usize] = gen;
                            changed = true;
                        }
                    }
                }
            }
        }
        let (mut weight, mut code_bytes) = (guarded_nodes.len(), 0usize);
        for &nid in &guarded_nodes {
            let node = plan.node(exact_plan::NodesId(nid));
            weight += node.bindings.len as usize + node.handlers.len as usize;
            for b in node.bindings.iter() {
                code_bytes += code_weight(plan.binding(b).expr, &mut derive_mark, gen);
            }
        }
        for r in &plan.regions {
            if r.arm.is_some_and(|a| arm_mark[a.0 as usize] == gen)
                || r.parent.is_some_and(|p| node_mark[p.0 as usize] == gen)
            {
                code_bytes += code_weight(r.subject, &mut derive_mark, gen)
                    + code_weight(r.key, &mut derive_mark, gen);
            }
        }
        total_w += weight;
        max_w = max_w.max(weight);
        max_c = max_c.max(code_bytes);
    }
    // The loader and integrity hashes cost about 500 compressed bytes per cold document.
    (total_w - max_w) >= 80 || max_c >= 1200
}

/// Fold large literals and computed results that save space over their dependencies.
pub(crate) fn constant_derives(
    plan: &Plan,
    runner: &DevStyleSnapshot,
) -> crate::plan::ConstantDerives {
    let mut pure = Vec::new();
    let mut serialized = vec![None; plan.derives.len()];
    let mut lengths = vec![0usize; plan.derives.len()];
    for (i, d) in plan.derives.iter().enumerate() {
        if d.owner.is_some() || d.unsettled || crate::derive::validation_candidate(plan, d.body) {
            continue;
        }
        let (mut ok, mut deps) = (true, Vec::new());
        for ins in active::walk(plan, vec![d.body]) {
            if crate::tx_opt::needs_live_input(&ins)
                || matches!(
                    ins.op,
                    Opcode::LoadParam | Opcode::LoadItem | Opcode::LoadBound
                )
            {
                ok = false;
                break;
            }
            if ins.op == Opcode::LoadDerive && ins.args[0] as usize != i {
                deps.push(ins.args[0] as u32);
            }
        }
        if ok {
            deps.sort_unstable();
            deps.dedup();
            if let Some(val) = runner.derive(plan.str(d.name)).as_ref().and_then(js_value) {
                lengths[i] = val.len();
                serialized[i] = Some(val);
            }
            pure.push((i as u32, deps));
        }
    }
    let mut folded = BTreeMap::new();
    for (id, deps) in pure {
        if serialized[id as usize].is_none() {
            continue;
        }
        let lit_len = lengths[id as usize];
        let dep_bytes: usize = deps
            .iter()
            .filter_map(|&dep| lengths.get(dep as usize))
            .sum();
        if (deps.is_empty() && lit_len >= 512) || (dep_bytes > 0 && lit_len + 32 < dep_bytes) {
            if let Some(lit) = serialized[id as usize].take() {
                folded.insert(id, lit);
            }
        }
    }
    crate::tx_opt::prune_constant_record_fields(plan, runner, &mut folded, js_value);
    crate::plan::ConstantDerives::new(folded)
}

fn js_value(v: &Value) -> Option<String> {
    let mut out = String::new();
    push_js_value(v, &mut out).then_some(out)
}

fn push_js_value(v: &Value, out: &mut String) -> bool {
    match v {
        Value::Unit => out.push_str("undefined"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Number(n) if !n.is_finite() => return false,
        Value::Number(n) if *n == 0.0 && n.is_sign_negative() => out.push_str("-0"),
        Value::Number(n) => out.push_str(&exact_core_eval::format_number(*n)),
        exact_plan::str_value!() => {
            let s = v.text();
            if s.bytes()
                .all(|b| (0x20..0x7f).contains(&b) && !matches!(b, b'"' | b'\\' | b'<' | b'>'))
            {
                out.push('"');
                out.push_str(s);
                out.push('"');
            } else {
                out.push_str(&resource::quote(s));
            }
        }
        Value::Option(None) => out.push_str("null"),
        Value::Option(Some(inner)) => return push_js_value(inner, out),
        Value::List(items) | Value::Record(items) => {
            out.push('[');
            for (idx, item) in items.iter().enumerate() {
                if idx > 0 {
                    out.push(',');
                }
                if !push_js_value(item, out) {
                    return false;
                }
            }
            out.push(']');
        }
    }
    true
}

/// Build shared SRI-verified sibling route template ES modules and patch every
/// single-session transactional cold document with its import map & lazy loader.
pub(crate) fn split_tx(
    plan: &Plan,
    documents: &[(String, String)],
    tx_docs: &[TxDoc],
    files: &mut BTreeMap<String, Vec<u8>>,
    census: &mut Census,
    import_map: &mut chunk_api::ImportMap,
    all_tabs: &tab_keys::Selection,
) -> Result<SplitOutcome, String> {
    let mut outcome = SplitOutcome::default();
    if tx_docs.is_empty() {
        return Ok(outcome);
    }

    // 1. Collect one concrete sample URL per declared route.
    let fallback = plan.route_index().fallback();
    let mut samples = vec![None; plan.routes.len()];
    for (url, file) in documents {
        if let Some(route) = plan.route_pattern(url).or(fallback) {
            samples[route].get_or_insert((url.as_str(), file.as_str()));
        }
    }

    let defer_nav = tx_docs
        .iter()
        .all(|doc| census.boots[&doc.file].nav.is_some());

    // 2. Intersect top-level session bindings across all cold transactional documents so
    // shared template modules reference only names present in every cold session.
    let shared = tx_docs
        .iter()
        .map(|doc| census.boots[&doc.file].rows)
        .reduce(LiveRows::common)
        .unwrap_or_default();
    let mut common_bound: Option<BTreeSet<String>> = None;
    let mut any_written: BTreeSet<String> = BTreeSet::new();
    let mut seen_route_shapes: BTreeSet<(&str, bool, bool, bool)> = BTreeSet::new();
    for doc in tx_docs {
        if !seen_route_shapes.insert((
            doc.route_name.as_str(),
            doc.has_inline_tabs,
            doc.has_reactive_each,
            doc.has_cold_handlers,
        )) {
            continue;
        }
        let html = std::str::from_utf8(files.get(&doc.file).ok_or("Missing tx document")?)
            .map_err(|e| e.to_string())?;
        let script = extract_tx_script(html)?;
        let probe = script
            .replacen(
                TX_BOOT_MARK,
                "let regionViews,regionLoads,regionNavSeq,regionLoad,regionContext,regionEnsureCss,regionValidators,regionRegisterValidators,regionRegisterMutations,regionUrlMap,regionNavPath,loadNav;",
                1,
            )
            .replacen(crate::tx_opt::TX_COLD_NAV_MARK, "{}", 1);
        let wrapped = format!("function _s(){{{probe}}}");
        let (bound, written) = chunk_api::session_names(&wrapped)?;
        any_written.extend(written);
        common_bound = Some(match common_bound {
            None => bound,
            Some(prev) => prev.intersection(&bound).cloned().collect(),
        });
    }
    if defer_nav {
        const NAV_WRITTEN: &[&str] = &[
            "nav",
            "published",
            "traversing",
            "publishing",
            "record",
            "writing",
            "routeMove",
            "routeHref",
            "routeCommitFn",
            "routeScrollRestore",
            "regionNavSeq",
        ];
        any_written.extend(NAV_WRITTEN.iter().map(|&s| s.to_owned()));
    }
    let common_bound = common_bound.unwrap_or_default();
    let canonical_session = build_canonical_session(&common_bound, &any_written);

    // 3. Emit one template expression per route (including proved static routes so live
    // sessions can SPA-navigate into them with live root state intact).
    let (derives_flag, bindings_flag) = crate::bindings::selection(plan);
    let binding_graph =
        bindings_flag || resource::sources::platforms(plan) || crate::mode::retained(plan);
    let instances = crate::bindings::scoped(plan) || routes::expanded(plan);
    let flat = !plan.regions.is_empty();
    let reached_len = resource::slots(plan).len();

    let mut any_hoisted_mutations = false;
    let mut any_dynamic_validators = false;
    let mut artwork = BTreeSet::new();
    let mut raw_templates = BTreeMap::new();
    for (route_row, sample) in plan.routes.iter().zip(samples) {
        let name = plan.str(route_row.name).to_string();
        let Some((sample_url, _)) = sample else {
            continue;
        };
        let runner = plan.boot(sample_url).map_err(|d| d.message)?;
        let arms = regions::selection(plan, &runner);
        let tabs = tab_keys::select_arms(plan, arms.clone());
        let mut selected_plan = plan.selection();
        selected_plan.facts.route_arms = Some(arms);
        selected_plan.facts.tx_split = true;
        selected_plan.facts.motion.clone_from(&plan.facts.motion);
        selected_plan.facts.release_single_session = true;
        selected_plan.facts.authored_tab_keys = tabs.authored.clone();
        selected_plan.facts.derive_cache.set(derives_flag);
        selected_plan.facts.binding_graph.set(binding_graph);
        selected_plan.facts.flat_view.set(flat);
        selected_plan.facts.tx_constant_derives = constant_derives(&selected_plan, &runner);
        selected_plan
            .facts
            .length_stops
            .get_or_init(|| census.length_stops.clone());

        let mut local = Census::default();
        local.length_stops = census.length_stops.clone();
        local.row_markup.clone_from(&census.row_markup);
        local.scheme_cookie = census.scheme_cookie.clone();
        local.region_template = true;
        local.defer_art = !shared.has_artwork();
        local.mixed = true;
        local.member_tables = Some(String::new());
        local.css_sheet = std::mem::take(&mut census.css_sheet);
        local.css_sheet_used = Some(BTreeSet::new());

        let emitted = (|| -> Result<String, String> {
            let shapes = selected_plan
                .facts
                .shapes
                .get_or_init(|| crate::shapes::Shapes::select(&selected_plan, &mut local));
            let view_expr = resource::view(&selected_plan, None, None, &mut local, instances)?;
            if !local.refusals.is_empty() {
                return Err(format!("Route {name} template: {:?}", local.refusals));
            }
            // Register validators absent from any cold document before allowing a commit.
            let mut reg_vals = Vec::new();
            for vid in crate::derive::route_validators(&selected_plan) {
                if !common_bound.contains(&format!("d{vid}")) {
                    crate::derive::call(&selected_plan, vid, &crate::expr::Scope::default())?;
                    reg_vals.push(format!("()=>d{vid}('')"));
                }
            }
            let val_install = if reg_vals.is_empty() {
                String::new()
            } else {
                any_dynamic_validators = true;
                format!("regionRegisterValidators([{}]);", reg_vals.join(","))
            };
            let mut_install =
                crate::tx_opt::emit_sibling_mutation_registration(&selected_plan, &mut local)?;
            any_hoisted_mutations |= !mut_install.is_empty();
            let rows = selected_plan.facts.live_rows.take();
            if rows.has_artwork() {
                artwork.insert(name.clone());
            }
            let mut helpers = rows.helpers(plan, shared, local.defer_art);
            let facts = &selected_plan.facts;
            if facts.expr_finite.get() && !common_bound.contains("finite") {
                crate::expr::Helper::Finite.require(&selected_plan);
            }
            helpers.push_str(&facts.expr_helpers.get().definitions(false, false)?);
            let mut derives = String::new();
            for body in selected_plan.facts.derive_functions.borrow().values() {
                derives.push_str(body);
            }
            let view_code = shapes.runtime(reached_len, true) + &local.view_functions.take();
            let row_tables = crate::markup::row::tables(&mut local);
            let tables = local.member_tables.as_deref().unwrap_or_default();
            let css_pairs = local
                .css_sheet
                .rules_pairs(local.css_sheet_used.as_ref().unwrap());
            let css_install = if css_pairs.is_empty() {
                String::new()
            } else {
                format!(
                    "regionEnsureCss({});",
                    serde_json::to_string(&css_pairs).unwrap()
                )
            };
            let tab_install = tabs
                .script
                .and(all_tabs.script)
                .map(tab_keys::idempotent_inline_install)
                .unwrap_or_default();
            Ok(format!("(()=>{{{css_install}{tab_install}{tables}{row_tables}{helpers}{derives}{val_install}{mut_install}{view_code}return ()=>({view_expr});}})()"))
        })();
        census.css_sheet = std::mem::take(&mut local.css_sheet);
        for (key, classes) in local.emitted {
            census.emitted.entry(key).or_default().extend(classes);
        }
        raw_templates.insert(name, emitted?);
    }

    const NAV_MODULE_KEY: &str = "__tx_nav__";
    if defer_nav {
        raw_templates.insert(
            NAV_MODULE_KEY.to_owned(),
            crate::tx_opt::build_nav_module(plan)?,
        );
    }

    // 4. Close every template (plus optional deferred nav module) over the common session
    // context and hash into regions/<hash>.js.
    let (mut closed_modules, context_literal) =
        chunk_api::close_templates(&raw_templates, &canonical_session)?;
    const SESSION_HELPERS: &[&str] = &[
        "$art",
        "$symbolRow",
        "$symbolSource",
        "$image",
        "$media",
        "$href",
        "$mcss",
        "finite",
        "kept",
        "derived",
        "region",
        "each",
        "controlRow",
        "controlEditor",
        "controlPublish",
        "regionEnsureCss",
        "regionRegisterValidators",
        "regionRegisterMutations",
        "act",
        "routeHref",
        "routeMove",
        "routePaint",
        "routeRevision",
    ];
    for (name, module_source) in &closed_modules {
        let missing = chunk_api::missing_session_helpers(module_source, SESSION_HELPERS)?;
        if !missing.is_empty() {
            return Err(format!("Split route {name} calls session helper(s) {missing:?} absent from a cold document"));
        }
    }
    let mut store_mod = |src: String| {
        let path = format!("regions/{}.js", chunk_api::digest(src.as_bytes()));
        files.insert(path.clone(), src.into_bytes());
        path
    };
    let nav_path = closed_modules.remove(NAV_MODULE_KEY).map(&mut store_mod);
    let url_map_json = defer_nav
        .then(|| crate::tx_opt::literal_url_map_json(plan))
        .unwrap_or_default();
    let template_paths: BTreeMap<_, _> = closed_modules
        .into_iter()
        .map(|(name, src)| (name, store_mod(src)))
        .collect();
    let loader = crate::tx_wake::inline_loader();
    let nav_shim = nav_path.as_deref().map_or_else(String::new, |np| {
        format!(
            "const regionUrlMap={url_map_json},regionNavPath={};\
const loadNav=()=>navMod?Promise.resolve(navMod):(navLoad??=loadRegion(regionNavPath).then(m=>(navMod=m.default(regionContext()))).catch(e=>{{navLoad=null;throw e;}}));",
            resource::quote(np)
        )
    });
    let (val_decl, val_repl) = if any_dynamic_validators {
        (
            ",regionValidators=[];function regionRegisterValidators(list){for(const fn of list)if(!regionValidators.includes(fn))regionValidators.push(fn);}",
            "for(const v of regionValidators)v('');",
        )
    } else {
        (";", "")
    };
    let mut_decl = pick(any_hoisted_mutations, "function regionRegisterMutations(srcs,muts){for(const[s,req]of srcs)if(!sources[s])sources[s]=req;for(const[m,dec,th]of muts)if(!mutations[m].decode){mutations[m].decode=dec;mutations[m].then=th;}}");
    type RouteMeta = (String, BTreeMap<String, String>, Option<(String, String)>);
    let mut route_meta: std::collections::HashMap<(&str, bool), RouteMeta> = Default::default();
    let mut entries = BTreeMap::new();
    for doc in tx_docs {
        let html = std::str::from_utf8(files.get(&doc.file).ok_or("Missing tx document")?)
            .map_err(|e| e.to_string())?;
        let boot = census
            .boots
            .get_mut(&doc.file)
            .ok_or("Missing transaction boot")?;
        let doc_has_keep = boot.rows.kept;
        let (paths_json, base_integrity, base_map) = route_meta
            .entry((doc.route_name.as_str(), doc_has_keep))
            .or_insert_with(|| {
                let (mut sibling_paths, mut integrity) = (BTreeMap::new(), BTreeMap::new());
                // A kept subtree needs its own template on first departure for offline Back.
                for (route_name, path) in &template_paths {
                    if doc_has_keep || route_name != &doc.route_name {
                        sibling_paths.insert(route_name.as_str(), path.as_str());
                        integrity.insert(format!("/{path}"), regions::sri_of(path));
                    }
                }
                if let Some(np) = &nav_path {
                    integrity.insert(format!("/{np}"), regions::sri_of(np));
                }
                let paths = crate::sanitize::escape_inline_script(
                    &serde_json::to_string(&sibling_paths).unwrap(),
                );
                let map = (!integrity.is_empty()).then(|| regions::import_map_markup(&integrity));
                (paths, integrity, map)
            });
        let css_json = serde_json::to_string(&extract_inlined_classes(html)).unwrap();
        let route_lit = resource::quote(&doc.route_name);
        let tabs_flag = pick(doc.has_inline_tabs, "r._exactTabs=1;");
        let load_fn = if doc_has_keep {
            format!(
                "const coldRoute={route_lit};let coldReady=false,regionNavSeq=0,regionScope;\
const regionContext=()=>regionScope??={context_literal};\
{nav_shim}\
function regionLoad(name){{const tasks=[];if(!coldReady&&name!==coldRoute){{if(!regionLoads.has(coldRoute)){{const cp=regionPaths[coldRoute];if(cp)regionLoads.set(coldRoute,loadRegion(cp).then(m=>{{const f=m.default(regionContext());regionViews.set(coldRoute,f);coldReady=true;return f;}}).finally(()=>regionLoads.delete(coldRoute)));}}if(regionLoads.has(coldRoute))tasks.push(regionLoads.get(coldRoute));}}if(!regionViews.has(name)){{if(!regionLoads.has(name)){{const p=regionPaths[name];if(!p)return Promise.reject(Error('Unknown region: '+name));regionLoads.set(name,loadRegion(p).then(m=>{{const f=m.default(regionContext());regionViews.set(name,f);return f;}}).finally(()=>regionLoads.delete(name)));}}tasks.push(regionLoads.get(name));}}return tasks.length?Promise.all(tasks):undefined;}}"
            )
        } else {
            format!(
                "let regionNavSeq=0,regionScope;\
const regionContext=()=>regionScope??={context_literal};\
{nav_shim}\
function regionLoad(name){{if(regionViews.has(name))return;if(!regionLoads.has(name)){{const p=regionPaths[name];if(!p)return Promise.reject(Error('Unknown region: '+name));regionLoads.set(name,loadRegion(p).then(m=>{{const f=m.default(regionContext());regionViews.set(name,f);return f;}}).finally(()=>regionLoads.delete(name)));}}return regionLoads.get(name);}}"
            )
        };
        let mut boot_shim = format!(
            "{tabs_flag}const regionPaths={paths_json},regionCss=new Set({css_json}){val_decl}{mut_decl}\
function regionEnsureCss(rows){{let a='';for(const[k,v]of rows)if(!regionCss.has(k)){{regionCss.add(k);a+='.'+k+'{{'+v+'}}';}}if(a){{const s=document.createElement('style');s.textContent=a;document.head.appendChild(s);}}}}\
{loader}"
        );
        let suffix = format!(
            "const regionViews=new Map([[{route_lit},coldView]]),regionLoads=new Map();\
{load_fn}"
        );
        boot_shim.push_str(&suffix);
        *boot.split.as_mut().ok_or("Missing region boot offset")? += suffix.len();
        let init_expr = defer_nav
            .then(|| crate::tx_opt::cold_nav_init(plan, &doc.route_name, &doc.url, boot))
            .transpose()?;
        let end = html
            .find(TX_BOOT_MARK)
            .ok_or("Missing transaction loader")?;
        if html[end + TX_BOOT_MARK.len()..].contains(TX_BOOT_MARK) {
            return Err(format!("Duplicate tx boot marker in {}", doc.file));
        }
        let mut html = std::borrow::Cow::Borrowed(html);
        if !boot.rows.has_artwork()
            && artwork
                .iter()
                .any(|name| doc_has_keep || name != &doc.route_name)
        {
            boot.writer.install(html.to_mut(), end)?;
        }
        if let Some(expr) = &init_expr {
            boot.nav_len = expr.len();
            boot.session_len += expr.len() - crate::tx_opt::TX_COLD_NAV_MARK.len();
        }
        boot.extend_tail_removal(boot_shim.len() - TX_BOOT_MARK.len());
        let pairs = [
            (TX_BOOT_MARK, boot_shim.as_str()),
            (TX_VAL_MARK, val_repl),
            (
                crate::tx_opt::TX_COLD_NAV_MARK,
                init_expr.as_deref().unwrap_or(""),
            ),
        ];
        let mut patched = crate::mutation::replace_many(
            &html,
            &pairs[..2 + usize::from(init_expr.is_some())],
            false,
        )
        .ok_or("Missing transaction loader")?;
        let (mut boot_module, mut deferred_map) = (None, None);
        if let Some(deferred) =
            crate::tx_wake::maybe_defer_boot(plan, boot, doc, &patched, base_integrity, files)?
        {
            boot.cold = false;
            patched = deferred.html;
            deferred_map = (!deferred.integrity.is_empty())
                .then(|| regions::import_map_markup(&deferred.integrity));
            boot_module = Some(deferred.boot_path);
        }
        let final_html =
            if let Some((map_markup, map_digest)) = deferred_map.as_ref().or(base_map.as_ref()) {
                // Keep the import map outside the children that the cold view adopts.
                let insert_at = patched
                    .rfind("</head>")
                    .or_else(|| patched.rfind("<script>(()=>{"))
                    .ok_or_else(|| format!("Missing </head> or inline script in {}", doc.file))?;
                let mut out = String::with_capacity(patched.len() + map_markup.len());
                out.push_str(&patched[..insert_at]);
                out.push_str(map_markup);
                out.push_str(&patched[insert_at..]);
                import_map.insert(
                    doc.file.clone(),
                    (insert_at..insert_at + map_markup.len(), map_digest.clone()),
                );
                out
            } else {
                patched
            };
        files.insert(doc.file.clone(), final_html.into_bytes());
        outcome.scripted.push(doc.file.clone());
        if let Some(tpl) = template_paths.get(&doc.route_name) {
            let mut entry = serde_json::json!({
                "template": format!("/{tpl}"),
                "route": doc.route_name,
                "single_session": true,
            });
            if let Some(bp) = boot_module {
                entry["boot"] = format!("/{bp}").into();
            }
            entries.insert(doc.file.clone(), entry);
        }
    }

    outcome.verified_template_modules = true;
    census.regions = Some(serde_json::json!({
        "templates": template_paths.iter().map(|(n, s)| (n, format!("/{s}"))).collect::<BTreeMap<_, _>>(),
        "patterns": plan.routes.iter().map(|r| (plan.str(r.name), plan.str(r.pattern))).collect::<BTreeMap<_, _>>(),
        "entries": entries,
        "single_session": true,
    }));
    Ok(outcome)
}

fn extract_tx_script(html: &str) -> Result<&str, String> {
    let mark = html
        .find(TX_BOOT_MARK)
        .ok_or("Missing tx boot marker in cold document")?;
    let start = html[..mark]
        .rfind("<script>(()=>{")
        .ok_or("Missing inline script opener before tx boot marker")?
        + "<script>(()=>{".len();
    let end = mark
        + html[mark..]
            .find("})();</script>")
            .ok_or("Missing inline script closer after tx boot marker")?;
    Ok(&html[start..end])
}

fn build_canonical_session(bound: &BTreeSet<String>, written: &BTreeSet<String>) -> String {
    use std::fmt::Write;
    let mut out = String::with_capacity(16 + bound.len() * 16);
    out.push_str("function _s(){");
    for name in bound {
        let _ = if written.contains(name) {
            write!(out, "let {name}=0;{name}=1;")
        } else {
            write!(out, "const {name}=0;")
        };
    }
    out.push('}');
    out
}

/// Extract `.e<id>{` class names already emitted in the cold document's `<style>` block.
fn extract_inlined_classes(html: &str) -> Vec<&str> {
    let Some(css) = html
        .split_once("<style>")
        .and_then(|(_, rest)| rest.split_once("</style>"))
        .map(|(css, _)| css)
    else {
        return Vec::new();
    };
    let (bytes, mut out, mut i) = (css.as_bytes(), Vec::new(), 0);
    while i < bytes.len() {
        if bytes[i] == b'.' && bytes.get(i + 1) == Some(&b'e') {
            let mut j = i + 2;
            while j < bytes.len() && bytes[j].is_ascii_alphanumeric() {
                j += 1;
            }
            if bytes.get(j) == Some(&b'{') && j > i + 2 {
                out.push(&css[i + 1..j]);
            }
            i = j;
        } else {
            i += 1;
        }
    }
    out
}

#[cfg(test)]
#[path = "region_tx_tests.rs"]
mod tests;
