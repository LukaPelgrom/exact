//! The development host runtime: the host template of a development page, its reply hook,
//! and the omitted-style and member-target hooks it places in that template.
use super::*;
use crate::control_emission::{choose, pick};
use crate::events::Template;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;
const MEMBER_TARGET: &str = "hostTargets[0][e.resource]";
pub(super) fn mutation_sends(plan: &Plan) -> Checked<(bool, bool)> {
    use exact_plan::{bytecode::instructions, SlotsId, StrId};
    let (module, mut any_send, mut app_send) = (&plan.facts.app_module, false, false);
    for action in &plan.actions {
        let mut sent = BTreeSet::new();
        let mut written = BTreeSet::new();
        for step in instructions(plan.code(action.body)) {
            let op = step.map_err(|error| format!("{error:?}"))?;
            if op.op == Opcode::Send {
                any_send = true;
                let Some(mutation) = plan.mutations.get(op.args[0] as usize) else {
                    return Err("unknown mutation".into());
                };
                sent.insert(mutation.slot);
                app_send |=
                    module.enabled() && module.has_source(plan.str(StrId(op.args[1] as u32)));
            } else if op.op == Opcode::StoreSlot && !plan.mutations.is_empty() {
                written.insert(SlotsId(op.args[0] as u32));
            }
        }
        if let Some(slot) = sent.intersection(&written).next() {
            let name = plan.str(plan.slot(*slot).name);
            return Err(format!(
                "An action cannot send and assign the same mutation (`{name}`). Move the assignment to a separate action."
            ));
        }
    }
    Ok((any_send, app_send))
}

