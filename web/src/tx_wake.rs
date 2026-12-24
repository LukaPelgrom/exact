//! Cold-dormant single-session wake-up for content and form routes on `tx_split`
//! publications.
//!
//! Routes whose cold view has no state-reactive collections, tab keys or root key capture
//! ship zero eager activation JS: the full cold activation session is extracted to an
//! SRI-verified ES module `regions/<boot-hash>.js` with Merkle-chained child chunk hashes,
//! leaving only a single-entry `<script type="importmap">` in `<head>` and a ~1.1 KB inline
//! Wake-Up Door that loads and adopts the live single session on first interaction or SPA
//! navigation while preserving typed drafts and replaying the triggering gesture in order.
use crate::{events::unique_hook, plan::Plan, region_tx::TxDoc, regions, routes::external_guard};
use std::collections::{BTreeMap, BTreeSet};

const ADOPT_ROW: &str = "fresh=false;node._k=row.key;";

/// Result of deferring a cold `tx_split` document's activation script into an SRI-verified
/// wake-up module `regions/<boot-hash>.js`.
pub(crate) struct DeferredBoot {
    pub html: String,
    pub integrity: BTreeMap<String, String>,
    pub boot_path: String,
}

/// Minimum raw boot-script size (bytes) before extracting an interactive cold route behind
/// a network wake round-trip; handler-free content routes stay dormant at any size.
const MIN_WAKE_BOOT_BYTES: usize = 16_000;

const EARLY_RECORDER_HEAD: &str =
    "<script>{const s=document.currentScript,r=s.parentNode;const q=r._log=[];";
const EARLY_RECORDER_TAIL: &str = "s.replaceWith('');}</script>";
pub(crate) fn inline_loader() -> &'static str {
    static LOADER: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    LOADER.get_or_init(|| {
        let verify: String = include_str!("region-verified.js").lines().map(str::trim).collect();
        format!("{verify}{INTEGRITY}const loadRegion=path=>{{const i=regionIntegrity()?.['/'+path];if(!i)return Promise.reject(Error('Region integrity check failed: '+path));return verifiedRegion(path,i);}};")
    })
}

const INTEGRITY: &str = "const regionIntegrity=()=>{const m=document.querySelector('script[type=\"importmap\"]');return m?JSON.parse(m.textContent).integrity:null;};";

/// Attempt to convert an already-patched cold `tx_split` document into a Cold-Dormant
/// Single-Session Wake-Up document. Returns `None` when the route stays eager inline
/// (e.g., interactive list/tab pages like `/order`, or documents needing boot-time effects).
pub(crate) fn maybe_defer_boot(
    plan: &Plan,
    boot: &crate::tx_lazy::Boot,
    doc: &TxDoc,
    patched: &str,
    integrity: &BTreeMap<String, String>,
    files: &mut BTreeMap<String, Vec<u8>>,
) -> Result<Option<DeferredBoot>, String> {
    if !eligible(plan, boot, doc) {
        return Ok(None);
    }
    let Some((script_start, body_start, body_end, script_end)) =
        crate::tx_lazy::find_main_iife_span(patched)
    else {
        return Ok(None);
    };
    let raw_body = &patched[body_start..body_end];
    if doc.has_cold_handlers && raw_body.len() < MIN_WAKE_BOOT_BYTES {
        return Ok(None);
    }
    let Some(mut boot_body) = boot.body(raw_body, false) else {
        return Ok(None);
    };
    let loader = inline_loader();
    let end = boot.split.and_then(|n| boot_body.len().checked_sub(n));
    let before = end.and_then(|end| boot_body.get(..end)?.strip_suffix(loader));
    let start = before.ok_or("Missing inline region loader")?.len();
    let hashes_json = serde_json::to_string(integrity).unwrap();
    let load_region_merkle = format!(
        "{INTEGRITY}const regionHashes={hashes_json};\
const loadRegion=path=>{{const i=regionIntegrity()?.['/'+path]||regionHashes['/'+path];\
if(!i)return Promise.reject(Error('Region integrity check failed: '+path));\
return verifiedRegion(path,i);}};"
    );
    boot_body.replace_range(start..start + loader.len(), &load_region_merkle);
    boot_body.push_str("return {runLink:regionRunLink,onEntryChange:regionEntryChange};");
    // This page's markup lacks most static keys. The router finds focus and scroll boxes by them.
    // Only the guard at the adoption site belongs to the patcher. App text can contain it too,
    // and a page with the text of that site stays awake.
    let at = unique_hook(&boot_body, ADOPT_ROW)?.end;
    let guard = crate::tx_patch::repeated_key_guard(plan);
    if boot_body[at..].starts_with(guard) {
        boot_body.replace_range(at..at + guard.len(), "");
    } else {
        boot_body.insert_str(at, crate::resource::range_rows::WRITE_KEY.0);
    }
    // The nodes inside a static block have no key at all. The full view of another page writes
    // its rows for them, so each has to be found, and removed, as itself.
    let old = "n._k??n.dataset.k";
    let end = boot_body[..at].rfind(old).ok_or("Missing old row keys")? + old.len();
    boot_body.insert_str(end, "??n");
    let boot_src = format!("export default function(r,verifiedRegion,initUrl){{{boot_body}}}");
    let boot_path = regions::chunk(files, boot_src);
    let boot_integrity = BTreeMap::from([(format!("/{boot_path}"), regions::sri_of(&boot_path))]);
    let door = plan.facts.wake_door.get_or_init(|| build_wake_door(plan));
    let mut out = String::with_capacity(patched.len() - (script_end - script_start) + door.len());
    let prefix = &patched[..script_start];
    let (before, after) = prefix
        .split_once(EARLY_RECORDER_HEAD)
        .and_then(|(a, b)| Some((a, b.split_once(EARLY_RECORDER_TAIL)?.1)))
        .unwrap_or((prefix, ""));
    let kept = crate::route_scroll::path_sites(plan);
    push_stripped_cold_data_k(before, &kept, &mut out);
    push_stripped_cold_data_k(after, &kept, &mut out);
    out.push_str(door);
    out.push_str(&patched[script_end..]);
    Ok(Some(DeferredBoot {
        html: out,
        integrity: boot_integrity,
        boot_path,
    }))
}

