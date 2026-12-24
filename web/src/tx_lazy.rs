//! In-memory lazy cold activation for interactive release documents.
//!
//! Large interactive single-session documents that stay 0-RTT inline (rather than extracting
//! an external `tx_wake` module) previously executed their full activation script and cold
//! `turn(()=>{})` synchronously inside the HTML parser, blocking `DOMContentLoaded` and
//! contending with early taps right after first paint.
//!
//! Wrapping the inline runtime inside a lazy-parsed `function _boot(_s){...}` behind a
//! compact synchronous capture-phase Wake-Up Door preserves 0-RTT inline delivery (zero extra
//! HTTP requests on Safari/4G) while eliminating cold load JS execution and waking
//! synchronously on the first user gesture (or settled pre-launched route request).
use crate::{census::Census, plan::Plan, resource::range_rows::plain_label};
use crate::{control_emission::pick, projection::nodes::managed_text};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// Minimum raw script body size (bytes) where in-memory lazy boot pays for the ~900 B door
/// under P9 ("pay for what you use"), keeping tiny apps and small fixtures at 0 B overhead.
const MIN_LAZY_SCRIPT_BYTES: usize = 24_000;

/// Minimum raw `_boot` body size (bytes) and sharing threshold (documents) at which
/// extracting a deduplicated SRI-verified external `<script defer>` eliminates N× redundant
/// inline script copies across multi-page static publications (e.g. 120-page docs portals).
const SHARED_EXTERNAL_MIN_BYTES: usize = 48_000;
const SHARED_EXTERNAL_MIN_DOCS: usize = 4;

/// Offsets within an activation. The session and early removal are relative to
/// the root declaration. Tail offsets count back from the end of the IIFE body,
/// so edits to the view between the session and startup move neither anchor.
#[derive(Clone, Copy, Default)]
pub(crate) struct Boot {
    pub cold: bool,
    pub early_actions: bool,
    // Bytes after the split marker, then after its loader once the shim is installed.
    pub split: Option<usize>,
    pub launch: bool,
    pub rows: crate::projection::nodes::LiveRows,
    pub writer: crate::region_tx::Writer,
    pub root: usize,
    pub remove: Option<usize>,
    pub tail_remove: Option<usize>,
    pub session: usize,
    pub session_len: usize,
    // The initializer is relative to the session. Its URL read is relative to the initializer.
    pub nav: Option<usize>,
    pub nav_len: usize,
    pub wrapped_shape: bool,
    pub address: usize,
    pub links: usize,
    pub startup: Option<usize>,
}

impl Boot {
    pub fn extend_tail(&mut self, len: usize) {
        if let Some(at) = &mut self.startup {
            *at += len;
        }
        if let Some(at) = &mut self.split {
            *at += len;
        }
        self.extend_tail_removal(len);
    }

    pub fn extend_tail_removal(&mut self, len: usize) {
        if let Some(at) = &mut self.tail_remove {
            *at += len;
        }
    }

    fn nav_span(self) -> Option<std::ops::Range<usize>> {
        let start = self.root + self.session + self.nav?;
        Some(start..start + self.nav_len)
    }

    fn initializer(self, expr: &str) -> String {
        let mut init = expr.to_owned();
        init.replace_range(
            self.address..self.address + "routeAddress()".len(),
            "initUrl",
        );
        init
    }

    pub fn body(self, raw: &str, external: bool) -> Option<String> {
        fn remove(body: &mut String, at: usize, expected: &str) -> Option<()> {
            body.get(at..)?.strip_prefix(expected)?;
            body.replace_range(at..at + expected.len(), "");
            Some(())
        }
        const REMOVE: &str = "document.currentScript.remove();";
        let mut body = raw.to_owned();
        if let Some(distance) = self.startup {
            let at = raw.len().checked_sub(distance)?;
            raw.get(at..)?.strip_prefix("!startupBoundary(activate)")?;
            body.insert_str(at, "_s||");
        }
        if let Some(distance) = self.tail_remove {
            let at = raw.len().checked_sub(distance)?;
            remove(&mut body, at, REMOVE)?;
        }
        let start = self.root + self.session;
        let end = start + self.session_len;
        if let Some(span) = self.nav_span() {
            let expr = raw.get(span.clone())?;
            expr.get(self.address..)?.strip_prefix("routeAddress()")?;
            let replacement = match (external, self.wrapped_shape) {
                (false, _) => self.initializer(expr),
                (true, true) => "routeShape(r._ir(initUrl))".into(),
                (true, false) => "r._ir(initUrl)".into(),
            };
            let restore = raw
                .get(span.end..end)?
                .replacen("===routeAddress()", "===initUrl", 1);
            body.replace_range(span.start..end, &(replacement + &restore));
        } else if self.session_len != 0 {
            // Only the initializer uses the opening address. Fragment changes compare the live URL.
            let mut session = raw.get(start..end)?.replacen(
                "routeURL(routeAddress(),true)",
                "routeURL(initUrl,true)",
                1,
            );
            if self.links != 0 {
                capture(
                    &mut session,
                    "currententrychange",
                    "firstEntry",
                    "({navigationType",
                )?;
            }
            body.replace_range(start..end, &session);
        }
        if let Some(offset) = self.remove {
            remove(&mut body, self.root + offset, REMOVE)?;
        }
        remove(
            &mut body,
            self.root,
            "const r=document.currentScript.parentElement;",
        )?;
        Some(body)
    }
}

