//! First-class `--embed` Web ES-module builder (`LLP 1212.002` D4).
//!
//! Emits a single self-contained `index.js` module exporting `mount(host, opts)`
//! (and optional `customElements.define(tag, ...)`), with ShadowRoot or light-DOM
//! `@scope` isolation, zero `document.currentScript`/`document.head`/`document.body`
//! leaks, `doc = r.getRootNode()` + `r.contains(doc.activeElement)` guarding,
//! light-DOM `instPrefix` ID/IDREF isolation, `composedPath()` click interception +
//! cancelable `exact-navigate` events, and deterministic `AbortController` teardown.

use exact_op::Envelope;

use crate::{
    build_for, build_record, census,
    diagnostic::usage,
    drawing,
    plan::Plan,
    projection::Page,
    route_embed::{embed_adapter, light_scope_css, shadow_css, EmbedBuild, HistoryMode},
    Build, ColdEntries,
};

/// Validates an HTML custom-element tag name per the HTML Living Standard.
pub fn valid_custom_element_tag(tag: &str) -> bool {
    const RESERVED: &[&str] = &[
        "annotation-xml",
        "color-profile",
        "font-face",
        "font-face-src",
        "font-face-uri",
        "font-face-format",
        "font-face-name",
        "missing-glyph",
    ];
    let bytes = tag.as_bytes();
    if bytes.len() < 3 || !bytes[0].is_ascii_lowercase() || !tag.contains('-') {
        return false;
    }
    if RESERVED.contains(&tag) {
        return false;
    }
    bytes
        .iter()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(*b, b'-' | b'.' | b'_'))
}

/// Build a self-contained `--embed` ES module (`index.js` + hashed assets).
pub fn build_embed(options: &Build, embed: &EmbedBuild) -> Envelope {
    build_recorded_embed(options, embed, None)
}

/// Build a recorded `--embed` ES module (`index.js` + hashed assets).
pub fn build_recorded_embed(
    options: &Build,
    embed: &EmbedBuild,
    recording: Option<&build_record::Recording<'_>>,
) -> Envelope {
    if options.fragment.is_some() {
        return usage("--embed cannot be combined with --fragment");
    }
    if let Some(tag) = &embed.custom_element {
        if !valid_custom_element_tag(tag) {
            return usage(format!(
                "--element {tag:?} must be a valid custom element name containing `-`"
            ));
        }
    }
    let mut census = census::Census::default();
    census.embed = Some(embed.clone());
    build_for(
        options,
        recording,
        ColdEntries::Full,
        drawing::Transport::Worker,
        crate::Measure::ExactBrotli,
        &mut census,
    )
}

/// Extract the raw JS body from a `<script>(()=>{...})();</script>` wrapper.
fn unwrap_script(script: &str) -> &str {
    let s = script.trim();
    let s = s
        .strip_prefix("<script>(()=>{")
        .or_else(|| s.strip_prefix("<script>(() => {"))
        .or_else(|| s.strip_prefix("<script>"))
        .unwrap_or(s);
    s.strip_suffix("})();</script>")
        .or_else(|| s.strip_suffix("</script>"))
        .unwrap_or(s)
}

/// Extract embedded JSON payload from `<script type="application/json">...</script>`.
fn unwrap_shape_json(shape_data: &str) -> Option<&str> {
    let (_, rest) = shape_data.split_once('>')?;
    let (json, _) = rest.rsplit_once("</script>")?;
    Some(json)
}

