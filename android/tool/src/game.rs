//! The game package (LLP 1183.014 N1, N11, N13): `ExactSurfaceActivity` over
//! `libexact_surface.so`, which registers Drift and Grey Box, with each game's baked Vulkan
//! bundle as its asset. It shares the SDK steps with Hello and nothing of Hello's inputs.

use crate::activity::compile_classes;
use crate::build::{cargo, development_key, io, output_directory, resolve, sign_with};
use crate::sdk::{run, Sdk, RUST_TARGET};
use crate::verify::{
    attribute, directory, elf, inspect, launchable, native_extraction, take_word, ApkTools,
};
use crate::{Result, PAGE};
use std::collections::HashSet;
use std::ffi::OsString;
use std::{env, fs, path::Path, path::PathBuf, process::Command};

const PACKAGE: &str = "com.exact.game";
const ACTIVITY: &str = "dev.exact.shell.ExactSurfaceActivity";
const ACTIVITY_SOURCE: &str = "android/shell/java/dev/exact/shell/ExactSurfaceActivity.java";
pub(crate) const GAME_MANIFEST: &str = "game/Cargo.toml";
const APK: &str = "game.apk";
/// The least API of the game host and the API it targets (N12).
const MIN_SDK: u32 = 33;
const GAME_TARGET_SDK: u32 = 35;
/// Names the game's development keystore; unset, it is kept in the user's cache.
const KEYSTORE: &str = "EXACT_ANDROID_GAME_KEYSTORE";
/// The kept key's validity: updates install over the game for as long as it is the signer.
const KEY_DAYS: &str = "10000";
const LIBRARY: &str = "lib/arm64-v8a/libexact_surface.so";
/// One bundle for each game `libexact_surface.so` registers, opened as `<game>.shaders`.
const SHADERS: [&str; 2] = ["assets/drift.shaders", "assets/greybox.shaders"];
/// The libraries the platform provides; the package carries no other.
const PLATFORM: [&str; 7] = [
    "libaaudio.so",
    "libandroid.so",
    "libc.so",
    "libdl.so",
    "liblog.so",
    "libm.so",
    "libvulkan.so",
];
const CONFIGURATION: &str = "mcc|mnc|locale|touchscreen|keyboard|keyboardHidden|navigation|\
screenLayout|fontScale|uiMode|orientation|density|screenSize|smallestScreenSize|layoutDirection|\
colorMode|fontWeightAdjustment|grammaticalGender";

/// The bytes of a signed game package, by part; `shaders` follows the order of the bundles.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GameSizes {
    pub apk: u64,
    pub library: u64,
    pub dex: u64,
    pub resources: u64,
    pub shaders: [u64; 2],
    pub signature: u64,
    pub zip_overhead: u64,
}

/// The game package's manifest: the shell's Activity, launched and exported, on a device with
/// Vulkan 1.1, held in the display's natural orientation, handling every configuration change,
/// with no permission.
pub(crate) fn manifest() -> String {
    format!(
        r#"<manifest xmlns:android="http://schemas.android.com/apk/res/android" package="{PACKAGE}" android:versionCode="1" android:versionName="1">
    <uses-sdk android:minSdkVersion="{MIN_SDK}" android:targetSdkVersion="{GAME_TARGET_SDK}" />
    <uses-feature android:name="android.hardware.vulkan.version" android:version="0x401000" android:required="true" />
    <application android:label="@string/app_name" android:extractNativeLibs="false">
        <activity android:name="{ACTIVITY}" android:exported="true" android:configChanges="{CONFIGURATION}" android:screenOrientation="nosensor" android:theme="@android:style/Theme.DeviceDefault.NoActionBar">
            <intent-filter>
                <action android:name="android.intent.action.MAIN" />
                <category android:name="android.intent.category.LAUNCHER" />
            </intent-filter>
        </activity>
    </application>
</manifest>
"#
    )
}

