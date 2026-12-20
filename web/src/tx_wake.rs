//! Cold-dormant single-session wake-up for content and form routes on `tx_split`
//! publications.
//!
//! Routes whose cold view has no state-reactive collections, tab keys or root key capture
//! ship zero eager activation JS: the full cold activation session is extracted to an
//! SRI-verified ES module `regions/<boot-hash>.js` with Merkle-chained child chunk hashes,
//! leaving only a single-entry `<script type="importmap">` in `<head>` and a ~1.1 KB inline
//! Wake-Up Door that loads and adopts the live single session on first interaction or SPA
//! navigation while preserving typed drafts and replaying the triggering gesture in order.
use crate::{chunk_api, plan::Plan, region_tx::TxDoc, regions};
use std::collections::BTreeMap;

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
    let end = boot
        .split
        .and_then(|n| boot_body.len().checked_sub(n))
        .ok_or("Missing region loader offset")?;
    let loader = inline_loader();
    if !boot_body.get(..end).is_some_and(|s| s.ends_with(loader)) {
        return Err("Missing inline region loader".into());
    }
    let hashes_json = serde_json::to_string(integrity).unwrap();
    let load_region_merkle = format!(
        "{INTEGRITY}const regionHashes={hashes_json};\
const loadRegion=path=>{{const i=regionIntegrity()?.['/'+path]||regionHashes['/'+path];\
if(!i)return Promise.reject(Error('Region integrity check failed: '+path));\
return verifiedRegion(path,i);}};"
    );
    boot_body.replace_range(end - loader.len()..end, &load_region_merkle);
    boot_body.push_str("return {runLink:regionRunLink,onEntryChange:regionEntryChange};");
    let boot_src = format!("export default function(r,verifiedRegion,initUrl){{{boot_body}}}");
    let boot_path = format!("regions/{}.js", chunk_api::digest(boot_src.as_bytes()));
    files.insert(boot_path.clone(), boot_src.into_bytes());
    let boot_integrity = BTreeMap::from([(format!("/{boot_path}"), regions::sri_of(&boot_path))]);
    let door = plan.facts.wake_door.get_or_init(|| build_wake_door(plan));
    let mut out = String::with_capacity(patched.len() - (script_end - script_start) + door.len());
    let prefix = &patched[..script_start];
    let (a, b) = prefix
        .find(EARLY_RECORDER_HEAD)
        .and_then(|s| {
            prefix[s..]
                .find(EARLY_RECORDER_TAIL)
                .map(|e| (&prefix[..s], &prefix[s + e + EARLY_RECORDER_TAIL.len()..]))
        })
        .unwrap_or((prefix, ""));
    push_stripped_cold_data_k(a, &mut out);
    push_stripped_cold_data_k(b, &mut out);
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
        && plan.module_events.is_empty()
        && plan.tools.is_empty()
        && plan.sequences.is_empty()
        && !plan.facts.drawings.enabled()
        && !plan.facts.media.enabled()
        && !plan.facts.modules.enabled()
        && !crate::window_mode::enabled(plan)
        && !crate::events::root_capture(plan)
}

/// Append `html` with ` data-k="n<digits>"` stripped inside opening HTML tags.
/// When the session wakes, `coldPatch` adopts children by index and stamps `node.dataset.k = row.key`.
fn push_stripped_cold_data_k(html: &str, out: &mut String) {
    let (bytes, mut i, mut copied, mut in_tag, mut quote) = (html.as_bytes(), 0, 0, false, None);
    while i < bytes.len() {
        let b = bytes[i];
        if !in_tag {
            in_tag = b == b'<';
        } else if let Some(q) = quote {
            if b == q {
                quote = None;
            }
        } else if b == b'"' || b == b'\'' {
            quote = Some(b);
        } else if b == b'>' {
            in_tag = false;
        } else if b == b' ' && html[i..].starts_with(" data-k=\"n") {
            let mut j = i + 10;
            while j < bytes.len() && bytes[j].is_ascii_digit() {
                j += 1;
            }
            if j > i + 10 && bytes.get(j) == Some(&b'"') {
                out.push_str(&html[copied..i]);
                i = j + 1;
                copied = i;
                continue;
            }
        }
        i += 1;
    }
    out.push_str(&html[copied..]);
}

