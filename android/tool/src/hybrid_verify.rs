//! Two-stage, race-free, non-circular verification for Android hybrid and embedded-world APKs
//! (`LLP 1224.000` D3).
//!
//! Stage 1 audits private unstripped `.so` copies via demangled `llvm-nm` (`no_driver` plus zero
//! `naga::`/`4naga`/`libnaga` symbols on embedded world libraries). Stage 2 validates the staged
//! signed APK before atomic publication: ZIP32 layout (at most 16 core entries plus verified
//! SDK resources and allowlisted app assets, `4..=512` total), stored uncompressed
//! 16 KiB `PT_LOAD`-aligned ELF64 AArch64 libraries, platform-only `NEEDED` libs, zero WGSL payload
//! `extractNativeLibs=false`, release-not-debuggable, no default cleartext traffic, cryptographic
//! `apksigner verify`, and `ExactWorldSurface` DEX P9 zero-world isolation.

mod jni;
use crate::build::linked_symbols;
use crate::game::{self, check_platform_needed};
use crate::native_views::{self, protocol};
use crate::sdk::{run, Sdk};
use crate::verify::{self, elf, launchable, native_extraction, ApkTools};
use crate::world_table::{
    parse_worlds_value, resolve_world, world_stem, Baker, WorldPackage, WorldSpec,
};
use crate::{Result, TARGET_SDK};
use exact_module_schema::{local, Target};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;
use std::io::{Cursor, Read, Seek};
use std::path::{Path, PathBuf};

pub(crate) const HYBRID_LIB: &str = "lib/arm64-v8a/libexact_android.so";
const SURFACE_LIB: &str = "lib/arm64-v8a/libexact_surface.so";
pub(crate) const HYBRID_PLAN: &str = "assets/app.plan";
const INVENTORY: &str = "assets/ExactResources.json";
const MODULES: &str = "assets/ExactModules.json";
const NOTICES: &str = "assets/ExactNotices.txt";
const HYBRID_ADMISSION: &str = "assets/app.plan.admission.json";
const HYBRID_VECTORS: &str = "assets/vectors.bin";
const HYBRID_IBC: &str = "assets/app.ibc";
const HYBRID_LAUNCH_EXLS: &str = "assets/launch.exls";
const HYBRID_FONT_STACKS: &str = "assets/font-stacks.json";
const WORLD_NAME_ASSET: &str = "assets/world.name";
const BUNDLED_ASSET_PREFIX: &str = "assets/app_assets/";
/// Core entries include the inventory for SDK resources, which are checked individually.
const HYBRID_MAX_CORE_ENTRIES: usize = 16;
/// Maximum total ZIP entries in a hybrid APK, including resources and assets.
const HYBRID_MAX_ENTRIES: usize = 512;
const INVALID_ZIP: &str = "hybrid APK ZIP directory is malformed; rebuild the APK";
const BUNDLED_IMAGE_EXTS: [&str; 8] = [
    ".png", ".jpg", ".jpeg", ".webp", ".gif", ".bmp", ".heic", ".heif",
];
const BUNDLED_VIDEO_EXTS: [&str; 2] = [".mp4", ".m4v"];
const BUNDLED_FONT_EXTS: [&str; 2] = [".ttf", ".otf"];
const MIB: u64 = 1024 * 1024;
/// A local-dev origin rewrite (`build.sh --origin`), admitted only with `--allow-cleartext`.
const ORIGIN_ASSET: &str = "assets/exact-origin.txt";
const WORLD_SURFACE_CLASS: &str = "dev.exact.shell.ExactWorldSurface";
const WORLD_GLYPHS_CLASS: &str = "dev.exact.shell.ExactWorldGlyphs";
const IBEX_NATIVE_CLASS: &str = "exact.android.IbexNative";
const IBEX_NATIVE_EXPORT_PREFIX: &str = "Java_exact_android_IbexNative_";
const IBEX_NATIVE_STANDALONE_EXPORT: &str = "Java_exact_android_IbexNative_createWithKeptAndIbc";
const IBEX_NATIVE_IN_APP_EXPORT: &str = "Java_exact_android_IbexNative_createInAppWithIbc";
const NATIVE_IN_APP_EXPORT: &str = "Java_exact_android_Native_createInApp";
const DYNAMIC_PALETTE_NATIVE_CLASS: &str = "exact.android.DynamicPaletteNative";
const DYNAMIC_PALETTE_HELPER_CLASS: &str = "exact.android.ExactDynamicPalette";
const DYNAMIC_PALETTE_SYMBOL: &str = "Java_exact_android_DynamicPaletteNative_setDynamicPalette";
const NATIVE_VIEW_HOST_CLASS: &str = "exact.android.ExactNativeViewHost";
const NATIVE_VIEW_MODULE_CLASS: &str = "exact.android.ExactModule";
const NATIVE_VIEW_INSTANCE_CLASS: &str = "exact.android.ExactNativeInstance";
const NATIVE_VIEW_EVENTS_CLASS: &str = "exact.android.ExactNativeEvents";
const NATIVE_VIEW_CONTAINER_CLASS: &str = "exact.android.ExactNativeContainer";
const NATIVE_VIEW_ENTRY_CLASS: &str = "exact.android.app.GeneratedExactModuleEntry";
const NATIVE_VIEW_CAPABILITY_SYMBOL: &str =
    "Java_exact_android_ExactNativeViewHost_nativeCapability";
pub(crate) const HYBRID_ACTIVITY: &str = "exact.android.ExactActivity";

// In-tree worlds whose symbols reveal a second world in the surface library.
const BUILT_IN_WORLDS: [&str; 5] = [
    "exact-game-plant-life",
    "exact-game-vector-swarm",
    "chronobounce",
    "exact-game-drift",
    "exact-game-greybox",
];

/// Options for [`verify_hybrid_apk`].
#[derive(Clone, Debug, Default)]
pub struct HybridVerifyOptions {
    pub apk: PathBuf,
    pub host_dev: bool,
    #[cfg(any(windows, test))]
    pub expected_plan: Option<Vec<u8>>,
    #[cfg(any(windows, test))]
    pub from_host_jars: bool,
    #[cfg(any(windows, test))]
    pub precompiled_host: bool,
    pub app_dir: Option<PathBuf>,
    pub package_override: Option<String>,
    pub world_override: Option<Option<String>>,
    pub unstripped_android: Option<PathBuf>,
    pub unstripped_surface: Option<PathBuf>,
    pub allow_cleartext: bool,
    pub expect_dynamic_colours: bool,
    pub expect_native_views: Option<bool>,
}

#[cfg(any(windows, test))]
impl HybridVerifyOptions {
    pub(crate) fn for_host_pack(plan: Option<&exact_plan::Plan>) -> Self {
        Self {
            precompiled_host: true,
            expected_plan: plan.map(exact_plan::Plan::encode),
            expect_dynamic_colours: plan.is_some_and(exact_core_link::plan_uses_android_palette),
            expect_native_views: Some(false),
            ..Self::default()
        }
    }
}