pub(super) fn host_runtime(plan: &Plan, census: &Census, reply_cause: bool) -> Checked<String> {
    let window = crate::window_mode::enabled(plan);
    let blur = plan.facts.route_blur.get();
    let modes = crate::mode::retained(plan);
    let leaves = modes && crate::leaf_updates::enabled(plan);
    let previous = choose(window, "hostStamp?.rows", "hostStamp");
    let result = if window { "rows" } else { "stamp" };
    let (commit, prepared, finish) = if window {
        // A redirect can install the final view's stamp inside hostCommit.
        let finish = if blur {
            "};if(mode)mode.present??=present;else present();\n"
        } else {
            "};if(mode)mode.present=present;else present();\n"
        };
        ("  const mode=modeTurn,rowsAtCommit=prepared;hostCommit();\n  const present=(tuple=modeTuple)=>{\n", "rowsAtCommit", finish)
    } else if blur {
        // The outer call sees the final rows after history accepts the redirect.
        (
            "  hostCommit();if(routeBlur.field)return;\n",
            "prepared",
            "",
        )
    } else {
        ("  hostCommit();\n", "prepared", "")
    };
    let (mut stamp, selection) = if modes {
        (if leaves {
            format!("  const leaves=Array.from(leafPaint,([node,row])=>[node,hostModeEntries.get(node._row),row]);\n{commit}  const changed=hostModeChanged(leaves), next=hostModeStamp({prepared},{previous},true);\n  const {result}=changed&&next==={previous}?{{...next}}:next;\n")
        } else {
            format!("  const clean=typeof leafPaint==='undefined'||!leafPaint.size;\n{commit}  const {result}=hostModeStamp({prepared},{previous},clean);\n")
        }, "      const entry=hostSites[n.dataset.site],selection=n._row?.selection?JSON.parse(n._row.selection())[property]:undefined;\n")
    } else {
        // Lazy rows share all source items and keys. Stamp each owner once per commit.
        let stamp = if census.list_windows.lazy {
            "const owners=new Map(),stamp=JSON.stringify(prepared,(k,v)=>{if(k==='_w'&&typeof v?.emit==='function'){if(owners.has(v))return owners.get(v);owners.set(v,owners.size);}return v;});"
        } else {
            "const stamp=JSON.stringify(prepared);"
        };
        let stamp = if !window && blur {
            format!("{commit}  {stamp}\n")
        } else {
            format!("  {stamp}\n{commit}")
        };
        (stamp,
         "      const entry=hostSites[n.dataset.site],selection=n.dataset.selection?JSON.parse(n.dataset.selection)[property]:undefined;\n")
    };
    stamp.push_if(window, "  const stamp=rows===hostStamp?.rows&&tuple===hostStamp.mode?hostStamp:{rows,mode:tuple};\n");
    let revision =
        format!("  if(stamp!==hostStamp){{hostStamp=stamp;hostAdvance();}}\n{finish}}};\n");
    let mut runtime = String::with_capacity(32 * 1024);
    for part in [
        include_str!("host-dev-start.js"),
        &stamp,
        &revision,
        include_str!("host-edit.js"),
        include_str!("host-dev.js"),
        selection,
    ] {
        runtime.push_str(part);
    }
    let components = !plan.component_uses.is_empty();
    let callers = |t| {
        crate::routes::select_template(t, "mounted-caller", components && census.session_selection)
    };
    let style_js = crate::routes::select_template(
        &crate::routes::select_template(
            &callers(include_str!("host-dev-style.js")),
            "selection",
            census
                .sites
                .iter()
                .any(|site| site.get("selections").is_some()),
        ),
        "token-links",
        !plan.theme.is_empty() || census.paint.is_some(),
    );
    runtime.push_str(&style_js);
    let module = &plan.facts.app_module;
    runtime.push_if(
        census.session_selection && !module.asset_path.is_empty() && !module.has_owned_sources(),
        "  async waitForAppModule(){await $appModP;},\n",
    );
    runtime.push_str(if census.session_selection {
        "  mounted:(sites,elements=[...r.querySelectorAll('[data-site]')])=>elements."
    } else {
        "  mounted:sites=>[...r.querySelectorAll('[data-site]')]."
    });
    let mount = crate::routes::select_template(
        include_str!("host-dev-mount.js"),
        "slot-frames",
        !plan.keyed_fills().is_empty(),
    );
    runtime.push_str(&crate::routes::select_template(
        &mount,
        "component-frames",
        components,
    ));
    runtime.push_str(&host_reply(include_str!("host-dev-end.js"), reply_cause)?);
    runtime.push_if(
        census.session_selection,
        include_str!("host-dev-selection.js"),
    );
    if modes {
        runtime.push_if(leaves, include_str!("host-mode-leaves.js"));
        runtime.push_str(include_str!("host-mode-stamp.js"));
        runtime.push_str(if leaves {
            "    const entry=before?.fields===fields&&before.below===below?before:{fields,below};\n    hostModeEntries.set(row,Object.assign(entry,{row}));\n    return entry;\n"
        } else {
            "    if(before?.fields===fields&&before.below===below){before.row=row;return before;}\n    return {row,fields,below};\n"
        });
        runtime.push_str(include_str!("host-mode-stamp-end.js"));
        runtime.push_str(include_str!("host-mode-trace.js"));
        let tuple = pick(
            census.sites.iter().any(|s| s.get("tuple").is_some()),
            "hostSites[node.dataset.site].tuple??",
        );
        let _ = writeln!(runtime, "    const node=nodes[row.node], tuple={tuple}node.closest('[data-exact-mode]')?.dataset.exactMode;");
        runtime.push_str(include_str!("host-mode.js"));
    }
    if crate::resource::sources::keyed(plan) {
        runtime.patch(
            MEMBER_TARGET,
            "hostTargets[0][resources[e.resource].family??e.resource]",
        )?;
    }
    if census.uses_omitted_style_reader() {
        runtime = omitted_style_runtime(&runtime)?;
    }
    if census
        .paint
        .as_ref()
        .is_some_and(|paint| paint.install_ranges)
    {
        runtime.push_str(&callers(include_str!("host-edit-ranges.js")));
        runtime.push_if(
            census.editable_button_layout,
            include_str!("host-edit-layout.js"),
        );
    }
    Ok(crate::events::compact_script(&runtime))
}

const STYLE_LOOKUP: &str = "const nodes=[...r.querySelectorAll('[data-site]')],number=n=>nodes.indexOf(n),numeric=/^(?:node )?([0-9]+)$/.exec(id);\n    const first=numeric&&Number(numeric[1])<=0xffffffff?nodes[Number(numeric[1])]:this.node(id);";
const STYLE_READ: &str = "const read=n=>{";

