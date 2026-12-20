use crate::control_emission::pick;
use crate::diagnostic::{refusal, IO};
use crate::output_measure::{brotli_bytes, measure_brotli_parallel, Measure};
use crate::plan::Plan;
use crate::projection::{escape, Page};
use exact_diag::Diagnostic;
use exact_op::{Artifact, Outcome};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::OpenOptions,
    io::Write,
    path::Path,
};

pub(crate) const DOCUMENT_END: &str = "</body></html>";

pub(crate) fn plan_has_tabpanel(plan: &Plan) -> bool {
    *plan
        .facts
        .has_tabpanel
        .get_or_init(|| (0..plan.nodes.len()).any(|site| is_tabpanel(plan, site)))
}

pub(crate) fn plan_has_inert(plan: &Plan) -> bool {
    crate::plan::has_prop(plan.bindings.iter(), exact_kernel_style::PropId::Inert)
}

// Cancelling an inherited transition can start another one level down.
// Count descendants only when a second pass is necessary.
const PANE_INPUT: &str = "for(let c=1,k=0,n=1;c&&k<=n;k++){c=0;\
for(const a of node.getAnimations?.({subtree:true})||[])\
if(a.transitionProperty==='interactivity'||a.transitionProperty==='pointer-events'){a.cancel();c++;}\
if(c&&!k)n=node.querySelectorAll?.('*').length||0;}";
const PANEL_INPUT: &str = "if(node.parentElement?.getAttribute?.('role')==='tabpanel')\
for(const a of node.parentElement.getAnimations?.()||[])\
if(a.transitionProperty==='pointer-events'||a.transitionProperty==='interactivity')a.cancel();";

pub(crate) fn split_input_js(plan: &Plan) -> String {
    let tab = plan_has_tabpanel(plan).then_some(PANEL_INPUT).unwrap_or("");
    format!("function routeSettleInput(node){{{tab}{PANE_INPUT}}}")
}

pub(crate) fn inert_patch(plan: &Plan, control_end: bool, split: bool) -> (&'static str, String) {
    let has_tabpanel = plan_has_tabpanel(plan);
    let has_inert = plan_has_inert(plan);
    let (tab, snap) = if split {
        ("", "routeSettleInput(node);")
    } else {
        (if has_tabpanel { PANEL_INPUT } else { "" }, PANE_INPUT)
    };
    let end = control_end
        .then_some("if(node.inert)controlInside(node,controlEnd);")
        .unwrap_or("");
    if has_tabpanel && has_inert && !split {
        let guard = "if(name==='inert'&&row.inert!==undefined)continue;if(name==='data-route-pane'&&node._cov===undefined)node._cov=node.getAttribute(name)==='';";
        let patch = format!(
            "if(row.inert!==undefined){{\
             const cov=!!row.inert,inert=cov||row.attrs.inert==='',\
             flip=node.inert!==inert,cf=node._cov!==undefined&&node._cov!==cov;\
             node._cov=cov;if(flip)node.inert=inert;\
             if(flip||cf){{{tab}}}if(flip){{{snap}{end}}}}}"
        );
        return (guard, patch);
    }
    let (guard, expr) = if has_inert {
        (
            "if(name==='inert'&&row.inert!==undefined)continue;",
            "!!row.inert||row.attrs.inert===''",
        )
    } else {
        ("", "!!row.inert")
    };
    let patch = format!("if(row.inert!==undefined){{const inert={expr};if(node.inert!==inert){{node.inert=inert;{tab}{snap}{end}}}}}");
    (guard, patch)
}

pub(crate) fn is_tabpanel(plan: &Plan, site: usize) -> bool {
    crate::projection::props::literal(plan, site, exact_kernel_style::PropId::AccessibilityRole)
        .is_some_and(|role| role == "tabpanel")
}

