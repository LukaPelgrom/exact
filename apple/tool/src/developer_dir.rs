//! The Apple developer directory that `xcrun` selects, found without starting a developer tool.
use std::ffi::OsString;
use std::path::{Path, PathBuf};

pub const XCODE: &str = "/Applications/Xcode.app";

/// What chose the developer directory. A non-empty `DEVELOPER_DIR` overrides
/// the `xcode-select` choice, as it does for `xcrun`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Environment,
    XcodeSelect,
    Default,
}

pub fn selected() -> (PathBuf, Source) {
    select(
        std::env::var_os("DEVELOPER_DIR"),
        Path::new("/var/db/xcode_select_link"),
    )
}

fn select(variable: Option<OsString>, link: &Path) -> (PathBuf, Source) {
    match variable.filter(|dir| !dir.is_empty()) {
        Some(dir) => (dir.into(), Source::Environment),
        None if link.is_symlink() => (link.into(), Source::XcodeSelect),
        None => (XCODE.into(), Source::Default),
    }
}

/// Names the xcode-select link by its target, as `xcode-select -p` does.
pub fn shown(dir: PathBuf, source: Source) -> PathBuf {
    match source {
        Source::XcodeSelect => std::fs::read_link(&dir).unwrap_or(dir),
        _ => dir,
    }
}

/// The directory that holds `Platforms` and `Toolchains`. A selection can also
/// name the Xcode bundle around it (xcode-select(1), ENVIRONMENT).
fn contents(dir: PathBuf) -> PathBuf {
    let inner = dir.join("Contents/Developer");
    if inner.is_dir() {
        inner
    } else {
        dir
    }
}

/// Files required for a Mac reload snapshot. `xcrun` can select a newer SDK
/// than the `MacOSX.sdk` link names. It selects by SDKSettings.plist and
/// reads the build number from SystemVersion.plist.
pub fn mac_tools(dir: PathBuf) -> Option<Vec<PathBuf>> {
    let developer = contents(dir);
    let (tools, sdks) = if developer.join("SDKs").is_dir() {
        ("usr/bin", "SDKs")
    } else {
        (
            "Toolchains/XcodeDefault.xctoolchain/usr/bin",
            "Platforms/MacOSX.platform/Developer/SDKs",
        )
    };
    let mut files = Vec::new();
    for entry in developer.join(sdks).read_dir().ok()? {
        let sdk = entry.ok()?.path();
        if sdk
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("sdk"))
            && sdk.try_exists().ok()?
        {
            files.extend([
                sdk.join("SDKSettings.json"),
                sdk.join("SDKSettings.plist"),
                sdk.join("System/Library/CoreServices/SystemVersion.plist"),
            ]);
        }
    }
    return_if!(files.is_empty() => None);
    files.sort();
    let tools = developer.join(tools);
    files.extend(["swiftc", "swift-frontend", "clang"].map(|name| tools.join(name)));
    Some(files)
}

/// Whether the selected Xcode has the SDK of `platform`, such as `MacOSX`.
/// Command Line Tools keeps its macOS SDK elsewhere and has no other.
pub fn has_sdk(dir: &Path, platform: &str) -> bool {
    contents(dir.into())
        .join(format!(
            "Platforms/{platform}.platform/Developer/SDKs/{platform}.sdk"
        ))
        .is_dir()
}

#[cfg(test)]
#[path = "developer_dir_tests.rs"]
mod tests;