/// Builds the signed game package `game.apk` in `directory`, signed with the game's kept
/// development key (`keystore_path`).
pub fn build_game(directory: &Path) -> Result<GameSizes> {
    let keystore = keystore_path(
        env::var_os(KEYSTORE),
        env::home_dir(),
        env::var_os("XDG_CACHE_HOME"),
    )?;
    build_game_with_key(directory, &keystore)
}

/// Builds `game.apk` in `directory`, signed with the key in `keystore`, which `keytool` makes
/// there once if it is absent. The keystore stays outside the checkout and is not the package.
pub fn build_game_with_key(directory: &Path, keystore: &Path) -> Result<GameSizes> {
    let workspace = crate::workspace()?;
    let directory = output_directory(&workspace, directory)?;
    not_the_package(keystore, &directory.join(APK))?;
    let sdk = Sdk::resolve(&workspace, false)?;
    let stage = crate::build::apk_stage(&directory)?;
    let stage = stage.path();
    let source = workspace.join(ACTIVITY_SOURCE);
    compile_classes(&sdk, stage, "Exact", &manifest(), &[], &[source], MIN_SDK)?;
    run(
        bake(&workspace, &sdk).arg(stage.join("assets")),
        "bake the games' Vulkan bundles",
    )?;
    link_surface(&workspace, &sdk, stage)?;
    let keystore = game_key(&sdk, &workspace, keystore)?;
    let signed = sign_with(
        &sdk,
        stage,
        &[&["classes.dex", LIBRARY][..], &SHADERS].concat(),
        &keystore,
    )?;
    let sizes = verify_signed(&sdk, &workspace, &signed)?;
    io(
        fs::rename(signed, directory.join(APK)),
        "publish verified game APK",
    )?;
    Ok(sizes)
}

/// Verifies a signed game package with the SDK's tools.
pub fn verify_game_apk(apk: &Path) -> Result<GameSizes> {
    let workspace = crate::workspace()?;
    verify_signed(&Sdk::resolve(&workspace, false)?, &workspace, apk)
}

/// The SHA-256 digest of the certificate `apksigner` reports for a signed package's one signer.
pub fn game_signer(apk: &Path) -> Result<String> {
    let sdk = Sdk::resolve(&crate::workspace()?, false)?;
    let certificates = run(
        sdk.command(&sdk.apksigner)
            .args(["verify", "--print-certs"])
            .arg(apk),
        "read the game APK's signer certificate",
    )?;
    signer(&certificates)
}

/// The one certificate digest `apksigner verify --print-certs` reports, however it names the
/// signer (`V3.0 Signer:`, `Signer #1`, or by its SDK range).
pub(crate) fn signer(certificates: &str) -> Result<String> {
    let mut digests: Vec<_> = certificates
        .lines()
        .filter_map(|line| line.split_once("certificate SHA-256 digest: "))
        .filter(|(signer, _)| signer.contains("Signer"))
        .map(|(_, digest)| digest.trim())
        .collect();
    digests.sort_unstable();
    digests.dedup();
    match digests.as_slice() {
        [digest] => Ok(digest.to_string()),
        _ => Err(format!(
            "the game APK must name one signer certificate; sign it with apksigner: {certificates}"
        )),
    }
}

/// Decodes each bundle at `paths`, named `<game>.shaders`, as the host registers it: its key
/// table must be the game's and its Vulkan manifest's framing, order and seals must hold.
pub fn verify_bundles(paths: &[PathBuf]) -> Result<()> {
    let workspace = crate::workspace()?;
    verify_bundles_with(&workspace, &Sdk::resolve(&workspace, false)?, paths)
}

pub(crate) fn verify_bundles_with(workspace: &Path, sdk: &Sdk, paths: &[PathBuf]) -> Result<()> {
    run(
        bake(workspace, sdk).arg("--verify").args(paths),
        "decode the games' Vulkan bundles as the host registers them",
    )
    .map(drop)
}