/// Verified byte breakdown of a signed hybrid or embedded-world APK.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HybridSizes {
    pub apk: u64,
    pub android_library: u64,
    pub surface_library: u64,
    pub dex: u64,
    pub resources: u64,
    pub plan: u64,
    pub shaders: u64,
    pub signature: u64,
    pub zip_overhead: u64,
}

/// Resolved package and world expectations derived independently from `app.json` and overrides.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct HybridExpectation {
    pub package: String,
    pub world: Option<WorldPackage>,
    pub min_sdk: u32,
    pub allow_cleartext: bool,
}

/// External tool interface for Stage 1 & Stage 2 verification (mocked in hostless W1 tests).
pub(crate) trait HybridTools {
    fn inspect(&self) -> Result<(String, String)>;
    fn needed(&self, entry_name: &str, library: &[u8]) -> Result<String>;
    fn exported(&self, entry_name: &str, library: &[u8]) -> Result<String>;
    fn dynamic_symbols(&self, entry_name: &str, library: &[u8]) -> Result<String>;
    fn unstripped_symbols(&self, label: &str, path: &Path) -> Result<String>;
    fn verify_shader_bundle(
        &self,
        world: &WorldPackage,
        entry_name: &str,
        bytes: &[u8],
        assets: Option<(&str, &[u8])>,
    ) -> Result<()>;
}

impl ApkTools<'_, Option<&Path>> {
    fn extract_hybrid(&self, name: &str, bytes: &[u8]) -> Result<PathBuf> {
        self.extract(name, bytes, &format!("extract hybrid APK entry {name}"))
    }
}

fn dynamic_symbols(sdk: &Sdk, library: &Path) -> Result<String> {
    run(
        sdk.command(&sdk.nm)
            .args(["--dynamic", "--defined-only"])
            .arg(library),
        &format!("read {} dynamic symbols", library.display()),
    )
}

fn dex_files(source: &Path) -> std::io::Result<impl Iterator<Item = String>> {
    use std::io::Error;
    let mut dex = Vec::new();
    for file in fs::read_dir(source)? {
        let name = file?.file_name();
        if let Some(name) = name.to_str().filter(|n| n.ends_with(".dex")) {
            let index =
                dex_entry_index(name).ok_or_else(|| Error::other("invalid DEX filename"))?;
            dex.push((index, name.to_owned()));
        }
    }
    order_dex(&mut dex).map_err(Error::other)?;
    Ok(dex.into_iter().map(|(_, name)| name))
}

/// Play takes the staged plan, DEX and library before APK signing (LLP 1265.000 D1).
pub fn check_play_input(stage: &Path) -> Result<()> {
    use crate::build::io;
    let (sdk, _) = crate::hybrid_sdk(false)?;
    let plan = crate::read_plan(&stage.join(HYBRID_PLAN))?;
    let dir = stage.join("dex");
    let mut dex = HashSet::new();
    for name in io(dex_files(&dir), "list staged DEX")? {
        let bytes = io(fs::read(dir.join(name)), "read staged DEX")?;
        game::collect_dex_classes(&bytes, &mut dex)?;
    }
    jni::product(
        &plan,
        false,
        &dex,
        &dynamic_symbols(&sdk, &stage.join(HYBRID_LIB))?,
    )
}

impl HybridTools for ApkTools<'_, Option<&Path>> {
    fn inspect(&self) -> Result<(String, String)> {
        verify::inspect(self.sdk, self.apk)
    }

    fn needed(&self, entry_name: &str, library: &[u8]) -> Result<String> {
        let path = self.extract_hybrid(entry_name, library)?;
        self.sdk
            .dynamic_section(&path, &format!("read {entry_name} dynamic section"))
    }

    fn exported(&self, entry_name: &str, library: &[u8]) -> Result<String> {
        let path = self.extract_hybrid(entry_name, library)?;
        self.sdk
            .dynamic_exports(&path, &format!("read {entry_name} dynamic exports"))
    }

    fn dynamic_symbols(&self, entry_name: &str, library: &[u8]) -> Result<String> {
        let path = self.extract_hybrid(entry_name, library)?;
        dynamic_symbols(self.sdk, &path)
    }

    fn unstripped_symbols(&self, _label: &str, path: &Path) -> Result<String> {
        linked_symbols(self.sdk, path)
    }

    fn verify_shader_bundle(
        &self,
        world: &WorldPackage,
        entry_name: &str,
        bytes: &[u8],
        assets: Option<(&str, &[u8])>,
    ) -> Result<()> {
        let workspace = self
            .workspace
            .ok_or("world verification needs a source checkout")?;
        let path = self.extract_hybrid(entry_name, bytes)?;
        if world.baker == Baker::Standalone {
            return game::verify_bundles_with(workspace, self.sdk, &[path]);
        }
        let assets = assets
            .map(|(name, bytes)| self.extract_hybrid(name, bytes))
            .transpose()?;
        let mut cmd = crate::build::cargo(workspace, self.sdk);
        world.verify_command(&mut cmd, &path, assets.as_deref());
        run(&mut cmd, "verify Vulkan shader bundle and SPIR-V modules").map(drop)
    }
}

/// Normalize a Contract `app.id` into an Android package name (matching `android/hybrid/build.sh`).
pub(crate) fn normalize_package(raw: &str) -> Result<String> {
    let folded = raw.trim().replace('-', "_");
    let allowed = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_');
    reject_if!(!folded.contains('.') || !folded.bytes().all(allowed) =>
        "invalid Android package identifier {raw:?}");
    Ok(folded)
}

fn valid_package(id: &str) -> bool {
    id.contains('.')
        && id.split('.').all(|part| {
            let mut bytes = part.bytes();
            bytes.next().is_some_and(|b| b.is_ascii_alphabetic())
                && bytes.all(|b| b.is_ascii_alphanumeric() || b == b'_')
        })
}

pub(crate) fn app_config(app: &Path) -> Result<serde_json::Value> {
    reject_if!(!app.is_dir() => "--app-dir {} does not exist or is not a directory", app.display());
    let path = app.join("app.json");
    if matches!(path.symlink_metadata(), Err(e) if e.kind() == std::io::ErrorKind::NotFound) {
        return Ok(serde_json::Value::Null);
    }
    reject_if!(!path.is_file() => "read {}: expected a regular file", path.display());
    crate::world_table::read_app_json(&path)
}

pub fn minimum_sdk(config: &serde_json::Value, world: bool) -> Result<u32> {
    let maximum = || {
        let ndk = exact_toolchain_api::android_sdk::hybrid_ndk()?;
        let bytes = fs::read(ndk.join("meta/platforms.json")).ok()?;
        let levels: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
        u32::try_from(levels["max"].as_u64()?).ok()
    };
    let limit = config
        .pointer(contract::Manifest::ANDROID_MINIMUM)
        .and_then(|_| maximum());
    contract::Manifest::android_minimum(config, world, limit)
}

