//! Pure-input memoization of `resource::script` across concrete documents of a publication
//! (`LLP 1243.001` D4).
//!
//! Large multi-document publications (`apps/shop`, Curve B1, Curve E2 with 256+ interactive
//! `pages="@static"` documents) project many concrete documents that share identical
//! `resource::script` inputs. This module captures the complete set of inputs that
//! `resource::script` reads from `Plan`, `Page`, and `Census` into an explicit hashable key
//! `ActivationInput`, stores the emitted `ActivationOutput`, and replays it identically on
//! cache hits.

use crate::census::Census;
use crate::plan::{Facts, Plan};
use crate::projection::Page;
use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ops::Range;

/// Complete key of every input `resource::script` reads across documents of one publication.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct ActivationInput {
    route_arms: Option<BTreeMap<u32, usize>>,
    pattern_cover: bool,
    defer_cover: bool,
    defer_route_links: bool,
    development: bool,
    split_regions: bool,
    data_regions: bool,
    literal_regions: bool,
    shared_region_url: bool,
    region_template: bool,
    route_launch: bool,
    cold: crate::control::ColdControls,
    cold_control: Option<bool>,
    request_head_html: String,
    initial_read: bool,
    window_baked: bool,
    live_style_choice: bool,
    live_length: bool,
    authored_tab_keys: BTreeSet<u32>,
    fragment_mode: Option<String>,
    unreachable_destructive: BTreeSet<u32>,
    row_markup_present: bool,
    viewport_bake_keys: Vec<(u32, bool)>,
    tx_split: bool,
    release_single_session: bool,
    tx_constant_derives_hash: [u8; 32],
    css_sheet_enabled: bool,
    #[cfg(test)]
    url_leak_seed: Option<String>,
}

/// Complete output written by `resource::script` onto `Page` and `Census`.
#[derive(Clone)]
pub(crate) struct ActivationOutput {
    activation: String,
    activation_view: Option<Range<usize>>,
    activation_module: bool,
    region_edits: Vec<crate::regions::Edit>,
    control_hooks: Option<crate::control::Hooks>,
    shape_data: String,
    view_helpers: crate::expr::Helpers,
    viewport_activation: bool,
    has_inline_script: bool,
    route_href: bool,
    deferred_href: bool,
    rebind_controls: bool,
    cold_control: Option<bool>,
    boot: crate::tx_lazy::Boot,
    row_helpers: String,
    css_uses_delta: Vec<(usize, usize)>,
    // Census deltas
    route_selectors: BTreeMap<(String, String), usize>,
    mode_css: BTreeMap<(String, usize), String>,
    emitted: BTreeMap<String, BTreeSet<&'static str>>,
    document_handlers: BTreeMap<String, BTreeSet<&'static str>>,
    emitted_handlers: usize,
    root_height: bool,
    local_insets: u32,
    paired_paint: bool,
    input: bool,
    events_multiple: bool,
    mode_children: bool,
    editable_button_layout: bool,
    row_tables: BTreeSet<u32>,
    list_windows: crate::list_window::Selection,
    // Plan fact flags toggled during script generation
    expr_helpers: crate::expr::Helpers,
    flags: ScriptFlags<bool>,
    local_insets_fact: u32,
}

// Replay enables the flags captured for this script and preserves earlier selections.
type ScriptFlags<T> = [T; 20];

fn script_flags(facts: &Facts) -> ScriptFlags<&Cell<bool>> {
    [
        &facts.expr_finite,
        &facts.list_maximum,
        &facts.flat_view,
        &facts.view_each,
        &facts.covered_regions,
        &facts.member_collection,
        &facts.member_version,
        &facts.visit_resource_inputs,
        &facts.binding_graph,
        &facts.derive_cache,
        &facts.route_href,
        &facts.fragment_href,
        &facts.route_encode,
        &facts.embed_non_doc,
        &facts.dynamic_setter,
        &facts.transition_css,
        &facts.container_units,
        &facts.emitted_press_haptic,
        &facts.scoped_dialog,
        &facts.unscoped_dialog,
    ]
}

#[derive(Default)]
pub(crate) struct ActivationCache {
    entries: HashMap<ActivationInput, ActivationOutput>,
    #[cfg(test)]
    pub(crate) hits: usize,
    #[cfg(test)]
    pub(crate) misses: usize,
}

impl ActivationCache {
    /// Whether `resource::script` can be safely memoized for this build mode.
    /// Development builds collect inspector and edit records while emitting the view.
    pub(crate) fn eligible(plan: &Plan, census: &Census) -> bool {
        !census.development
            && census.paint.is_none()
            && census.edit_scripts.is_none()
            && census.sites.is_empty()
            && census.embed.is_none()
            && census.fragment.is_none()
            && plan.facts.cold_region.is_none()
    }

