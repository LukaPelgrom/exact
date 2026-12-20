//! Portable checkout-free unsigned iOS development-host stamper (`LLP 1242` D3, D6).

use crate::classify::{classify_and_compile, ClassifyRequest, DevelopmentHost, PlanClassification};
use crate::fs_confined::{
    clean_relative, copy_dir_confined, dir_bytes, join_confined, read_no_follow, write_file_mode,
};
use crate::host_manifest::{HostPackManifest, HostPartPin};
use crate::plist::{render_info_plist, sanitize_bundle_stem, BundleOverrides};
use crate::{SdkTarget, StampError, StepEvent};
use exact_session_host::{BuildPublication, BuildRecord, BuildStatus, BuildStep};
use exact_toolchain_api::{HostEnvironment, Target};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

pub struct StampRequest<'a> {
    pub app_dir: &'a Path,
    pub host_pack_dir: &'a Path,
    pub out_dir: &'a Path,
    pub sdk: SdkTarget,
    pub host_target: Target,
    pub host_env: HostEnvironment,
    pub expected_commit: Option<&'a str>,
    pub allow_unpinned_host_pack: bool,
    pub bundle_id_override: Option<&'a str>,
    pub version_override: Option<&'a str>,
    pub build_number_override: Option<&'a str>,
    pub part_pin: Option<&'a HostPartPin>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CohortStamp {
    pub flavor: String,
    pub distributable: bool,
    pub bundle_id: String,
    pub version: String,
    pub build_number: String,
    pub sdk: SdkTarget,
    pub host_id: String,
    pub engine: String,
    pub style_column: String,
    pub commit: String,
    pub executable_sha256: String,
    pub plan_digest: String,
    pub unpinned_host_pack: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StampedProduct {
    pub bundle: PathBuf,
    pub executable: PathBuf,
    pub identifier: String,
    pub version: String,
    pub build_number: String,
    pub flavor: String,
    pub distributable: bool,
    pub signed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signing_inputs: Option<SigningInputs>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ipa: Option<PathBuf>,
    pub unpinned_host_pack: bool,
    pub executable_bytes: u64,
    pub bundle_bytes: u64,
    pub ledger: BTreeMap<String, u64>,
}

#[derive(Clone, Debug)]
pub struct StampResult {
    pub bundle_path: PathBuf,
    pub executable_path: PathBuf,
    pub entitlements_path: PathBuf,
    pub cohort_path: PathBuf,
    pub product_path: PathBuf,
    pub build_record_path: PathBuf,
    pub product: StampedProduct,
    pub cohort: CohortStamp,
    pub classification: PlanClassification,
    pub build_record: BuildRecord,
}

fn record_step(
    steps: &mut Vec<BuildStep>,
    on_step: &mut impl FnMut(StepEvent),
    name: &str,
    status: BuildStatus,
    reason: impl Into<String>,
    started: Instant,
) {
    let ms = started.elapsed().as_millis() as u64;
    let status_tag = if status == BuildStatus::Reused {
        "reused"
    } else {
        "rebuilt"
    };
    on_step(StepEvent::done(name, status_tag, ms));
    steps.push(BuildStep {
        name: name.into(),
        status,
        reason: Some(reason.into()),
        inputs: Vec::new(),
        #[cfg(not(target_os = "ios"))]
        elapsed_ms: Some(ms),
    });
}

fn write_json(path: &Path, value: &impl Serialize) -> Result<Vec<u8>, StampError> {
    let bytes = serde_json::to_vec_pretty(value)
        .map_err(|e| StampError::new("stamp.json", e.to_string()))?;
    write_file_mode(path, &bytes, false)?;
    Ok(bytes)
}

pub fn stamp(
    req: &StampRequest<'_>,
    on_step: impl FnMut(StepEvent),
) -> Result<StampResult, StampError> {
    assemble(req, on_step, Tools::default())
}

pub type SignBundle = dyn Fn(&Path, &str) -> Result<(), StampError>;
pub type PrepareSigner<'a> =
    dyn Fn(&crate::plist::Entitlements) -> Result<Box<SignBundle>, StampError> + 'a;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SigningInputs {
    pub entitlements: crate::plist::Entitlements,
    pub nested_code: Vec<PathBuf>,
}