pub(crate) fn hybrid_manifest(min_sdk: u32) -> String {
    include_str!("../../hybrid/app/src/main/AndroidManifest.xml").replace(
        r#"android:minSdkVersion="29""#,
        &format!(r#"android:minSdkVersion="{min_sdk}""#),
    )
}

/// Derive expected package ID and expected world non-circularly from `<app-dir>/app.json`,
/// applying explicit `--package` override to package only without altering world detection.
/// Uses the canonical fail-closed single-`"world"` parser (`LLP 1225.001` D2).
pub(crate) fn resolve_expectations(options: &HybridVerifyOptions) -> Result<HybridExpectation> {
    let value = options
        .app_dir
        .as_deref()
        .map(app_config)
        .transpose()?
        .unwrap_or_default();
    let android = &value["host"]["android"];
    reject_if!(android.get("id").is_some() =>
        "use host.android.applicationId instead of host.android.id");
    let mut package = if let Some(id) = android.get("applicationId") {
        id.as_str()
            .filter(|s| valid_package(s))
            .ok_or("invalid host.android.applicationId")?
            .to_owned()
    } else if let Some(id) = value["app"]["id"].as_str().or(value["id"].as_str()) {
        normalize_package(id)?
    } else {
        "org.exact.app".to_owned()
    };
    let app_world = parse_worlds_value(&value)?;
    if let Some(raw) = &options.package_override {
        package = normalize_package(raw)?;
    }
    let world = match &options.world_override {
        Some(None) => None,
        Some(Some(stem)) if app_world.as_ref().map(|w| &w.stem) != Some(stem) => {
            let package = BUILT_IN_WORLDS
                .into_iter()
                .find(|name| world_stem(name).is_ok_and(|s| s == *stem))
                .ok_or_else(|| format!("declare world {stem:?} in app.json and pass --app-dir"))?;
            Some(WorldSpec {
                package: package.to_owned(),
                stem: stem.clone(),
            })
        }
        _ => app_world,
    }
    .map(|spec| resolve_world(&crate::workspace()?, options.app_dir.as_deref(), spec))
    .transpose()?;
    Ok(HybridExpectation {
        package,
        min_sdk: minimum_sdk(&value, world.is_some())?,
        world,
        allow_cleartext: options.allow_cleartext,
    })
}

/// Delivery-mode refusal guards in `exact_game_core::development` (LLP 1183.012 V12) that
/// intentionally ship in release game surfaces to reject `exact.dev/` commands.
const SURFACE_DEV_GUARDS: [&str; 5] = [
    "exact_game_core::development::topic_reserved",
    "exact_game_core::development::reserved",
    "exact_game_core::development::capsule_input",
    "exact_game_core::development::delivery",
    "exact_game_core::development::recording",
];

/// Verify that an app-specific `libexact_surface.so` does not leak unrelated in-tree
/// worlds or `exact_apple_world` (LLP 1225.001 D1/D2).
pub(crate) fn check_surface_world_isolation(
    package: &str,
    dependencies: &[String],
    symbols: &str,
) -> Result<()> {
    reject_if!(symbols.contains("exact_apple_world::") =>
        "libexact_surface.so leaked exact_apple_world symbols into an Android build (LLP 1225.001 D1)");
    // A wrapper can re-export one directly linked world's hosted_world.
    let mut can_wrap = !BUILT_IN_WORLDS.contains(&package);
    for name in BUILT_IN_WORLDS {
        let prefix = format!("{}::", name.replace('-', "_"));
        if name != package && symbols.contains(&prefix) {
            if can_wrap && dependencies.iter().any(|dep| dep == name) {
                can_wrap = false;
                continue;
            }
            bail!(
                "libexact_surface.so for {package} leaked unrelated world symbol prefix {prefix} (LLP 1225.001 D2)"
            );
        }
    }
    Ok(())
}

fn parse_nm_symbol_line(line: &str) -> Option<(char, &str)> {
    let mut parts = line.split_whitespace();
    let (addr, ty, name, extra) = (parts.next()?, parts.next()?, parts.next()?, parts.next());
    if extra.is_some() || !addr.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let [ch] = ty.as_bytes() else {
        return None;
    };
    (ch.is_ascii_alphabetic() && !matches!(ch, b'U' | b'u')).then_some((*ch as char, name))
}

fn exports(required: &str) -> impl Fn((char, &str)) -> bool + '_ {
    move |(ty, name)| name == required && matches!(ty, 'T' | 'W')
}

fn check_dynamic_colour_symbols(expect_dynamic_colours: bool, symbols: &str) -> Result<()> {
    let mut parsed = symbols.lines().filter_map(parse_nm_symbol_line).peekable();
    reject_if!(parsed.peek().is_none() =>
        "{HYBRID_LIB} dynamic symbol table contains zero parseable symbols; verify packaged JNI exports");
    if expect_dynamic_colours {
        reject_if!(!parsed.any(exports(DYNAMIC_PALETTE_SYMBOL)) =>
            "{HYBRID_LIB} is missing exported {DYNAMIC_PALETTE_SYMBOL}; build with --cfg exact_dynamic_colours and JNI version script");
    } else {
        let prefix = "Java_exact_android_DynamicPaletteNative_";
        reject_if!(parsed.any(|(_, name)| name.starts_with(prefix)) =>
            "{HYBRID_LIB} leaked {DYNAMIC_PALETTE_SYMBOL} into a non-dynamic-colour build (violates P9)");
    }
    Ok(())
}

/// Refuse any `naga` translator symbol in demangled or mangled `llvm-nm` output (`LLP 1224.000` D3).
pub(crate) fn no_naga_symbols(symbols: &str) -> Result<()> {
    reject_if!(symbols.trim().is_empty() =>
        "surface symbol table is empty; build libexact_surface.so with strip=false before stripping");
    let markers = ["naga::", "4naga", "libnaga"];
    for line in symbols.lines() {
        let lower = line.to_ascii_lowercase();
        reject_if!(markers.iter().any(|needle| lower.contains(needle)) =>
            "surface library linked forbidden shader translator symbol {line}; build with --cfg exact_baked_shaders");
    }
    Ok(())
}

/// Refuse raw WGSL shader fragments in the stripped `libexact_surface.so` bytes.
pub(crate) fn no_wgsl_payload(bytes: &[u8]) -> Result<()> {
    for needle in [
        b"@vertex" as &[u8],
        b"@fragment",
        b"@compute",
        b"@workgroup_size",
        b"fn vs_main",
        b"fn fs_main",
        b"@group(",
        b"@binding(",
        b"var<uniform>",
        b"var<storage",
        b"fn exact_cloud_transmittance",
        b"fn fx_translucency",
        b"fn exact_road_elevation",
        b"fn particle_picture",
        b"fn sdf_box",
        b"lit_payloads[",
    ] {
        if bytes.windows(needle.len()).any(|w| w == needle) {
            let text = String::from_utf8_lossy(needle);
            bail!(
                "{SURFACE_LIB} contains raw WGSL marker `{text}`; build with --cfg exact_baked_shaders"
            );
        }
    }
    Ok(())
}