/// Match only code tokens in the original activation. A quoted API name and
/// the JSON inserted for shape sites must both survive verbatim.
fn sanitize_embed_body(
    raw_js: &str,
    shape_data: &str,
    history: HistoryMode,
) -> Result<String, String> {
    use oxc_parser::{config::TokensParserConfig, Kind, ParseOptions, Parser};

    let arena = oxc_allocator::Allocator::default();
    let parsed = Parser::new(&arena, raw_js, oxc_span::SourceType::mjs())
        .with_config(TokensParserConfig)
        .with_options(ParseOptions {
            allow_return_outside_function: true,
            ..Default::default()
        })
        .parse();
    if let Some(error) = parsed.diagnostics.first() {
        return Err(format!("Cannot parse the embedded activation: {error:?}"));
    }

    // Longer forms precede their prefixes. Each replacement is final.
    let mut rules = vec![
        ("const r=document.currentScript.parentElement;", ""),
        ("document.currentScript.remove();", ""),
        ("document.currentScript.parentElement", "r"),
        ("document.currentScript.previousElementSibling", "r.firstElementChild"),
        ("document.currentScript.previousSibling", "r.firstChild"),
        ("document.currentScript", "null"),
        ("document.body.dataset.exactMode=", "r.dataset.exactMode="),
        ("const r=document.body", "const _rb=r"),
        ("document.documentElement.style.colorScheme=", "r.style.colorScheme="),
        ("document.body.exactLaunchScript=", "r._exactLaunch="),
        ("document.activeElement.", "__activeEl()?."),
        ("document.activeElement", "__activeEl()"),
        ("document.getElementById(", "__byId("),
        ("document.querySelectorAll('[popover]:popover-open')", "r.querySelectorAll('[popover]:popover-open')"),
        ("document.head.querySelector(", "r.querySelector("),
        ("document.head.append(", "r.append("),
        ("document.addEventListener('beforetoggle',", "__on(r,'beforetoggle',"),
        ("document.addEventListener?.('visibilitychange',()=>{if(!document.hidden)routeFencePoll();})",
         "__on(document,'visibilitychange',()=>{if(!document.hidden)routeFencePoll();})"),
        ("document.addEventListener('", "__on(document,'"),
        ("r.addEventListener('", "__on(r,'"),
        ("routeSplitMedia.addEventListener('", "__on(routeSplitMedia,'"),
        ("new ResizeObserver(", "new __RO("),
        ("new MutationObserver(", "new __MO("),
        ("new BroadcastChannel(", "new __BC("),
    ];
    let shape_sites;
    if let Some(json) = unwrap_shape_json(shape_data) {
        shape_sites = format!("const shapeSites={json};");
        rules.push((
            "const shapeData=document.currentScript.previousElementSibling,shapeSites=JSON.parse(shapeData.textContent);shapeData.remove();",
            &shape_sites,
        ));
    }
    match history {
        HistoryMode::Memory => rules.extend([
            ("window.scrollTo(", "__noop("),
            ("scrollTo(", "__noop("),
            ("location.replace(", "__noop("),
            ("localStorage.setItem(routeAfKey,raw)", "void 0"),
            ("localStorage.getItem(routeAfKey)", "null"),
        ]),
        HistoryMode::Hash => rules.push((
            "addEventListener('hashchange',()=>{nav[5]=location.hash.slice(1);patch(r,view());});",
            "",
        )),
        HistoryMode::Document => {}
    }

    let mut js = String::with_capacity(raw_js.len());
    let mut copied = 0;
    for token in &parsed.tokens {
        let at = token.start() as usize;
        if at < copied || !matches!(token.kind(), Kind::Ident | Kind::Const | Kind::New) {
            continue;
        }
        if let Some(&(from, to)) = rules
            .iter()
            .find(|(from, _)| raw_js[at..].starts_with(from))
        {
            js.push_str(&raw_js[copied..at]);
            js.push_str(to);
            copied = at + from.len();
        }
    }
    js.push_str(&raw_js[copied..]);
    Ok(js)
}

// A script running inside a shadow tree has no document.currentScript.
pub(crate) fn fragment_root(id: &str) -> String {
    let host = crate::resource::quote(id);
    format!("document.currentScript?.parentElement??document.getElementById({host}).shadowRoot")
}

/// Format a `--fragment` HTML snippet with its scoped stylesheet.
pub(crate) fn fragment_document(
    root: &str,
    scheme: Option<&str>,
    mode_css: &str,
    layout_css: &str,
    page_html: &str,
) -> String {
    let scheme = scheme
        .map(|s| format!(";color-scheme:{s}"))
        .unwrap_or_default();
    const SHEET: &str = " data-exact-mode-sheet";
    let sheet = if mode_css.is_empty() { "" } else { SHEET };
    let style_body = crate::sanitize::escape_inline_style(&format!(
        "@scope (#{root}){{:scope{{font:1rem system-ui,sans-serif{scheme}}}{layout_css}}}"
    ));
    format!("<style{sheet}>{style_body}</style>{page_html}")
}