/// The module linker admits only sibling frameworks. Sign each before the app.
pub fn nested_code(bundle: &Path) -> Result<Vec<PathBuf>, StampError> {
    let root = join_confined(bundle, Path::new("Frameworks"))?;
    if !root
        .try_exists()
        .map_err(|e| StampError::new("stamp.io", e.to_string()))?
    {
        return Ok(Vec::new());
    }
    let mut code = Vec::new();
    for entry in crate::fs_confined::sorted_entries(&root)? {
        let path = entry.path();
        if path.is_symlink()
            || !path.is_dir()
            || !path.extension().is_some_and(|e| e == "framework")
        {
            return Err(StampError::new(
                "stamp.unexpected-code",
                "expected only Frameworks/*.framework",
            ));
        }
        code.push(Path::new("Frameworks").join(entry.file_name()));
    }
    Ok(code)
}

pub struct LinkInput<'a> {
    pub request: &'a StampRequest<'a>,
    pub host: &'a HostPackManifest,
    pub plan: &'a exact_plan::Plan,
    pub manifest: &'a contract::Manifest,
    pub bundle: &'a Path,
    pub plist: &'a mut crate::plist::PlistOptions,
    pub entitlements: &'a crate::plist::Entitlements,
}

pub type LinkModules<'a> = dyn Fn(LinkInput<'_>) -> Result<(), StampError> + 'a;
pub type ArchiveBundle<'a> = dyn Fn(&Path, &Path) -> Result<(), StampError> + 'a;

#[derive(Default)]
pub struct Tools<'a> {
    pub link: Option<&'a LinkModules<'a>>,
    pub prepare_signer: Option<&'a PrepareSigner<'a>>,
    pub archive: Option<&'a ArchiveBundle<'a>>,
}