fn build_wake_door(plan: &Plan) -> String {
    let mouse = plan.takes_mouse_record();
    let script = "(()=>{const s=document.currentScript,r=s.parentElement,iu=location.pathname+location.search;s.remove();\
async function verifiedRegion(p,i){if(!('integrity'in Request.prototype))throw Error('SRI');\
const q=await fetch('/'+p,{integrity:i,mode:'same-origin'});\
if(!q.ok)throw Error(p);\
const u=URL.createObjectURL(new Blob([await q.arrayBuffer()],{type:'text/javascript'}));\
try{return await import(u);}finally{URL.revokeObjectURL(u);}}\
let mp,api,aw=0;const dirty=new Set(),q=[],ac=new AbortController(),sig={capture:1,signal:ac.signal},\
on=(t,e,f)=>t.addEventListener(e,f,sig),\
inp='input,textarea,select',btn='button,[role=\"button\"],[role=\"tab\"]',\
ev=(n,t)=>n.dispatchEvent(new Event(t,{bubbles:1,cancelable:1})),\
go=()=>{wake().catch(()=>{});};\
const load=()=>mp??=(async()=>{const m=document.querySelector('script[type=\"importmap\"]'),\
e=m&&Object.entries(JSON.parse(m.textContent).integrity||{})[0];\
if(!e)throw Error('SRI');return(await verifiedRegion(e[0].slice(1),e[1])).default;})().catch(e=>{mp=0;throw e;});\
const wake=()=>api?Promise.resolve(api):load().then(fn=>{if(api)return api;aw=1;ac.abort();\
const vs=[...dirty].map(n=>[n,n.type==='checkbox'||n.type==='radio'?n.checked:n.value]);dirty.clear();\
api=fn(r,verifiedRegion,iu);\
for(const[n,v]of vs){if(!r.contains(n))continue;\
if(n.type==='checkbox'||n.type==='radio'){if(n.checked!==v)n.checked=v;if(n.model!==v)ev(n,'change');}\
else{if(n.value!==v)n.value=v;if(n.model!==v)ev(n,n.localName==='select'?'change':'input');}}\
for(const[k,t,e]of q.splice(0)){if(!r.contains(t)||t.disabled||t.closest('[inert]'))continue;\
if(k)ev(t,'submit');else if(t._door&&t._press)t._door(e);else t./*click*/;}\
return api;});\
on(r,'pointerdown',e=>{/*warm*/if(e.target?.closest?.('a,'+btn+','+inp))load().catch(()=>{});});\
on(r,'focusin',e=>{if(e.target?.matches?.(inp))load().catch(()=>{});});\
const mk=e=>{const t=e.target;if(t?.matches?.(inp)){dirty.add(t);go();}};\
on(r,'input',mk);on(r,'change',mk);\
on(r,'click',e=>{const t=e.target?.closest?.(btn);if(!t||t.disabled||t.closest('a'))return;e.preventDefault();e.stopPropagation();q.push([0,t,e]);go();});\
on(r,'submit',e=>{if(!e.target)return;e.preventDefault();e.stopPropagation();q.push([1,e.target,e]);go();});\
const nv=globalThis.navigation;\
if(nv){\
on(nv,'navigate',e=>{if(aw||!r.isConnected||!e.canIntercept||e.hashChange||e.downloadRequest!==null||!/^push|replace$/.test(e.navigationType))return;\
const a=e.sourceElement?.closest('a');if(a?.matches('/*native-link*/'))return;\
const u=new URL(e.destination.url);if(u.origin!==location.origin)return;/*external*/\
e.intercept({focusReset:'manual',scroll:'manual',async handler(){try{const b=await wake();e.signal.throwIfAborted();await b.runLink(e,u,a);}catch{if(!e.signal.aborted)location.assign(e.destination.url);}}});});\
on(nv,'currententrychange',e=>{if(!aw&&e.navigationType==='traverse')wake().then(b=>b.onEntryChange(e),()=>location.reload());});\
}else on(self,'popstate',()=>{if(!aw)wake().then(b=>b.onEntryChange({navigationType:'traverse'}),()=>location.reload());});\
})();";
    let script = script
        .replace("/*native-link*/", crate::routes::NATIVE_LINK)
        .replace("/*click*/", crate::active::events::replay_click(mouse))
        .replace(
            "/*warm*/",
            &crate::routes::external_guard(plan, "e.target?.closest?.('a')"),
        )
        .replace("/*external*/", &crate::routes::external_guard(plan, "a"));
    let body = crate::sanitize::escape_inline_script(&script);
    format!("<script>{body}</script>")
}