/// Refuse any non-allowlisted `android:usesCleartextTraffic` value on `<application>` unless
/// explicitly opted in. Uses `verify::attribute` so duplicate `<application>` elements, resource
/// references (`@bool/...`), and raw `aapt2` boolean encodings (`(type 0x12)0xffffffff`) all fail
/// closed (`P13`).
pub(crate) fn check_cleartext(tree: &str, allow_cleartext: bool) -> Result<()> {
    let values = verify::attribute(
        tree,
        "      E: application ",
        "usesCleartextTraffic(0x010104ec)",
    )
    .ok_or("AndroidManifest.xml must declare exactly one <application>; rebuild the manifest")?;
    reject_if!(!allow_cleartext && !matches!(values.as_slice(), [] | ["false"]) =>
        "release hybrid APK declares non-false android:usesCleartextTraffic ({values:?}); omit cleartext traffic or pass --allow-cleartext for local dev");
    Ok(())
}

pub(crate) fn dex_entry_index(name: &str) -> Option<usize> {
    if name == "classes.dex" {
        return Some(1);
    }
    let digits = name.strip_prefix("classes")?.strip_suffix(".dex")?;
    if digits.is_empty() || digits.starts_with('0') || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let idx = digits.parse::<usize>().ok()?;
    (idx >= 2).then_some(idx)
}

/// Parse `exact-android-tool verify-hybrid` CLI arguments, rejecting conflicting flags.
pub fn parse_verify_hybrid_args(
    rest: &[std::ffi::OsString],
    usage: &str,
) -> Result<HybridVerifyOptions> {
    let Some(apk) = rest.first() else {
        bail!("missing APK path for verify-hybrid; {usage}");
    };
    let mut opts = HybridVerifyOptions {
        apk: PathBuf::from(apk),
        ..Default::default()
    };
    let mut args = rest[1..].iter();
    while let Some(arg) = args.next() {
        let flag = arg.to_str().unwrap_or("");
        let path = |arg: Option<&std::ffi::OsString>| {
            arg.map(PathBuf::from)
                .ok_or_else(|| format!("missing path after {flag}"))
        };
        let mut text = |kind| {
            args.next()
                .and_then(|arg| arg.to_str())
                .map(str::to_owned)
                .ok_or_else(|| format!("missing {kind} after {flag}"))
        };
        match flag {
            "--app-dir" => opts.app_dir = Some(path(args.next())?),
            "--unstripped-android" => opts.unstripped_android = Some(path(args.next())?),
            "--unstripped-surface" => opts.unstripped_surface = Some(path(args.next())?),
            "--package" => opts.package_override = Some(text("package")?),
            "--expect-world" => opts.world_override = Some(Some(text("world name")?)),
            "--no-world" => opts.world_override = Some(None),
            "--expect-native-views" | "--no-native-views" => {
                let expected = flag == "--expect-native-views";
                let prior = opts.expect_native_views.replace(expected);
                reject_if!(prior.is_some_and(|prior| prior != expected) =>
                    "conflicting verify-hybrid flags: --expect-native-views and --no-native-views");
            }
            "--host-dev" => opts.host_dev = true,
            "--allow-cleartext" => opts.allow_cleartext = true,
            "--expect-dynamic-colours" => opts.expect_dynamic_colours = true,
            other => bail!("unknown verify-hybrid flag {other:?}; {usage}"),
        }
    }
    Ok(opts)
}

#[cfg(any(windows, test))]
pub fn bundled_image(name: &str) -> bool {
    valid_asset_path(name, &BUNDLED_IMAGE_EXTS)
}

fn is_bundled_asset(name: &str, extensions: &[&str]) -> bool {
    name.strip_prefix(BUNDLED_ASSET_PREFIX)
        .is_some_and(|rel| valid_asset_path(rel, extensions))
}

fn valid_asset_path(rel: &str, extensions: &[&str]) -> bool {
    let Some(dot) = rel.rfind('.') else {
        return false;
    };
    extensions
        .iter()
        .any(|ext| rel[dot..].eq_ignore_ascii_case(ext))
        && !rel.contains('\\')
        && rel
            .split('/')
            .all(|part| !part.is_empty() && !part.starts_with('.'))
}

#[cfg(any(windows, test))]
pub(crate) mod package;

/// Sign a plain hybrid stage with a fresh test key and publish only after verification.
#[cfg(windows)]
pub use package::{check_resource_plan, package_hybrid, package_hybrid_to};

// Video and font payloads have independent per-entry and total budgets in MiB.
fn check_media(item: &verify::Entry, video: &mut u64, font: &mut u64) -> Result<()> {
    let name = item.name;
    if is_bundled_asset(name, &BUNDLED_IMAGE_EXTS) {
        reject_if!(item.data.is_empty() || item.uncompressed_len == 0 =>
            "bundled image asset {name} is empty");
        return Ok(());
    }
    let len = item.data.len() as u64;
    let (kind, unit, [first, second], per_file, combined, total) =
        if is_bundled_asset(name, &BUNDLED_VIDEO_EXTS) {
            ("video", "clip", BUNDLED_VIDEO_EXTS, 10, 32, video)
        } else if is_bundled_asset(name, &BUNDLED_FONT_EXTS) {
            ("font", "file", BUNDLED_FONT_EXTS, 8, 24, font)
        } else {
            bail!("unexpected hybrid APK entry {name}; remove v1 META-INF or unallowlisted assets");
        };
    reject_if!(item.method != 0 =>
        "bundled {kind} asset {name} must be stored uncompressed (aapt2 -0 {first} -0 {second})");
    reject_if!(item.data.is_empty() || item.uncompressed_len == 0 =>
        "bundled {kind} asset {name} is empty");
    let single = per_file * MIB;
    reject_if!(len > single =>
        "bundled {kind} asset {name} ({len} bytes) exceeds per-{unit} limit ({single} bytes)");
    *total = total.saturating_add(len);
    let limit = combined * MIB;
    reject_if!(*total > limit =>
        "bundled {kind} assets total ({total} bytes) exceeds limit ({limit} bytes)");
    Ok(())
}

pub(crate) fn order_dex<T>(dex: &mut [(usize, T)]) -> Result<()> {
    dex.sort_by_key(|item| item.0);
    reject_if!(dex.is_empty() || dex.iter().enumerate().any(|(i, item)| item.0 != i + 1) =>
        "hybrid APK DEX entries must be canonical contiguous classes.dex, classes2.dex, ...");
    Ok(())
}