fn bake(workspace: &Path, sdk: &Sdk) -> Command {
    let mut command = cargo(workspace, sdk);
    command
        .args(["run", "--locked", "--manifest-path", GAME_MANIFEST])
        .args([
            "-p",
            "exact-game-android",
            "--example",
            "bake_shaders",
            "--",
        ]);
    command
}

/// The keystore named by `EXACT_ANDROID_GAME_KEYSTORE`, else one in the user's cache.
pub(crate) fn keystore_path(
    given: Option<OsString>,
    home: Option<PathBuf>,
    cache: Option<OsString>,
) -> Result<PathBuf> {
    if let Some(given) = given.filter(|given| !given.is_empty()) {
        return Ok(given.into());
    }
    let missing = || format!("no home directory for the game's development key; set {KEYSTORE}");
    let cache = match cache.map(PathBuf::from).filter(|cache| cache.is_absolute()) {
        Some(cache) if !cfg!(target_os = "macos") => cache,
        _ if cfg!(target_os = "macos") => home.ok_or_else(missing)?.join("Library/Caches"),
        _ => home.ok_or_else(missing)?.join(".cache"),
    };
    Ok(cache.join("exact/android/game-development.p12"))
}

/// Makes the game's development key at `keystore` once, outside the checkout, so every build
/// signs as the last and `adb install -r` keeps the game's saves (N13). Gives its absolute path.
fn game_key(sdk: &Sdk, workspace: &Path, keystore: &Path) -> Result<PathBuf> {
    let keystore = io(std::path::absolute(keystore), "resolve the game's keystore")?;
    let (Some(parent), Some(_)) = (keystore.parent(), keystore.file_name()) else {
        bail!("name a keystore file in {KEYSTORE}");
    };
    io(
        fs::create_dir_all(parent),
        "create the game's keystore directory",
    )?;
    if io(parent.canonicalize(), "resolve the game's keystore")?.starts_with(workspace) {
        bail!(
            "the game's keystore {} is inside the checkout; set {KEYSTORE} outside it",
            keystore.display()
        );
    }
    if keystore.is_file() {
        return Ok(keystore);
    }
    keep_key(&keystore, |key| development_key(sdk, key, KEY_DAYS))
}

/// Refuses a keystore that resolves, through links, `..`, or ASCII case on the final name, to
/// the package `apk` publishes over, before any key is made there.
pub(crate) fn not_the_package(keystore: &Path, apk: &Path) -> Result<()> {
    let step = "resolve the game's keystore";
    let (key, out) = (resolve(keystore, step)?, resolve(apk, step)?);
    let same_name = key
        .file_name()
        .zip(out.file_name())
        .is_some_and(|(a, b)| a.eq_ignore_ascii_case(b));
    if key == out || (key.parent() == out.parent() && same_name) {
        bail!(
            "the game's keystore {} is the game APK it signs; set {KEYSTORE} to another file",
            keystore.display()
        );
    }
    Ok(())
}

#[cfg(windows)]
fn keep_key(_: &Path, _: impl FnOnce(&Path) -> Result<()>) -> Result<PathBuf> {
    Err("Creating a persistent game key requires a Unix build host.".into())
}

/// Makes a key with `make` in an owner-only directory beside `keystore`, leaves it readable and
/// writable by its owner alone, and links it as `keystore`.
#[cfg(unix)]
pub(crate) fn keep_key(keystore: &Path, make: impl FnOnce(&Path) -> Result<()>) -> Result<PathBuf> {
    use std::{fs::Permissions, os::unix::fs::PermissionsExt};
    let made = io(
        tempfile::Builder::new()
            .permissions(Permissions::from_mode(0o700))
            .tempdir_in(keystore.parent().unwrap_or(Path::new("."))),
        "stage the game's development key",
    )?;
    let key = made.path().join("development.p12");
    make(&key)?;
    io(
        fs::set_permissions(&key, Permissions::from_mode(0o600)),
        "restrict the game's development key to its owner",
    )?;
    // A link refuses an existing keystore, so a concurrent build's key is kept, not replaced.
    match fs::hard_link(&key, keystore) {
        Err(error) if error.kind() != std::io::ErrorKind::AlreadyExists => {
            Err(format!("keep the game's development key: {error}"))
        }
        _ => Ok(keystore.to_path_buf()),
    }
}