fn omitted_style_runtime(base: &str) -> Checked<String> {
    use crate::active::events::replace_once;
    let mut indexed = replace_once(
        base,
        STYLE_LOOKUP,
        r"hostStyleVisits=0;
    const nodes=hostMutations?hostNodes:[...r.querySelectorAll('[data-site]')];
    const number=n=>hostMutations?hostNumbers.get(n):nodes.indexOf(n),numeric=/^(?:node )?([0-9]+)$/.exec(id);
    hostStyleVisits++;
    const first=numeric&&Number(numeric[1])<=0xffffffff?nodes[Number(numeric[1])]:hostMutations?hostNamed.get(id):this.node(id);",
    )?;
    indexed.patch(
        STYLE_READ,
        "const read=n=>hostOmittedTrace(n,property,resolve(n));\n    const resolve=n=>{",
    )?;
    indexed.push_str(include_str!("host-style-index.js"));
    Ok(indexed)
}

pub(super) fn host_reply(template: &str, reply_cause: bool) -> Checked<String> {
    let reply = if reply_cause {
        concat!(
            "(ticket,reply)=>{let refusal;reply.refused=error=>{refusal=error;};",
            "const replied=complete(capabilities.find(c=>c.ticket===ticket),reply);",
            "const commit=replied==='CommitRefused';",
            "if(!commit&&(replied!=='ReplyRefused'||!refusal))return replied;",
            "const error=commit?(refusal??turn.error):refusal;",
            "return {[commit?'reply_commit_refused':'reply_refused']:{cause:error.message??JSON.stringify(error)}};}"
        )
    } else {
        "(ticket,reply)=>complete(capabilities.find(c=>c.ticket===ticket),reply)"
    };
    crate::active::events::replace_once(template, "/*reply.host*/", reply)
}

pub(super) fn reply_recovery(
    template: &str,
    reply_source: bool,
    reply_cause: bool,
) -> Checked<String> {
    let recovery = "turn(apply({failure:['error',turn.error.message,'']}))";
    let observe = pick(reply_cause, "reply.refused?.(turn.error),");
    let with_verdict = format!("({observe}{recovery},verdict=result)");
    crate::active::events::replace_once(
        template,
        "/*reply.recovery*/",
        choose(reply_source, &with_verdict, recovery),
    )
}

pub(super) fn checkpoint(
    template: &str,
    local: bool,
    late: bool,
    instances: Option<&crate::routes::InstanceSlots<'_>>,
) -> Checked<String> {
    let (save, restore) = pick(late, ("initialized,", "initialized=saved.initialized;"));
    let (locals, rollback) = match instances {
        Some(slots) if slots.keeps() => (
            ",kept:keptBegin(),instances:structuredClone(routeLocals)",
            "routeLocals=saved.instances;keptFinish(saved.kept,true);",
        ),
        Some(_) => (
            ",instances:structuredClone(routeLocals)",
            "routeLocals=saved.instances;",
        ),
        None => ("", ""),
    };
    // Without the request fields the preceding slot or control already ends in a comma.
    let locals = if local {
        locals.trim_start_matches(',')
    } else {
        locals
    };
    crate::control_emission::parts(
        template,
        &[
            ("late-save", save),
            ("late-restore", restore),
            ("instance-save", locals),
            ("instance-restore", rollback),
        ],
    )
}

pub(super) fn page_request_template(plan: &Plan, writes: bool, managed: bool) -> String {
    // Host-managed pages and writes that can land later need the scheduler.
    let scheduled = managed
        || !plan.mutation_failures.is_empty()
        || crate::admission::auth::declared(plan)
        || plan
            .mutations
            .iter()
            .any(|m| m.mode == exact_plan::MutationMode::Queue || m.then.is_some());
    request_template(include_str!("mutation.js"), writes, scheduled)
}

