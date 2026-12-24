use super::{manifest, Libraries, Pin, Requests};
use crate::native_views::{
    sdk_tests::{resource_app, run},
    stage_android_native_views,
};

#[test]
fn seeded_shared_maven_pins_name_both_import_chains_on_conflict() {
    let mut graph = Libraries::default();
    let pin = |version: &str, digest: &str| Pin {
        key: "example:Leaf".into(),
        version: Some(version.into()),
        digest: digest.into(),
        via: format!("example:Scan:1 -> example:Leaf:{version}"),
    };
    graph.merge("local/one", pin("1", "a")).unwrap();
    graph.merge("local/two", pin("1", "a")).unwrap();
    assert_eq!(graph.pins.len(), 1);
    for conflicting in [pin("2", "a"), pin("1", "b")] {
        let err = graph.merge("local/two", conflicting).unwrap_err();
        assert!(
            err.contains("local/one -> example:Scan:1 -> example:Leaf:1")
                && err.contains("local/two -> example:Scan:1 -> example:Leaf:"),
            "{err}"
        );
    }
}

/// Read the rule itself. Staging an app for each spelling costs a unit's whole processor bound.
#[test]
fn seeded_aar_minimum_preserves_decimal_spellings() {
    for (value, want) in [
        (" 29 ", None),
        ("00000000029", None),
        ("+29", None),
        ("2_9", None),
        (" 030 ", Some("requires API 30")),
        ("invalid", Some("literal API level")),
        ("_29", Some("literal API level")),
    ] {
        let xml = format!(
            r#"<manifest package="example.widgets"><uses-sdk xmlns:android="http://schemas.android.com/apk/res/android" android:minSdkVersion="{value}"/></manifest>"#
        );
        let mut errors = Vec::new();
        let source = "widgets.aar!/AndroidManifest.xml".to_owned();
        manifest(
            (source, xml.into(), Some("widgets".into())),
            29,
            &mut Requests::new(),
            &mut errors,
            &mut Default::default(),
        );
        assert_eq!(
            errors.len(),
            usize::from(want.is_some()),
            "{value:?}: {errors:?}"
        );
        assert!(
            want.is_none_or(|text| errors[0].contains(text)),
            "{value:?}: {errors:?}"
        );
    }
}

#[test]
fn seeded_only_a_library_can_name_the_api_it_targets() {
    let xml = r#"<manifest package="example.widgets"><uses-sdk xmlns:android="http://schemas.android.com/apk/res/android" android:minSdkVersion="23" android:targetSdkVersion="35"/></manifest>"#;
    for (source, refused) in [
        ("widgets.aar!/AndroidManifest.xml", 0),
        ("AndroidManifest.xml", 1),
    ] {
        let mut errors = Vec::new();
        let input = (source.to_owned(), xml.into(), None);
        let mut requests = Requests::new();
        manifest(
            input,
            29,
            &mut requests,
            &mut errors,
            &mut Default::default(),
        );
        assert_eq!(errors.len(), refused, "{source}: {errors:?}");
    }
}

