//! Web sign-in (LLP 1172.009 E5, E15). Account calls use the page's
//! request runtime. A backend or a dedicated worker keeps tokens outside
//! the page. Only pages with account operations link this runtime (P9).

use crate::control_emission::choose;
use crate::events::Template;
use crate::plan::Plan;
use exact_plan::{FetchPartsRange, FetchPartsRow, FetchesRow, StrId};

/// The account sources, each with its method and the `auth.web` endpoint it asks.
const SOURCES: [(&str, &str); 3] = [
    ("exactAccount", "GET"),
    ("exactSignIn", "POST"),
    ("exactSignOut", "POST"),
];

/// Answer `plan`'s account sources from `manifest`'s `auth.web`, after lowering: each becomes
/// a declared request to the account origin. A plan that names no account source, or a
/// manifest without `auth.web`, is left as it was.
pub(crate) fn lower(plan: &mut exact_plan::Plan, manifest: &serde_json::Value) {
    let Ok(Some(web)) = contract::web_auth(manifest) else {
        return;
    };
    for (name, method) in SOURCES {
        let url = match name {
            "exactAccount" => &web.session,
            "exactSignIn" => &web.sign_in,
            _ => &web.sign_out,
        };
        let Some(source) = plan.sources.iter().position(|s| plan.str(s.name) == name) else {
            continue;
        };
        if plan.fetch_named(name).is_some() {
            continue;
        }
        let start = plan.fetch_parts.len() as u32;
        if method == "POST" {
            // A header a cross-site form cannot send. A cross-origin caller is preflighted.
            let row = FetchPartsRow {
                name: intern(plan, "X-Exact-Account"),
                value: intern(plan, name),
            };
            plan.fetch_parts.push(row);
        }
        let headers = FetchPartsRange {
            start,
            len: plan.fetch_parts.len() as u32 - start,
        };
        let origin = choose(web.origin.is_empty(), "this page's origin", &web.origin);
        let row = FetchesRow {
            source: exact_plan::SourcesId(source as u32),
            method: intern(plan, method),
            url: intern(plan, url),
            origin: intern(plan, origin),
            params: FetchPartsRange { start, len: 0 },
            headers,
            body: intern(plan, ""),
            document: intern(plan, ""),
            pointer: intern(plan, ""),
        };
        plan.fetches.push(row);
    }
}

fn intern(plan: &mut exact_plan::Plan, text: &str) -> StrId {
    let found = plan.strings.iter().position(|s| s == text);
    StrId(found.unwrap_or_else(|| {
        plan.strings.push(text);
        plan.strings.len() - 1
    }) as u32)
}

/// Whether `plan` answers account sources as `lower` writes them: a page with web sign-in.
/// Such a page keeps no visit values on browser entries: a draft can contain an account
/// answer, and an entry has no login generation to check it against on a later traversal
/// (LLP 1172.007.000 I24).
pub(crate) fn declared(plan: &exact_plan::Plan) -> bool {
    SOURCES
        .iter()
        .any(|(name, _)| plan.fetch_named(name).is_some())
}

/// All visits share the live document's account and request book.
pub(crate) fn refusal(
    plan: &Plan,
    census: &crate::census::Census,
    live: bool,
) -> Option<&'static str> {
    if !declared(plan) {
        return None;
    }
    if census.split_regions || census.tx_split {
        return Some("account sign-in requires a whole document. Publish without split regions");
    }
    if census.fragment.is_some() || census.embed.is_some() {
        return Some(
            "account sign-in requires a whole document. Build without a fragment or embedding",
        );
    }
    if plan.resources.iter().any(|r| r.keep) {
        return Some("account sign-in cannot keep answers across launches. Remove `keep`");
    }
    if plan.router.is_some() && crate::web_persist::has_persisted_slots(plan) {
        return Some("routed account sign-in cannot share state between logins. Remove `persist`");
    }
    if !live {
        return Some(
            "account sign-in on the web requires a live document. Publish without snapshots",
        );
    }
    None
}

/// The session GET establishes the login. Every other request uses it.
pub(crate) fn factory(plan: &Plan, f: &FetchesRow, request: String) -> String {
    if !declared(plan) {
        return request;
    }
    let make = format!("({request})(args)");
    match plan.str(plan.sources[f.source.0 as usize].name) {
        "exactAccount" => format!("args=>({{...{make},check:true}})"),
        name @ ("exactSignIn" | "exactSignOut") => format!("args=>accountSend({make},'{name}')"),
        _ => format!("args=>accountSend({make})"),
    }
}

const RAW_REPLY: &str = "/*account.reply.raw*/";

/// Account validation needs the original reply even when decoding retains numeric rows.
pub(crate) fn reply_fields(plan: &Plan, template: &str) -> Result<String, String> {
    let raw = if declared(plan) { ",raw:parsed" } else { "" };
    crate::active::events::replace_once(template, RAW_REPLY, raw)
}

fn account_script(paginated: bool) -> Result<String, String> {
    let mut script = include_str!("auth.js").to_owned();
    if paginated {
        // An account switch can reopen the same query in this turn. Close it
        // first so a forced refresh cannot preserve the previous login's pages.
        script.patch(
            "resources.map(row=>row.value)",
            "resources.map(row=>row.pageLimit?null:row.value)",
        )?;
        script.patch(
            "    Object.assign(row,blank);",
            "    if(row.pageLimit){pageGate(row,i,false);continue;}Object.assign(row,blank);",
        )?;
    }
    Ok(script)
}

const ACCOUNT_RUNTIME: &str = "/*account.runtime*/";