fn verify_signed(sdk: &Sdk, workspace: &Path, apk: &Path) -> Result<GameSizes> {
    let bytes = io(fs::read(apk), "read signed game APK")?;
    let scratch = io(tempfile::tempdir(), "create game APK scratch directory")?;
    let tools = ApkTools {
        sdk,
        workspace,
        apk,
        scratch,
    };
    verify_game(&bytes, &tools)
}

/// What the SDK's tools read of a signed game package and of the entries it stores.
pub(crate) trait Tools {
    /// The package's alignment and signature checked, its badging and manifest tree.
    fn inspect(&self) -> Result<(String, String)>;
    /// The stored library's exports and dynamic section, as `llvm-nm` and `llvm-readelf` print.
    fn links(&self, library: &[u8]) -> Result<(String, String)>;
    /// Each stored bundle, by entry name, decoded as the host registers it.
    fn bundles(&self, shaders: [(&str, &[u8]); 2]) -> Result<()>;
}

impl Tools for ApkTools<'_, &Path> {
    fn inspect(&self) -> Result<(String, String)> {
        inspect(self.sdk, self.apk)
    }

    fn links(&self, library: &[u8]) -> Result<(String, String)> {
        let library = self.extract(LIBRARY, library, "extract a game APK entry")?;
        let exports = self
            .sdk
            .dynamic_exports(&library, "read libexact_surface.so exports")?;
        let dynamic = self
            .sdk
            .dynamic_section(&library, "read libexact_surface.so dynamic section")?;
        Ok((exports, dynamic))
    }

    fn bundles(&self, shaders: [(&str, &[u8]); 2]) -> Result<()> {
        let paths = shaders
            .into_iter()
            .map(|(name, bytes)| self.extract(name, bytes, "extract a game APK entry"))
            .collect::<Result<Vec<_>>>()?;
        verify_bundles_with(self.workspace, self.sdk, &paths)
    }
}

/// Links `libexact_surface.so` for the game host's least API with 16 KiB load segments and no
/// unresolved symbol, and strips it into the stage.
fn link_surface(workspace: &Path, sdk: &Sdk, stage: &Path) -> Result<()> {
    let clang = sdk
        .clang
        .with_file_name(format!("{RUST_TARGET}{MIN_SDK}-clang"));
    let flags = [
        format!("-Clink-arg=-Wl,-z,max-page-size={PAGE}"),
        "-Clink-arg=-Wl,--no-undefined".into(),
        "--cfg=exact_baked_shaders".into(),
    ];
    let messages = run(
        cargo(workspace, sdk)
            .env("CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER", &clang)
            .env("CC_aarch64_linux_android", &clang)
            .env("AR_aarch64_linux_android", &sdk.ar)
            .env("CARGO_ENCODED_RUSTFLAGS", flags.join("\x1f"))
            .args(["build", "--message-format=json", "--locked", "--release"])
            .args(["--target", RUST_TARGET, "--manifest-path", GAME_MANIFEST])
            .args(["-p", "exact-game-android-surface", "--lib"]),
        "link libexact_surface.so",
    )?;
    crate::build::strip_library(sdk, &surface_artifact(&messages)?, &stage.join(LIBRARY))
}

fn surface_artifact(messages: &str) -> Result<PathBuf> {
    let mut found = Vec::new();
    for row in messages
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok())
    {
        found.extend(
            crate::build::artifact_paths(&row, "exact_surface", None)
                .filter(|file| file.file_name() == Some("libexact_surface.so".as_ref()))
                .map(Path::to_owned),
        );
    }
    crate::build::only(
        found,
        "Cargo did not report one libexact_surface.so; build exact-game-android-surface for Android",
    )
}