/// Host-specific operations see only the staged bundle. No partial product replaces a good build.
pub fn assemble(
    req: &StampRequest<'_>,
    mut on_step: impl FnMut(StepEvent),
    tools: Tools<'_>,
) -> Result<StampResult, StampError> {
    let mut steps = Vec::with_capacity(4);

    on_step(StepEvent::start("verify-host"));
    let t0 = Instant::now();
    let mut verified = HostPackManifest::load_and_verify(
        req.host_pack_dir,
        req.expected_commit,
        req.allow_unpinned_host_pack,
        req.sdk,
    )?;
    record_step(
        &mut steps,
        &mut on_step,
        "verify-host",
        BuildStatus::Reused,
        format!(
            "verified prebuilt host `{}` ({})",
            verified.template.id, verified.manifest.target
        ),
        t0,
    );

    on_step(StepEvent::start("compile"));
    let t1 = Instant::now();
    let mut compiled = classify_and_compile(&ClassifyRequest {
        app_dir: req.app_dir,
        overrides: BundleOverrides {
            bundle_id: req.bundle_id_override,
            version: req.version_override,
            build_number: req.build_number_override,
        },
        sdk: req.sdk,
        host_target: req.host_target,
        host_env: req.host_env,
        development_host: Some(DevelopmentHost {
            manifest: &verified.manifest,
            part_pin: req.part_pin,
        }),
    })?;
    let signer = tools
        .prepare_signer
        .map(|prepare| prepare(&compiled.entitlements))
        .transpose()?;
    let link = tools.link.filter(|_| compiled.classification.module_link);
    if link.is_none() && !compiled.classification.stampable {
        let summary = compiled
            .classification
            .native_reasons
            .iter()
            .map(|r| format!("{}: {}", r.kind, r.detail))
            .collect::<Vec<_>>()
            .join("; ");
        return Err(StampError::new(
            "stamp.not-stampable",
            format!("app requires a per-app native build: {summary}"),
        ));
    }
    verified
        .manifest
        .plan_format_contract
        .admits_plan(&compiled.plan)?;
    record_step(
        &mut steps,
        &mut on_step,
        "compile",
        BuildStatus::Rebuilt,
        "compiled app.contract and admitted plan",
        t1,
    );

    on_step(StepEvent::start("vectors"));
    let t2 = Instant::now();
    let interim = link.is_none() && verified.template.engine == "interim";
    let has_svg = crate::vectors::needed(&compiled.plan);
    let vector_data = if has_svg {
        crate::vectors::bake(&compiled.plan).map_err(|e| {
            StampError::new("stamp.svg-bake-failed", format!("SVG bake failed: {e}"))
        })?
    } else if interim || link.is_some() {
        // Both the interim template and the module host load a catalogue at launch.
        // A plan with no drawings still needs the little-endian record count.
        0u32.to_le_bytes().to_vec()
    } else {
        Vec::new()
    };
    record_step(
        &mut steps,
        &mut on_step,
        "vectors",
        if has_svg {
            BuildStatus::Rebuilt
        } else {
            BuildStatus::Reused
        },
        if has_svg {
            "baked SVG vectors.bin"
        } else {
            "no SVG nodes in plan"
        },
        t2,
    );

    on_step(StepEvent::start("bundle-assembly"));
    let t3 = Instant::now();
    let private = signer.is_some() && req.sdk == SdkTarget::Device;
    let output = crate::publication::Staged::new(req.out_dir, private)?;
    let stem = sanitize_bundle_stem(&compiled.manifest.name);
    let bundle_name = format!("{stem}.app");
    let bundle_path = output.path().join(&bundle_name);
    let mut plist_opts = compiled.plist;
    plist_opts.app_accent = exact_core_link::app_accent(&compiled.plan);
    if let Some(linker) = link {
        fs::create_dir(&bundle_path).map_err(|e| StampError::new("stamp.io", e.to_string()))?;
        plist_opts.executable_name = stem.clone();
        plist_opts.url_schemes.clear();
        plist_opts = plist_opts.with_url_schemes(&compiled.manifest);
        linker(LinkInput {
            request: req,
            host: &verified.manifest,
            plan: &compiled.plan,
            manifest: &compiled.manifest,
            bundle: &bundle_path,
            plist: &mut plist_opts,
            entitlements: &compiled.entitlements,
        })?;
        let bytes = read_no_follow(&bundle_path.join(&plist_opts.executable_name))?;
        read_no_follow(&bundle_path.join("ExactModules.json"))?;
        let template = &mut verified.template;
        template.id = format!("modules-{}", req.sdk.as_str());
        template.engine = "core".into();
        template.executable_name = plist_opts.executable_name.clone();
        template.executable_sha256 = crate::host_manifest::sha256_hex(&bytes);
        template.host_bytes = bytes.len() as u64;
        verified.ledger = BTreeMap::from([("linked-executable".into(), template.host_bytes)]);
        compiled.classification.symbol_archive = None;
        if let Some(host) = &mut compiled.classification.host {
            host.host_id = template.id.clone();
            host.engine = template.engine.clone();
            host.host_digest = template.executable_sha256.clone();
            host.core_admission_digest = None;
        }
    } else {
        copy_dir_confined(&verified.bundle_dir, &bundle_path, true)?;
    }
    if plist_opts.asset_icon.is_none() {
        plist_opts.icon_files = copy_dev_png_icons(req.app_dir, &compiled.manifest, &bundle_path)?;
    }
    plist_opts.app_fonts = crate::plist::collect_bundled_fonts(req.app_dir, &compiled.plan);

    let write = |name: &str, bytes: &[u8]| write_file_mode(&bundle_path.join(name), bytes, false);
    write("Info.plist", render_info_plist(&plist_opts).as_bytes())?;
    write(
        "PrivacyInfo.xcprivacy",
        compiled.classification.privacy_manifest.as_bytes(),
    )?;
    write("hello.plan", &compiled.plan_bytes)?;
    if let Some(stacks_json) = crate::plist::serialize_custom_font_stacks(&compiled.plan) {
        write("font-stacks.json", &stacks_json)?;
    }
    if !vector_data.is_empty() {
        write("vectors.bin", &vector_data)?;
    }
    let sites = compiled
        .map
        .development_table(&compiled.plan_bytes, req.app_dir)
        .map_err(|e| StampError::new("stamp.sites-failed", e))?;
    write("hello.sites", &sites)?;
    if interim {
        let sel = compiled
            .map
            .selection_table(&compiled.plan_bytes, req.app_dir)
            .map_err(|e| StampError::new("stamp.selections-failed", e))?;
        write("hello.selections", &sel)?;
    }
    let assets = req.app_dir.join("assets");
    if assets.is_dir() {
        copy_dir_confined(&assets, &bundle_path.join("assets"), false)?;
        bake_svg_images(&bundle_path, &compiled.map)?;
    }
    copy_ios_resources(req.app_dir, &compiled.manifest, &bundle_path)?;

    let cohort = CohortStamp {
        flavor: "development".into(),
        distributable: false,
        bundle_id: plist_opts.bundle_id.clone(),
        version: plist_opts.short_version.clone(),
        build_number: plist_opts.build_version.clone(),
        sdk: req.sdk,
        host_id: verified.template.id.clone(),
        engine: verified.template.engine.clone(),
        style_column: verified.template.style_column.clone(),
        commit: verified.manifest.commit.clone(),
        executable_sha256: verified.template.executable_sha256.clone(),
        plan_digest: compiled.classification.plan_digest.clone(),
        unpinned_host_pack: verified.unpinned_host_pack,
    };
    let cohort_bytes = write_json(&bundle_path.join("exact-cohort.json"), &cohort)?;
    let cohort_path = output.path().join("exact-cohort.json");
    write_file_mode(&cohort_path, &cohort_bytes, false)?;
    let entitlements_path = output.path().join("entitlements.plist");
    write_file_mode(
        &entitlements_path,
        compiled.classification.entitlements.as_bytes(),
        false,
    )?;

    record_step(
        &mut steps,
        &mut on_step,
        "bundle-assembly",
        BuildStatus::Rebuilt,
        format!(
            "{} unsigned `{stem}.app`",
            if link.is_some() { "linked" } else { "stamped" }
        ),
        t3,
    );
    if let Some(sign) = &signer {
        on_step(StepEvent::start("signing"));
        let started = Instant::now();
        sign(&bundle_path, &plist_opts.executable_name)?;
        record_step(
            &mut steps,
            &mut on_step,
            "signing",
            BuildStatus::Rebuilt,
            format!("signed the {} bundle", req.sdk.as_str()),
            started,
        );
    }
    let ipa = if let Some(archive) = tools.archive {
        let name = format!("{stem}.ipa");
        archive(&bundle_path, &output.path().join(&name))?;
        Some(req.out_dir.join(name))
    } else {
        None
    };
    let executable_path = bundle_path.join(&verified.template.executable_name);
    let executable_bytes = fs::metadata(&executable_path)
        .map_err(|e| StampError::new("stamp.io", format!("stat executable: {e}")))?
        .len();
    let (bundle_bytes, bundle_files) = dir_bytes(&bundle_path)?;
    let mut ledger = verified.ledger;
    for (rel, bytes) in bundle_files {
        if rel != verified.template.executable_name {
            ledger.insert(format!("resource:{rel}"), bytes);
        }
    }
    if signer.is_some() && executable_bytes > verified.template.host_bytes {
        ledger.insert(
            "code-signature".into(),
            executable_bytes - verified.template.host_bytes,
        );
    }
    let signing_inputs = if req.sdk == SdkTarget::Device {
        Some(SigningInputs {
            entitlements: compiled.entitlements,
            nested_code: nested_code(&bundle_path)?,
        })
    } else {
        None
    };
    let bundle_path = req.out_dir.join(bundle_name);
    let executable_path = bundle_path.join(&verified.template.executable_name);
    let product = StampedProduct {
        bundle: bundle_path.clone(),
        executable: executable_path.clone(),
        identifier: plist_opts.bundle_id,
        version: plist_opts.short_version,
        build_number: plist_opts.build_version,
        flavor: "development".into(),
        distributable: false,
        signed: signer.is_some(),
        signing_inputs,
        ipa,
        unpinned_host_pack: verified.unpinned_host_pack,
        executable_bytes,
        bundle_bytes,
        ledger,
    };
    let product_path = req.out_dir.join("product.json");
    write_json(&output.path().join("product.json"), &product)?;

    let selection = BTreeMap::from([
        ("flavor".into(), "development".into()),
        ("distributable".into(), "false".into()),
        ("sdk".into(), req.sdk.as_str().into()),
        ("host_id".into(), verified.template.id),
        ("engine".into(), verified.template.engine),
        ("style_column".into(), verified.template.style_column),
        (
            "unpinned_host_pack".into(),
            verified.unpinned_host_pack.to_string(),
        ),
    ]);
    let build_record = BuildRecord {
        target: format!("ios/{}", req.sdk.as_str()),
        key: compiled.classification.plan_digest.clone(),
        previous_key: None,
        steps,
        publication: Some(BuildPublication {
            selection,
            cache_key: verified.template.executable_sha256,
            executable_bytes,
            bundle_bytes,
            open_reused: None,
            reinstalled: false,
            plan_replaced_in_place: None,
            live_plan_revision: None,
        }),
    };
    let build_record_path = req.out_dir.join("build-record.json");
    write_json(&output.path().join("build-record.json"), &build_record)?;
    output.publish(req.out_dir, &product)?;
    let cohort_path = req.out_dir.join("exact-cohort.json");
    let entitlements_path = req.out_dir.join("entitlements.plist");

    Ok(StampResult {
        bundle_path,
        executable_path,
        entitlements_path,
        cohort_path,
        product_path,
        build_record_path,
        product,
        cohort,
        classification: compiled.classification,
        build_record,
    })
}