/// Wire the request template before the view or app modules can supply matching text.
pub(crate) fn runtime(
    plan: &Plan,
    web: Option<&contract::WebAuth>,
    mut template: String,
) -> Result<String, String> {
    use crate::active::events::replace_once;
    if !declared(plan) {
        return replace_once(&template, ACCOUNT_RUNTIME, "");
    }
    let web = web.ok_or("account sign-in on the web needs `auth.web`")?;
    let mut rows = Vec::new();
    let mut scoped = Vec::new();
    for (i, row) in plan.resources.iter().enumerate() {
        let source = plan.str(row.source);
        if source == "exactAccount" {
            rows.push(i.to_string());
        } else if plan.fetch_named(source).is_some() || crate::app_data::esm::resource(plan, row) {
            scoped.push(i.to_string());
        }
    }
    let fetch = |name| {
        crate::resource::sources::fetch_index(plan, name)
            .map_or_else(|| "-1".into(), |i| i.to_string())
    };
    let script = account_script(!plan.resource_pages.is_empty())?;
    let script = crate::routes::select_template(&script, "public", web.pkce.is_some());
    let script =
        crate::routes::select_template(&script, "esm", crate::app_data::esm::enabled(plan));
    let settings = crate::web_persist::has_persisted_slots(plan);
    let script = crate::routes::select_template(&script, "settings", settings);
    let script =
        crate::routes::select_template(&script, "source-host", plan.facts.modules.account_sources);
    let script = crate::routes::select_template(
        &script,
        "partition",
        settings || plan.facts.modules.account_sources,
    );
    let script = crate::routes::select_template(&script, "development", plan.facts.development);
    let mut script = crate::routes::select_template(&script, "routed", plan.router.is_some());
    for (from, to) in [
        ("/*account.app*/''", crate::resource::quote(&plan.app_id)),
        ("/*account.issuer*/''", crate::resource::quote(&web.issuer)),
        (
            "/*account.session*/''",
            crate::resource::quote(&web.session),
        ),
        ("/*account.rows*/[]", format!("[{}]", rows.join(","))),
        ("/*account.scoped*/[]", format!("[{}]", scoped.join(","))),
        ("/*account.sign-in*/-1", fetch("exactSignIn")),
        ("/*account.sign-out*/-1", fetch("exactSignOut")),
    ] {
        script = script.replacen(from, &to, 1);
    }
    if !plan.mutation_failures.is_empty() {
        // A request can fail during preparation, before it reaches accountSend.
        template.after(
            "function send(index,source,args){",
            "if(accountHold)throw Error('login changed');",
        )?;
        script.after(
            "m.value=accountUnsent[i];",
            "if(m.completed)m.completed=[];",
        )?;
    }
    if let Some(provider) = &web.pkce {
        let config = serde_json::json!({
            "clientId": provider.client_id,
            "additionalClients": web.additional_clients,
            "scope": provider.scopes.join(" "),
            "issuer": provider.issuer,
            "authorization": provider.authorization_endpoint,
            "token": provider.token_endpoint,
            "userInfo": provider.user_info_endpoint,
            "origin": web.origin,
        });
        let quoted = crate::resource::quote(&config.to_string());
        let public = replace_once(
            include_str!("auth-public.js"),
            "/*public.client*/{}",
            &format!("JSON.parse({quoted})"),
        )?;
        script.push_str(&public);
    }
    // The action can copy a private reply before it asks to change the login.
    // Discard that turn's buffered writes while keeping later navigation live.
    if plan.fetch_named("exactSignIn").is_some() || plan.fetch_named("exactSignOut").is_some() {
        template.before(
            "for(const [i,v]of edits)applyWrite(i,v);",
            "if(!accountLeaving(true))",
        )?;
    }
    template.patch("credentials:'omit'", "credentials:'same-origin'")?;
    template.patch(
        "const session=crypto.randomUUID()",
        "const session=accountId()",
    )?;
    if !plan.resources.is_empty() {
        template.patch(
            "options.cache=forced?'reload':'default';",
            "options.cache='no-store';",
        )?;
    }
    template.patch(
        "fetch(request.url,options)",
        "accountFetch(request,options)",
    )?;
    template.patch(
        "const result=turn(apply(decodeReply(entry,reply)));",
        "const result=accountReceive(entry,reply,apply);",
    )?;
    replace_once(&template, ACCOUNT_RUNTIME, &script)
}

#[cfg(test)]
#[path = "auth_tests.rs"]
mod tests;

/// Keep the redirect separate from the router. A normal route may consume
/// the provider's query before the window that opened it sees the code.
pub(crate) fn publish_client(
    files: &mut std::collections::BTreeMap<String, Vec<u8>>,
) -> Result<(), String> {
    let callback = br#"<!doctype html><meta name="referrer" content="no-referrer"><link rel="icon" href="data:,"><title>Completing sign-in</title>"#;
    let worker = include_bytes!("async-oauth.js");
    for (path, bytes) in [
        ("exact-oauth-worker.js", worker.as_slice()),
        ("exact-oauth.html", callback.as_slice()),
    ] {
        if files.insert(path.into(), bytes.to_vec()).is_some() {
            return Err(format!("Browser sign-in reserves /{path}"));
        }
    }
    if let Some(table) = files.get_mut("routes.json") {
        let mut rows: Vec<serde_json::Value> =
            serde_json::from_slice(table).map_err(|e| e.to_string())?;
        for row in &rows {
            for path in ["/exact-oauth.html", "/exact-oauth-worker.js"] {
                if row["url"] == path || row["pattern"] == path {
                    return Err(format!("Browser sign-in reserves {path}"));
                }
            }
        }
        rows.push(serde_json::json!({
            "url":"/exact-oauth.html", "document":"exact-oauth.html", "head_path":true
        }));
        *table = serde_json::to_vec(&rows).unwrap();
    }
    Ok(())
}