// Each decoded failure is a fresh record. Its identity lets the handler acknowledge
// that send without overwriting a later answer or cancelling a retry (LLP 1172.013 E11).
pub(super) fn failure_actions(
    template: &mut String,
    preparation: bool,
    resources: bool,
) -> Checked<()> {
    template.patch_all(&[
        (
            "if(success&&mutation.then)mutation.due=sample();",
            "recordReply(mutation,answer.failure);",
        ),
        ("result=turn(m.then);", "result=runReply(m);"),
        (
            "if(hidden)return verdict='Accepted';",
            "if(hidden||!r.isConnected)return verdict='Accepted';",
        ),
    ])?;
    // A chain of synchronous failures can keep just one completion outstanding.
    template.after(
        "pumping=true;",
        &format!("let remaining={};", exact_plan_analysis::TIMER_FIRE_LIMIT),
    )?;
    template.after("if(!due)break;", "if(--remaining<0)return stopLanding();")?;
    template.before(
        "if(mutation.mode==='queue'",
        "if(mutation.completed?.length>=64)throw Error('completion queue full');",
    )?;
    template.patch(
        "mutation.active.length>=64",
        "mutation.active.length+(mutation.completed?.length||0)>=64",
    )?;
    template.after("m.waiting=[];", "if(m.completed)m.completed=[];")?;
    if preparation {
        // A synchronous preparation failure changes status. Wait until the action
        // has read its snapshot, then prepare every send in statement order.
        template.patch_all(&[
            ("function send(", "function prepareSend("),
            (
                "/*mode.body*/",
                "try{/*mode.body*/for(const args of sends)prepareSend(...args);}finally{sends.length=0;}",
            ),
            ("head.request=requestFor(source,args);", ""),
            ("mutation.active.push(head);", "startSend(mutation,head);"),
            (
                "head.request=requestFor(head.source,head.args);m.active.push(head);",
                "startSend(m,head);",
            ),
            ("if(m.active.some(e=>!e.capability))m.failure=null;", ""),
        ])?;
    }
    let script =
        crate::routes::select_template(include_str!("mutation-failures.js"), "refresh", resources);
    template.push_script(&crate::routes::select_template(
        &script,
        "preparation",
        preparation,
    ));
    Ok(())
}

pub(super) fn request_template(source: &str, writes: bool, scheduled: bool) -> String {
    let source = crate::routes::select_template(source, "scheduled", writes && scheduled);
    crate::routes::select_template(&source, "writes", writes)
}

fn reference_transaction(source: &str, local: bool, writes: bool) -> Checked<String> {
    transaction_with_requests(
        &reply_recovery(&request_template(source, writes, true), true, false)?,
        local,
        false,
        crate::routes::requests::Transport {
            mutations: writes,
            ..Default::default()
        },
        false,
        false,
        None,
    )
}

/// A local continuation has no request delivery. Derive its missing bindings
/// from both expansions of the same transaction template. The route emitter
/// supplies routeGates separately on pages with requests.
pub(crate) fn check_local_delivery(script: &str) -> Checked<()> {
    let bindings = |local| {
        let body = reference_transaction(include_str!("mutation.js"), local, true)?;
        crate::chunk_api::session_names(&format!("function session(){{{body}}}"))
            .map(|(names, _)| names)
    };
    let full = bindings(false)?;
    let local = bindings(true)?;
    let mut omitted = vec!["routeGates"];
    omitted.extend(full.difference(&local).map(String::as_str));
    let missing = crate::chunk_api::missing_session_helpers(script, &omitted)?;
    if let Some(word) = missing.first() {
        return Err(format!(
            "Local continuation references omitted {word}; select the request delivery template"
        ));
    }
    Ok(())
}

pub(super) fn local_request_rows(plan: &Plan) -> Checked<()> {
    let source = plan
        .fetches
        .first()
        .map(|row| plan.sources[row.source.0 as usize].name)
        .or_else(|| plan.resources.first().map(|row| row.name))
        .or_else(|| {
            plan.mutations
                .first()
                .map(|row| plan.slots[row.slot.0 as usize].name)
        });
    if let Some(name) = source {
        return Err(format!(
            "Local continuation omits request delivery for {}; select the request delivery template",
            plan.str(name)
        ));
    }
    Ok(())
}

// Local turns omit delivery and scheduling from the same turn template.
pub(super) const DELIVERY_MARKERS: [&str; 3] = ["/*delivery{*/", "/*}else{*/", "/*}delivery*/"];

pub(super) fn transaction_with_requests(
    source: &str,
    local: bool,
    launch: bool,
    transport: crate::routes::requests::Transport,
    normalized: bool,
    keep_headers: bool,
    drawing_runtime: Option<(&str, bool)>,
) -> Checked<String> {
    let source = crate::routes::select_template(source, "hydrate", keep_headers);
    if DELIVERY_MARKERS
        .iter()
        .any(|marker| source.matches(marker).count() != 32)
    {
        return Err("Restore the delivery alternatives in the transaction template".into());
    }
    let source = crate::drawing::turn(&source, drawing_runtime)?;
    let mut source = crate::routes::requests::wire_transport(
        &source,
        launch,
        transport,
        normalized,
        keep_headers,
    )?;
    if local {
        source.patch(crate::resource::sources::GATES_END, "")?;
    }
    Ok(crate::routes::select_template(&source, "delivery", !local))
}