/// Use only staged files so every builder observes its own asset copy policy.
pub fn bake_svg_images(bundle: &Path, map: &contract::SourceMap) -> Result<(), StampError> {
    use resvg::{tiny_skia, usvg};
    for path in map.bundled_svg_images().filter(|p| p.starts_with("assets")) {
        let source = join_confined(bundle, path)?;
        if !source.is_file() {
            continue;
        }
        let data = read_no_follow(&source)?;
        // The compiler also accepts raster files with an SVG extension.
        let xml = data.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&data);
        if !xml.trim_ascii_start().starts_with(b"<") {
            continue;
        }
        let fail = |reason: String| {
            StampError::new(
                "stamp.svg-bake-failed",
                format!(
                    "Cannot draw {} ({reason}). Use static SVG shapes or a PNG.",
                    path.display()
                ),
            )
        };
        let resolvers = usvg::Resolvers {
            image_href: usvg::ImageHrefResolver {
                resolve_data: Box::new(|_, _, _, _| None),
                resolve_string: Box::new(|_, _, _| None),
            },
        };
        let tree = usvg::Tree::from_data(xml, &usvg::Options::default(), &resolvers)
            .map_err(|e| fail(e.to_string()))?;
        let size = tree.size().to_int_size();
        let edge = size.width().max(size.height());
        if edge > 4096 {
            return Err(fail("reduce the longest edge to 4096 pixels".into()));
        }
        // Larger drawings already cover the loader's largest thumbnail.
        let (scale, suffix) = if edge < 768 {
            (3, "3x.png")
        } else {
            (1, "png")
        };
        let mut pixels = tiny_skia::Pixmap::new(size.width() * scale, size.height() * scale)
            .ok_or_else(|| fail("invalid image size".into()))?;
        let transform = tiny_skia::Transform::from_scale(scale as f32, scale as f32);
        resvg::render(&tree, transform, &mut pixels.as_mut());
        let png = pixels.encode_png().map_err(|e| fail(e.to_string()))?;
        let output = Path::new("ExactImages")
            .join(path)
            .with_added_extension(suffix);
        write_file_mode(&join_confined(bundle, &output)?, &png, false)?;
    }
    Ok(())
}