    pub(crate) fn key(plan: &Plan, page: &Page, census: &Census) -> ActivationInput {
        ActivationInput {
            route_arms: plan.facts.route_arms.clone(),
            pattern_cover: census.pattern_cover,
            defer_cover: census.defer_cover,
            defer_route_links: census.defer_route_links,
            development: census.development,
            split_regions: census.split_regions,
            data_regions: census.data_regions,
            literal_regions: census.literal_regions,
            shared_region_url: census.shared_region_url,
            region_template: census.region_template,
            route_launch: census.route_launch,
            cold: page.cold,
            cold_control: page.cold_control,
            request_head_html: page.request_head.html.clone(),
            initial_read: page.initial_read,
            window_baked: page.window_baked,
            live_style_choice: plan.facts.live_style_choice,
            live_length: plan.facts.live_length,
            authored_tab_keys: plan.facts.authored_tab_keys.clone(),
            fragment_mode: census.fragment_mode.clone(),
            unreachable_destructive: census.unreachable_destructive.iter().map(|n| n.0).collect(),
            row_markup_present: census.row_markup.is_some(),
            viewport_bake_keys: plan
                .facts
                .viewport_bake
                .iter()
                .map(|(&k, (_, b))| (k, *b))
                .collect(),
            tx_split: plan.facts.tx_split,
            release_single_session: plan.facts.release_single_session,
            tx_constant_derives_hash: plan.facts.tx_constant_derives.hash(),
            css_sheet_enabled: census.css_sheet.enabled,
            #[cfg(test)]
            url_leak_seed: None,
        }
    }

    pub(crate) fn run(plan: &Plan, page: &mut Page, census: &mut Census) -> Result<(), String> {
        let Some(cache_rc) = Self::eligible(plan, census)
            .then(|| census.activation_cache.clone())
            .flatten()
        else {
            return crate::resource::script(plan, page, census);
        };
        let key = Self::key(plan, page, census);
        {
            let cache = cache_rc.borrow();
            if let Some(output) = cache.entries.get(&key) {
                apply_output(plan, page, census, output);
                drop(cache);
                #[cfg(test)]
                {
                    cache_rc.borrow_mut().hits += 1;
                }
                return Ok(());
            }
        }
        let prev_mode_css = census.mode_css.clone();
        let prev_emitted_handlers = census.emitted_handlers;
        let prev_css_uses = census.css_sheet.snapshot_uses();
        crate::resource::script(plan, page, census)?;
        if census.refusals.is_empty() {
            let output = capture_output(
                plan,
                page,
                census,
                &prev_mode_css,
                prev_emitted_handlers,
                &prev_css_uses,
            );
            let mut cache = cache_rc.borrow_mut();
            #[cfg(test)]
            {
                cache.misses += 1;
            }
            cache.entries.insert(key, output);
        }
        Ok(())
    }
}

fn capture_output(
    plan: &Plan,
    page: &Page,
    census: &Census,
    prev_mode_css: &BTreeMap<(String, usize), String>,
    prev_emitted_handlers: usize,
    prev_css_uses: &[usize],
) -> ActivationOutput {
    let mut mode_css = BTreeMap::new();
    for (k, v) in &census.mode_css {
        if prev_mode_css.get(k) != Some(v) {
            mode_css.insert(k.clone(), v.clone());
        }
    }
    ActivationOutput {
        activation: page.activation.clone(),
        activation_view: page.activation_view.clone(),
        activation_module: page.activation_module,
        region_edits: page.region_edits.clone(),
        control_hooks: page.control_hooks.clone(),
        shape_data: page.shape_data.clone(),
        view_helpers: page.view_helpers,
        viewport_activation: page.viewport_activation,
        has_inline_script: page.has_inline_script,
        route_href: page.route_href,
        deferred_href: page.deferred_href,
        rebind_controls: page.rebind_controls,
        cold_control: page.cold_control,
        boot: page.boot,
        row_helpers: page.row_helpers.clone(),
        css_uses_delta: census.css_sheet.diff_uses(prev_css_uses),
        route_selectors: census.route_selectors.clone(),
        mode_css,
        emitted: census.emitted.clone(),
        document_handlers: census.document_handlers.clone(),
        emitted_handlers: census
            .emitted_handlers
            .saturating_sub(prev_emitted_handlers),
        root_height: census.root_height,
        local_insets: census.local_insets,
        paired_paint: census.paired_paint,
        input: census.input,
        events_multiple: census.events_multiple,
        mode_children: census.mode_children,
        editable_button_layout: census.editable_button_layout,
        row_tables: census.row_tables.clone(),
        list_windows: census.list_windows.clone(),
        expr_helpers: plan.facts.expr_helpers.get(),
        flags: script_flags(&plan.facts).map(Cell::get),
        local_insets_fact: plan.facts.local_insets.get(),
    }
}