fn eligible(plan: &Plan, boot: &crate::tx_lazy::Boot, doc: &TxDoc) -> bool {
    boot.nav.is_some()
        && boot.cold
        && !doc.has_inline_tabs
        && !doc.has_reactive_each
        && plan.timers.is_empty()
        && plan.resources.is_empty()
        && crate::tx_lazy::can_wait_for_input(plan)
        && !crate::events::root_capture(plan)
        && !plan.strings.iter().any(|text| text.contains(ADOPT_ROW))
}

/// Append `html` with ` data-k="n<digits>"` stripped inside opening HTML tags.
/// When the session wakes, `coldPatch` adopts children by index and stamps `node.dataset.k = row.key`.
/// A static block has one row, so nothing inside it is stamped. The `kept` nodes keep their keys.
fn push_stripped_cold_data_k(html: &str, kept: &BTreeSet<u32>, out: &mut String) {
    let (bytes, mut i, mut copied, mut in_tag, mut quote) = (html.as_bytes(), 0, 0, false, None);
    while i < bytes.len() {
        let b = bytes[i];
        if !in_tag {
            in_tag = b == b'<';
        } else if let Some(q) = quote {
            quote = (b != q).then_some(q);
        } else if b == b'"' || b == b'\'' {
            quote = Some(b);
        } else if b == b'>' {
            in_tag = false;
        } else if b == b' ' && html[i..].starts_with(" data-k=\"n") {
            let (site, _) = html[i + 10..].split_once('"').unwrap_or_default();
            if site.parse().is_ok_and(|id| !kept.contains(&id)) {
                out.push_str(&html[copied..i]);
                i += site.len() + 11;
                copied = i;
                continue;
            }
        }
        i += 1;
    }
    out.push_str(&html[copied..]);
}

/// Notes each event a field receives while the page sleeps.
pub(crate) const NOTE_EDIT: &str = "(dirty.get(t)??dirty.set(t,new Map()).get(t)).set(e.type,e);";

/// Reads the fields before the session replaces their values.
pub(crate) const HELD_EDITS: &str = "const vs=[...dirty].map(([n,k])=>{const p=n.type==='checkbox'||n.type==='radio'?'checked':'value';return[n,k,p,n[p]];});dirty.clear();";

/// Restore edits before the actions that read them. An event still on its way to a field
/// needs no replay. A cancelled click needs the browser to run the button's command too.
const REPLAY: &str = "for(const[n,k,p,v]of vs){if(!r.contains(n))continue;if(n[p]!==v)n[p]=v;if(n.model!==v)for(const[t,e]of k)e.eventPhase||ev(n,t);}\
for(const[k,t,e]of q.splice(0)){if(!r.contains(t)||t.disabled||t.closest('[inert]'))continue;\
/*deliver*/}";