const LARGE_TABLE: usize = 128 * 1024;

pub(crate) struct Inspector {
    declarations: String,
    asset: Option<String>,
}

pub(super) fn install_inspector(
    census: &mut Census,
    js: &mut String,
    inline: usize,
) -> Option<std::ops::Range<usize>> {
    let inspector = census.inspector.get_or_insert_with(|| {
        Inspector::new(
            &census.sites,
            &census.styles,
            census.inspector_documents,
            census.edit_only,
        )
    });
    // A failed fetch must disable the session surface after its hooks are installed.
    let at = if inspector.asset.is_some() {
        js.len()
    } else {
        inline
    };
    js.insert_str(at, &inspector.declarations);
    census
        .edit_scripts
        .as_ref()
        .map(|_| at..at + inspector.declarations.len())
}

impl Inspector {
    pub(crate) fn publish(
        self,
        files: &mut BTreeMap<String, Vec<u8>>,
        scripts: BTreeMap<String, Vec<&str>>,
        reader: bool,
    ) {
        fn asset(files: &mut BTreeMap<String, Vec<u8>>, tag: &str, js: String) -> String {
            let path = format!("regions/{}.js", crate::chunk_api::digest(js.as_bytes()));
            let sri = crate::regions::sri_of(&path);
            files.insert(path.clone(), js.into_bytes());
            format!(r#"{tag} src="/{path}" integrity="{sri}"></script>"#)
        }
        let table = self
            .asset
            .map(|js| asset(files, "<script data-exact-inspector", js))
            .unwrap_or_default();
        const RETRY: &str = include_str!("development-retry.js");
        let mut recovery = None;
        for (mut script, documents) in scripts {
            if let Some((tag, body)) = script
                .strip_suffix("</script>")
                .and_then(|s| s.split_once('>'))
                .filter(|(tag, _)| matches!(*tag, "<script" | "<script data-exact-route-requests"))
            {
                // The standalone reader policy requires an inline script digest.
                let share =
                    !reader && body.len().saturating_mul(documents.len() - 1) >= LARGE_TABLE;
                if share || !table.is_empty() {
                    let body = if table.is_empty() {
                        body.to_owned()
                    } else {
                        format!("if(!document.currentScript.previousElementSibling?.hasAttribute('data-exact-inspector')){{{body}}}")
                    };
                    script = if share {
                        asset(files, tag, body)
                    } else {
                        format!("{tag}>{body}</script>")
                    };
                    script.push_str(recovery.get_or_insert_with(|| {
                        asset(files, "<script data-exact-retry", RETRY.into())
                    }));
                }
            }
            for file in documents {
                let html = files.get_mut(file).expect("projected document");
                html.reserve_exact(table.len() + script.len() + crate::output::DOCUMENT_END.len());
                html.extend_from_slice(table.as_bytes());
                html.extend_from_slice(script.as_bytes());
            }
        }
    }

    fn new(
        sites: &[serde_json::Value],
        styles: &std::collections::BTreeMap<usize, String>,
        documents: usize,
        edit_only: bool,
    ) -> Self {
        if edit_only {
            return Self {
                declarations: String::new(),
                asset: None,
            };
        }
        let sites = crate::sanitize::escape_inline_script(&serde_json::to_string(sites).unwrap());
        let styles = crate::sanitize::escape_inline_script(&serde_json::to_string(styles).unwrap());
        // Bound the extra copies in a publication, including many small documents.
        let repeated = (sites.len() + styles.len()).saturating_mul(documents.saturating_sub(1));
        let sites = inspector_sites(sites);
        if repeated >= LARGE_TABLE {
            let script = format!("document.currentScript.parentElement.exactInspector={{sites:{sites},styles:{styles}}};document.currentScript.remove();");
            Self {
                declarations: concat!(
                    "let hostSites=r.exactInspector?.sites;const hostStyles=r.exactInspector?.styles;",
                    "delete r.exactInspector;",
                    "if(!hostStyles){delete r.sessionHost;",
                    "hostBindStyle=(node,site,suffix)=>{if(suffix)node.style.cssText=suffix;};}",
                ).into(),
                asset: Some(script),
            }
        } else {
            Self {
                declarations: format!("let hostSites={sites};const hostStyles={styles};"),
                asset: None,
            }
        }
    }
}

/// Large development pages load the site table as data. The compact JSON
/// has already been escaped for an inline script, including line separators.
pub(super) fn inspector_sites(json: String) -> String {
    if json.len() < LARGE_TABLE {
        return json;
    }
    let mut out = String::with_capacity(json.len() + 16);
    out.push_str("JSON.parse('");
    let mut start = 0;
    for (at, _) in json.match_indices(['\\', '\'']) {
        out.push_str(&json[start..at]);
        out.push('\\');
        start = at;
    }
    out.push_str(&json[start..]);
    out.push_str("')");
    out
}

pub(super) fn route_turn(
    plan: &Plan,
    mut runtime: String,
    local: bool,
    keep_rows: bool,
) -> Checked<String> {
    let (prepare_hook, gates) = if local {
        ("/*route.prepare*/", "")
    } else if crate::resource::sources::keyed(plan) {
        ("gates();", "gates();")
    } else {
        ("gates();", "routeGates();")
    };
    let commit = crate::routes::commit_body(plan, true);
    if plan.facts.route_options.slide {
        runtime.before("const saved=snapshot();", "slideFlush();")?;
    }
    let blur = plan.facts.route_blur.get();
    let paint = pick(blur, "function routePaint(){patch(r,prepared);}");
    runtime.patch(prepare_hook, gates)?;
    if blur && (!local || !plan.timers.is_empty() || crate::web_persist::has_persisted_slots(plan))
    {
        // Only the enclosing turn can release requests, timers and persisted writes.
        // A successful blur supplies the timer keys and delays for the final view.
        let (outer, nested) = if plan.timers.is_empty() {
            ("", "")
        } else {
            runtime.after(
                "/*clock.prepare*/",
                "if(!routeBlur.field)routeBlur.timing=timing;",
            )?;
            ("const {timing}=routeBlur;", "routeBlur.timing=timing;")
        };
        let jobs = pick(
            !local && crate::app_data::esm::enabled(plan),
            "$appPending=saved.jobs.concat($appPending);",
        );
        runtime.before(
            "/*clock.release*/",
            &format!("if(!routeBlur.field){{{outer}"),
        )?;
        runtime.before(
            "/*mode.accept*/",
            &format!("}}else{{{nested}{jobs}verdict='Accepted';}}"),
        )?;
    }
    // History can refuse a write after the new rows are visible. The platform
    // sampler already repaints on refusal unless a field can join the turn.
    let snapshot = if blur || keep_rows && !crate::resource::sources::platforms(plan) {
        // A refused change must leave the field mounted for the following blur.
        let restore_rows = if blur {
            "if(saved?.rows&&prepared!==saved.rows){prepared=saved.rows;if(!routeBlur.field)patch(r,saved.rows);}"
        } else {
            "if(saved?.rows&&prepared!==saved.rows)patch(r,prepared=saved.rows);"
        };
        runtime.before("turn.error=error;", restore_rows)?;
        "return {rows:prepared,navigation:nav,slots:read(),"
    } else {
        "return {navigation:nav,slots:read(),"
    };
    if !plan.facts.embed_non_doc.get() && crate::regions::redirects(plan) {
        // The address already changed. Give it a fresh turn while the failed
        // handler still returns refusal to the queue that owns its commands.
        runtime.patch(
            "turn.error=error;",
            concat!(
                "if(traversing==='refused'){",
                "traversing='arrived';console.error(error);",
                "routeInput(routeAddress()+location.hash,null);verdict='CommitRefused';}",
                "turn.error=error;",
            ),
        )?;
    }
    if runtime.matches("commitView();").count() != 1 {
        return Err("a routed turn must call commitView(); exactly once".into());
    }
    runtime.patch_all(&[
        ("return {slots:read(),", snapshot),
        (
            "function commitView(){patch(r,prepared);}",
            &format!("{paint}function commitView(){{{commit}}}"),
        ),
        (
            "restore(saved.slots);",
            "restore(saved.slots);nav=saved.navigation;",
        ),
    ])?;
    Ok(runtime)
}

// Queue writes on a single draft. A refused view still restores the original slots.
pub(super) fn draft(runtime: &str) -> Checked<String> {
    let mut runtime = runtime.to_owned();
    runtime.patch("edits.push([i,v]);", "edits[i]=v;")?;
    runtime.patch(";edits=[];", ";edits=read();")?;
    runtime.patch(
        "for(const [i,v]of edits)applyWrite(i,v);",
        "restore(edits);",
    )?;
    Ok(runtime)
}

/// Remove what this page never reads from its turn, or count the work of a development turn.
pub(super) fn trim(
    plan: &Plan,
    runtime: String,
    development: bool,
    local: bool,
) -> Checked<String> {
    let numeric = plan.fetches.iter().any(|f| {
        plan.sources[f.source.0 as usize]
            .params
            .iter()
            .any(|p| plan.type_(plan.source_params[p.0 as usize].ty).kind == TypeKind::Number)
    });
    let strip_finite = !(crate::resource::guarded(plan, None) && numeric);
    let runtime = if !development && local && plan.resources.is_empty() && plan.mutations.is_empty()
    {
        runtime
            .replace(",forced=new Set()", "")
            .replace("forced=new Set();", "")
            .replace("forced.clear();", "")
    } else {
        runtime
    };
    if development {
        let runtime = crate::turn_work::instrument(runtime)?;
        Ok(if strip_finite {
            replace_many(&runtime, &[("args.forEach(finite);", "")], false).unwrap_or(runtime)
        } else {
            runtime
        })
    } else {
        // Retire entries now to keep release scans O(live) (LLP 1247.002 D1).
        const RELEASE_PAIRS: &[(&str, &str)] = &[
            (",capabilities=[],work=[],cancelled=[],deliveries=[]", ""),
            ("capabilities.push(capability);", ""),
            ("cancelled.push(entry.capability.ticket);", ""),
            ("work.push({ticket,forced,method:request.method,url:request.url,body:request.body,headers:request.headers});", ""),
            ("function complete(capability,reply){const result=deliver(capability,reply);deliveries.push({ticket:capability.ticket,kind:reply.kind||'Response',verdict:result});return result;}", "const complete=deliver;"),
            ("deliveries.push({ticket:capability.ticket,kind:reply.kind||'Response',verdict:result});", ""),
            ("function complete(capability,reply){const result=deliver(capability,reply);return result;}", "const complete=deliver;"),
            ("defer=false,", ""),
            ("defer?'Accepted':", ""),
            ("hidden||defer||pumping", "hidden||pumping"),
            (
                "for(const entry of book.values())if(entry.status==='Pending'&&!wanted.includes(entry)){entry.status='Cancelled';",
                "for(const entry of book.values())if(entry.status==='Pending'&&!wanted.includes(entry)){book.delete(entry.capability);",
            ),
            ("entry.status='Consumed';", "book.delete(capability);"),
            (
                "for(const entry of book.values())if(entry.status==='Pending'){entry.status='OwnerGone';",
                "for(const entry of book.values())if(entry.status==='Pending'){book.delete(entry.capability);",
            ),
            ("args.forEach(finite);", ""),
        ];
        Ok(replace_many(
            &runtime,
            &RELEASE_PAIRS[..RELEASE_PAIRS.len() - usize::from(!strip_finite)],
            false,
        )
        .unwrap_or(runtime))
    }
}

/// Match only the original source. At the same position a complete hook wins over its prefix.
pub(crate) fn replace_many(src: &str, pairs: &[(&str, &str)], once: bool) -> Option<String> {
    let mut spans = Vec::new();
    for &(n, r) in pairs.iter().filter(|(n, _)| !n.is_empty()) {
        if once {
            if let Some(s) = src.find(n) {
                spans.push((s, s + n.len(), r));
            }
        } else {
            spans.extend(src.match_indices(n).map(|(s, _)| (s, s + n.len(), r)));
        }
    }
    if spans.is_empty() {
        return None;
    }
    spans.sort_unstable_by(|a, b| a.0.cmp(&b.0).then_with(|| b.1.cmp(&a.1)));
    let growth: usize = spans
        .iter()
        .map(|(s, e, r)| r.len().saturating_sub(e - s))
        .sum();
    let mut out = String::with_capacity(src.len() + growth);
    let mut cursor = 0;
    for (s, e, r) in spans {
        if s >= cursor {
            out.push_str(&src[cursor..s]);
            out.push_str(r);
            cursor = e;
        }
    }
    out.push_str(&src[cursor..]);
    Some(out)
}

pub(super) fn push_host_style_schema(plan: &Plan, js: &mut String) {
    use exact_kernel_style::StyleId::{self as S, *};
    const GATED: [S; 10] = [
        Animation,
        ClipPath,
        Filter,
        Rotate,
        BackdropFilter,
        LocalInsetTop,
        LocalInsetRight,
        LocalInsetBottom,
        LocalInsetLeft,
        BackgroundImage,
    ];
    type Row = (S, String, Option<String>);
    static ENTRIES: std::sync::OnceLock<Vec<Row>> = std::sync::OnceLock::new();
    let entries = ENTRIES.get_or_init(|| {
        let (defaults, mut raw) = (exact_kernel_style::StyleProps::default(), String::new());
        let mut rows: Vec<Row> = S::ALL
            .into_iter()
            .map(|id| {
                raw.clear();
                exact_kernel_style::row_json::row_json(id, defaults.get(id), &mut raw);
                let val: serde_json::Value = serde_json::from_str(&raw).expect("schema JSON");
                let name = id.name();
                let css = crate::projection::STYLES
                    .iter()
                    .rfind(|(s, ..)| *s == id && !crate::provenance::site_css(*s))
                    .map(|&(_, c, _)| {
                        if name.replace('_', "-") == c {
                            "true".into()
                        } else {
                            quote(c)
                        }
                    });
                (
                    id,
                    crate::sanitize::escape_inline_script(&val.to_string()),
                    css,
                )
            })
            .collect();
        rows.sort_unstable_by_key(|r| r.0.name());
        rows
    });
    let mut bound = exact_kernel_style::StyleMask::EMPTY;
    for b in plan.view_bindings() {
        if b.kind == exact_plan::BindingKind::Style {
            if let Some(id) = S::from_bit(b.id.into()) {
                bound.set(id);
            }
        }
    }
    js.push_str("const hostStyleSchema={");
    for (idx, (id, val, css)) in entries.iter().enumerate() {
        let name = id.name();
        let sep = if idx > 0 { "," } else { "" };
        let ok = match *id {
            Transition => plan.facts.transition_css.get(),
            id if GATED.contains(&id) => bound.has(id),
            _ => true,
        };
        let _ = write!(js, "{sep}\"{name}\":[{val}");
        if let Some(c) = css.as_deref().filter(|_| ok) {
            let _ = write!(js, ",{c}");
        } else if id.inherited() {
            js.push_str(",null");
        }
        js.push_str(if id.inherited() { ",true]" } else { "]" });
    }
    js.push_str("};");
}

pub(crate) fn request(plan: &Plan, f: &exact_plan::FetchesRow) -> Checked<String> {
    if crate::resource::sources::carried(plan, f) {
        return crate::resource::sources::request(plan, f);
    }
    let (mut out, mut body, has_body) = (
        format!(
            "args=>({{method:{},url:{}",
            quote(plan.str(f.method)),
            quote(plan.str(f.url))
        ),
        String::new(),
        !plan.str(f.body).is_empty(),
    );
    for (i, (name, _)) in plan.fetch_parts(f.params).enumerate() {
        let _ = write!(
            out,
            ".replaceAll({},encode(args[{i}]))",
            quote(&format!("{{{name}}}"))
        );
        if has_body {
            let _ = write!(
                body,
                "{}{}:args[{i}]",
                if i > 0 { "," } else { "" },
                quote(name)
            );
        }
    }
    let _ = if has_body {
        write!(out, ",body:JSON.stringify({{{body}}}),headers:[['Accept','application/json'],['Content-Type','application/json']]}})")
    } else {
        write!(out, ",body:'',headers:[['Accept','application/json']]}})")
    };
    Ok(out)
}

#[cfg(test)]
#[path = "mutation_template_tests.rs"]
pub(crate) mod template_tests;