fn apply_output(plan: &Plan, page: &mut Page, census: &mut Census, out: &ActivationOutput) {
    page.activation.clone_from(&out.activation);
    census.css_sheet.replay_uses(&out.css_uses_delta);
    page.activation_view.clone_from(&out.activation_view);
    page.activation_module = out.activation_module;
    page.region_edits.clone_from(&out.region_edits);
    page.control_hooks.clone_from(&out.control_hooks);
    page.shape_data.clone_from(&out.shape_data);
    page.view_helpers = out.view_helpers;
    page.viewport_activation |= out.viewport_activation;
    page.has_inline_script |= out.has_inline_script;
    page.route_href |= out.route_href;
    page.deferred_href |= out.deferred_href;
    page.rebind_controls |= out.rebind_controls;
    page.cold_control = out.cold_control;
    page.boot = out.boot;
    page.row_helpers.clone_from(&out.row_helpers);

    for (k, v) in &out.route_selectors {
        if census.route_selectors.get(k) != Some(v) {
            census.route_selectors.insert(k.clone(), *v);
        }
    }
    for (k, v) in &out.mode_css {
        if census.mode_css.get(k) != Some(v) {
            census.mode_css.insert(k.clone(), v.clone());
        }
    }
    for (dst, src) in [
        (&mut census.emitted, &out.emitted),
        (&mut census.document_handlers, &out.document_handlers),
    ] {
        for (k, set) in src {
            if let Some(s) = dst.get_mut(k) {
                s.extend(set.iter().copied());
            } else {
                dst.insert(k.clone(), set.clone());
            }
        }
    }
    census.emitted_handlers += out.emitted_handlers;
    census.root_height |= out.root_height;
    census.local_insets |= out.local_insets;
    census.paired_paint |= out.paired_paint;
    census.input |= out.input;
    census.events_multiple |= out.events_multiple;
    census.mode_children |= out.mode_children;
    census.editable_button_layout |= out.editable_button_layout;
    census.row_tables.extend(out.row_tables.iter().copied());
    census.list_windows.merge_from(&out.list_windows);

    let facts = &plan.facts;
    facts.expr_helpers.set(out.expr_helpers);
    facts
        .local_insets
        .set(facts.local_insets.get() | out.local_insets_fact);
    for (flag, enabled) in script_flags(facts).into_iter().zip(out.flags) {
        if enabled {
            flag.set(true);
        }
    }
}

/// Route-arm-keyed cache of pure `tx_split` / `release_single_session` plan facts so large
/// parameterized `pages=` publications compute constant derives and route predicates once per
/// distinct route shape rather than once per concrete URL.
#[derive(Clone)]
pub(crate) struct TxRouteFacts {
    pub(crate) constant_derives: crate::plan::ConstantDerives,
    pub(crate) has_reactive_each: bool,
    pub(crate) has_cold_handlers: bool,
}

#[derive(Default)]
pub(crate) struct TxRouteCache {
    by_arms: [HashMap<BTreeMap<u32, usize>, TxRouteFacts>; 2],
    without_arms: [Option<TxRouteFacts>; 2],
}