// Normal declarations in the first layer yield to authored table collapse.
// Important declarations there keep later layers from delaying the clip.
pub(crate) fn covering_css<'a>(plan: &'a Plan) -> &'a str {
    plan.facts.covering_css.get_or_init(|| {
        // A modal leaves its immediate presenter inert but visible. A retained
        // modal in another tab is itself inert and must reveal nothing.
        let overlay = plan.bindings.iter().any(|b| {
            b.kind == exact_plan::BindingKind::Prop
                && b.id == exact_kernel_style::PropId::NavigationPresentation as u16
                && crate::routes::split::literal_value(plan, b.expr)
                    .is_none_or(|v| matches!(v, "modal" | "sheet"))
        });
        let covered = if overlay {
            r#"[data-route-pane=""][inert]:not(:has(+[data-route-modal]:not([inert],[navigationpresentation=fullscreen])))"#
        } else {
            r#"[data-route-pane=""][inert]"#
        };
        let panel = if plan_has_tabpanel(plan) {
            r#"[role=tabpanel]:has(>[data-route-pane=""][inert]):not(:has(>[data-route-pane]:not([data-route-pane=""][inert]))){pointer-events:none!important}"#
        } else {
            ""
        };
        format!(
            "@layer{{:where({covered}){{visibility:hidden}}\
             [data-route-pane]{{transition-behavior:normal!important}}\
             {covered}{{clip-path:polygon(0 0)!important}}{panel}}}"
        )
    })
}

pub(crate) fn covering_script_if(plan: &Plan, needed: bool) -> String {
    if !needed {
        return String::new();
    }
    let css = crate::sanitize::escape_inline_style(covering_css(plan));
    format!("document.head.insertAdjacentHTML('afterbegin','<style>{css}</style>');")
}

pub(crate) fn append_scheme(css: &mut String, scheme: &str) {
    use std::fmt::Write;
    write!(css, "html{{color-scheme:{scheme}}}").expect("writing CSS into a string");
}

const DOCUMENT_BASE_CSS: &str = "body{margin:0;font:1rem system-ui,sans-serif}";

pub(crate) fn document_sheet(css: &str) -> String {
    format!("{css}{DOCUMENT_BASE_CSS}")
}

