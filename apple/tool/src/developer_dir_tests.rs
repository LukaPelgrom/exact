use super::*;
use std::fs;

fn sdk_records(sdk: &Path) -> [PathBuf; 3] {
    [
        sdk.join("SDKSettings.json"),
        sdk.join("SDKSettings.plist"),
        sdk.join("System/Library/CoreServices/SystemVersion.plist"),
    ]
}

fn add_sdk(sdk: &Path) {
    for record in sdk_records(sdk) {
        fs::create_dir_all(record.parent().unwrap()).unwrap();
        fs::write(record, "").unwrap();
    }
}

#[test]
fn a_versioned_xcode_bundle_or_its_developer_directory_has_the_sdk() {
    let tmp = tempfile::tempdir().unwrap();
    let bundle = tmp.path().join("Xcode-Beta.app");
    let developer = bundle.join("Contents/Developer");
    let sdks = developer.join("Platforms/MacOSX.platform/Developer/SDKs");
    fs::create_dir_all(&sdks).unwrap();
    assert!(!has_sdk(&bundle, "MacOSX"));
    assert_eq!(mac_tools(bundle.clone()), None);
    let sdk = sdks.join("MacOSX.sdk");
    add_sdk(&sdk);
    let mut expected = sdk_records(&sdk).to_vec();
    let bin = developer.join("Toolchains/XcodeDefault.xctoolchain/usr/bin");
    expected.extend(["swiftc", "swift-frontend", "clang"].map(|file| bin.join(file)));
    for dir in [bundle, developer.clone()] {
        assert!(has_sdk(&dir, "MacOSX") && !has_sdk(&dir, "iPhoneOS"));
        assert_eq!(contents(dir.clone()), developer);
        assert_eq!(mac_tools(dir).unwrap(), expected);
    }
}

#[cfg(unix)]
#[test]
fn command_line_tools_are_identified_by_every_sdk_they_hold() {
    let tmp = tempfile::tempdir().unwrap();
    let tools = tmp.path().join("CommandLineTools");
    let sdk = |name: &str| tools.join("SDKs").join(name);
    let compilers = ["swiftc", "swift-frontend", "clang"];
    let compilers = compilers.map(|name| tools.join("usr/bin").join(name));
    let expected = |sdks: &[&str]| {
        let mut files: Vec<_> = sdks
            .iter()
            .flat_map(|name| sdk_records(&sdk(name)))
            .collect();
        files.extend(compilers.clone());
        files
    };
    assert_eq!(mac_tools(tools.clone()), None);
    add_sdk(&sdk("MacOSX26.5.sdk"));
    std::os::unix::fs::symlink("MacOSX26.5.sdk", sdk("MacOSX.sdk")).unwrap();
    std::os::unix::fs::symlink("removed.sdk", sdk("MacOSX15.sdk")).unwrap();
    let older = expected(&["MacOSX.sdk", "MacOSX26.5.sdk"]);
    assert_eq!(mac_tools(tools.clone()).unwrap(), older);
    // xcrun takes the newer SDK even while MacOSX.sdk names the older one.
    add_sdk(&sdk("MacOSX27.3.sdk"));
    let both = expected(&["MacOSX.sdk", "MacOSX26.5.sdk", "MacOSX27.3.sdk"]);
    assert_eq!(mac_tools(tools.clone()).unwrap(), both);
    fs::remove_dir_all(sdk("MacOSX27.3.sdk")).unwrap();
    assert_eq!(mac_tools(tools).unwrap(), older);
}

#[cfg(unix)]
#[test]
fn the_variable_then_the_xcode_select_link_choose_the_directory() {
    use Source::*;
    let tmp = tempfile::tempdir().unwrap();
    let (link, tools) = (tmp.path().join("link"), tmp.path().join("CommandLineTools"));
    let chosen = |variable: Option<&str>| select(variable.map(Into::into), &link);
    assert_eq!(chosen(None), (XCODE.into(), Default));
    // A dangling link still names the directory it selects.
    std::os::unix::fs::symlink(&tools, &link).unwrap();
    for variable in [None, Some("")] {
        let (dir, source) = chosen(variable);
        assert_eq!((dir.as_path(), source), (link.as_path(), XcodeSelect));
        assert_eq!(shown(dir, source), tools);
    }
    let (dir, source) = chosen(Some(link.to_str().unwrap()));
    assert_eq!(source, Environment);
    assert_eq!(shown(dir, source), link);
}