/// The library exports only the loader's entry, which registers the shell's natives, and
/// needs only libraries the platform provides.
pub(crate) fn surface_links(exports: &str, dynamic: &str) -> Result<()> {
    let exported: Vec<_> = crate::verify::export_names(exports).collect();
    reject_if!(exported != ["JNI_OnLoad"] =>
        "{LIBRARY} exports {exported:?}; expected only JNI_OnLoad");
    check_platform_needed(LIBRARY, dynamic)
}

pub(crate) fn check_platform_needed(entry: &str, dynamic: &str) -> Result<()> {
    let mut needed = dynamic
        .lines()
        .filter(|line| line.contains("(NEEDED)"))
        .filter_map(|line| line.split_once("Shared library: [")?.1.strip_suffix(']'))
        .peekable();
    reject_if!(needed.peek().is_none() => "{entry} names no needed library");
    if let Some(name) = needed.find(|name| !PLATFORM.contains(name)) {
        bail!("{entry} needs {name}. Link it statically because Android does not provide it.");
    }
    Ok(())
}

/// Checks a signed game package: its entries and each bundle's framing, its library's load
/// segments and the class it defines, `inspect`'s badging and manifest tree, then what the
/// library links and how each bundle decodes, read from the stored entries themselves.
pub(crate) fn verify_game(bytes: &[u8], tools: &impl Tools) -> Result<GameSizes> {
    let (sizes, library, shaders) = measure(bytes)?;
    let (badge, tree) = tools.inspect()?;
    launchable(&badge, PACKAGE, MIN_SDK, GAME_TARGET_SDK, ACTIVITY)?;
    if let Some(line) = badge
        .lines()
        .find(|line| line.starts_with("uses-permission"))
    {
        bail!("the game package asks {line}; it needs no permission");
    }
    native_extraction(&tree)?;
    // The display's natural orientation, whatever the sensor or the rotation lock says, as
    // `nosensor` (5): the executor presents only at the identity transform until it turns
    // the picture itself, and a turned phone's picture stops (LLP 1183.014 N7, LLP 1187.001
    // B3, V5). The pinned aapt2 indents the application's children ten spaces.
    let activity = "          E: activity ";
    reject_if!(attribute(&tree, activity, "screenOrientation(0x0101001e)") != Some(vec!["5"]) =>
        "the game's Activity must ask android:screenOrientation=\"nosensor\", the display's natural orientation, which the executor presents at; rebuild the manifest");
    let (exports, dynamic) = tools.links(library)?;
    surface_links(&exports, &dynamic)?;
    tools.bundles([(SHADERS[0], shaders[0]), (SHADERS[1], shaders[1])])?;
    Ok(sizes)
}