/// Hash the final script after CSS expansion. Keep its position and execution order.
pub(crate) fn cache_session(
    files: &mut BTreeMap<String, Vec<u8>>,
    activations: &BTreeMap<String, std::ops::Range<usize>>,
) {
    for (document, range) in activations {
        let html = files
            .get_mut(document)
            .expect("a published document exists");
        let activation = std::str::from_utf8(&html[range.clone()]).expect("generated script");
        let Some(script) = activation
            .strip_prefix("<script>")
            .and_then(|s| s.strip_suffix("</script>"))
            .filter(|s| !s.contains("</script>"))
        else {
            continue;
        };
        let digest = format!("{:x}", Sha256::digest(script.as_bytes()));
        let file = format!("assets/session.{}.js", &digest[..12]);
        let bytes = script.as_bytes().to_vec();
        let tag = format!(r#"<script src="/{file}"></script>"#);
        html.splice(range.clone(), tag.bytes());
        files.insert(file, bytes);
    }
}

pub(crate) fn open_document(
    title: &str,
    lang: &str,
    page: &Page,
    styles: (&str, &str, &str),
    viewport: &str,
    editable_sheet: bool,
) -> String {
    let (order, css, sizes) = styles;
    let editable = pick(editable_sheet, " data-exact-edit-sheet");
    let mode = crate::window_mode::attribute(&page.root_mode);
    let title = page.head.title.as_deref().unwrap_or(title);
    let metadata = crate::head::tags(&page.head);
    let launch = &page.request_head.html;
    let (markup, scripts) = if launch.is_empty() {
        (page.html.as_str(), "")
    } else {
        // Projection appends these two fields after the rendered markup.
        page.html
            .split_at(page.html.len() - page.shape_data.len() - page.activation.len())
    };
    let css = crate::sanitize::escape_inline_style(css);
    let preconnect = &page.request_head.preconnect;
    let preloads: String = page
        .hero_preloads
        .iter()
        .map(|href| {
            format!(
                r#"<link rel="preload" as="image" href="{}" fetchpriority="high">"#,
                escape(href)
            )
        })
        .collect();
    // Preserve comparison operators in the media prelude. Only raw-text
    // terminators need escaping in the generated size sheet.
    let sizes = if sizes.is_empty() {
        String::new()
    } else {
        format!(
            "<style>{}</style>",
            crate::sanitize::escape_inline_style(sizes)
        )
    };
    let app_head = &page.app_head;
    let root = if !app_head.is_empty() && !markup.contains(r#" id="exact-root""#) {
        r#" id="exact-root""#
    } else {
        ""
    };
    let icon = if app_head.contains(r#"<link rel="icon""#) {
        ""
    } else {
        r#"<link rel="icon" href="data:,">"#
    };
    let mut html = format!("<!doctype html><html lang=\"{}\"><head><meta charset=\"utf-8\"><title>{}</title><meta name=\"viewport\" content=\"width=device-width,initial-scale=1{viewport}\">{icon}{preconnect}{preloads}{order}<style{editable}>{css}{DOCUMENT_BASE_CSS}</style>{sizes}{metadata}{}{app_head}</head><body{mode}{root}>", escape(lang), escape(title), page.host_head);
    // Leave room for the closing tags before retaining the document for assembly.
    html.reserve_exact(page.html.len() + launch.len() + DOCUMENT_END.len());
    html.push_str(markup);
    html.push_str(launch);
    html.push_str(scripts);
    html
}

#[cfg(test)]
pub(crate) fn publish(
    out: &Path,
    files: BTreeMap<String, Vec<u8>>,
) -> Result<Outcome, Box<Diagnostic>> {
    publish_with_measure(out, files, Measure::ExactBrotli)
}

#[cfg(test)]
pub(crate) fn publish_with_measure(
    out: &Path,
    files: BTreeMap<String, Vec<u8>>,
    measure: Measure,
) -> Result<Outcome, Box<Diagnostic>> {
    publish_recorded(out, files, None, &mut Default::default(), measure)
}

/// The name a case-insensitive filesystem that ignores canonical Unicode equivalence
/// compares: the canonical caseless key, NFD(case fold(NFD(name))).
pub(crate) fn folded(name: &str) -> String {
    if name.is_ascii() {
        return name.to_ascii_lowercase();
    }
    let nfd = icu_normalizer::DecomposingNormalizerBorrowed::new_nfd();
    let fold = icu_casemap::CaseMapper::new();
    nfd.normalize(&fold.fold_string(&nfd.normalize(name)))
        .into_owned()
}

fn overlap(previous: &str, name: &str) -> Box<Diagnostic> {
    Box::new(refusal(
        crate::diagnostic::INPUT,
        format!("Publication paths overlap: {previous} and {name}"),
        "Choose output paths that differ on a case-insensitive filesystem",
    ))
}

// Exact route rows take precedence over files. Decode one segment as the
// host does, so an escaped slash never turns into a path separator.
fn check_path(kind: &str, url: &str) -> Result<(), Box<Diagnostic>> {
    let Some(path) = url.strip_prefix('/') else {
        return Ok(());
    };
    let root = path.split(['/', '?', '#']).next().unwrap();
    let decoded = root
        .contains('%')
        .then(|| exact_location::decode_url(root, false));
    let root = decoded.as_deref().unwrap_or(root);
    let suffix = if contract::WEB_OUTPUT_DIRECTORIES.contains(&root) {
        "/"
    } else if matches!(
        root,
        "404.html"
            | "delivery.js"
            | "delivery.json"
            | "exact-modules.mjs"
            | "exact-motion.mjs"
            | "exact-preview.mjs"
            | "index.html"
            | "index.js"
            | "motion.wasm"
            | "provenance.json"
            | "routes.json"
            | "sdui-csp.json"
    ) {
        ""
    } else {
        return Ok(());
    };
    Err(refusal(
        crate::diagnostic::INPUT,
        format!("{kind} {url} uses reserved prefix /{root}{suffix}"),
        "Choose a path outside the web publisher's reserved paths",
    )
    .into())
}

pub(crate) fn check_declared_paths(
    plan: &Plan,
    manifest: &serde_json::Value,
) -> Result<(), Box<Diagnostic>> {
    for row in &plan.routes {
        check_path("Route", plan.str(row.pattern))?;
    }
    for row in &plan.redirects {
        check_path("Redirect", plan.str(row.from_pattern))?;
    }
    if let Some(entries) = manifest["web_entries"].as_array() {
        for entry in entries.iter().filter_map(serde_json::Value::as_str) {
            check_path("web_entries URL", entry)?;
        }
    }
    Ok(())
}

/// Check before generated documents enter the file map or reach staging.
pub(crate) fn check_document_assets(
    documents: &[(String, String)],
    assets: &crate::assets::Cache,
) -> Result<(), Box<Diagnostic>> {
    let mut keys: BTreeMap<_, _> = BTreeMap::new();
    for (authored, fp) in assets {
        keys.insert(folded(authored), authored.as_str());
        keys.insert(folded(&fp.published_path), fp.published_path.as_str());
    }
    for (url, doc) in documents {
        // A capture can materialize a reserved name through pages, links or snapshots.
        check_path("Document", url)?;
        let fdoc = folded(doc);
        if let Some(file) = keys.get(&fdoc) {
            return Err(refusal(
                crate::diagnostic::INPUT,
                format!("Generated document overlaps referenced asset {file}"),
                "Move the asset or choose a route with a different output path",
            )
            .into());
        }
        // Also refuse routes whose directory prefix collides with any authored asset file name.
        for (end, _) in fdoc.match_indices('/') {
            if let Some(previous) = keys.get(&fdoc[..end]) {
                return Err(overlap(previous, doc));
            }
        }
    }
    Ok(())
}

pub(crate) fn publish_recorded(
    out: &Path,
    files: BTreeMap<String, Vec<u8>>,
    receipt: Option<crate::build_record::Receipt>,
    assets: &mut crate::assets::Cache,
    measure: Measure,
) -> Result<Outcome, Box<Diagnostic>> {
    let mut assets: BTreeMap<_, _> = assets
        .values_mut()
        .map(|fp| (fp.published_path.clone(), fp))
        .collect();
    let names: BTreeSet<_> = files.keys().chain(assets.keys()).cloned().collect();
    let mut keys = BTreeMap::new();

    for name in &names {
        if let Some(previous) = keys.insert(folded(name), name) {
            return Err(overlap(previous, name));
        }
    }
    for (path, name) in &keys {
        for (end, _) in path.match_indices('/') {
            if let Some(previous) = keys.get(&path[..end]) {
                return Err(overlap(previous, name));
            }
        }
    }
    if out.exists() {
        return Err(refusal(
            IO,
            "Output already exists; a build cannot erase unrelated files",
            "Choose a new output destination",
        )
        .into());
    }
    let parent = out
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    std::fs::create_dir_all(parent).map_err(|e| {
        refusal(
            IO,
            format!("Cannot create output parent: {e}"),
            "Choose a writable output parent directory",
        )
    })?;
    let mut stage = tempfile::Builder::new()
        .prefix(".exact-site-")
        .tempdir_in(parent)
        .map_err(|e| {
            refusal(
                IO,
                format!("Cannot create staging directory: {e}"),
                "Choose a writable output parent",
            )
        })?;
    // Pre-hash all in-memory artifacts and deduplicate distinct blobs so
    // ExactBrotli runs in parallel across distinct digests while RawOnly
    // skips Brotli compression altogether (`LLP 1243.001` D1).
    let mut revisions: BTreeMap<&str, String> = BTreeMap::new();
    let mut distinct_blobs: BTreeMap<String, &[u8]> = BTreeMap::new();
    for (name, bytes) in &files {
        let revision = assets.get(name).map_or_else(
            || format!("{:x}", Sha256::digest(bytes)),
            |asset| asset.published_digest().to_owned(),
        );
        if measure == Measure::ExactBrotli {
            distinct_blobs.entry(revision.clone()).or_insert(bytes);
        }
        revisions.insert(name, revision);
    }
    let (compressed, compression_bytes) = match measure {
        Measure::ExactBrotli => measure_brotli_parallel(distinct_blobs.into_iter().collect())?,
        Measure::RawOnly => (BTreeMap::new(), 0),
    };
    #[cfg(not(test))]
    let _ = compression_bytes;
    let mut artifacts = Vec::new();
    let mut measured = Vec::new();
    for name in &names {
        let path = stage.path().join(name);
        std::fs::create_dir_all(path.parent().unwrap()).map_err(|e| {
            refusal(
                IO,
                format!("Cannot create artifact directory: {e}"),
                "Restore write access to the output parent and retry",
            )
        })?;
        let write_refusal = |e| {
            refusal(
                IO,
                format!("Cannot write artifact {name}: {e}"),
                "Restore output write access and free disk space, then retry",
            )
        };
        let published = out.join(name);
        let asset = assets.get_mut(name);
        let (raw, brotli, revision) = if let Some(bytes) = files.get(name) {
            let revision = revisions
                .remove(name.as_str())
                .expect("precomputed revision for in-memory file");
            let brotli = (measure == Measure::ExactBrotli).then(|| compressed[&revision]);
            OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)
                .and_then(|mut file| file.write_all(bytes))
                .map_err(write_refusal)?;
            (bytes.len() as u64, brotli, revision)
        } else {
            let asset = asset
                .as_ref()
                .expect("only a retained asset can lack file bytes");
            let (raw, cached_brotli) = asset.reuse(&path).map_err(write_refusal)?;
            let brotli = match (measure, cached_brotli) {
                (Measure::RawOnly, _) => None,
                (_, Some(size)) => Some(size),
                (_, None) => Some(brotli_bytes(&std::fs::read(&path).map_err(write_refusal)?)?),
            };
            (raw, brotli, asset.published_digest().to_owned())
        };
        if let Some(asset) = asset {
            asset
                .installed(&path, published.clone(), brotli)
                .map_err(write_refusal)?;
        }
        artifacts.push(Artifact {
            path: published.to_string_lossy().into_owned(),
            revision,
            bytes: raw,
        });
        let entry = match brotli {
            Some(b) => json!({"file": name, "raw": raw, "brotli": b}),
            None => json!({"file": name, "raw": raw}),
        };
        measured.push(entry);
    }
    let mut receipt = receipt.map(|r| r.stage(out, stage.path())).transpose()?;
    std::fs::rename(stage.path(), out).map_err(|e| {
        refusal(
            IO,
            format!("Cannot publish staging directory: {e}"),
            "Choose a new output destination in a writable parent and retry",
        )
    })?;
    stage.disable_cleanup(true);
    if let Some(receipt) = &mut receipt {
        receipt.disable_cleanup(true);
    }
    let mut outcome = Outcome::new(
        json!({"files":measured}),
        format!("Built {} files", names.len()),
    );
    outcome.artifacts = artifacts;
    #[cfg(test)]
    {
        outcome.result["compression_work"] = json!({
            "artifacts": compressed.len(), "bytes": compression_bytes
        });
    }
    Ok(outcome)
}

