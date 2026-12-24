//! Pure shared macOS target admission check (`LLP 1258.003` D4.2/D4.3, `P11`).
//!
//! Invoked by both `exact build macos` (`build_app`) and `exact check macos` so target-specific
//! refusals share one single source of truth without spawning `cargo` or `swiftc`.

use crate::{build::select_for_plan, MacosAppConfig};
pub use exact_apple_tool::admit::format_refusal_guidance;
use exact_apple_tool::build::{account_origin, clipboard::clipboard_writer, native_views::local};
use exact_apple_tool::reject_if;
use exact_core_plan::AdmissionSite;
use exact_plan::Plan;
use std::collections::BTreeSet;
use std::path::Path;

/// Check the complete AppKit presentation, including uses outside the candidate subtree.
pub fn select_scroll_views(plan: &mut Plan, map: &contract::SourceMap) {
    let inspect = macos_checker(map.compiled_app_root(), Some(map), false);
    map.select_native_scroll_views(plan, "macos", inspect);
}

/// One structured macOS target admission refusal with actionable guidance.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MacosAdmissionRefusal {
    pub key: Option<String>,
    pub sites: BTreeSet<AdmissionSite>,
    pub message: String,
    pub guidance: Option<String>,
    pub gaps: Option<Box<exact_core_link::AppkitGaps>>,
}

pub(super) fn keyed(key: impl Into<String>, message: impl Into<String>) -> MacosAdmissionRefusal {
    MacosAdmissionRefusal {
        key: Some(key.into()),
        message: message.into(),
        ..Default::default()
    }
}

pub fn admit_collection(compiled: &contract::CompiledCollection) -> Result<(), String> {
    collection_product(compiled).map(drop)
}

pub(crate) fn collection_product(
    compiled: &contract::CompiledCollection,
) -> Result<Option<account_origin::Account>, String> {
    let dir = compiled.map.compiled_app_root();
    let collection = &compiled.plan;
    let Some(account) = account_origin::select(dir, collection)? else {
        return exact_origin_start::check_installation_directory(collection, &compiled.directory)
            .map(|_| None)
            .map_err(|failure| format!("On macOS, {}", failure.message()));
    };
    let config = MacosAppConfig::load(dir)?;
    let plan = collection.plan();
    let selected = select_for_plan(plan, &config, false);
    let name = &collection.declaration().name;
    reject_if!(dir.join("app.ibc").is_file() =>
        "Remove bundled `app.ibc` from the macOS account collection `{name}`.");
    reject_if!(selected.multi_window
        || selected.workspace
        || selected.keep_running
        || selected.accessory
        || crate::launches_documents(&contract::Manifest::read(dir)?.json) =>
        "The macOS account collection `{name}` supports one window. Remove new window links, window commands, workspaces and document windows. Leave keepRunning and accessory off.");
    reject_if!(dir.join("delivery.json").exists()
        || dir.join("app.ts").exists()
        || config.store
        || crate::build::app_has_worlds(dir)? =>
        "Remove delivery.json, app.ts, worlds and host.macos.store from the macOS account collection `{name}`.");
    reject_if!(selected.native_events
        || selected.host_commands
        || selected.custom_fonts
        || selected.archive_plan.ibex_carrier
        || selected.nav_chrome
        || selected.webview
        || selected.video
        || selected.menus
        || selected.viewport =>
        "The macOS account collection `{name}` supports plain text, input, buttons and lists. Remove native controls and events, custom fonts, host commands, app sources, navigation bars, embedded pages, video, menus and viewport reads.");
    exact_core_link::admit_ios_account(plan)?;
    Ok(Some(account))
}

pub(super) fn granted(dir: &Path, name: &str) -> Result<bool, String> {
    Ok(contract::Manifest::read(dir)?.json["grants"]
        .as_array()
        .is_some_and(|grants| grants.iter().any(|g| g == name)))
}

/// Checks whether `plan` at `app_dir` is admitted for native macOS without invoking Cargo or Swift.
pub fn admit_plan(plan: &Plan, app_dir: &Path, is_origin: bool) -> AdmissionResult {
    check_macos_plan(plan, app_dir, None, is_origin, true)
}

/// Opening a list at its end needs the scene consumer of placement requests, which only a
/// standalone product with a captured session links (LLP 1172.002.001). Following later
/// appends needs no consumer.
pub(crate) fn check_list_placement(plan: &Plan, linked: bool) -> Result<(), MacosAdmissionRefusal> {
    if linked || !exact_core_plan::lists::starts_at_end(plan) {
        return Ok(());
    }
    Err(keyed(
        "list.window-policy",
        r#"Opening a list with scroll-start="end" requires a standalone AppKit product with list placement. Use scroll-start="start" in a shared host."#,
    ))
}

