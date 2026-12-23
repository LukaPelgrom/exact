//! Android SDK discovery for build planning and APK packaging (LLP 1209.002 D1).
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

pub const TARGET_SDK: u32 = 36;
pub const NDK: &str = "27.1.12297006";

fn versions(dir: PathBuf, prefix: &'static str) -> impl Iterator<Item = (Vec<u32>, PathBuf)> {
    fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(move |entry| {
            let entry = entry.ok()?;
            let version = entry
                .file_name()
                .to_str()?
                .strip_prefix(prefix)?
                .split('.')
                .map(str::parse)
                .collect::<Result<Vec<_>, _>>()
                .ok()?;
            Some((version, entry.path()))
        })
}

/// Windows uses the pinned NDK. The hybrid shell builder selects the newest version.
pub fn hybrid_ndk() -> Option<PathBuf> {
    let dir = root()?.join("ndk");
    if cfg!(windows) {
        return Some(dir.join(NDK));
    }
    versions(dir, "").max().map(|(_, path)| path)
}

/// An explicit SDK location takes precedence over the platform installation directory.
pub fn root() -> Option<PathBuf> {
    ["ANDROID_HOME", "ANDROID_SDK_ROOT"]
        .into_iter()
        .find_map(|key| env::var_os(key).filter(|value| !value.is_empty()))
        .map(PathBuf::from)
        .or_else(default_root)
}

#[cfg(windows)]
fn default_root() -> Option<PathBuf> {
    env::var_os("LOCALAPPDATA")
        .filter(|p| !p.is_empty())
        .map(PathBuf::from)
        .or_else(|| env::home_dir().map(|home| home.join("AppData/Local")))
        .map(|local| local.join("Android/Sdk"))
}

#[cfg(not(windows))]
fn default_root() -> Option<PathBuf> {
    let path = if cfg!(target_os = "macos") {
        "Library/Android/sdk"
    } else {
        "Android/Sdk"
    };
    env::home_dir().map(|home| home.join(path))
}

/// Prefer the pinned platform. Hybrid products can also use a later installed platform.
pub fn resolve_platform_jar(sdk: &Path, allow_newer: bool) -> Result<PathBuf, String> {
    let exact = sdk.join(format!("platforms/android-{TARGET_SDK}/android.jar"));
    if exact.is_file() {
        return Ok(exact);
    }
    let missing = || {
        format!(
            "Android SDK platform {TARGET_SDK} is missing; run sdkmanager 'platforms;android-{TARGET_SDK}'"
        )
    };
    if !allow_newer {
        return Err(missing());
    }
    versions(sdk.join("platforms"), "android-")
        .filter(|(version, _)| version[0] >= TARGET_SDK)
        .filter_map(|(mut version, dir)| {
            while version.last() == Some(&0) {
                version.pop();
            }
            let jar = dir.join("android.jar");
            jar.is_file().then_some((version, jar))
        })
        .max()
        .map(|(_, jar)| jar)
        .ok_or_else(missing)
}