/// Check the assembled APK before alignment and signing without reading the payload.
pub fn check_hybrid_entries(apk: &Path) -> Result<()> {
    let file = fs::File::open(apk).map_err(|e| format!("open APK {}: {e}", apk.display()))?;
    hybrid_directory(file).map(drop)
}

fn hybrid_directory(apk: impl Read + Seek) -> Result<verify::Directory> {
    let dir = verify::zip_directory(apk)
        .filter(|dir| dir.count >= 4)
        .ok_or(INVALID_ZIP)?;
    let count = dir.count;
    reject_if!(count > HYBRID_MAX_ENTRIES =>
        "hybrid APK has {count} entries. The limit is {HYBRID_MAX_ENTRIES} total entries. Reduce the number of bundled files.");
    Ok(dir)
}

/// Verify a hybrid or embedded-world APK end to end using live SDK tools.
pub fn verify_hybrid_apk(options: &HybridVerifyOptions) -> Result<HybridSizes> {
    let expected = resolve_expectations(options)?;
    let (sdk, workspace) = crate::hybrid_sdk(expected.world.is_some())?;
    let bytes = fs::read(&options.apk)
        .map_err(|e| format!("read staged APK {}: {e}", options.apk.display()))?;
    let scratch = tempfile::tempdir().map_err(|e| format!("create verify scratch dir: {e}"))?;
    let tools = ApkTools {
        sdk: &sdk,
        workspace: workspace.as_deref(),
        apk: &options.apk,
        scratch,
    };
    verify_hybrid_with(&bytes, options, &expected, &tools)
}