fn copy_dev_png_icons(
    app_dir: &Path,
    manifest: &contract::Manifest,
    bundle: &Path,
) -> Result<Vec<String>, StampError> {
    let Some(icons) = manifest.json.get("icons").and_then(|v| v.as_array()) else {
        return Ok(Vec::new());
    };
    let mut names = Vec::new();
    for (idx, icon) in icons.iter().enumerate() {
        let Some(src) = icon.get("src").and_then(|v| v.as_str()) else {
            continue;
        };
        if !src.to_ascii_lowercase().ends_with(".png") {
            continue;
        }
        let path = join_confined(app_dir, &clean_relative(src)?)?;
        if path.is_file() {
            let name = format!("AppIcon{idx}.png");
            write_file_mode(&bundle.join(&name), &read_no_follow(&path)?, false)?;
            names.push(name);
        }
    }
    Ok(names)
}

fn copy_ios_resources(
    app_dir: &Path,
    manifest: &contract::Manifest,
    bundle: &Path,
) -> Result<(), StampError> {
    let ios = manifest.host("ios");
    let mut pairs: Vec<(&str, &str)> = match ios.get("resources") {
        Some(serde_json::Value::Array(arr)) => arr
            .iter()
            .filter_map(|i| Some((i.get("from")?.as_str()?, i.get("to")?.as_str()?)))
            .collect(),
        Some(serde_json::Value::Object(map)) => map
            .iter()
            .filter_map(|(to, from)| Some((from.as_str()?, to.as_str())))
            .collect(),
        _ => Vec::new(),
    };
    pairs.sort();
    for (from, to) in pairs {
        let src = join_confined(app_dir, &clean_relative(from)?)?;
        let dst = join_confined(&bundle.join("Resources"), &clean_relative(to)?)?;
        if src.is_dir() {
            copy_dir_confined(&src, &dst, false)?;
        } else {
            write_file_mode(&dst, &read_no_follow(&src)?, false)?;
        }
    }
    Ok(())
}