pub(super) fn plan_refusals(
    plan: &Plan,
    app_dir: &Path,
    is_origin: bool,
) -> (Vec<MacosAdmissionRefusal>, bool) {
    use exact_apple_tool::admit::{inactive_site, last_prop};
    use exact_core_plan::native_tables::{literal_string, unsupported_field_type};
    use exact_scene::{Host, Role};
    use exact_schema::{NodeType, PropId};

    let mut refusals = std::collections::BTreeMap::new();
    for (i, node) in plan.nodes.iter().enumerate() {
        let id = exact_plan::NodesId(i as u32);
        let mut refuse = |key: String, message: String, repair: &str| {
            if !inactive_site(plan, id) {
                let entry = refusals.entry(key.clone());
                let r = entry.or_insert_with(|| MacosAdmissionRefusal {
                    guidance: Some(repair.into()),
                    ..keyed(key, message)
                });
                r.sites.insert(AdmissionSite::Node(id));
            }
        };
        if is_origin && exact_core_plan::native_tables::is_audio(plan, &node) {
            refuse(
                "node.Audio".into(),
                "AppKit cannot play audio elements.".into(),
                "Remove the audio element from the macOS view.",
            );
        }
        let native = (node.node_type == NodeType::Control as u8)
            .then(|| exact_apple_tool::selection::control_kind(plan, &node))
            .and_then(|control| exact_scene::kind_of_schema(NodeType::Control, control));
        let unsupported = last_prop(plan, &node, PropId::Type).and_then(|b| {
            if native.is_some_and(|kind| !kind.appkit_supported()) {
                literal_string(plan, b.expr).map(|word| ("control", word))
            } else if node.node_type == NodeType::TextInput as u8 {
                unsupported_field_type(plan, &b).map(|word| ("field", word))
            } else {
                None
            }
        });
        if let Some((category, word)) = unsupported {
            refuse(
                format!("host.macos.unpresented-{category}.{word}"),
                format!("AppKit cannot present input type={word:?}"),
                "Use a text field or an app-owned native view for this control.",
            );
        }
        let Some(binding) = last_prop(plan, &node, PropId::AccessibilityRole) else {
            continue;
        };
        let repair = "Choose a role presented by AppKit in scene/tables/scene.json.";
        let role = native.map(exact_scene::Kind::role);
        let check = |word: &str| match Role::authored(word) {
            Ok(Some(r)) if !r.presented(Host::Appkit) && role != Some(r) => refuse(
                format!("host.macos.unpresented-role.{}", r.name()),
                format!("AppKit cannot present role={:?}", r.name()),
                repair,
            ),
            Err(why) => refuse("host.macos.invalid-role".into(), why, repair),
            _ => {}
        };
        if !exact_core_plan::closed_string_words(plan, &binding, check) {
            refuse(
                "host.macos.unproven-role".into(),
                "AppKit needs a closed set of role values.".into(),
                "Use a literal role or a choice between literal roles supported by AppKit.",
            );
        }
    }
    let (presenters, has_motion) = exact_core_link::appkit_presenter_refusals(plan, is_origin);
    let mut out: Vec<_> = presenters
        .into_iter()
        .map(|r| MacosAdmissionRefusal {
            sites: r.sites,
            guidance: Some(r.repair),
            ..keyed(r.key, r.message)
        })
        .collect();
    if exact_core_link::plan_uses_vectors(plan) {
        let (_, issues) =
            exact_vector::lower::lower_catalogue(plan, None, exact_vector::Catalogue::Uikit);
        for issue in issues {
            let node = exact_plan::NodesId(issue.site);
            let site = issue.binding.map_or(AdmissionSite::Node(node), |id| {
                AdmissionSite::NodeBinding(node, id)
            });
            out.push(MacosAdmissionRefusal {
                sites: BTreeSet::from([site]),
                key: Some("host.macos.vector".into()),
                message: format!("macOS cannot draw this SVG ({}). {}", issue.what, issue.fix),
                guidance: Some(issue.fix),
                ..Default::default()
            });
        }
    }
    if is_origin && crate::select::uses_page_zoom(plan) {
        out.push(keyed(
            format!("command.{}", exact_core_plan::PAGE_ZOOM_COMMAND),
            "Page zoom requires a standalone AppKit session with window commands",
        ));
    }
    out.extend(refusals.into_values());
    if exact_core_plan::text_export_required(plan)
        && (!granted(app_dir, "fs.write doc:/").unwrap_or(false) || is_origin)
    {
        out.push(keyed(
            "command.saveFile.text",
            "Export text with saveFile in a standalone Mac app with the fs.write doc:/ grant.",
        ));
    }
    if exact_core_plan::clipboard_writer_required(plan) {
        let result = if is_origin {
            let why =
                "copyText requires a standalone AppKit product with the clipboard writer linked";
            Err(why.into())
        } else {
            contract::Manifest::read(app_dir)
                .and_then(|m| clipboard_writer(plan, &m.json).map(|_| ()))
        };
        if let Err(message) = result {
            out.push(keyed("command.copyText", message));
        }
    }
    if is_origin {
        out.extend(check_list_placement(plan, false).err());
    }
    if exact_core_plan::wakelock_required(plan) {
        let message = match crate::build::app_has_worlds(app_dir) {
            Ok(false) if !is_origin => return (out, has_motion),
            Ok(_) => "This macOS host has no screen wake reader".into(),
            Err(error) => error,
        };
        let fix = "Omit `wakelock` or build a standalone AppKit app without a world.";
        out.push(MacosAdmissionRefusal {
            guidance: Some(fix.into()),
            ..keyed("prop.wakelock", message)
        });
    }
    (out, has_motion)
}