impl TxRouteCache {
    pub(crate) fn get_or_compute<F>(
        &mut self,
        tx_split: bool,
        arms: Option<&BTreeMap<u32, usize>>,
        compute: F,
    ) -> TxRouteFacts
    where
        F: FnOnce() -> TxRouteFacts,
    {
        let index = usize::from(tx_split);
        let Some(arms) = arms else {
            return self.without_arms[index].get_or_insert_with(compute).clone();
        };
        let entries = &mut self.by_arms[index];
        if let Some(hit) = entries.get(arms) {
            return hit.clone();
        }
        let facts = compute();
        entries.insert(arms.clone(), facts.clone());
        facts
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{census::Census, drawing, plan::ConstantDerives, prepare_for, ColdEntries};

    #[test]
    fn seeded_activation_cache_tx_split_constant_derives_matches_uncached() {
        let mut items = String::new();
        for i in 1..=6 {
            items.push_str(&format!(
                "    Doc(slug=\"doc-{i}\", title=\"Guide {i}\", body=\"Detailed technical reference guide {i} covering multi-page static publication caching, CSS sheet replay, and transactional route splitting.\"),\n"
            ));
        }
        let src = format!(
            concat!(
                "type Doc = {{ slug: string, title: string, body: string }}\n",
                "fn allDocs() -> Doc[] = [\n",
                "{items}",
                "]\n",
                "routes nav\n",
                "  home \"/\" render=build\n",
                "  doc \"/docs/:slug\" render=build pages=allDocs().map(d => d.slug)\n",
                "  notfound render=build\n",
                "component App\n",
                "  state q = \"\"\n",
                "  state tab = \"a\"\n",
                "  derive docs = allDocs()\n",
                "  derive cur = top(nav)\n",
                "  derive active = cur.name == \"doc\" ? first(docs.filter(d => d.slug == cur.params.slug)) : none\n",
                "  action follow(u: string)\n",
                "    nav = go(nav, u)\n",
                "  action editQ(v: string)\n",
                "    q = v\n",
                "  action pick(t: string)\n",
                "    tab = t\n",
                "  view\n",
                "    column navigationKey=`${{cur.id}}` navigate=follow padding=16 background-color=\"#ffffff\"\n",
                "      header padding=12 background-color=\"#f8fafc\"\n",
                "        link href=path(\"home\")\n",
                "          text \"Home\"\n",
                "        input type=\"text\" value=q input=editQ aria-label=\"Search\" padding=8\n",
                "      if cur.name == \"home\"\n",
                "        column gap=8 padding=12\n",
                "          h1 \"Portal Home\"\n",
                "          for d in docs key=d.slug\n",
                "            link href=path(\"doc\", d.slug) padding=8\n",
                "              text d.title\n",
                "      elif cur.name == \"doc\":\n",
                "        match active\n",
                "          case some(d)\n",
                "            column gap=8 padding=12\n",
                "              head title=d.title description=d.body\n",
                "              h1 d.title\n",
                "              text d.body\n",
                "              row role=\"tablist\" gap=8\n",
                "                button role=\"tab\" press=pick(\"a\") padding=8\n",
                "                  text \"A\"\n",
                "                button role=\"tab\" press=pick(\"b\") padding=8\n",
                "                  text \"B\"\n",
                "              text (tab == \"a\" ? d.title : d.body)\n",
                "          case none\n",
                "            text \"Missing\"\n",
                "      else\n",
                "        text \"404\"\n",
            ),
            items = items,
        );
        let dir = tempfile::tempdir().unwrap();
        let app = dir.path().join("app");
        std::fs::create_dir_all(&app).unwrap();
        std::fs::write(
            app.join("app.json"),
            r#"{"name":"Docs","app":{"id":"test.docs.cache","name":"Docs"}}"#,
        )
        .unwrap();
        std::fs::write(app.join("app.contract"), &src).unwrap();

        let prepare = |out: &str, census: &mut Census| {
            prepare_for(
                &crate::tests::options(&app, &dir.path().join(out)),
                census,
                None,
                ColdEntries::Automatic,
                drawing::Transport::Worker,
                None,
                &mut std::path::Path::canonicalize,
            )
            .unwrap()
        };
        let mut c_on = Census::default();
        let on = prepare("on", &mut c_on);

        let mut c_off = Census::default();
        std::rc::Rc::get_mut(&mut c_off.publication_work)
            .unwrap()
            .disable_activation_cache = true;
        let off = prepare("off", &mut c_off);

        assert_eq!(c_on.publication_work.row_label_scans.get(), 1);
        assert_eq!(c_off.publication_work.row_label_scans.get(), 1);
        let cache = c_on.activation_cache.as_ref().unwrap().borrow();
        assert!(
            cache.hits >= 5,
            "6 concrete /docs/:slug pages with folded tx_constant_derives must hit ActivationCache (hits={}, misses={})",
            cache.hits,
            cache.misses
        );
        assert_eq!(
            on.files, off.files,
            "ActivationCache output must be 100% byte-identical to uncached build"
        );

        // Seeded mutation (W1): differing tx_constant_derives must produce distinct cache keys.
        let compiled = contract::compile(&src).unwrap();
        let mut p1 = Plan::new(&compiled);
        let mut p2 = Plan::new(&compiled);
        p1.facts.tx_constant_derives = ConstantDerives::new(BTreeMap::from([(0u32, "[1]".into())]));
        p2.facts.tx_constant_derives = ConstantDerives::new(BTreeMap::from([(0u32, "[2]".into())]));
        let page = Page::default();
        let census = Census::default();
        assert_ne!(
            ActivationCache::key(&p1, &page, &census),
            ActivationCache::key(&p2, &page, &census),
            "different folded constant derives must never share an ActivationCache entry"
        );
    }
}
