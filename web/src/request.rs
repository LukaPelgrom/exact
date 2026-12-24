//! Anonymous request documents through CoreEngine (LLP 1153.004).
//! Prepare once alongside the static publication. A `None` answer leaves the
//! request with the static host, including guards that need browser state.
use crate::{census::Census, output, plan::Plan, projection, route_documents, snapshot};
use exact_core_engine::{style_snapshot::RequestPlan, Capability, CoreEngine};
use exact_core_route::{RouteTables, Routes};
use exact_diag::Diagnostic;
use exact_engine_api::{Calls, Engine, Reply, Verdict, Work};
use exact_plan::{EventKind, RenderPolicy, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, Read};
use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

#[path = "request_fetch.rs"]
mod transport;
use transport::Budget;
pub use transport::{Get, Limits, Upstream};

#[derive(Debug)]
pub struct Answer {
    pub status: u16,
    pub location: Option<String>,
    pub html: String,
    /// For server diagnostics only. Never include this in the response body.
    pub refusal: Option<String>,
}

impl Answer {
    pub fn headers(&self) -> impl Iterator<Item = (&'static str, &str)> {
        [
            ("Cache-Control", "no-store"),
            ("Content-Type", "text/html; charset=utf-8"),
        ]
        .into_iter()
        .chain(self.location.as_deref().map(|url| ("Location", url)))
    }

    fn document(status: u16, html: String) -> Self {
        Self {
            status,
            html,
            location: None,
            refusal: None,
        }
    }

    fn redirect(status: u16, url: String) -> Self {
        Self {
            location: Some(url),
            ..Self::document(status, String::new())
        }
    }

    fn error(status: u16, why: impl Into<String>) -> Self {
        Self {
            refusal: Some(why.into()),
            ..Self::document(status, String::new())
        }
    }

    fn refused(why: impl Into<String>) -> Self {
        Self::error(500, why)
    }
}

/// The release plan and document inputs. No request borrows the compiler or app directory.
pub struct Server {
    request: Option<RequestPlan>,
    routes: Arc<RouteTables>,
    policies: BTreeMap<usize, Policy>,
    documents: Vec<(String, String)>,
    missing: String,
    title: String,
    lang: String,
    scheme: &'static str,
    fonts: String,
    app_head: String,
    viewport: String,
    options: crate::routes::codec::Options,
    asset_urls: Arc<BTreeMap<String, String>>,
    asset_dims: Arc<BTreeMap<String, (u32, u32)>>,
    control_paint: BTreeMap<usize, String>,
    mode_css: BTreeMap<(String, usize), String>,
    pointer: crate::viewport_pointer::Sheet,
    paired: bool,
}

/// Compile, admit and project the ordinary release once. Serve its files alongside this renderer.
pub fn prepare(app: &Path) -> Result<Server, Vec<Diagnostic>> {
    let build = crate::Build {
        app: app.into(),
        out: Default::default(),
        development: false,
        fragment: None,
    };
    let mut census = Census::default();
    census.prepare_requests = true;
    let prepared = crate::prepare_recorded(&build, &mut census)?;
    Ok(*prepared.server.expect("request preparation selected"))
}