/// The package's sizes, its stored library and its stored bundles in `SHADERS`' order.
type Measured<'a> = (GameSizes, &'a [u8], [&'a [u8]; 2]);

fn measure(bytes: &[u8]) -> Result<Measured<'_>> {
    let invalid = "game APK ZIP directory is malformed; rebuild the game APK";
    let dir = directory(bytes).ok_or(invalid)?;
    let block = dir
        .signature(bytes)
        .ok_or("game APK signature block is missing or malformed; sign it with apksigner")?;
    let mut sizes = GameSizes {
        apk: bytes.len() as u64,
        signature: block as u64,
        ..GameSizes::default()
    };
    let mut entries = std::collections::HashMap::with_capacity(dir.count);
    for entry in dir.entries(bytes, Some((block, invalid)), invalid) {
        let entry = entry?;
        reject_if!(entries.insert(entry.name, entry.data).is_some() =>
            "duplicate game APK entry {}", entry.name);
        let len = entry.data.len() as u64;
        let shader = SHADERS.iter().position(|asset| *asset == entry.name);
        reject_if!(entry.method != 0 && (entry.name == LIBRARY || shader.is_some()) =>
            "{} must be stored; pack it with zip -0", entry.name);
        match entry.name {
            LIBRARY => {
                elf(entry.data).map_err(|why| format!("{LIBRARY}: {why}"))?;
                sizes.library = len;
            }
            name if let Some(index) = shader => {
                shader_bundle(name, entry.data)?;
                sizes.shaders[index] = len;
            }
            "classes.dex" => {
                defines(entry.data, ACTIVITY)?;
                sizes.dex = len;
            }
            "AndroidManifest.xml" => sizes.resources += len,
            "resources.arsc" if entry.method == 0 => sizes.resources += len,
            name => bail!("unexpected game APK entry {name}; rebuild the game APK"),
        }
    }
    let required = |name: &str| {
        entries
            .get(name)
            .copied()
            .ok_or_else(|| format!("the game APK has no {name}; rebuild the game APK"))
    };
    required("AndroidManifest.xml")?;
    required("resources.arsc")?;
    required("classes.dex")?;
    let library = required(LIBRARY)?;
    let shaders = [required(SHADERS[0])?, required(SHADERS[1])?];
    let parts = sizes.library + sizes.dex + sizes.resources + sizes.signature;
    sizes.zip_overhead = (sizes.apk)
        .checked_sub(parts + sizes.shaders.iter().sum::<u64>())
        .ok_or(invalid)?;
    Ok((sizes, library, shaders))
}

/// A game's bundle is its shader key table (`EXGSKEY1`, its rows), then the Vulkan manifest
/// (`EXVKMNF1`, the shader ABI, a count of entries and the entries) the executor registers.
/// The entries' seals are the host's to decode (`verify_bundles`).
pub(crate) fn shader_bundle(name: &str, bytes: &[u8]) -> Result<()> {
    fn wide(at: &mut &[u8]) -> Option<usize> {
        usize::try_from(u64::from_le_bytes(at.split_off(..8)?.try_into().ok()?)).ok()
    }
    fn framed(mut at: &[u8]) -> Option<()> {
        at = at.strip_prefix(b"EXGSKEY1")?;
        let rows = take_word(&mut at)? as usize;
        for _ in 0..rows {
            let name = take_word(&mut at)? as usize;
            at.split_off(..name)?;
            let words = take_word(&mut at)? as usize;
            at.split_off(..words.checked_mul(4)?.checked_add(40)?)?;
        }
        at = at.strip_prefix(b"EXVKMNF1")?;
        let abi = wide(&mut at)?;
        at.split_off(..abi)?;
        let entries = wide(&mut at)?;
        (rows > 0 && abi > 0 && entries > 0 && !at.is_empty()).then_some(())
    }
    framed(bytes).ok_or_else(|| format!(
        "{name} is not a baked Vulkan bundle (a shader key table, then a Vulkan manifest); rebake it"
    ))
}

/// Minimal wire-framing check for a world's optional baked multi-family asset
/// bundle (`EXASBND1`, LLP 1226.001 D3).
pub(crate) fn asset_bundle(name: &str, bytes: &[u8]) -> Result<()> {
    if bytes.len() >= 13 && bytes.starts_with(b"EXASBND1") && bytes[8] > 0 {
        Ok(())
    } else {
        Err(format!(
            "{name} is not a valid EXASBND1 multi-family asset bundle; rebake it"
        ))
    }
}