// A listener installed during dispatch can miss the event that woke the session.
fn capture(template: &mut String, event: &str, handler: &str, signature: &str) -> Option<()> {
    let listener = format!("navigation.addEventListener('{event}',");
    let hook = format!("{listener}{signature}");
    let at = template.find(&hook)?;
    template.replace_range(
        at..at + listener.len(),
        &format!("let {handler};{listener}{handler}="),
    );
    Some(())
}

struct Candidate {
    file: String,
    script_start: usize,
    body: std::ops::Range<usize>,
    script_end: usize,
    raw_hash: [u8; 32],
    is_startup: bool,
    boot: Boot,
}

enum BuiltWrap {
    External {
        boot_path: String,
        sri: String,
        js_bytes: Vec<u8>,
    },
    Inline(String),
}

/// Wrap eligible large interactive release documents in an in-memory synchronous Wake-Up Door,
/// extracting startup route-request boots and heavily shared large multi-page boots to a
/// deduplicated SRI-verified `<script defer>` with high-priority head preload.
pub(crate) fn maybe_wrap_documents(
    plan: &Plan,
    options: &crate::Build,
    census: &Census,
    document_files: &BTreeSet<String>,
    files: &mut BTreeMap<String, Vec<u8>>,
) {
    if !eligible_plan(plan, options, census) {
        return;
    }
    let mut candidates = Vec::new();
    let mut shared_counts: HashMap<[u8; 32], usize> = HashMap::new();
    for file in document_files {
        let Some(&boot) = census.boots.get(file).filter(|b| b.cold) else {
            continue;
        };
        let Some(html) = files
            .get(file)
            .and_then(|bytes| std::str::from_utf8(bytes).ok())
        else {
            continue;
        };
        // Use the same large-range cutoff, counting only this site's
        // baked buttons. Another page can mount a different set.
        let repeated = census.shared_buttons.iter().any(|id| {
            let key = format!(r#"<button data-k="n{id}""#);
            html.matches(&key).nth(47).is_some()
        });
        let Some(cand) = analyze_document(plan, file, html, repeated, boot) else {
            continue;
        };
        if !cand.is_startup {
            *shared_counts.entry(cand.raw_hash).or_default() += 1;
        }
        candidates.push(cand);
    }
    if candidates.is_empty() {
        return;
    }
    let kept_prefix = (!crate::web_keep::eligible_indices(plan, census).is_empty())
        .then(|| format!("exact:kept:v1:{}:", crate::web_keep::plan_digest12(plan)));
    let mut built: HashMap<([u8; 32], bool, bool), Option<BuiltWrap>> = HashMap::new();
    let mut pending = BTreeMap::new();
    for cand in candidates {
        let shared = !cand.is_startup
            && cand.body.len() >= SHARED_EXTERNAL_MIN_BYTES
            && shared_counts.get(&cand.raw_hash).copied().unwrap_or(0) >= SHARED_EXTERNAL_MIN_DOCS;
        let external = cand.is_startup || shared;
        let html = std::str::from_utf8(files.get(&cand.file).unwrap()).unwrap();
        let raw_body = &html[cand.body.clone()];
        let key = (cand.raw_hash, cand.is_startup, external);
        let entry = built.entry(key).or_insert_with(|| {
            build_wrap_payload(raw_body, cand.boot, external, kept_prefix.as_deref(), plan)
        });
        let Some(payload) = entry.as_ref() else {
            continue;
        };
        match payload {
            BuiltWrap::External {
                boot_path,
                sri,
                js_bytes,
            } => {
                let init = cand
                    .boot
                    .nav_span()
                    .map(|span| cand.boot.initializer(&raw_body[span]));
                let wrapped = apply_external_wrap(html, &cand, boot_path, sri, init.as_deref());
                pending.insert(cand.file, wrapped.into_bytes());
                pending
                    .entry(boot_path.clone())
                    .or_insert_with(|| js_bytes.clone());
            }
            BuiltWrap::Inline(door_body) => {
                let mut out = String::with_capacity(html.len() + 1024);
                out.push_str(&html[..cand.body.start]);
                // The cold patch adopts these buttons by position and assigns
                // their full keys before the first input reaches the app.
                for &id in &census.shared_buttons {
                    let site = exact_plan::NodesId(id as u32);
                    if plain_label(plan, site, "button").is_some_and(|l| l.fixed) {
                        out = out.replace(&format!(r#"<button data-k="n{id}""#), "<button");
                    }
                }
                out.push_str(door_body);
                out.push_str(&html[cand.body.end..]);
                pending.insert(cand.file, out.into_bytes());
            }
        }
    }
    files.extend(pending);
}

fn eligible_plan(plan: &Plan, options: &crate::Build, census: &Census) -> bool {
    !options.development
        && options.fragment.is_none()
        && census.embed.is_none()
        && !census.edit_only
        && !census.split_regions
        // A sign-in or sign-out press needs a confirmed login at dispatch.
        && !crate::admission::auth::declared(plan)
        && all_timers_cold_off(plan)
        && can_wait_for_input(plan)
        && !crate::web_persist::has_persisted_slots(plan)
        && !crate::tx_opt::has_virtualized_list(plan)
        && !crate::resource::sources::platforms(plan)
}

pub(crate) fn can_wait_for_input(plan: &Plan) -> bool {
    use exact_plan::EventKind::{Change, Close, Input, Keycapture, Navigate, Press, Submit};
    let capture_keys = crate::events::root_capture(plan);
    plan.handlers.iter().all(|handler| match handler.event {
        Press | Input | Change | Submit | Navigate => true,
        // The opening press has already started the session.
        Close => true,
        // Window capture starts an inline session before the key reaches the document.
        Keycapture => capture_keys,
        _ => false,
    })
        && plan.module_events.is_empty()
        && plan.tools.is_empty()
        && plan.sequences.is_empty()
        // Atom fields must show their initial labels before the first gesture.
        && !plan.facts.replies.atoms
        && !plan.facts.drawings.enabled()
        && !plan.facts.media.enabled()
        && !plan.facts.modules.enabled()
        && !crate::window_mode::enabled(plan)
        // The page asks for the reader's language as it opens.
        && !crate::texts::loads(plan)
}

/// True when the plan has zero timers, or every timer is statically proven off at cold load
/// (gated solely by a boolean state slot initialized to `false` and never reading `performance.now()`).
fn all_timers_cold_off(plan: &Plan) -> bool {
    use exact_plan::Opcode;
    plan.timers.iter().all(|timer| {
        !crate::admission::clock::reads(plan, plan.action(timer.action).body)
            && crate::plan::direct(plan, timer.gate)
                .filter(|op| op.op == Opcode::LoadSlot)
                .and_then(|op| plan.slots.get(op.args[0] as usize))
                .and_then(|slot| crate::plan::direct(plan, slot.init))
                .is_some_and(|op| op.op == Opcode::Bool && op.args[0] == 0)
    })
}

fn analyze_document(
    plan: &Plan,
    file: &str,
    html: &str,
    repeated: bool,
    boot: Boot,
) -> Option<Candidate> {
    let (script_start, body_start, body_end, script_end) = find_main_iife_span(html)?;
    let raw_body = &html[body_start..body_end];
    let is_startup = boot.startup.is_some() && boot.launch;
    if raw_body.len() < MIN_LAZY_SCRIPT_BYTES && !repeated
        || !plan.resources.is_empty() && !is_startup
    {
        return None;
    }
    let mut hasher = Sha256::new();
    if let Some(span) = boot.nav_span() {
        hasher.update(raw_body.as_bytes().get(..span.start)?);
        hasher.update(b"\0EXACT_NAV_INIT\0");
        hasher.update([u8::from(boot.wrapped_shape)]);
        hasher.update(raw_body.as_bytes().get(span.end..)?);
    } else {
        hasher.update(raw_body.as_bytes());
    }
    Some(Candidate {
        file: file.to_owned(),
        script_start,
        body: body_start..body_end,
        script_end,
        raw_hash: hasher.finalize().into(),
        boot,
        is_startup,
    })
}

fn build_wrap_payload(
    raw_body: &str,
    boot: Boot,
    external: bool,
    kept_prefix: Option<&str>,
    plan: &Plan,
) -> Option<BuiltWrap> {
    // A key can arrive before the external script installs window capture.
    if external && crate::events::root_capture(plan) {
        return None;
    }
    let is_startup = boot.startup.is_some();
    let mut boot_body = boot.body(raw_body, external)?;
    let mut first_link = String::from("wake().nav?.(e);");
    let ret_tail = if boot.nav.is_some() {
        let scroll = crate::route_scroll::link_scroll(plan, "u");
        let leave = crate::tx_opt::leave("e");
        first_link = format!("{leave}const b=wake();e.intercept({{focusReset:'manual',scroll:{scroll},handler:()=>b.rl(e,u,a)}});");
        "return {rl:regionRunLink,ec:regionEntryChange};"
    } else if boot.links != 0 {
        let mut links = boot_body.split_off(boot_body.len() - boot.links);
        capture(&mut links, "navigate", "firstLink", "event=>{")?;
        boot_body.push_str(&links);
        "return {nav(e){routeCapture(e);firstLink(e);},ec:firstEntry};"
    } else {
        "return {};"
    };
    boot_body.push_str(ret_tail);

    // A reload or a return after eviction must restore the entry before a
    // traversal can move the browser to another record.
    let resume = pick(
        plan.router.is_some(),
        "if(!aw&&(nv?nv.currentEntry?.getState()?.router:history.state?.router))wake();",
    );
    // The first gesture can reach the recorder before the wake listeners exist.
    let queued = pick(boot.early_actions, "if(r._log?.length)wake();");
    let resume = format!("{queued}{resume}");
    if external {
        let kept_wake = match kept_prefix {
            Some(prefix) if is_startup => format!(
                "let hk=false;try{{const s=globalThis.localStorage;if(s)for(let i=0;i<s.length;i++)if(s.key(i)?.startsWith('{prefix}')){{hk=true;break;}}}}catch{{}}"
            ),
            _ => String::new(),
        };
        let kept_check = if kept_wake.is_empty() { "" } else { "hk||" };
        let on_settle = pick(
            is_startup,
            "else r.exactLaunchScript?.exactLaunch?.onSettled?.(wake);",
        );
        let settle_hook = format!(
            "r._eac?.abort();const eq=r._eq?.splice(0)||[];delete r._eq;delete r._eac;\
const ed=r._ed;delete r._ed;if(ed)for(const[n,k]of ed)dirty.set(n,k);\
for(const it of eq)q.push(it);{kept_wake}if({kept_check}eq.length||dirty.size)wake();{on_settle}{resume}"
        );
        let ext_body = build_lazy_door_body(
            "const r=document.body,iu=location.pathname+location.search;",
            &boot_body,
            &settle_hook,
            &first_link,
            plan,
        );
        let ext_src = format!("(()=>{{{ext_body}}})();");
        let boot_path = format!(
            "regions/{}.js",
            crate::chunk_api::digest(ext_src.as_bytes())
        );
        let sri = crate::regions::sri_of(&boot_path);
        return Some(BuiltWrap::External {
            boot_path,
            sri,
            js_bytes: ext_src.into_bytes(),
        });
    }

    let door_body = build_lazy_door_body(
        "const s=document.currentScript,r=s.parentElement,iu=location.pathname+location.search;s.remove();",
        &boot_body,
        &resume,
        &first_link,
        plan,
    );
    Some(BuiltWrap::Inline(door_body))
}

fn apply_external_wrap(
    html: &str,
    cand: &Candidate,
    boot_path: &str,
    sri: &str,
    nav_init: Option<&str>,
) -> String {
    let capture_door = "const s=document.currentScript,r=s.parentElement;s.remove();\
const q=r._eq=[],dirty=r._ed=new Map(),ac=r._eac=new AbortController(),sig={capture:1,signal:ac.signal};\
r.addEventListener('click',e=>{const t=e.target?.closest?.('button,[role=\"button\"],[role=\"tab\"],[role=\"checkbox\"],[role=\"switch\"],[role=\"radio\"]');\
if(!t||t.disabled||t.closest('a'))return;e.preventDefault();e.stopPropagation();q.push([0,t,e]);},sig);\
r.addEventListener('submit',e=>{if(!e.target)return;e.preventDefault();e.stopPropagation();q.push([1,e.target,e]);},sig);\
const mk=e=>{const t=e.target;if(t?.matches?.('input,textarea,select')){/*note*/}};\
r.addEventListener('input',mk,sig);r.addEventListener('change',mk,sig);";
    use std::fmt::Write;
    let removed = cand.script_end - cand.script_start;
    let mut out = String::with_capacity(html.len() - removed + 920 + nav_init.map_or(0, str::len));
    let head = &html[..cand.body.start];
    if let Some(close) = head.rfind("</head>") {
        out.push_str(&head[..close]);
        write!(out, r#"<link rel="preload" as="script" fetchpriority="high" href="/{boot_path}" integrity="{sri}">"#).unwrap();
        out.push_str(&head[close..]);
    } else {
        out.push_str(head);
    }
    out.push_str(&capture_door.replace("/*note*/", crate::tx_wake::NOTE_EDIT));
    if let Some(init) = nav_init {
        let init = if cand.boot.wrapped_shape {
            &init["routeShape(".len()..init.len() - 1]
        } else {
            init
        };
        write!(out, "r._ir=initUrl=>({init});").unwrap();
    }
    out.push_str(&html[cand.body.end..cand.script_end]);
    write!(
        out,
        r#"<script defer src="/{boot_path}" integrity="{sri}"></script>"#
    )
    .unwrap();
    out.push_str(&html[cand.script_end..]);
    out
}

#[cfg(test)]
pub(crate) fn fixture_boot(html: &str) -> Boot {
    let (_, start, end, _) = find_main_iife_span(html).unwrap();
    let body = &html[start..end];
    let root = body
        .find("const r=document.currentScript.parentElement;")
        .unwrap();
    let nav = body.find("let nav=").map(|i| i + "let nav=".len());
    Boot {
        cold: true,
        launch: true,
        root,
        remove: body
            .find("document.currentScript.remove();")
            .map(|i| i - root),
        startup: body.find("!startupBoundary(").map(|i| body.len() - i),
        nav: nav.map(|i| i - root),
        wrapped_shape: body.contains("let nav=routeShape("),
        address: nav.map_or(0, |i| body[i..].find("routeAddress()").unwrap()),
        nav_len: nav.map_or(0, |i| body.find(";if(start.router").unwrap() - i),
        session_len: if nav.is_some() { body.len() - root } else { 0 },
        split: body
            .find(crate::tx_wake::inline_loader())
            .map(|at| body.len() - at - crate::tx_wake::inline_loader().len()),
        ..Default::default()
    }
}

pub(crate) fn find_main_iife_span(html: &str) -> Option<(usize, usize, usize, usize)> {
    const OPEN: &str = "<script>(()=>{";
    const CLOSE: &str = "})();</script>";
    let script_start = html.rfind(OPEN)?;
    let body_start = script_start + OPEN.len();
    let body_end = body_start + html[body_start..].find(CLOSE)?;
    Some((script_start, body_start, body_end, body_end + CLOSE.len()))
}

fn build_lazy_door_body(
    root_init: &str,
    boot_body: &str,
    settle_hook: &str,
    first_link: &str,
    plan: &Plan,
) -> String {
    let click = crate::active::events::replay_click(plan.takes_mouse_record());
    let external = crate::routes::external_guard(plan, "a");
    let warm = crate::routes::external_guard(plan, "e.target?.closest?.('a')");
    // Window capture can install the document listener before this same key reaches it.
    let (key_target, key_test) = if crate::events::root_capture(plan) {
        ("self", "e.key!=null")
    } else {
        ("r", "/^(Arrow|Enter$| $)/.test(e.key)")
    };
    let head = format!("{root_init}function _boot(_s,initUrl){{");
    let native = crate::routes::NATIVE_LINK;
    // A checkbox is already toggled during click capture. Keep that value through boot and
    // let the click finish. A click cancelled before the shared script loaded needs native
    // activation again so the browser toggles the field and sends input and change.
    let controls = crate::projection::nodes::controlled(plan);
    let toggle = pick(controls, "if(t.localName==='input')return mk(e);");
    let button = pick(controls, "t.localName!=='input'&&");
    // While starting a session, distinguish live text from a completed edit.
    let text = plan.view_nodes().any(|(_, n)| managed_text(plan, &n));
    let (begin, end) = pick(text, ("r._ed=e;try{", "}finally{delete r._ed}"));
    use crate::tx_wake::{HELD_EDITS, NOTE_EDIT, REPLAY_EDITS};
    // The door forwards the first navigation itself. Listen for it in the same phase as the
    // session, so the listener that wake installs cannot receive that event a second time.
    let tail = format!(
        "}}let api,aw=0;const dirty=new Map(),q=[],ac=new AbortController(),nv=globalThis.navigation,sig={{capture:1,signal:ac.signal}},\
on=(t,e,f)=>t.addEventListener(e,f,sig),\
inp='input,textarea,select',btn='button,[role=\"button\"],[role=\"tab\"],[role=\"checkbox\"],[role=\"switch\"],[role=\"radio\"]',\
ev=(n,t)=>n.dispatchEvent(new Event(t,{{bubbles:1,cancelable:1}}));\
function wake(){{if(aw)return api;aw=1;ac.abort();\
{HELD_EDITS}\
api=_boot(1,iu);\
{REPLAY_EDITS}\
for(const[k,t,e]of q.splice(0)){{if(!r.contains(t)||t.disabled||t.closest('[inert]'))continue;\
if(k)ev(t,'submit');else if({button}t._door&&t._press)t._door(e);else t.{click};}}\
return api;}}\
on(r,'pointerdown',e=>{{{warm}if(e.target?.closest?.('a,'+btn+','+inp+',label'))wake();}});\
on(r,'focusin',e=>{{if(e.target?.matches?.(inp))wake();}});\
on({key_target},'keydown',e=>{{{warm}if({key_test})wake();}});\
const mk=e=>{{const t=e.target;if(t?.matches?.(inp)){{{NOTE_EDIT}{begin}wake();{end}}}}};\
on(r,'input',mk);on(r,'change',mk);\
on(r,'click',e=>{{const t=e.target?.closest?.(btn);if(!t||t.disabled||t.closest('a'))return;{toggle}e.preventDefault();e.stopPropagation();q.push([0,t,e]);wake();}});\
on(r,'submit',e=>{{if(!e.target)return;e.preventDefault();e.stopPropagation();q.push([1,e.target,e]);wake();}});\
sig.capture=0;if(nv){{\
on(nv,'navigate',e=>{{if(aw||!r.isConnected||!e.canIntercept||e.hashChange||e.downloadRequest!==null||!/^push|replace$/.test(e.navigationType))return;\
const a=e.sourceElement?.closest('a');if(a?.matches('{native}'))return;\
const u=new URL(e.destination.url);if(u.origin!==location.origin)return;{external}{first_link}}});\
on(nv,'currententrychange',e=>{{if(!aw&&e.navigationType==='traverse')wake().ec?.(e);}});\
}}else on(self,'popstate',()=>{{if(!aw)wake().ec?.({{navigationType:'traverse'}});}});\
{settle_hook}"
    );
    [head.as_str(), boot_body, &tail].concat()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::{options, publish};

    fn wrap_document(plan: &Plan, html: &str) -> (String, BTreeMap<String, Vec<u8>>) {
        let opts = options(".".as_ref(), "out".as_ref());
        let mut census = Census::default();
        census.boots.insert("index.html".into(), fixture_boot(html));
        let docs = BTreeSet::from(["index.html".to_owned()]);
        let mut files = BTreeMap::from([("index.html".into(), html.as_bytes().to_vec())]);
        maybe_wrap_documents(plan, &opts, &census, &docs, &mut files);
        let page = String::from_utf8(files.remove("index.html").unwrap()).unwrap();
        (page, files)
    }

    #[test]
    fn seeded_tx_lazy_door_wraps_large_cold_patch_and_skips_small_apps() {
        let compiled = contract::compile("component App\n  state n = 0\n  action inc\n    n = n + 1\n  view\n    button press=inc\n      text `${n}`\n").unwrap();
        let plan = Plan::new(&compiled);
        let pad = " ".repeat(MIN_LAZY_SCRIPT_BYTES);
        let mut big_html = String::from(
            "<!doctype html><html><body><div><button>0</button><script>(()=>{const r=document.currentScript.parentElement;document.currentScript.remove();let coldPatch=false;coldPatch=true;",
        );
        big_html.push_str(&pad);
        big_html.push_str("})();</script></div></body></html>");
        let (wrapped, ext) = wrap_document(&plan, &big_html);
        assert!(ext.is_empty());
        assert!(wrapped.contains("function _boot(_s,initUrl){"));
        assert!(wrapped.contains("on(r,'pointerdown'"));
        let keydown = &wrapped[wrapped.find("on(r,'keydown',").unwrap()..];
        let bytes = keydown.find("});").unwrap() + "});".len();
        assert!(bytes <= 88, "button-only keydown listener is {bytes} bytes");
        assert!(wrapped.contains("sig.capture=0;if(nv){on(nv,"));
        assert!(!wrapped.contains("const r=document.currentScript.parentElement;"));
        // Only a page whose router arrives with the first link intercepts it here. The browser
        // goes to the part that this link names. The commit places the others.
        let part = "scroll:u.hash?undefined:'manual'";
        assert!(!wrapped.contains(part));
        let nav = "coldPatch=true;let nav=routeAddress();if(start.router)nav=start.router;";
        let deferred = big_html.replacen("coldPatch=true;", nav, 1);
        assert!(wrap_document(&plan, &deferred).0.contains(part));

        // Startup route-request documents extract to SRI-verified external `<script defer>`.
        let mut startup_html = String::from(
            "<!doctype html><html><body><script data-exact-route-requests></script><div><button>0</button><script>(()=>{const r=document.currentScript.parentElement;document.currentScript.remove();let coldPatch=false;coldPatch=true;if(!startupBoundary(activate))activate();",
        );
        startup_html.push_str(&pad);
        startup_html.push_str("})();</script></div></body></html>");
        let (swrapped, files) = wrap_document(&plan, &startup_html);
        assert_eq!(files.len(), 1);
        let (path, js_bytes) = files.first_key_value().unwrap();
        assert!(path.starts_with("regions/") && path.ends_with(".js"));
        assert!(swrapped.contains(&format!(
            "<script defer src=\"/{path}\" integrity=\"sha256-"
        )));
        assert!(swrapped.contains("r._eq=[]"));
        let with_head = startup_html.replace("<body>", "<head><title>T</title></head><body>");
        let (preloaded, _) = wrap_document(&plan, &with_head);
        let (head, body) = preloaded.split_once("</head>").unwrap();
        assert!(head.contains(&format!(
            r#"<link rel="preload" as="script" fetchpriority="high" href="/{path}""#
        )));
        assert!(body.contains(&format!(r#"<script defer src="/{path}""#)));

        let js_str = std::str::from_utf8(js_bytes).unwrap();
        assert!(js_str.contains(
            "const r=document.body,iu=location.pathname+location.search;function _boot(_s,initUrl){"
        ));
        assert!(js_str.contains("_s||!startupBoundary(activate))activate();"));

        let keys = contract::compile(
            r#"component App:
  state key = ""
  action record(k: string):
    key = k
  view:
    column keycapture=record:
      text key
"#,
        )
        .unwrap();
        let keys = Plan::new(&keys);
        assert!(wrap_document(&keys, &big_html)
            .0
            .contains("on(self,'keydown',e=>{if(e.key!=null)wake();});"));
        assert_eq!(wrap_document(&keys, &startup_html).0, startup_html);

        // Seeded small script (< MIN_LAZY_SCRIPT_BYTES) stays eager inline (P9).
        let small_html = "<!doctype html><html><body><div><button>0</button><script>(()=>{const r=document.currentScript.parentElement;let coldPatch=false;coldPatch=true;})();</script></div></body></html>";
        assert_eq!(wrap_document(&plan, small_html).0, small_html);
    }

    #[test]
    fn seeded_tx_dynamic_style_declaration_order_matches_ssr_and_js() {
        // Declare color (higher StyleId) BEFORE border-color and background-color (lower StyleId)
        // in Contract source; both SSR HTML and JS row.attrs.style must emit in canonical StyleId order.
        let src = r##"routes nav
  home "/" render=build
  notfound render=build

component App
  state active = false
  action toggle
    active = !active
  view
    column
      button testId="btn" press=toggle padding=8 color=(active ? "#ffffff" : "#111111") border-color=(active ? "#b45309" : "#e5ddd0") background-color=(active ? "#b45309" : "#ffffff")
        text "Toggle"
"##;
        let app = tempfile::tempdir().unwrap();
        let dir = app.path();
        std::fs::write(
            dir.join("app.json"),
            r#"{"app":{"name":"StyleOrder","id":"style.order"}}"#,
        )
        .unwrap();
        std::fs::write(dir.join("app.contract"), src).unwrap();
        let html = publish(dir, &dir.join("out"));
        let ssr_pos_bg = html.find("background-color:#ffffffff;").expect("SSR bg");
        let ssr_pos_border = html
            .find("border-top-color:#e5ddd0ff;")
            .expect("SSR border");
        let ssr_pos_color = html.find("color:#111111ff;").expect("SSR color");
        assert!(
            ssr_pos_bg < ssr_pos_border && ssr_pos_border < ssr_pos_color,
            "SSR dynamic styles must be in StyleId order"
        );
        let script = html.split("<script>").nth(1).unwrap();
        let js_pos_bg = script.find("background-color:#ffffffff;").expect("JS bg");
        let js_pos_border = script
            .find("border-top-color:#e5ddd0ff;")
            .expect("JS border");
        let js_pos_color = script.find("color:#111111ff;").expect("JS color");
        assert!(
            js_pos_bg < js_pos_border && js_pos_border < js_pos_color,
            "JS dynamic styles must match SSR canonical StyleId order (bg={js_pos_bg}, border={js_pos_border}, color={js_pos_color})"
        );
    }

    #[test]
    fn seeded_tx_wire_cold_patch_removes_doomed_before_place_and_aligns_heads() {
        let dom = "function patch(parent,rows){if(parent._rows===rows)return;parent._rows=rows;const old=new Map();for(const n of parent.children)old.set(old.has(n.dataset.k)?Symbol():n.dataset.k,n);let cursor=parent.firstElementChild;for(const row of rows){let node=old.get(row.key);const fresh=!node;old.delete(row.key);if(node&&node._row===row){if(node!==cursor)parent.insertBefore(node,cursor);else cursor=cursor.nextElementSibling;continue;}if(!node){node=document.createElement(row.tag);node.dataset.k=row.key;}if(!node._door){node._door=e=>e;}for(const [name,value]of Object.entries(row.attrs)){if(node.getAttribute(name)!==String(value))node.setAttribute(name,value);}if(row.text!==undefined){node.textContent=row.text;}else patch(node,row.children);node._row=row;node._press=row.press;if(node!==cursor)parent.insertBefore(node,cursor);else cursor=cursor.nextElementSibling;}for(const node of old.values()){controlDrop(node);node.remove();}if(parent===r)documentHead();}";
        let wired = crate::tx_patch::wire_cold_patch(
            dom.to_owned(),
            true,
            None,
            false,
            None,
            "",
            "if(node!==cursor)parent.insertBefore(node,cursor);else cursor=cursor.nextElementSibling;",
            "for(const node of old.values()){controlDrop(node);node.remove();}",
            "if(parent===r)documentHead();",
        )
        .unwrap();
        let dead_pos = wired
            .find("const keep=new Set();")
            .expect("dead-before-place");
        let loop_pos = wired
            .find("for(const row of rows){let node,fresh;")
            .unwrap();
        assert!(
            dead_pos < loop_pos,
            "doomed children must be removed before the placement loop"
        );
        assert!(
            wired.contains("controlDrop(node);node.remove();"),
            "controlDrop must run during dead-before-place removal"
        );
        assert!(
            wired.contains("parent.insertBefore(node,anchors[i])"),
            "coldHeads must insert at exact index via captured anchors"
        );
    }

    #[test]
    fn seeded_shared_external_boot_deduplicates_multipage_nav_and_keeps_small_sites_inline() {
        let compiled = contract::compile(
            "component App\n  state n = 0\n  action inc\n    n = n + 1\n  view\n    button press=inc\n      text `${n}`\n",
        )
        .unwrap();
        let plan = Plan::new(&compiled);
        let opts = options(".".as_ref(), "out".as_ref());
        let mut census = Census::default();
        let pad = " ".repeat(SHARED_EXTERNAL_MIN_BYTES);
        let make_doc = |slug: &str, extra: &str| {
            let mut html = String::from("<!doctype html><html><head><title>");
            html.push_str(slug);
            html.push_str("</title></head><body><div><button>");
            html.push_str(slug);
            html.push_str(
                "</button><script>(()=>{const r=document.currentScript.parentElement;\
document.currentScript.remove();let coldPatch=false;coldPatch=true;",
            );
            html.push_str(extra);
            html.push_str(&pad);
            html.push_str(
                "let nav=routeShape({tabs:[[\"doc\",[[1,\"doc\",routeAddress(),\"doc\",[\"",
            );
            html.push_str(slug);
            html.push_str(
                "\"],'']]]],tab:\"doc\",next:2});\
if(start.router?.stack?.at(-1)?.[2]===routeAddress())nav=routeShape(start.router);})();</script></div></body></html>",
            );
            html
        };

        let mut publish = |slugs: &[&str], custom: Option<(&str, &str)>| {
            let mut files = BTreeMap::new();
            for (slug, extra) in slugs.iter().map(|&slug| (slug, "")).chain(custom) {
                let file = format!("docs/{slug}/index.html");
                let html = make_doc(slug, extra);
                census.boots.insert(file.clone(), fixture_boot(&html));
                files.insert(file, html.into_bytes());
            }
            let docs = files.keys().cloned().collect();
            maybe_wrap_documents(&plan, &opts, &census, &docs, &mut files);
            files
        };

        // 5 sibling pages (>= SHARED_EXTERNAL_MIN_DOCS) sharing >= 48 KB script except nav slug:
        let slugs = ["alpha", "beta", "gamma", "delta", "epsilon"];
        let files = publish(&slugs, None);
        let ext_files: Vec<_> = files
            .keys()
            .filter(|k| k.starts_with("regions/") && k.ends_with(".js"))
            .cloned()
            .collect();
        assert_eq!(
            ext_files.len(),
            1,
            "all 5 sibling pages must deduplicate to one shared external boot module"
        );
        let ext_js = std::str::from_utf8(&files[&ext_files[0]]).unwrap();
        assert!(
            ext_js.contains("let nav=routeShape(r._ir(initUrl));if(start.router"),
            "shared external boot must read per-page router initializer from r._ir(initUrl)"
        );
        for slug in slugs {
            let html = std::str::from_utf8(&files[&format!("docs/{slug}/index.html")]).unwrap();
            assert!(
                html.len() < 4096,
                "wrapped HTML must shrink from >48 KB to a compact shell (got {} B)",
                html.len()
            );
            assert!(html.contains(&format!(
                "<link rel=\"preload\" as=\"script\" fetchpriority=\"high\" href=\"/{}\"",
                ext_files[0]
            )));
            assert!(html.contains(&format!(
                "<script defer src=\"/{}\" integrity=\"sha256-",
                ext_files[0]
            )));
            assert!(
                html.contains(&format!("r._ir=initUrl=>({{tabs:[[\"doc\",[[1,\"doc\",initUrl,\"doc\",[\"{slug}\"],'']]]],tab:\"doc\",next:2}});")),
                "each page must supply its own exact slug via r._ir(initUrl)"
            );
        }

        // Seeded refusal 1 (P9): fewer than 4 documents stay 0-RTT inline (0 external files).
        let small_files = publish(&["one", "two", "three"], None);
        assert!(
            !small_files.keys().any(|k| k.starts_with("regions/")),
            "sites below SHARED_EXTERNAL_MIN_DOCS must remain 0-RTT inline"
        );

        // Seeded refusal 2: a non-nav script difference must never collide with the shared module.
        let mixed_files = publish(
            &["a", "b", "c", "d"],
            Some(("custom", "const uniqueMarker=1;")),
        );
        let custom_html = std::str::from_utf8(&mixed_files["docs/custom/index.html"]).unwrap();
        assert!(
            custom_html.contains("const uniqueMarker=1;")
                && !custom_html.contains("<script defer src=\"/regions/"),
            "distinct non-nav script body must stay isolated from the shared external boot"
        );
    }
}