/// Compile for a single request. A long-lived host should use [`prepare`] and [`render_compiled`].
pub fn render<R: Read>(
    app: &Path,
    url: &str,
    limits: Limits,
    fetch: impl Fn(Get<'_>) -> io::Result<Upstream<R>> + Sync,
) -> Result<Option<Answer>, Vec<Diagnostic>> {
    Ok(render_compiled(&prepare(app)?, url, limits, fetch))
}

/// Render one origin-relative path and query. The host supplies a single-hop
/// transport that observes the given deadline through the last body read.
pub fn render_compiled<R: Read>(
    server: &Server,
    url: &str,
    limits: Limits,
    fetch: impl Fn(Get<'_>) -> io::Result<Upstream<R>> + Sync,
) -> Option<Answer> {
    server.respond(url, limits, fetch, Instant::now)
}

impl Server {
    pub(crate) fn from_publication(
        plan: &Plan,
        census: &Census,
        shared: &route_documents::Shared,
        files: &BTreeMap<String, Vec<u8>>,
    ) -> Result<Self, Box<Diagnostic>> {
        let routing = plan.shared_routing();
        let routes = routing
            .routes
            .map_err(projection::unsupported)?
            .ok_or_else(|| projection::unsupported("Declare a router for request rendering"))?;
        let missing = if plan.routes.iter().any(|r| r.notfound) {
            files
                .get("404.html")
                .map(|bytes| String::from_utf8(bytes.clone()))
                .transpose()
                .map_err(|e| projection::unsupported(e.to_string()))?
                .unwrap_or_default()
        } else {
            String::new()
        };
        let mut policies = BTreeMap::new();
        for (sample, _) in shared.routes {
            if let Some(i) = plan.route_pattern(sample) {
                if plan.routes[i].render == RenderPolicy::Request {
                    policies.insert(i, policy(plan, &routes, sample));
                }
            }
        }
        let request = policies
            .values()
            .any(|p| matches!(p, Policy::Render(_)))
            .then(|| RequestPlan::new(routing.index, snapshot::host().column))
            .transpose()
            .map_err(projection::unsupported)?;
        Ok(Self {
            request,
            policies,
            routes,
            documents: shared.routes.to_vec(),
            missing,
            title: shared.title.into(),
            lang: shared.lang.into(),
            scheme: census.edit_scheme,
            fonts: shared.fonts.into(),
            app_head: shared.app_head.into(),
            viewport: shared.viewport_meta.clone()?,
            options: plan.facts.route_options.clone(),
            asset_urls: plan.facts.asset_urls.clone(),
            asset_dims: plan.facts.asset_dims.clone(),
            control_paint: census.control_paint.clone(),
            mode_css: shared.control_mode_css.clone(),
            pointer: census.pointer.clone(),
            paired: shared.control_paired_paint,
        })
    }

    fn respond<R: Read>(
        &self,
        url: &str,
        limits: Limits,
        fetch: impl Fn(Get<'_>) -> io::Result<Upstream<R>> + Sync,
        now: impl Fn() -> Instant + Sync,
    ) -> Option<Answer> {
        let mut budget = Budget::new(limits, &now);
        let routes = Routes::sharing(self.routes.clone());
        let missing = || Answer::document(404, self.missing.clone());
        if url.contains('#') || url.bytes().any(|b| b.is_ascii_control()) {
            return Some(Answer::error(400, "Supply the encoded path and query"));
        }
        let (canonical, redirect) = match routes.web_request(url) {
            Ok(pair) => pair,
            Err(e) if e.reason == exact_location::Reason::UnknownRoute => return Some(missing()),
            Err(e) => return Some(Answer::error(400, e.to_string())),
        };
        if let Some(status) = redirect {
            return Some(Answer::redirect(status, canonical));
        }
        let Some(route) = routes.table.matches_pattern_index(&canonical) else {
            return Some(missing());
        };
        let inputs = match self.policies.get(&route)? {
            Policy::Shell => return None,
            Policy::Refuse(why) => return Some(Answer::refused(why)),
            Policy::Render(inputs) => inputs,
        };
        let result = (|| {
            budget.check()?;
            let request = self.request.as_ref().expect("admitted request route");
            let mut engine = request.engine(snapshot::host()).map_err(Answer::refused)?;
            engine
                .open(&canonical)
                .map_err(|e| Answer::refused(e.to_string()))?;
            settle(&mut engine, &canonical, inputs, &mut budget, &fetch)?;
            let settled = request
                .project(&engine)
                .map_err(Answer::refused)?
                .ok_or_else(|| Answer::error(502, "The view did not handle a failed resource"))?;
            let document = self.document(&settled)?;
            budget.check()?;
            Ok(document)
        })();
        Some(result.unwrap_or_else(|response| response))
    }

    fn document(&self, settled: &exact_core_engine::DevStyleSnapshot) -> Result<Answer, Answer> {
        let mut source = Plan::new(settled.plan());
        source.facts.asset_dims = self.asset_dims.clone();
        source.facts.asset_urls = self.asset_urls.clone();
        source.facts.route_options = self.options.clone();
        let mut census = Census::default();
        census.native = true;
        census.edit_scheme = self.scheme;
        census.control_paint.clone_from(&self.control_paint);
        census.mode_css.clone_from(&self.mode_css);
        census.pointer.clone_from(&self.pointer);
        let mut page = projection::project_plan(
            Plan::for_projection(&source, settled.plan()),
            settled,
            None,
            &self.documents,
            &mut census,
            (false, false),
        )
        .map_err(|d| Answer::refused(d.message))?;
        if let Some(d) = census.refusals.values().next() {
            return Err(Answer::refused(&d.message));
        }
        if page.has_inline_script
            || !page.activation.is_empty()
            || !page.request_head.html.is_empty()
        {
            return Err(Answer::refused(
                "Serve the published shell for a page that needs activation",
            ));
        }
        page.app_head.clone_from(&self.app_head);
        if crate::grouped::selected(&source) {
            page.grouped_style = crate::grouped::document_sheet(&source, settled, false);
        }
        let insets = projection::styles::reads_local_inset(&self.pointer.css);
        let sheets = route_documents::sheets(
            &source,
            &mut census,
            &page,
            &self.fonts,
            insets,
            self.paired,
            None,
        );
        let html = output::open_document(
            &self.title,
            &self.lang,
            &page,
            (census.ink_order, &sheets.root_css, self.pointer.sheets().1),
            &self.viewport,
            false,
        );
        Ok(Answer::document(
            page.head.status.unwrap_or(200),
            html + output::DOCUMENT_END,
        ))
    }
}

fn browser_source(plan: &exact_plan::Plan, resource: &exact_plan::ResourcesRow) -> bool {
    let name = plan.str(resource.source);
    crate::resource::sources::platform(plan, resource)
        || name == "exactAccount"
        || plan.fetch_named(name).is_none()
}

enum Policy {
    Shell,
    Refuse(String),
    Render(BTreeSet<String>),
}

// Resolve the guard's dependencies and the route-name branches once, at publication.
// The request engine alone decides the guard and the branches that depend on data.
fn policy(plan: &Plan, routes: &RouteTables, sample: &str) -> Policy {
    // Launch includes the implicit root and every background tab. A redirect
    // can hold on its own guard before the engine commits a new URL.
    let mut predicates = Vec::new();
    if !plan.route_guards.is_empty() {
        let (router, refusal) = routes.table.launch(sample, false);
        if let Some(error) = refusal {
            return Policy::Refuse(error.message);
        }
        let mut pending: Vec<_> = router
            .tabs
            .iter()
            .flat_map(|tab| &tab.stack)
            .filter_map(|entry| routes.table.index_named(&entry.name))
            .collect();
        let mut visited = BTreeSet::new();
        while let Some(route) = pending.pop() {
            if !visited.insert(route) {
                continue;
            }
            // Each row already includes its ancestor guards.
            for guard in &plan.route_guards {
                if guard.route.0 as usize == route {
                    predicates.push(guard.predicate);
                    pending.push(guard.redirect_to.0 as usize);
                }
            }
        }
    }
    let mut inputs = BTreeSet::new();
    for read in crate::active::walk(plan, predicates) {
        let id = read.args[0] as usize;
        if read.op == exact_plan::Opcode::LoadSlot && plan.slots[id].persist {
            return Policy::Shell;
        }
        if crate::active::reads_resource(read.op) {
            let resource = &plan.resources[id];
            if browser_source(plan, resource) {
                return Policy::Shell;
            }
            inputs.insert(plan.str(resource.name).to_owned());
        }
    }
    for resource in &plan.resources {
        if browser_source(plan, resource) {
            return Policy::Refuse(format!(
                "Serve the published shell for {}()",
                plan.str(resource.source)
            ));
        }
    }
    if crate::admission::auth::declared(plan)
        || !plan.timers.is_empty()
        || crate::web_persist::has_persisted_slots(plan)
    {
        return Policy::Refuse("Serve the published shell for client state or timers".into());
    }
    let runner = match plan.boot(sample) {
        Ok(runner) => runner,
        Err(d) => return Policy::Refuse(d.message),
    };
    let mut selected = plan.selection();
    selected.facts.route_arms = Some(crate::regions::selection(plan, &runner));
    if plan.nodes.iter().any(|node| {
        plan.events(&node).any(|event| event != EventKind::Navigate)
            && crate::regions::included(&selected, node.parent, node.arm)
    }) {
        return Policy::Refuse("Serve the published shell for a page with event handlers".into());
    }
    Policy::Render(inputs)
}

type Request = Work<Capability>;

fn settle<R: Read>(
    engine: &mut CoreEngine,
    canonical: &str,
    inputs: &BTreeSet<String>,
    budget: &mut Budget<'_>,
    fetch: &(impl Fn(Get<'_>) -> io::Result<Upstream<R>> + Sync),
) -> Result<(), Answer> {
    let mut deferred: Vec<Request> = Vec::new();
    loop {
        let destination = engine.url();
        if destination != canonical {
            return Err(Answer::redirect(302, destination));
        }
        if !engine.take_calls().is_empty() {
            return Err(Answer::refused("Serve the published shell for app calls"));
        }
        let mut work = engine.take_work();
        deferred.retain(|w| engine.accepts_reply(&w.capability));
        work.append(&mut deferred);
        if engine.slot_by_name("@route_hold") == Some(&Value::Bool(true)) {
            (work, deferred) = work
                .into_iter()
                .partition(|w| inputs.contains(w.target.as_str()));
            if work.is_empty() {
                return Err(Answer::refused("The route guard has no remaining input"));
            }
        }
        if work.is_empty() {
            return Ok(());
        }
        let replies = budget.wave(engine, &work, fetch)?;
        for (request, reply) in work.iter().zip(replies) {
            if !engine.accepts_reply(&request.capability) {
                continue;
            }
            deliver(engine, request, reply)?;
            let destination = engine.url();
            if destination != canonical {
                return Err(Answer::redirect(302, destination));
            }
        }
    }
}

fn deliver(engine: &mut CoreEngine, request: &Request, reply: Reply) -> Result<(), Answer> {
    let verdict = engine.deliver(&request.capability, reply);
    if verdict != Verdict::Accepted {
        return Err(Answer::refused(format!(
            "Reply to {} refused. {verdict:?}",
            request.target
        )));
    }
    Ok(())
}

#[cfg(test)]
#[path = "request_tests.rs"]
mod regressions_tests;