#[cfg(test)]
mod tests {
    #[test]
    fn appending_tab_keys_does_not_double_a_large_document() {
        let size = 256 * 1024;
        let mut html = vec![b'x'; size];
        crate::tab_keys::emit(&mut html, None, crate::tab_keys::Script::Tabs);
        html.extend_from_slice(super::DOCUMENT_END.as_bytes());
        assert!(html.capacity() < 2 * size);
    }

    #[test]
    fn development_documents_share_one_large_inspector_table() {
        let mut source = String::from(
            "routes nav:\n  home \"/\" render=build\n  about \"/about\" render=build\n\
             component App:\n  view:\n    column:\n      text top(nav).url\n",
        );
        source.push_str(&"      text \"Row\"\n".repeat(1024));
        let (_temp, request) = crate::regressions_tests::fixture(&source);
        let mut census = crate::census::Census::default();
        let site = crate::prepare_recorded(&request, &mut census).unwrap();
        let copies = |bytes: &[u8]| {
            std::str::from_utf8(bytes)
                .unwrap()
                .matches(r#""origins":"#)
                .count()
        };
        let rows = census.sites.len();
        assert_eq!(rows, 1026);
        assert_eq!(site.files.values().map(|b| copies(b)).sum::<usize>(), rows);
        let (path, script) = site.files.iter().find(|(_, b)| copies(b) == rows).unwrap();
        assert_eq!(
            path,
            &format!("regions/{}.js", crate::chunk_api::digest(script))
        );
        for file in ["index.html", "about/index.html"] {
            let html = std::str::from_utf8(&site.files[file]).unwrap();
            let (before, after) = html.split_once(&format!(r#"src="/{path}""#)).unwrap();
            assert!(!before.contains("let hostSites="));
            assert!(after.contains("let hostSites="));
        }
    }

    #[test]
    fn web_open_reports_publication_progress_without_measuring_compression() {
        use exact_session_host::stage;
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join("web");
        let app = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../apps/hello");
        let mut design = crate::Design::read_session(
            app.canonicalize().unwrap(),
            std::fs::read_to_string(app.join("app.contract")).unwrap(),
            None,
            String::new(),
            Default::default(),
        );
        stage::write(&dir, "compile").unwrap();
        let result = design.publish(&dir.join("publication"));
        assert_eq!(result.exit_code, 0, "{:?}", result.findings);
        assert_eq!(result.result["compression_work"]["bytes"], 0);
        assert_eq!(stage::read(&dir).unwrap().name, "publish");
    }

    #[test]
    fn identical_artifacts_share_brotli_measurement() {
        use super::{brotli_bytes, publish};
        let output = tempfile::tempdir().unwrap();
        let out = output.path().join("site");
        let one = b"home and the other route render the same HTML".to_vec();
        let two = b"different route bytes".to_vec();
        let files = [
            ("a.html".into(), one.clone()),
            ("b.html".into(), one.clone()),
            ("c.html".into(), two.clone()),
        ];
        let result = publish(&out, files.clone().into()).unwrap();
        assert_eq!(result.result["compression_work"]["artifacts"], 2);
        assert_eq!(
            result.result["compression_work"]["bytes"],
            one.len() + two.len()
        );
        for ((file, bytes), measured) in
            files.iter().zip(result.result["files"].as_array().unwrap())
        {
            assert_eq!(std::fs::read(out.join(file)).unwrap(), *bytes);
            assert_eq!(measured["brotli"], brotli_bytes(bytes).unwrap());
        }
        assert_eq!(result.artifacts[0].revision, result.artifacts[1].revision);
        assert_ne!(result.artifacts[0].revision, result.artifacts[2].revision);
    }

    #[test]
    fn unmeasured_publication_compresses_nothing() {
        use super::{publish_with_measure, Measure};
        let output = tempfile::tempdir().unwrap();
        let out = output.path().join("site");
        let a = b"<html><body>dev page A</body></html>".to_vec();
        let b = b"<html><body>dev page B</body></html>".to_vec();
        let files = [("a.html".into(), a.clone()), ("b.html".into(), b.clone())];
        let result = publish_with_measure(&out, files.into(), Measure::RawOnly).unwrap();
        assert_eq!(result.result["compression_work"]["artifacts"], 0);
        assert_eq!(result.result["compression_work"]["bytes"], 0);
        for row in result.result["files"].as_array().unwrap() {
            assert!(
                row.get("brotli").is_none(),
                "RawOnly must omit `brotli` instead of fabricating 0: {row}"
            );
            assert!(row["raw"].as_u64().unwrap() > 0);
        }
        assert_eq!(std::fs::read(out.join("a.html")).unwrap(), a);
        assert_eq!(std::fs::read(out.join("b.html")).unwrap(), b);
    }

    #[test]
    fn parallel_measure_matches_sequential() {
        use super::{brotli_bytes, measure_brotli_parallel};
        let payloads: Vec<(String, Vec<u8>)> = (0..12)
            .map(|i| {
                let text = format!(
                    "route-{i}: {}",
                    "exact3 static web payload ".repeat(100 + i * 73)
                );
                (format!("rev-{i:02}"), text.into_bytes())
            })
            .collect();
        let seq: std::collections::BTreeMap<String, usize> = payloads
            .iter()
            .map(|(rev, bytes)| (rev.clone(), brotli_bytes(bytes).unwrap()))
            .collect();
        let (par, total) = measure_brotli_parallel(
            payloads
                .iter()
                .map(|(rev, bytes)| (rev.clone(), bytes.as_slice()))
                .collect(),
        )
        .unwrap();
        assert_eq!(
            par, seq,
            "parallel Brotli-11 must match sequential byte-for-byte"
        );
        assert_eq!(total, payloads.iter().map(|(_, b)| b.len()).sum::<usize>());
    }

    #[test]
    fn hello_and_notes_build_without_a_runtime_on_path() {
        const CHILD: &str = "EXACT_BROTLI_NO_RUNTIME_CHILD";
        if std::env::var_os(CHILD).is_none() {
            let empty = tempfile::tempdir().unwrap();
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "output::tests::hello_and_notes_build_without_a_runtime_on_path",
                    "--nocapture",
                ])
                .env("PATH", empty.path())
                .env(CHILD, "1")
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}\n{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            return;
        }
        assert_eq!(
            std::process::Command::new("bun")
                .status()
                .unwrap_err()
                .kind(),
            std::io::ErrorKind::NotFound
        );
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap();
        for app in ["hello", "notes"] {
            let temp = tempfile::tempdir().unwrap();
            let result = crate::build(&crate::Build {
                app: root.join("apps").join(app),
                out: temp.path().join("site"),
                development: false,
                fragment: None,
            });
            assert_eq!(result.exit_code, 0, "{app}: {:?}", result.findings);
            let files = result.result["files"].as_array().unwrap();
            // Notes publishes three documents, its route table and four shared modules.
            assert_eq!(files.len(), if app == "hello" { 2 } else { 8 });
            for file in files {
                assert!(file["brotli"].as_u64().unwrap() > 0, "{app}: {file}");
            }
        }
    }
}

#[cfg(test)]
#[path = "output_tests.rs"]
mod list_maximum_tests;
