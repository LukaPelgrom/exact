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
        manifest((source, xml.into()), 29, &mut Requests::new(), &mut errors);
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
                 'assets/map.json', 'res/../escape.xml', 'libs/empty.jar']:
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
    unsupported_entry("res/../escape.xml", "supported resource paths");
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