type AdmissionResult<T = ()> = Result<T, Vec<MacosAdmissionRefusal>>;

/// Check AppKit presentation even when shared engine diagnostics already explain a link refusal.
pub fn check_macos_plan(
    plan: &Plan,
    app_dir: &Path,
    map: Option<&contract::SourceMap>,
    is_origin: bool,
    check_links: bool,
) -> AdmissionResult {
    macos_checker(app_dir, map, is_origin)(plan, check_links)
}

// Scroll selection changes only node kinds. Reuse the manifest and preflight
// for one plan, then check workspace roles and product links on each variant.
fn macos_checker<'a>(
    app_dir: &'a Path,
    map: Option<&'a contract::SourceMap>,
    is_origin: bool,
) -> impl Fn(&Plan, bool) -> AdmissionResult + 'a {
    let config = std::cell::LazyCell::new(move || MacosAppConfig::load(app_dir));
    let preflight = std::cell::OnceCell::<AdmissionResult<_>>::new();
    move |plan, check_links| {
        let refusal = |message, node: Option<_>| MacosAdmissionRefusal {
            sites: node.into_iter().map(AdmissionSite::Node).collect(),
            message,
            ..Default::default()
        };
        let general = |message| vec![refusal(message, None)];
        let config = config
            .as_ref()
            .map_err(|e| vec![keyed("host.macos.manifest", e.clone())])?;
        config.workspace_columns(plan).map_err(|r| vec![r])?;

        let (mut refusals, has_motion_refusal) = preflight
            .get_or_init(|| {
                crate::resources::plan(app_dir).map_err(general)?;
                crate::launch::sources(app_dir, &config.launch).map_err(general)?;
                crate::reader::documents(plan, app_dir, is_origin).map_err(general)?;
                local::check_macos(plan, app_dir).map_err(|errors| {
                    errors
                        .into_iter()
                        .map(|e| refusal(e.message, e.node))
                        .collect::<Vec<_>>()
                })?;
                crate::calls::compile_mapped(plan, app_dir, map, config, is_origin, false)
                    .map_err(general)?;
                if config.store {
                    crate::calls::store_package(app_dir, config, false).map_err(general)?;
                }
                Ok(plan_refusals(plan, app_dir, is_origin))
            })
            .clone()?;
        if check_links && !is_origin {
            let selected = select_for_plan(plan, config, false);
            let linked = crate::links_optional::list_placement_prefix(&selected).is_some();
            refusals.extend(check_list_placement(plan, linked).err());
            let mut gaps = Default::default();
            if let Err(err) = exact_core_link::admit_appkit_with_sites(
                plan,
                selected.archive_plan.images,
                selected.native_hints || has_motion_refusal,
                selected.scene_admission,
                &mut gaps,
            ) {
                refusals.push(link_refusal(err, gaps));
            }
        }
        refusals.is_empty().then_some(()).ok_or(refusals)
    }
}

pub(super) fn link_refusal(
    raw: String,
    gaps: exact_core_link::ProductGaps,
) -> MacosAdmissionRefusal {
    let (key, guidance) = format_refusal_guidance(&raw);
    let message = match &guidance {
        Some(hint) => format!("exact-core-link did not admit plan whole: {raw}; fix: {hint}"),
        None => format!("exact-core-link did not admit plan whole: {raw}"),
    };
    MacosAdmissionRefusal {
        key,
        message,
        guidance,
        gaps: gaps.appkit,
        ..Default::default()
    }
}

/// Resolve declarations outside the node tree from the same inputs as admission.
pub fn declaration_range(map: &contract::SourceMap, key: &str) -> Option<exact_diag::Range> {
    match key {
        "host.macos.collection" => exact_apple_tool::build::collection_declaration_range(map),
        "host.macos.workspace" | "host.macos.workspace.rows" | "host.macos.manifest" => {
            let (_, bytes) = map.admitted_manifest()?;
            let file = map.compiled_app_root().join("app.json");
            let text = std::str::from_utf8(bytes).ok()?;
            crate::workspace::workspace_range(&file.to_string_lossy(), text, key)
        }
        _ => None,
    }
}