/// Validate `dex`'s header (`035`..=`041`) and class-definition tables, inserting defined
/// dot-separated class names (e.g. `"exact.android.ExactModule"`) into `out`.
/// Fails closed (`Err`) on unsupported DEX versions, invalid headers, undeclared trailing bytes,
/// out-of-range table extents, header-pointing string offsets, invalid indices, non-canonical
/// MUTF-8/ULEB128 string lengths, malformed class descriptors, or duplicate class definitions
/// (`P13`).
pub(crate) fn collect_dex_classes(dex: &[u8], out: &mut HashSet<String>) -> Result<()> {
    reject_if!(dex.len() < 0x70 || &dex[..4] != b"dex\n" || dex[7] != 0 =>
        "malformed DEX: invalid magic or header shorter than 112 bytes");
    let version = &dex[4..7];
    reject_if!(!matches!(version, b"035" | b"037" | b"038" | b"039" | b"040" | b"041") =>
        "malformed DEX: unsupported version {:?}", String::from_utf8_lossy(version));
    let word = |at: usize| -> Result<usize> {
        let end = at.checked_add(4).ok_or("malformed DEX: offset overflow")?;
        let bytes = dex.get(at..end).ok_or("malformed DEX: truncated word")?;
        usize::try_from(u32::from_le_bytes(bytes.try_into().unwrap()))
            .map_err(|_| "malformed DEX: offset exceeds usize".into())
    };
    let header_size = word(0x24)?;
    let expected_header = if version == b"041" { 0x78 } else { 0x70 };
    reject_if!(header_size != expected_header =>
        "malformed DEX: header_size {header_size:#x} != expected {expected_header:#x}");
    let file_size = word(0x20)?;
    reject_if!(file_size < header_size || file_size != dex.len() =>
        "malformed DEX: header file_size {file_size} != actual {} (min {header_size})", dex.len());
    if version == b"041" {
        let container_size = word(0x70)?;
        let header_offset = word(0x74)?;
        reject_if!(container_size != file_size || header_offset != 0 =>
            "malformed DEX: unsupported DEX 041 container (container_size={container_size}, header_offset={header_offset}, file_size={file_size})");
    }
    let endian_tag = word(0x28)?;
    reject_if!(endian_tag != 0x1234_5678 =>
        "malformed DEX: unsupported endian_tag {endian_tag:#x}");
    let check_table = |size_at: usize, width: usize, name: &str| -> Result<(usize, usize)> {
        let count = word(size_at)?;
        let off = word(size_at + 4)?;
        if count == 0 {
            return Ok((0, off));
        }
        let span = count
            .checked_mul(width)
            .ok_or_else(|| format!("malformed DEX: {name} table size overflow"))?;
        let end = off
            .checked_add(span)
            .ok_or_else(|| format!("malformed DEX: {name} table end overflow"))?;
        reject_if!(off < header_size || end > dex.len() =>
            "malformed DEX: {name} table ({off}..{end}) exceeds DEX size {}", dex.len());
        Ok((count, off))
    };
    let (str_count, str_off) = check_table(0x38, 4, "string_ids")?;
    let (type_count, type_off) = check_table(0x40, 4, "type_ids")?;
    let (def_count, def_off) = check_table(0x60, 32, "class_defs")?;

    fn decode_3(raw: &mut &[u8]) -> Result<u32> {
        let [a @ 0xe0..=0xef, b @ 0x80..=0xbf, c @ 0x80..=0xbf, rest @ ..] = *raw else {
            return Err("malformed DEX: invalid 3-byte MUTF-8 sequence".into());
        };
        reject_if!(*a == 0xe0 && *b < 0xa0 => "malformed DEX: overlong 3-byte MUTF-8 sequence");
        *raw = rest;
        Ok((u32::from(a & 15) << 12) | (u32::from(b & 63) << 6) | u32::from(c & 63))
    }

    for def in 0..def_count {
        let class_idx = word(def_off + def * 32)?;
        reject_if!(class_idx >= type_count =>
            "malformed DEX: class_def[{def}] class_idx {class_idx} >= type_ids_size {type_count}");
        let desc_idx = word(type_off + class_idx * 4)?;
        reject_if!(desc_idx >= str_count =>
            "malformed DEX: type_id[{class_idx}] descriptor_idx {desc_idx} >= string_ids_size {str_count}");
        let mut at = word(str_off + desc_idx * 4)?;
        reject_if!(at < header_size || at >= dex.len() =>
            "malformed DEX: string_data_off {at:#x} out of data bounds");
        let mut utf16_len = 0usize;
        let mut shift = 0u32;
        loop {
            let byte = *dex
                .get(at)
                .ok_or("malformed DEX: string_data_off out of bounds")?;
            at += 1;
            reject_if!(shift == 28 && (byte & 0xF0) != 0 =>
                "malformed DEX: ULEB128 string length overflow");
            utf16_len |= usize::from(byte & 0x7F) << shift;
            if byte & 0x80 == 0 {
                reject_if!(shift > 0 && byte == 0 =>
                    "malformed DEX: non-canonical overlong ULEB128 string length");
                break;
            }
            shift += 7;
            reject_if!(shift >= 35 => "malformed DEX: unterminated ULEB128 string length");
        }
        let rest = dex
            .get(at..)
            .ok_or("malformed DEX: string_data missing payload")?;
        let nul = rest
            .iter()
            .position(|&b| b == 0)
            .ok_or("malformed DEX: string_data missing NUL terminator")?;
        let mut raw = &rest[..nul];
        let mut desc = String::with_capacity(raw.len());
        let mut units = 0;
        while let Some(&lead) = raw.first() {
            let scalar = match lead {
                0..=0x7f => {
                    raw = &raw[1..];
                    u32::from(lead)
                }
                0xc0..=0xdf => {
                    let [_, second @ 0x80..=0xbf, rest @ ..] = raw else {
                        return Err("malformed DEX: invalid 2-byte MUTF-8 sequence".into());
                    };
                    reject_if!(lead < 0xc2 && !(lead == 0xc0 && *second == 0x80) =>
                        "malformed DEX: overlong 2-byte MUTF-8 sequence");
                    raw = rest;
                    (u32::from(lead & 31) << 6) | u32::from(second & 63)
                }
                0xe0..=0xef => match decode_3(&mut raw)? {
                    hi @ 0xd800..=0xdbff => {
                        let lo = decode_3(&mut raw)?;
                        reject_if!(!(0xdc00..=0xdfff).contains(&lo) =>
                            "malformed DEX: unpaired high surrogate in MUTF-8");
                        0x10000 + ((hi - 0xd800) << 10) + (lo - 0xdc00)
                    }
                    0xdc00..=0xdfff => {
                        return Err("malformed DEX: unpaired low surrogate in MUTF-8".into())
                    }
                    value => value,
                },
                _ => return Err("malformed DEX: invalid MUTF-8 leading byte".into()),
            };
            let ch = char::from_u32(scalar).ok_or(if scalar > 0xffff {
                "malformed DEX: invalid surrogate pair"
            } else {
                "malformed DEX: invalid MUTF-8 scalar"
            })?;
            units += ch.len_utf16();
            desc.push(ch);
        }
        reject_if!(units != utf16_len =>
            "malformed DEX: string_data utf16_size {utf16_len} != decoded {units}");
        let inner = desc
            .strip_prefix('L')
            .and_then(|s| s.strip_suffix(';'))
            .filter(|s| {
                !s.is_empty()
                    && !s.starts_with('/')
                    && !s.ends_with('/')
                    && !s.contains("//")
                    && !s
                        .bytes()
                        .any(|b| b < 0x20 || b == b';' || b == b'[' || b == b'.')
            })
            .ok_or("malformed DEX: invalid class descriptor")?;
        let class_name = inner.replace('/', ".");
        reject_if!(!out.insert(class_name) =>
            "hybrid APK contains duplicate DEX class definitions; rebuild the APK");
    }
    Ok(())
}

/// Check the shell's Activity against every class definition and preserve malformed DEX errors.
pub(crate) fn defines(dex: &[u8], class: &str) -> Result<()> {
    let mut classes = HashSet::new();
    let reason = match collect_dex_classes(dex, &mut classes) {
        Ok(()) if classes.contains(class) => return Ok(()),
        Ok(()) => String::new(),
        Err(error) => format!(" ({error})"),
    };
    Err(format!(
        "classes.dex is not a DEX file that defines {class}{reason}; compile the shell's Activity into it"
    ))
}