/// Bundle a projected root page into a self-contained ES module (`index.js`).
pub(crate) fn bundle_module(
    plan: &Plan,
    page: &Page,
    root_css: &str,
    embed: &EmbedBuild,
    app_id: Option<&str>,
) -> Result<String, String> {
    let app_hash = crate::route_window::app_id_hash(plan, app_id);
    let shadow_sheet = shadow_css(root_css);
    let light_sheet = light_scope_css(&app_hash, root_css);
    let markup_len = page
        .html
        .len()
        .saturating_sub(page.shape_data.len() + page.activation.len());
    let markup = &page.html[..markup_len];
    let initial_html_json = serde_json::to_string(markup).unwrap_or_else(|_| "\"\"".into());
    let shadow_css_json = serde_json::to_string(&shadow_sheet).unwrap_or_else(|_| "\"\"".into());
    let light_css_json = serde_json::to_string(&light_sheet).unwrap_or_else(|_| "\"\"".into());
    let app_hash_json = serde_json::to_string(&app_hash).unwrap_or_else(|_| "\"app\"".into());

    let raw_body = unwrap_script(&page.activation);
    let sanitized_body = sanitize_embed_body(raw_body, &page.shape_data, embed.history)?;

    let mut adapter = match embed.history {
        HistoryMode::Document => {
            "const routeEmbedAc=new AbortController(),routeEmbedRoot=()=>r.getRootNode();\
r.exactDestroy=()=>{routeEmbedAc.abort();};"
                .to_owned()
        }
        mode => embed_adapter(mode, "/"),
    };

    if page.press_haptic {
        adapter.push(';');
        adapter.push_str(&crate::press_haptic::install("r,routeEmbedAc.signal"));
    }

    let form_ref = if crate::control::submit::needed(plan) {
        adapter.push_str(&crate::control::submit::install(true));
        ",'form'"
    } else {
        ""
    };
    let navigate_body = if plan.router.is_some() {
        "if(typeof turn==='function'&&typeof routeMove==='function'){turn(()=>{nav=routeMove('open',nav,String(url||'/'));});}else if(typeof routeURL==='function'&&typeof patch==='function'){const d=routeURL(String(url||'/'),true);nav=[0,d.row.name,d.url,'',[],d.fragment||''];patch(r,view());}"
    } else {
        "void url;"
    };
    let url_getter = if plan.router.is_some() {
        "return typeof routeTop==='function'?(routeTop()?.[2]||(typeof routeEmbedAddress==='function'?routeEmbedAddress():'/')):'/';"
    } else {
        "return '/';"
    };

    // The first layer wins for important declarations, including those in the host page.
    let install = if page.covered || !page.split_style.is_empty() || crate::routes::joined(plan) {
        "prepend"
    } else {
        "appendChild"
    };
    let native = crate::routes::NATIVE_LINK;
    let external = crate::routes::external_guard(plan, "a");
    let mut out = format!(
        "// Exact3 embedded Web module (LLP 1212.002 D4)\n\
let __exactInstSeq=0;\n\
const __SHADOW_CSS={shadow_css_json};\n\
const __LIGHT_CSS={light_css_json};\n\
const __INITIAL_HTML={initial_html_json};\n\
const __APP_HASH={app_hash_json};\n\
const __IDREF_ATTRS=new Set(['aria-controls','aria-labelledby','aria-describedby','aria-activedescendant','popovertarget','commandfor','for'{form_ref}]);\n\
export function mount(host,opts={{}}){{\n\
  const {{initialUrl='/',shadow=true,storageKey,signal}}=opts;\n\
  const routeEmbedInitUrl=String(initialUrl||'/');\n\
  const routeEmbedStorageKey=typeof storageKey==='string'?storageKey:'';\n\
  const instId='ex'+(++__exactInstSeq);\n\
  const instPrefix=id=>shadow?id:(id?instId+'-'+id:id);\n\
  let container;\n\
  if(shadow){{\n\
    const sr=host.shadowRoot||host.attachShadow({{mode:'open'}});\n\
    sr.textContent='';\n\
    const st=document.createElement('style');\n\
    st.textContent=__SHADOW_CSS;\n\
    sr.appendChild(st);\n\
    container=document.createElement('div');\n\
    container.dataset.exactApp=__APP_HASH;\n\
    container.dataset.exactInst=instId;\n\
    sr.appendChild(container);\n\
  }}else{{\n\
    const rootNode=host.getRootNode();\n\
    const styleHost=rootNode instanceof ShadowRoot?rootNode:(rootNode.querySelector?.('head')||host);\n\
    if(styleHost&&!styleHost.querySelector?.('style[data-exact-scope=\"'+__APP_HASH+'\"]')){{\n\
      const st=document.createElement('style');\n\
      st.setAttribute('data-exact-scope',__APP_HASH);\n\
      st.textContent=__LIGHT_CSS;\n\
      styleHost.{install}(st);\n\
    }}\n\
    container=document.createElement('div');\n\
    container.dataset.exactApp=__APP_HASH;\n\
    container.dataset.exactInst=instId;\n\
    host.appendChild(container);\n\
  }}\n\
  const r=container;\n\
  r.innerHTML=__INITIAL_HTML;\n\
  const __prefixTree=root=>{{\n\
    if(shadow||!root||!root.querySelectorAll)return;\n\
    for(const el of root.querySelectorAll('[id]')){{\n\
      const cur=el.getAttribute('id');\n\
      if(cur&&!cur.startsWith(instId+'-'))el.setAttribute('id',instPrefix(cur));\n\
    }}\n\
    for(const attr of __IDREF_ATTRS){{\n\
      for(const el of root.querySelectorAll('['+attr+']')){{\n\
        const cur=el.getAttribute(attr);\n\
        if(!cur)continue;\n\
        const next=cur.split(/\\s+/).map(tok=>tok&&!tok.startsWith(instId+'-')?instPrefix(tok):tok).join(' ');\n\
        if(next!==cur)el.setAttribute(attr,next);\n\
      }}\n\
    }}\n\
  }};\n\
  __prefixTree(r);\n\
  const doc=r.getRootNode();\n\
  const __activeEl=()=>{{const a=doc.activeElement;return a&&r.contains(a)?a:null;}};\n\
  const __byId=id=>{{const pid=instPrefix(id);return (typeof doc.getElementById==='function'?doc.getElementById(pid):null)||r.querySelector('[id=\"'+String(pid).replace(/\\\\/g,'\\\\\\\\').replace(/\"/g,'\\\\\"')+'\"]');}};\n\
  const __noop=()=>{{}};\n\
  {adapter}\n\
  if(signal){{\n\
    if(signal.aborted)routeEmbedAc.abort(signal.reason);\n\
    else signal.addEventListener('abort',()=>routeEmbedAc.abort(signal.reason),{{once:true,signal:routeEmbedAc.signal}});\n\
  }}\n\
  const __obs=[],__chans=[],__timers=new Set();\n\
  const __RO=typeof ResizeObserver==='function'?class extends ResizeObserver{{constructor(cb){{super(cb);__obs.push(this);}}}}:class{{observe(){{}}disconnect(){{}}}};\n\
  const __MO=typeof MutationObserver==='function'?class extends MutationObserver{{constructor(cb){{super(cb);__obs.push(this);}}}}:class{{observe(){{}}disconnect(){{}}}};\n\
  const __BC=typeof BroadcastChannel==='function'?class extends BroadcastChannel{{constructor(n){{super(n);__chans.push(this);}}}}:class{{postMessage(){{}}close(){{}}}};\n\
  const __sig=s=>{{if(!s)return routeEmbedAc.signal;if(typeof AbortSignal!=='undefined'&&typeof AbortSignal.any==='function')return AbortSignal.any([routeEmbedAc.signal,s]);const ac=new AbortController(),end=e=>ac.abort(e?.target?.reason);if(routeEmbedAc.signal.aborted||s.aborted)ac.abort(routeEmbedAc.signal.aborted?routeEmbedAc.signal.reason:s.reason);else{{routeEmbedAc.signal.addEventListener('abort',end,{{once:true,signal:ac.signal}});s.addEventListener('abort',end,{{once:true,signal:ac.signal}});}}return ac.signal;}};\n\
  const __on=(t,ev,fn,opt)=>t?.addEventListener?.(ev,fn,typeof opt==='object'&&opt?{{...opt,signal:__sig(opt.signal)}}:{{capture:!!opt,signal:routeEmbedAc.signal}});\n\
  const addEventListener=(t,fn,opt)=>__on(window,t,fn,opt);\n\
  const setTimeout=(fn,ms,...a)=>{{const id=globalThis.setTimeout(()=>{{__timers.delete(id);fn(...a);}},ms);__timers.add(id);return id;}};\n\
  const setInterval=(fn,ms,...a)=>{{const id=globalThis.setInterval(fn,ms,...a);__timers.add(id);return id;}};\n\
  const clearTimeout=id=>{{__timers.delete(id);globalThis.clearTimeout(id);}};\n\
  const clearInterval=id=>{{__timers.delete(id);globalThis.clearInterval(id);}};\n\
  if(!shadow){{\n\
    const __idMo=new __MO(()=>__prefixTree(r));\n\
    __idMo.observe(r,{{childList:true,subtree:true,attributes:true,attributeFilter:['id',...__IDREF_ATTRS]}});\n\
  }}\n\
  const __baseDestroy=r.exactDestroy;\n\
  routeEmbedAc.signal.addEventListener('abort',()=>{{for(const o of __obs)try{{o.disconnect();}}catch{{}}for(const c of __chans)try{{c.close();}}catch{{}}for(const id of __timers)try{{globalThis.clearTimeout(id);globalThis.clearInterval(id);}}catch{{}}__timers.clear();if(typeof routeSplitCleanup==='function')routeSplitCleanup();}},{{once:true}});\n\
  r.addEventListener('click',e=>{{\n\
    if(e.defaultPrevented||e.button!==0||e.metaKey||e.ctrlKey||e.shiftKey||e.altKey)return;\n\
    const path=typeof e.composedPath==='function'?e.composedPath():[e.target];\n\
    const a=path.find(n=>n&&n.nodeType===1&&n.tagName==='A'&&n.hasAttribute('href'));\n\
    if(!a||a.matches('{native}'))return;\n\
    const href=a.getAttribute('href');\n\
    if(!href||!href.startsWith('/')||href.startsWith('//'))return;{external}\n\
    const ev=new CustomEvent('exact-navigate',{{detail:{{url:href}},cancelable:true,bubbles:true,composed:true}});\n\
    if(!host.dispatchEvent(ev))return;\n\
    e.preventDefault();\n\
    navigate(href);\n\
  }},{{signal:routeEmbedAc.signal}});\n\
  {sanitized_body}\n\
  function navigate(url){{{navigate_body}}}\n\
  function destroy(){{__baseDestroy?.();if(shadow&&host.shadowRoot)host.shadowRoot.textContent='';else r.remove();}}\n\
  return {{destroy,navigate,get url(){{{url_getter}}}}};\n\
}}\n"
    );

    if let Some(tag) = &embed.custom_element {
        let tag_json = serde_json::to_string(tag).unwrap();
        out.push_str(&format!(
            "if(typeof customElements!=='undefined'&&!customElements.get({tag_json})){{\n\
  customElements.define({tag_json},class extends HTMLElement{{\n\
    connectedCallback(){{this._exact=mount(this,{{initialUrl:this.getAttribute('initial-url')||'/',shadow:this.getAttribute('shadow')!=='false',storageKey:this.getAttribute('storage-key')||undefined}});}}\n\
    disconnectedCallback(){{this._exact?.destroy();this._exact=null;}}\n\
    navigate(url){{return this._exact?.navigate(url);}}\n\
    get url(){{return this._exact?.url??'/';}}\n\
  }});\n\
}}\n"
        ));
    }

    Ok(out)
}