// Inline startup can let a click finish. Only a script that arrives later holds clicks.
pub(crate) fn replay(plan: &Plan, held_clicks: bool) -> String {
    use crate::projection::props::artwork::pressed;
    let delivery = if held_clicks {
        let dispatch = plan.takes_mouse_record() || pressed(plan).target;
        let click = crate::active::events::replay_click(dispatch);
        format!("if(k)ev(t,'submit');else t.{click};")
    } else {
        "ev(t,'submit');".into()
    };
    REPLAY.replace("/*deliver*/", &delivery)
}

fn build_wake_door(plan: &Plan) -> String {
    let script = "(()=>{const s=document.currentScript,r=s.parentElement,iu=location.pathname+location.search;s.remove();\
async function verifiedRegion(p,i){if(!('integrity'in Request.prototype))throw Error('SRI');\
const q=await fetch('/'+p,{integrity:i,mode:'same-origin'});\
if(!q.ok)throw Error(p);\
const u=URL.createObjectURL(new Blob([await q.arrayBuffer()],{type:'text/javascript'}));\
try{return await import(u);}finally{URL.revokeObjectURL(u);}}\
let mp,api,aw=0;const dirty=new Map(),q=[],ac=new AbortController(),sig={capture:1,signal:ac.signal},\
on=(t,e,f)=>t.addEventListener(e,f,sig),\
inp='input,textarea,select',btn='button,[role=\"button\"],[role=\"tab\"]',\
ev=(n,t)=>n.dispatchEvent(new Event(t,{bubbles:1,cancelable:1})),\
go=()=>{wake().catch(()=>{});};\
const load=()=>mp??=(async()=>{const m=document.querySelector('script[type=\"importmap\"]'),\
e=m&&Object.entries(JSON.parse(m.textContent).integrity||{})[0];\
if(!e)throw Error('SRI');return(await verifiedRegion(e[0].slice(1),e[1])).default;})().catch(e=>{mp=0;throw e;});\
const wake=()=>api?Promise.resolve(api):load().then(fn=>{if(api)return api;aw=1;ac.abort();\
/*held*/\
api=fn(r,verifiedRegion,iu);\
/*replay*/\
return api;});\
on(r,'pointerdown',e=>{/*out*/if(e.target?.closest?.('a,'+btn+','+inp))load().catch(()=>{});});\
on(r,'focusin',e=>{if(e.target?.matches?.(inp))load().catch(()=>{});});\
const mk=e=>{const t=e.target;if(t?.matches?.(inp)){/*note*/go();}};\
on(r,'input',mk);on(r,'change',mk);\
on(r,'click',e=>{const t=e.target?.closest?.(btn);if(!t||t.disabled||t.closest('a'))return;e.preventDefault();e.stopPropagation();q.push([0,t,e]);go();});\
on(r,'submit',e=>{if(!e.target)return;e.preventDefault();e.stopPropagation();q.push([1,e.target,e]);go();});\
const nv=globalThis.navigation;\
if(nv){\
on(nv,'navigate',e=>{if(aw||!r.isConnected||!e.canIntercept||e.hashChange||e.downloadRequest!==null||!/^push|replace$/.test(e.navigationType))return;\
const a=e.sourceElement?.closest('a');if(a?.matches('/*native-link*/'))return;\
const u=new URL(e.destination.url);if(u.origin!==location.origin)return;/*external*/\
/*leave*/e.intercept({focusReset:'manual',scroll:/*scroll*/,async handler(){try{const b=await wake();e.signal.throwIfAborted();await b.runLink(e,u,a);}catch{if(!e.signal.aborted)location.reload();}}});});\
on(nv,'currententrychange',e=>{if(!aw&&e.navigationType==='traverse')wake().then(b=>b.onEntryChange(e),()=>location.reload());});\
}else on(self,'popstate',()=>{if(!aw)wake().then(b=>b.onEntryChange({navigationType:'traverse'}),()=>location.reload());});\
})();";
    let script = script
        .replace("/*held*/", HELD_EDITS)
        .replace("/*replay*/", &replay(plan, true))
        .replace("/*note*/", NOTE_EDIT)
        .replace("/*native-link*/", crate::routes::NATIVE_LINK)
        .replace("/*out*/", &external_guard(plan, "e.target?.closest?.('a')"))
        .replace("/*external*/", &external_guard(plan, "a"))
        .replace("/*scroll*/", &crate::route_scroll::link_scroll(plan, "u"))
        .replace("/*leave*/", &crate::tx_opt::leave("e"));
    "<script>".to_owned() + &crate::sanitize::escape_inline_script(&script) + "</script>"
}