// All cases inspect one staging attempt. Only the immutable report survives the temporary app.
fn report() -> &'static str {
    static REPORT: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    REPORT.get_or_init(|| {
        let (tmp, plan) = resource_app();
        let root = tmp.path().join("app");
        let out = tmp.path().join("stage");
        run(&root, "python3", &["-I", "-c", r#"
from pathlib import Path
import io, json, zipfile

app = Path('app.json')
config = json.loads(app.read_text())
config['android'] = {'permissions': ['android.permission.INTERNET']}
app.write_text(json.dumps(config))

manifest = '''<manifest xmlns:android="http://schemas.android.com/apk/res/android" package="example.map">
    <application><provider/></application>
    <uses-feature android:name="android.hardware.wifi" android:required="false"/>
    <uses-permission android:name="android.permission.INTERNET"/>
    <uses-permission android:name="android.permission.ACCESS_FINE_LOCATION"/>
    <uses-permission android:name="android.permission.ACCESS_COARSE_LOCATION"/>
</manifest>'''
one = Path('modules/one/android')
with zipfile.ZipFile(one/'map.aar', 'w') as z:
    z.writestr('AndroidManifest.xml', manifest)
    for path in ['proguard.txt', 'jni/arm64-v8a/librender.so', 'prefab/modules/render/include/map.hpp',
                 'assets/map.json', 'res/../escape.xml', 'libs/empty.jar',
                 'res/layout/card', 'res/layout/card.binarypb', 'res/raw/info.other.binarypb']:
        z.writestr(path, 'data')
# A streaming ZIP writer puts the sizes and CRC after the entry.
class Stream(io.BytesIO):
    def seek(self, *args):
        raise io.UnsupportedOperation()
stream = Stream()
with zipfile.ZipFile(stream, 'w', zipfile.ZIP_DEFLATED) as z:
    z.comment = b'widgets'
    z.writestr('AndroidManifest.xml', manifest.encode('utf-16'))
(one/'widgets.aar').write_bytes(stream.getvalue())
two = Path('modules/two/android')
(two/'broken.aar').write_bytes(b'invalid')
(two/'empty.jar').write_bytes(b'invalid')
with zipfile.ZipFile(two/'invalid.aar', 'w') as z:
    z.writestr('AndroidManifest.xml', '<')
with zipfile.ZipFile(two/'widgets.aar', 'w') as z:
    z.writestr('AndroidManifest.xml', '<!DOCTYPE manifest>' + manifest)
"#]);
        let report = stage_android_native_views(&plan, &root, &out).unwrap_err();
        assert!(!out.exists());
        let checked = crate::check_manifests(&plan, &root, 29).unwrap_err();
        for issue in report.lines().filter(|line| line.contains("!/AndroidManifest.xml")) {
            assert!(checked.lines().any(|line| line == issue), "{issue} missing from {checked}");
        }
        report
    })
}

fn expect_issue(path: &str, problem: &str, remedy: &str) {
    assert!(
        report()
            .lines()
            .any(|line| line.contains(path) && line.contains(problem) && line.contains(remedy)),
        "{path} lacks {problem} or {remedy} in {}",
        report()
    );
}

#[test]
fn seeded_corrupt_manifest_keeps_the_packaging_error() {
    let (tmp, plan) = resource_app();
    let root = tmp.path().join("app");
    // The ZIP fixture leaves the checksum zero.
    let aar =
        crate::hybrid_fixture::build_zip(&[("AndroidManifest.xml", b"<manifest/>", 0)], false);
    std::fs::write(root.join("modules/one/android/corrupt.aar"), aar).unwrap();
    let err = stage_android_native_views(&plan, &root, &tmp.path().join("out")).unwrap_err();
    assert!(
        err.starts_with("local/one: Traceback") && err.contains("Bad CRC-32"),
        "{err}"
    );
    assert!(crate::check_manifests(&plan, &root, 29)
        .unwrap_err()
        .contains("Bad CRC-32"));
}

#[test]
fn seeded_aar_bad_jar_and_manifest_do_not_hide_other_entries() {
    for path in [
        "one -> map.aar!/libs/empty.jar",
        "two -> broken.aar",
        "two -> empty.jar",
        "two -> invalid.aar!/AndroidManifest.xml",
    ] {
        expect_issue(&format!("local/{path}:"), "Supply", "valid");
    }
    assert!(!report().contains("Traceback"));
}

#[test]
fn seeded_aar_feature_after_an_unsupported_component() {
    let path = "local/one -> map.aar!/AndroidManifest.xml";
    expect_issue(path, "application/provider", "use a library");
    expect_issue(path, "uses-feature android.hardware.wifi", "Use a library");
}

fn unsupported_entry(file: &str, remedy: &str) {
    expect_issue(
        &format!("local/one -> map.aar!/{file}:"),
        "unsupported",
        remedy,
    );
}

#[test]
fn seeded_aar_consumer_rules() {
    unsupported_entry("proguard.txt", "without consumer shrinker rules");
}

#[test]
fn seeded_aar_native_code() {
    unsupported_entry(
        "jni/arm64-v8a/librender.so",
        "without native shared objects",
    );
}

#[test]
fn seeded_aar_prefab() {
    unsupported_entry(
        "prefab/modules/render/include/map.hpp",
        "without Prefab files",
    );
}

#[test]
fn seeded_aar_resource_path() {
    for file in [
        "res/../escape.xml",
        "res/layout/card",
        "res/layout/card.binarypb",
        "res/raw/info.other.binarypb",
    ] {
        unsupported_entry(file, "supported resource paths");
    }
}

#[test]
fn seeded_aar_assets() {
    unsupported_entry("assets/map.json", "without embedded assets");
}

#[test]
fn seeded_aar_permissions_keep_their_sources_across_archives_and_packages() {
    assert!(!report().contains("INTERNET"));
    assert_eq!(
        report().matches("missing approval").count(),
        6,
        "{}",
        report()
    );
    for archive in ["one -> map", "one -> widgets", "two -> widgets"] {
        let path = format!("local/{archive}.aar!/AndroidManifest.xml");
        for name in ["ACCESS_FINE_LOCATION", "ACCESS_COARSE_LOCATION"] {
            expect_issue(&path, name, "app.json android.permissions");
        }
    }
}

#[test]
fn seeded_missing_host_kotlin_names_the_setting_without_a_traceback() {
    let tmp = tempfile::tempdir().unwrap();
    let output = std::process::Command::new("python3")
        .args(["-I", "-c", super::STAGE])
        .arg(tmp.path())
        .args([super::KOTLIN, ""])
        .env("KOTLIN_STDLIB", tmp.path().join("absent.jar"))
        .output()
        .unwrap();
    let error = String::from_utf8(output.stderr).unwrap();
    assert!(!output.status.success());
    assert!(
        error.contains("KOTLIN_STDLIB") && !error.contains("Traceback"),
        "{error}"
    );
}

#[test]
fn seeded_library_manifest_requires_the_apps_exact_approval() {
    use std::fs;
    let (tmp, plan) = resource_app();
    let root = tmp.path().join("app");
    let dir = root.join("modules/one/android");
    let out = tmp.path().join("out");
    let app = root.join("android/AndroidManifest.xml");
    fs::create_dir(root.join("android")).unwrap();
    let xml = r#"<manifest xmlns:android="http://schemas.android.com/apk/res/android"
        xmlns:tools="http://schemas.android.com/tools" package="example.store">
        <uses-permission android:name="example.LOCATION"/>
        <uses-feature android:name="android.hardware.wifi" android:required="false"/>
        <queries>
          <intent><action android:name="example.BIND"/></intent>
          <intent><action android:name="example.TEST"/></intent>
          <package android:name="example.companion"/>
        </queries>
        <application>
          <meta-data android:name="example.version" android:value="9.1.0"/>
          <activity android:name="example.Proxy" android:exported="false" android:configChanges="keyboard|orientation" android:theme="@android:style/Theme.Translucent.NoTitleBar"/>
          <activity android:name="example.ProxyV2" android:exported="false" android:launchMode="singleTop"/>
        </application>
    </manifest>"#;
    let library = |text: &str| {
        run(
            &dir,
            "python3",
            &[
                "-I",
                "-c",
                r#"
import io, sys, zipfile
classes = io.BytesIO()
with zipfile.ZipFile(classes, "w") as jar:
    for name in ("Proxy", "ProxyV2"):
        jar.writestr("example/" + name + ".class", b"stub")
with zipfile.ZipFile("store.aar", "w") as z:
    z.writestr("AndroidManifest.xml", sys.argv[1])
    z.writestr("classes.jar", classes.getvalue())
"#,
                text,
            ],
        );
    };
    let refused = |needle: &str| {
        let err = crate::check_manifests(&plan, &root, 29).unwrap_err();
        assert!(err.contains(needle), "{err}");
        assert_eq!(
            err,
            stage_android_native_views(&plan, &root, &out).unwrap_err()
        );
        assert!(!out.exists());
    };
    library(xml);
    refused("android/AndroidManifest.xml");
    let approved = xml.replace(
        "example.LOCATION\"",
        r#"example.LOCATION" tools:node="remove" tools:selector="example.store""#,
    );
    fs::write(&app, approved.replace("example.store", "example.other")).unwrap();
    refused("matched 0 declarations");
    fs::write(&app, approved.replace("9.1.0", "8.0.0")).unwrap();
    refused("example.version");
    fs::write(&app, &approved).unwrap();
    library(&xml.replace(
        "<intent><action android:name=\"example.BIND\"/></intent>",
        "<action android:name=\"example.BIND\"/>",
    ));
    refused("one action");
    library(&xml.replace("exported=\"false", "exported=\"true"));
    refused("example.Proxy");
    library(&xml.replace("required=\"false", "required=\"true"));
    refused("android.hardware.wifi");
    fs::write(
        &app,
        approved.replace(r#"android:required="false""#, r#"tools:node="remove""#),
    )
    .unwrap();
    refused("Cannot remove uses-feature");
    let missing = |s: &str| s.replace("example.ProxyV2", "example.Missing");
    fs::write(&app, missing(&approved)).unwrap();
    library(&missing(xml));
    crate::check_manifests(&plan, &root, 29).unwrap();
    let error = stage_android_native_views(&plan, &root, &out).unwrap_err();
    assert!(
        error.contains("Missing Android activity example.Missing"),
        "{error}"
    );
    assert!(!out.exists());

    library(&xml.replace(r#"package="example.store""#, ""));
    fs::write(&app, &approved).unwrap();
    refused("matched 0 declarations");
    fs::write(
        &app,
        approved.replace(r#"tools:selector="example.store""#, ""),
    )
    .unwrap();
    crate::check_manifests(&plan, &root, 29).unwrap();
    stage_android_native_views(&plan, &root, &tmp.path().join("unscoped")).unwrap();

    fs::write(&app, &approved).unwrap();
    library(xml);
    crate::check_manifests(&plan, &root, 29).unwrap();
    stage_android_native_views(&plan, &root, &out).unwrap();
    let merged = fs::read_to_string(out.join("AndroidManifest.xml")).unwrap();
    for name in [
        "example.BIND",
        "example.TEST",
        "example.companion",
        "example.version",
        "example.ProxyV2",
        "android.hardware.wifi",
    ] {
        assert_eq!(merged.matches(name).count(), 1, "{merged}");
    }
    assert!(!merged.contains("example.LOCATION"));
    let config = root.join("app.json");
    let mut settings: serde_json::Value =
        serde_json::from_slice(&fs::read(&config).unwrap()).unwrap();
    settings["android"]["permissions"] = serde_json::json!(["example.LOCATION"]);
    fs::write(config, settings.to_string()).unwrap();
    fs::write(
        &app,
        approved.replace(
            "<queries>",
            r#"<uses-permission android:name="example.LOCATION"/><queries>"#,
        ),
    )
    .unwrap();
    let retained = tmp.path().join("retained");
    stage_android_native_views(&plan, &root, &retained).unwrap();
    assert!(fs::read_to_string(retained.join("AndroidManifest.xml"))
        .unwrap()
        .contains("example.LOCATION"));
    assert_ne!(
        fs::read(out.join("ExactModules.json")).unwrap(),
        fs::read(retained.join("ExactModules.json")).unwrap()
    );
    assert_eq!(merged.matches("android:exported=\"false\"").count(), 2);
    assert!(fs::read_to_string(out.join("activities.pro"))
        .unwrap()
        .contains("example.ProxyV2"));
}
