//! A text share reaches the app as a route (LLP 1172.016 E1, E10).
use super::*;
use exact_apple_stamp::plist::{share_group, Entitlements, PlistOptions};
use serde_json::{json, Value};

pub(super) const EXTENSION: &str = "PlugIns/ExactShare.appex";

fn prefix(target: &Value) -> String {
    let name = exact_core_route::encode_uri_component(target["params"]["text"].as_str().unwrap());
    format!("{}?{name}=", target["action"].as_str().unwrap())
}

pub(crate) fn check(
    manifest: &Value,
    plan: &exact_plan::Plan,
    standalone: bool,
) -> std::result::Result<(), String> {
    let_or_return!(Some(target) = manifest.get("share_target") => Ok(()));
    let refuse = |why: &str| {
        format!(
            "The iOS share extension needs {why}. \
             Remove `share_target` from app.json to build the app alone."
        )
    };
    reject_if!(!standalone || publication::supports_multiple_scenes(plan) =>
        refuse("a standalone, single-window app without collections, Canvas drawers or worlds"));
    let action = target["action"].as_str().unwrap_or_default();
    reject_if!(!action.starts_with('/') || action.starts_with("//") ||
        action.contains(['?', '#', '\\']) || action.chars().any(char::is_control) =>
        refuse("a local share_target.action path without a query or fragment"));
    let params = target["params"].as_object();
    reject_if!(target.get("method").is_some_and(|m| m != "GET")
        || target.get("enctype").is_some_and(|e| e != "application/x-www-form-urlencoded")
        || target.get("apple").is_some()
        || !params.is_some_and(|p| p.len() == 1) || !target["params"]["text"].is_string() =>
        refuse("GET with only share_target.params.text and no share_target.apple overrides"));
    reject_if!(exact_core_route::route_table(plan).matches_pattern(action).is_none() =>
        refuse("a share_target.action that matches a declared route and its published pages"));
    let name = &target["params"]["text"];
    let probe = format!("{}a%2Bb", prefix(target));
    exact_core_route::canonical_url(plan, Some(&probe)).map_err(|e| {
        refuse(&format!(
            "a text query parameter on {action}. Read searchParam(top(nav), {name}) on that route. {e}"
        ))
    })?;
    Ok(())
}

pub(super) fn link(manifest: &Value, id: &str, registry: &mut String, sources: &mut Vec<PathBuf>) {
    let_or_return!(Some(target) = manifest.get("share_target") => ());
    sources.group("share", &["Inbox", "Receive"]);
    *registry += &format!(
        "let shareGroup = {:?}\nlet sharePrefix = {:?}\n",
        share_group(id),
        prefix(target)
    );
}

pub(super) fn info(opts: &PlistOptions, app: &Entitlements) -> Value {
    json!({
        "CFBundleIdentifier": format!("{}.share", opts.bundle_id),
        "CFBundleName": "ExactShare",
        "CFBundleDisplayName": opts.display_name.as_ref().unwrap_or(&opts.bundle_name),
        "CFBundlePackageType": "XPC!",
        "CFBundleExecutable": "ExactShare",
        "CFBundleShortVersionString": opts.short_version,
        "CFBundleVersion": opts.build_version,
        "MinimumOSVersion": opts.minimum_os,
        "UIDeviceFamily": opts.device_family,
        "ExactShareGroup": app.application_groups[0],
        "NSExtension": {
            "NSExtensionPointIdentifier": "com.apple.share-services",
            "NSExtensionPrincipalClass": "ExactShare.Controller",
            "NSExtensionAttributes": {
                "NSExtensionActivationRule": {"NSExtensionActivationSupportsText": true}
            }
        }
    })
}

pub(super) fn package(
    ctx: &swift_link::SwiftLinkInputs<'_>,
    opts: &PlistOptions,
    app: &Entitlements,
) -> Result<()> {
    let bundle = ctx.bundle.join(EXTENSION);
    fs::create_dir_all(&bundle)?;
    let info = info(opts, app);
    let plist = bundle.join("Info.plist");
    fs::write(&plist, serde_json::to_vec(&info).unwrap())?;
    run(
        "/usr/bin/plutil",
        &strings(&["-convert", "binary1", &plist.display().to_string()]),
    )?;
    let mut args = swift_link::optimized_module("ExactShare", "5", ctx.sdk, ctx.triple);
    source_paths(&mut args, ctx.swift_cache_root, ctx.sdk);
    args.extend(strings(&[
        "-application-extension",
        "-emit-executable",
        "-Xlinker",
        "-e",
        "-Xlinker",
        "_NSExtensionMain",
    ]));
    let executable = bundle.join("ExactShare");
    for file in ["Inbox", "Controller"] {
        args.push(
            root()
                .join(format!("apple/share/{file}.swift"))
                .display()
                .to_string(),
        );
    }
    args.extend(["-o".into(), executable.display().to_string()]);
    let simulator = ctx.options.simulator;
    let extension = app.share_extension();
    let sections = swift_link::entitle_simulator(&mut args, &bundle, simulator, &extension)?;
    run_swift(&args, ctx.swift_cache_root)?;
    sections.remove()?;
    run(
        "xcrun",
        &strings(&["strip", &executable.display().to_string()]),
    )?;
    if simulator {
        publication::sign_simulator(&bundle)?;
    }
    Ok(())
}

pub(super) fn signing_inputs(
    out: &Path,
    app: &Entitlements,
) -> Result<BTreeMap<PathBuf, Entitlements>> {
    let mut extensions = BTreeMap::new();
    let file = out.join("share-entitlements.plist");
    if !app.application_groups.is_empty() {
        let extension = app.share_extension();
        fs::write(file, extension.plist(false))?;
        extensions.insert(EXTENSION.into(), extension);
    } else if file.try_exists()? {
        fs::remove_file(file)?;
    }
    Ok(extensions)
}