/// Core Stage 1 + Stage 2 verifier decoupled from filesystem/SDK for hostless W1 tests.
pub(crate) fn verify_hybrid_with(
    bytes: &[u8],
    options: &HybridVerifyOptions,
    expected: &HybridExpectation,
    tools: &dyn HybridTools,
) -> Result<HybridSizes> {
    // Stage 1: pre-strip symbol audit on private unstripped .so copies.
    let mut unstripped_has_views = None;
    if let Some(unstripped_android) = &options.unstripped_android {
        let symbols = tools.unstripped_symbols(HYBRID_LIB, unstripped_android)?;
        verify::no_driver(&symbols)?;
        check_dynamic_colour_symbols(options.expect_dynamic_colours, &symbols)?;
        unstripped_has_views = Some(symbols.contains("exact_android::native_views::"));
    }
    if let Some(world) = &expected.world {
        if let Some(unstripped_surface) = &options.unstripped_surface {
            let symbols = tools.unstripped_symbols(SURFACE_LIB, unstripped_surface)?;
            for line in symbols.lines() {
                let name = line.split_whitespace().last();
                if name.is_some_and(|name| !SURFACE_DEV_GUARDS.contains(&name)) {
                    verify::no_driver(line)?;
                }
            }
            no_naga_symbols(&symbols)?;
            check_surface_world_isolation(&world.spec.package, &world.dependencies, &symbols)?;
        }
    } else if options.unstripped_surface.is_some() {
        return Err(
            "non-world hybrid app supplied an unstripped libexact_surface.so; omit world artifacts (P9)".into(),
        );
    }

    // Stage 2: staged signed APK ZIP/ELF/DEX/shader/manifest/signature verification.
    let dir = hybrid_directory(Cursor::new(bytes))?;
    let block = dir
        .signature(bytes)
        .ok_or("hybrid APK signature block is missing or malformed; sign with apksigner")?;

    let mut entries = HashMap::with_capacity(dir.count);
    let mut core_entries = 0usize;
    let mut video_bytes = 0u64;
    let mut font_bytes = 0u64;
    let mut sizes = HybridSizes {
        apk: bytes.len() as u64,
        signature: block as u64,
        ..HybridSizes::default()
    };
    let mut dex_entries = Vec::new();
    let mut resources = native_views::resources::Receipt::default();
    let mut notices = None;
    let mut shader_entry = None;
    let mut asset_entry = None;
    let descriptor =
        "hybrid APK ZIP data descriptors are unsupported; rebuild with the SDK pipeline";
    for item in dir.entries(bytes, Some((block, descriptor)), INVALID_ZIP) {
        let item = item?;
        reject_if!(entries.insert(item.name, item.data).is_some() =>
            "duplicate hybrid APK entry {}", item.name);
        let len = item.data.len() as u64;
        match item.name {
            "AndroidManifest.xml" => sizes.resources += len,
            "resources.arsc" => {
                reject_if!(item.method != 0 => "resources.arsc must be stored uncompressed");
                resources.record(&item)?;
                sizes.resources += len;
            }
            INVENTORY => {
                reject_if!(item.method != 0 => "ExactResources.json must be uncompressed");
                sizes.resources += len;
            }
            name if name.starts_with("res/") => {
                resources.record(&item)?;
                sizes.resources += len;
                continue;
            }
            NOTICES => {
                notices = Some(item);
                sizes.resources += len;
                continue;
            }
            HYBRID_PLAN => {
                item.stored_asset("aapt2 -0 .plan")?;
                sizes.plan += len;
            }
            HYBRID_ADMISSION => sizes.plan += len,
            HYBRID_VECTORS => {
                item.stored_asset("aapt2 -0 .bin")?;
                sizes.resources += len;
            }
            MODULES => {
                reject_if!(item.method != 0 || item.data.is_empty() =>
                    "{MODULES} must be nonempty and stored uncompressed");
                sizes.plan += len;
            }
            HYBRID_IBC => {
                let ibc = item.stored_asset("aapt2 -0 .ibc")?;
                exact_js_ibex::verify_ibc_bytes(ibc)
                    .map_err(|e| format!("{HYBRID_IBC} verification failed: {e}"))?;
                sizes.plan += len;
            }
            HYBRID_LAUNCH_EXLS => {
                item.require_stored("aapt2 -0 .exls")?;
                reject_if!(item.data.is_empty() => "{HYBRID_LAUNCH_EXLS} is empty (violates P9)");
                sizes.plan += len;
            }
            HYBRID_FONT_STACKS => {
                let stacks = item.stored_asset("aapt2 -0 .json")?;
                let parsed: serde_json::Value = serde_json::from_slice(stacks)
                    .map_err(|e| format!("{HYBRID_FONT_STACKS} is not valid JSON: {e}"))?;
                reject_if!(!parsed.is_object() => "{HYBRID_FONT_STACKS} must be a JSON object");
                sizes.resources += len;
            }
            ORIGIN_ASSET => {
                reject_if!(!expected.allow_cleartext =>
                    "release hybrid APK carries the local-dev origin rewrite {ORIGIN_ASSET}; omit --origin or pass --allow-cleartext for local dev");
                sizes.plan += len;
            }
            name if let Some(index) = dex_entry_index(name) => {
                item.require_stored("zip -0")?;
                sizes.dex += len;
                dex_entries.push((index, item.data));
            }
            SURFACE_LIB | WORLD_NAME_ASSET if expected.world.is_none() => {
                bail!(
                    "non-world APK leaked {} (violates P9 zero-world isolation)",
                    item.name
                );
            }
            HYBRID_LIB | SURFACE_LIB => {
                item.require_stored("zip -0")?;
                let _headers = elf(item.data)?;
                #[cfg(any(windows, test))]
                if options.precompiled_host && item.name == HYBRID_LIB {
                    crate::windows_host::check_native_api(item.data, _headers, expected.min_sdk)?;
                }
                if item.name == SURFACE_LIB {
                    no_wgsl_payload(item.data)?;
                    sizes.surface_library = len;
                } else {
                    sizes.android_library = len;
                }
            }
            WORLD_NAME_ASSET => {
                reject_if!(item.method != 0 => "{WORLD_NAME_ASSET} must be stored uncompressed");
                sizes.plan += len;
            }
            name if name.starts_with("assets/")
                && (name.ends_with(".shaders") || name.ends_with(".assets")) =>
            {
                let (kind, ext, slot) = if name.ends_with(".shaders") {
                    ("shader", "shaders", &mut shader_entry)
                } else {
                    ("asset", "assets", &mut asset_entry)
                };
                let path = expected
                    .world
                    .as_ref()
                    .map(|w| format!("assets/{}.{ext}", w.spec.stem));
                reject_if!(path.as_deref() != Some(name) =>
                    "unexpected {kind} bundle entry {name} (expected {path:?})");
                item.require_stored(&format!("aapt2 -0 .{ext}"))?;
                *slot = Some((name, item.data));
                sizes.shaders += len;
            }
            _ => {
                check_media(&item, &mut video_bytes, &mut font_bytes)?;
                sizes.resources += len;
                continue;
            }
        }
        core_entries += 1;
        reject_if!(core_entries > HYBRID_MAX_CORE_ENTRIES =>
            "hybrid APK has more than {HYBRID_MAX_CORE_ENTRIES} non-image entries; rebuild the APK");
    }
    let payload = |name: &str| entries.get(name).copied();
    let missing = "required hybrid APK entries are missing";
    payload("AndroidManifest.xml").ok_or(missing)?;
    payload("resources.arsc").ok_or(missing)?;
    let raw_plan = payload(HYBRID_PLAN).ok_or(missing)?;
    dex_entries.first().ok_or(missing)?;
    let android_lib = payload(HYBRID_LIB).ok_or(missing)?;
    let modules = payload(MODULES);
    let resource_inventory = payload(INVENTORY);
    let vectors_bytes = payload(HYBRID_VECTORS);
    let ibc_bytes = payload(HYBRID_IBC);
    resources.verify(resource_inventory, modules)?;

    // Validate canonical contiguous DEX numbering (classes.dex, classes2.dex, ...) and every DEX
    // entry up front, collecting all defined classes (P13 fail-closed).
    order_dex(&mut dex_entries)?;
    let mut dex_classes = HashSet::new();
    for &(_, dex) in &dex_entries {
        game::collect_dex_classes(dex, &mut dex_classes)?;
    }

    #[cfg(any(windows, test))]
    if options.precompiled_host || options.from_host_jars {
        crate::windows_host::check_host_dex(
            &dex_classes,
            &dex_entries,
            expected.min_sdk,
            options.from_host_jars,
        )?;
    }

    let notice_digest = if let Some(item) = notices {
        reject_if!(modules.is_none() => "{NOTICES} without Android providers. Rebuild the app.");
        let mut hash = Sha256::new();
        item.extract(&mut hash)
            .map_err(|e| format!("{e} Rebuild the app."))?;
        Some(hash.finalize().into())
    } else {
        None
    };
    native_views::check_release_class(&dex_classes, modules, resource_inventory, notice_digest)?;

    // Fail-closed app.plan / app.ibc / IbexNative DEX & ELF P9 parity.
    let android_exports_raw = tools.exported(HYBRID_LIB, android_lib)?;
    let android_exports: HashSet<_> = verify::export_names(&android_exports_raw).collect();
    if let Some(vb) = vectors_bytes {
        validate_vectors_bin(vb)?;
    }
    #[cfg(any(windows, test))]
    reject_if!(matches!(&options.expected_plan, Some(plan) if plan != raw_plan) =>
        "Stale Android host pack. Rebuild the full stage for this app revision to update app.plan.");
    let decoded_plan = exact_plan::Plan::decode(raw_plan)
        .map_err(|e| format!("{HYBRID_PLAN} decode failed: {e}"))?;
    crate::plan::check_scene_wire(&decoded_plan, &dex_classes, &android_exports_raw)?;
    let local_ids = decoded_plan
        .package_extensions()
        .into_values()
        .filter(|id| local::app_owned(id))
        .collect::<BTreeSet<_>>();
    let mut routes = BTreeMap::new();
    let mut local_calls = false;
    let mut local_views = false;
    if let Some(bytes) = modules {
        let release: local::Release =
            serde_json::from_slice(bytes).map_err(|e| format!("{MODULES}: {e}"))?;
        let ids = release.implementations.keys().map(String::as_str);
        for entry in &release.surface.entries {
            match entry.symbol_kind.as_str() {
                "operation" | "published-value" | "stream" => local_calls = true,
                "view" => {
                    local_views = true;
                    local_calls |= !entry.view_commands.is_empty();
                }
                _ => bail!("unsupported symbol in {MODULES}"),
            }
        }
        reject_if!(local_ids.is_empty() || !ids.eq(local_ids) || release.target != Target::Android =>
            "{MODULES} disagrees with the linked Android providers");
        if let Some(app) = options.app_dir.as_deref() {
            let expected = local::release(app, &decoded_plan, Target::Android)?;
            reject_if!(expected.as_deref() != Some(bytes) =>
                "{MODULES} disagrees with current Android provider inputs");
        }
        routes = release.protocol_routes;
    } else if !local_ids.is_empty() {
        bail!("missing {MODULES} for app-owned providers");
    } else if let Some(app) = options.app_dir.as_deref() {
        routes = local::protocol_routes(app)?;
    }
    let document = protocol::validate(&decoded_plan, &routes)?;
    reject_if!(dex_classes.contains(protocol::DOCUMENT) != document =>
        "Android protocol routes and windows disagree with the document activity in DEX");
    if !routes.is_empty() {
        for required in [
            "Java_exact_android_Native_appCreate",
            NATIVE_IN_APP_EXPORT,
            "Java_exact_android_Native_open",
        ] {
            reject_if!(!android_exports.contains(required) =>
                "Android protocol routes need {required} in {HYBRID_LIB}");
        }
    }
    {
        let plan = &decoded_plan;
        let needs_vectors = exact_core_link::plan_uses_vectors(plan);
        if needs_vectors {
            let Some(vb) = vectors_bytes else {
                bail!("plan declares inline <svg> but {HYBRID_VECTORS} is missing");
            };
            let baked = exact_vector::bake_android(plan)
                .map_err(|e| format!("bake vectors check failed: {e}"))?;
            reject_if!(vb != baked.as_slice() =>
                "{HYBRID_VECTORS} does not match canonical bake of {HYBRID_PLAN}");
        } else if vectors_bytes.is_some() {
            bail!("{HYBRID_VECTORS} present on non-vector plan (violates P9)");
        }
        let needs_ibc = exact_core_plan::has_app_sources(plan);
        let has_ibex_native_class = dex_classes.contains(IBEX_NATIVE_CLASS);
        if needs_ibc {
            let Some(ibc) = ibc_bytes else {
                bail!("plan declares app sources but {HYBRID_IBC} is missing");
            };
            exact_js_ibex::IbexAppCarrier::verify_plan_exports(&plan, ibc)
                .map_err(|e| format!("{HYBRID_IBC} export parity failed: {e}"))?;
            reject_if!(!has_ibex_native_class =>
                "{HYBRID_IBC} is present but DEX is missing {IBEX_NATIVE_CLASS}");
            reject_if!(!android_exports.contains(IBEX_NATIVE_STANDALONE_EXPORT) =>
                "{HYBRID_IBC} is present but {HYBRID_LIB} is missing JNI export {IBEX_NATIVE_STANDALONE_EXPORT}");
            reject_if!(android_exports.contains(NATIVE_IN_APP_EXPORT)
                && !android_exports.contains(IBEX_NATIVE_IN_APP_EXPORT) =>
                "{HYBRID_IBC} is present in a multi-window build but {HYBRID_LIB} is missing JNI export {IBEX_NATIVE_IN_APP_EXPORT}");
        } else {
            reject_if!(ibc_bytes.is_some() =>
                "{HYBRID_IBC} present on plan with no app sources (violates P9)");
            reject_if!(has_ibex_native_class =>
                "non-ibc APK DEX leaked {IBEX_NATIVE_CLASS} (violates P9)");
            if let Some(leaked) = android_exports
                .iter()
                .find(|sym| sym.starts_with(IBEX_NATIVE_EXPORT_PREFIX))
            {
                bail!("non-ibc APK {HYBRID_LIB} leaked JNI export {leaked} (violates P9)");
            }
        }
    }

    // The host treats absence as proof that no requests can start early.
    let rows = exact_plan::launch_set::LaunchSet::<String>::derive(&decoded_plan)
        .rows
        .len();
    if let Some(exls) = payload(HYBRID_LAUNCH_EXLS) {
        let manifest = exact_loader::exls::decode(exls, Some(raw_plan), expected.allow_cleartext)
            .map_err(|e| format!("{HYBRID_LAUNCH_EXLS} validation failed: {e}"))?;
        reject_if!(rows == 0 || (manifest.pre_url_rows.is_empty() && !manifest.has_route_dependent()) =>
            "{HYBRID_LAUNCH_EXLS} has zero launch rows (violates P9 zero-cost isolation)");
        reject_if!(!manifest.has_route_dependent() && manifest.pre_url_rows.len() != rows =>
            "{HYBRID_LAUNCH_EXLS} is missing launch rows. Rebuild the manifest for this plan.");
    } else if rows != 0 {
        bail!("missing {HYBRID_LAUNCH_EXLS}. Rebuild the manifest for this plan.");
    }

    // Dynamic NEEDED and packaged `.dynsym` JNI export checks on stored ELF libraries.
    let android_dyn = tools.needed(HYBRID_LIB, android_lib)?;
    check_platform_needed(HYBRID_LIB, &android_dyn)?;
    let android_dynsym = tools.dynamic_symbols(HYBRID_LIB, android_lib)?;
    check_dynamic_colour_symbols(options.expect_dynamic_colours, &android_dynsym)?;
    // Strict fail-closed DEX class-definition P9 isolation / presence checks.
    let defined = |class: &&str| dex_classes.contains(*class);
    if options.expect_dynamic_colours {
        reject_if!(!dex_classes.contains(DYNAMIC_PALETTE_NATIVE_CLASS) =>
            "dynamic-colour APK DEX is missing {DYNAMIC_PALETTE_NATIVE_CLASS}");
    } else if let Some(leaked) = [DYNAMIC_PALETTE_NATIVE_CLASS, DYNAMIC_PALETTE_HELPER_CLASS]
        .into_iter()
        .find(defined)
    {
        bail!("non-dynamic-colour APK DEX leaked {leaked} (violates P9 zero-cost isolation)");
    }

    let uses_calls = local_calls
        || decoded_plan.account_call().is_some()
        || decoded_plan
            .modules
            .iter()
            .any(|row| decoded_plan.str(row.package).starts_with("local/"));
    jni::product(
        &decoded_plan,
        options.host_dev,
        &dex_classes,
        &android_dynsym,
    )?;
    jni::verify(&decoded_plan, uses_calls, &dex_classes, &android_dynsym)?;
    // Native-view P9 isolation / presence check (LLP 1024).
    let uses_native_views = local_views || exact_core_link::plan_uses_native_views(&decoded_plan);
    if let Some(expected_nv) = options.expect_native_views {
        reject_if!(uses_native_views != expected_nv =>
            "plan native-view usage ({uses_native_views}) disagrees with verify-hybrid expectation ({expected_nv})");
    }
    const OVERFLOW_INDEX: &str = "exact.android.SceneOverflowIndex";
    let overflow = uses_native_views || exact_core_link::plan_uses_android_overflow(&decoded_plan);
    reject_if!(overflow && !dex_classes.contains(OVERFLOW_INDEX) =>
        "Scrolling or native views require DEX class {OVERFLOW_INDEX}");
    let nv_required_classes = [
        NATIVE_VIEW_HOST_CLASS,
        NATIVE_VIEW_MODULE_CLASS,
        NATIVE_VIEW_INSTANCE_CLASS,
        NATIVE_VIEW_EVENTS_CLASS,
        NATIVE_VIEW_CONTAINER_CLASS,
        "exact.android.ExactModuleEntry",
        NATIVE_VIEW_ENTRY_CLASS,
    ];
    let mut symbols = android_dynsym.lines().filter_map(parse_nm_symbol_line);
    if uses_native_views {
        for required in nv_required_classes {
            reject_if!(!dex_classes.contains(required) =>
                "native-view APK DEX is missing {required}");
        }
        reject_if!(!symbols.any(exports(NATIVE_VIEW_CAPABILITY_SYMBOL)) =>
            "native-view {HYBRID_LIB} is missing dynamic export {NATIVE_VIEW_CAPABILITY_SYMBOL}; rebuild with --cfg exact_native_views");
    } else {
        let leaked = dex_classes.iter().find(|c| {
            let outer = c.split_once('$').map_or(c.as_str(), |(name, _)| name);
            match outer {
                OVERFLOW_INDEX | "exact.android.SceneOverflowKt" => !overflow,
                // Call-only Kotlin libraries share the module API with native views.
                NATIVE_VIEW_MODULE_CLASS
                | NATIVE_VIEW_INSTANCE_CLASS
                | NATIVE_VIEW_EVENTS_CLASS
                | "exact.android.ExactModuleEntry"
                | "exact.android.ExactModuleContext"
                | "exact.android.ExactTicket"
                | "exact.android.ExactFrameTick"
                | "exact.android.ExactNativeFactory"
                | "exact.android.ExactNativeApiKt" => !uses_calls,
                NATIVE_VIEW_HOST_CLASS
                | NATIVE_VIEW_CONTAINER_CLASS
                | NATIVE_VIEW_ENTRY_CLASS
                | "exact.android.ExactNativeViewHostStubKt"
                | "exact.android.ExactNativeViewHostKt"
                | "exact.android.ExactNativeViewWireKt"
                | "exact.android.NativeViewGeometryKt"
                | "exact.android.NativeViewBackdropKt"
                | "exact.android.NativeViewSpec"
                | "exact.android.SharedNativeModuleState"
                | "exact.android.NativeViewProjection"
                | "exact.android.ParsedNativeViewTail"
                | "exact.android.NativeAffine2D"
                | "exact.android.NativeContainerAxMode"
                | "exact.android.BackdropClipOutScratch"
                | "exact.android.SceneOverflowStubKt"
                | "exact.android.OcclusionSyncCache"
                | "exact.android.OcclusionSyncCacheKt" => true,
                _ => false,
            }
        });
        if let Some(leaked) = leaked {
            bail!(
                "non-native-view APK DEX leaked {leaked} (violates P9 zero-native-view isolation)"
            );
        }
        if let Some((_, leaked_sym)) =
            symbols.find(|(_, sym)| sym.starts_with("Java_exact_android_ExactNativeViewHost_"))
        {
            bail!(
                "non-native-view {HYBRID_LIB} leaked dynamic symbol {leaked_sym} (violates P9 zero-native-view isolation)"
            );
        }
    }
    if unstripped_has_views.is_some_and(|present| present != uses_native_views) {
        let error = if uses_native_views {
            "native-view libexact_android.so is missing exact_android::native_views symbols; rebuild with --cfg exact_native_views"
        } else {
            "non-native-view libexact_android.so leaked exact_android::native_views symbols (violates P9 zero-native-view isolation)"
        };
        return Err(error.into());
    }

    if let Some(source) = &expected.world {
        let world = &source.spec.stem;
        let package = &source.spec.package;
        let surf = payload(SURFACE_LIB)
            .ok_or_else(|| format!("world app {world:?} is missing {SURFACE_LIB}"))?;
        let surf_dyn = tools.needed(SURFACE_LIB, surf)?;
        check_platform_needed(SURFACE_LIB, &surf_dyn)?;
        let raw_name = payload(WORLD_NAME_ASSET)
            .ok_or_else(|| format!("world app {world:?} is missing {WORLD_NAME_ASSET}"))?;
        let actual_world = std::str::from_utf8(raw_name)
            .map_err(|_| format!("{WORLD_NAME_ASSET} is not valid UTF-8"))?
            .trim();
        reject_if!(actual_world != world =>
            "{WORLD_NAME_ASSET} contains {actual_world:?}, expected {world:?}");
        let (shader_name, shader_bytes) =
            shader_entry.ok_or_else(|| format!("{package} is missing assets/{world}.shaders"))?;
        game::shader_bundle(shader_name, shader_bytes).map_err(|e| format!("{package}: {e}"))?;
        reject_if!((source.baker == Baker::Assets) != asset_entry.is_some() =>
            "{package}: assets/{world}.assets must match [package.metadata.exact.world].assets");
        if let Some((asset_name, asset_bytes)) = asset_entry {
            game::asset_bundle(asset_name, asset_bytes)?;
        }
        tools
            .verify_shader_bundle(source, shader_name, shader_bytes, asset_entry)
            .map_err(|e| format!("{package}: {e}"))?;
        reject_if!(!dex_classes.contains(WORLD_SURFACE_CLASS) =>
            "world app {world:?} DEX is missing {WORLD_SURFACE_CLASS}");
    } else if let Some(leaked) = [WORLD_SURFACE_CLASS, WORLD_GLYPHS_CLASS]
        .into_iter()
        .find(defined)
    {
        bail!("non-world APK DEX leaked {leaked} (violates P9 zero-world isolation)");
    }

    // Cryptographic signature, alignment, badging, extractNativeLibs, and cleartext policy.
    let (badge, tree) = tools.inspect()?;
    launchable(
        &badge,
        &expected.package,
        expected.min_sdk,
        TARGET_SDK,
        HYBRID_ACTIVITY,
    )?;
    native_extraction(&tree)?;
    check_cleartext(&tree, expected.allow_cleartext)?;
    crate::activity::verify_orientation(&tree, HYBRID_ACTIVITY, options.app_dir.as_deref())?;
    protocol::verify(&tree, HYBRID_ACTIVITY, routes, document)?;

    let accounted = sizes.android_library
        + sizes.surface_library
        + sizes.dex
        + sizes.resources
        + sizes.plan
        + sizes.shaders
        + sizes.signature;
    sizes.zip_overhead = sizes.apk.checked_sub(accounted).ok_or(INVALID_ZIP)?;
    Ok(sizes)
}

fn validate_vectors_bin(bytes: &[u8]) -> Result<()> {
    let mut input = bytes;
    let truncated = || format!("{HYBRID_VECTORS} is truncated");
    let count = verify::take_word(&mut input).ok_or_else(truncated)?;
    reject_if!(count == 0 => "{HYBRID_VECTORS} has zero records (violates P9)");
    let mut sites = HashSet::new();
    for _ in 0..count {
        let site = verify::take_word(&mut input).ok_or_else(truncated)?;
        let len = verify::take_word(&mut input).ok_or_else(truncated)?;
        if len == 0 {
            let alias = verify::take_word(&mut input)
                .ok_or_else(|| format!("{HYBRID_VECTORS} alias is truncated"))?;
            reject_if!(!sites.contains(&alias) =>
                "{HYBRID_VECTORS} has unresolved alias {site} -> {alias}");
        } else if input.split_off(..len as usize).is_none() {
            bail!("{HYBRID_VECTORS} record is truncated");
        }
        reject_if!(!sites.insert(site) => "duplicate site {site} in {HYBRID_VECTORS}");
    }
    reject_if!(!input.is_empty() => "{HYBRID_VECTORS} has trailing bytes");
    Ok(())
}
