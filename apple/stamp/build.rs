//! Generates the P15 iOS manifest-key impact table from the reconciled
//! `tools/browser/app.schema.json` (LLP 1242 D4, LLP 1172.010 Q1) and pins
//! the SHA-256 digest of `engine/core-plan/tables/admission.in`.

use serde_json::Value;
use sha2::{Digest, Sha256};
use std::env;
use std::fmt::Write;
use std::fs;
use std::path::PathBuf;

fn main() {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let root = manifest_dir.join("../..");
    let app_schema_path = root.join("tools/browser/app.schema.json");
    let apple_schema_path = root.join("apple/app.schema.json");
    let admission_path = root.join("engine/core-plan/tables/admission.in");

    for path in [&app_schema_path, &apple_schema_path, &admission_path] {
        println!("cargo:rerun-if-changed={}", path.display());
    }

    let app_schema: Value = serde_json::from_str(
        &fs::read_to_string(&app_schema_path).expect("read tools/browser/app.schema.json"),
    )
    .expect("parse tools/browser/app.schema.json");
    let apple_schema: Value = serde_json::from_str(
        &fs::read_to_string(&apple_schema_path).expect("read apple/app.schema.json"),
    )
    .expect("parse apple/app.schema.json");

    let top_props = app_schema["properties"]
        .as_object()
        .expect("app.schema.json root properties");
    if let Some(apple_props) = apple_schema["properties"].as_object() {
        for key in apple_props.keys() {
            assert!(
                top_props.contains_key(key),
                "apple/app.schema.json key `{key}` is missing from tools/browser/app.schema.json"
            );
        }
    }

    let admission_bytes =
        fs::read(&admission_path).expect("read engine/core-plan/tables/admission.in");
    let admission_digest = format!("{:x}", Sha256::digest(&admission_bytes));

    let mut out = format!("pub const CORE_ADMISSION_DIGEST: &str = {admission_digest:?};\n\n");
    for (name, scope, schema) in [
        ("TOP_LEVEL_IMPACT", "root", &app_schema),
        ("APP_KEY_IMPACT", "app", &top_props["app"]),
        ("HOST_PLATFORM_IMPACT", "host", &top_props["host"]),
        (
            "HOST_IOS_KEY_IMPACT",
            "host.ios",
            &top_props["host"]["properties"]["ios"],
        ),
    ] {
        let props = schema["properties"]
            .as_object()
            .unwrap_or_else(|| panic!("{scope}.properties"));
        emit_table(&mut out, name, scope, props);
    }

    let dest = PathBuf::from(env::var("OUT_DIR").unwrap()).join("manifest_impact.rs");
    fs::write(dest, out).expect("write generated manifest_impact.rs");
}

fn emit_table(out: &mut String, name: &str, scope: &str, props: &serde_json::Map<String, Value>) {
    writeln!(out, "pub const {name}: &[(&str, ManifestImpact)] = &[").unwrap();
    let mut entries: Vec<_> = props.iter().collect();
    entries.sort_unstable_by_key(|(key, _)| *key);
    for (key, node) in entries {
        let raw = node
            .get("x-ios-impact")
            .and_then(Value::as_str)
            .unwrap_or_else(|| {
                panic!(
                    "tools/browser/app.schema.json property `{scope}.{key}` lacks `x-ios-impact` (LLP 1242 D4, P15)"
                )
            });
        let variant = match raw {
            "stamp-plist" => "ManifestImpact::StampPlist",
            "stamp-entitlements" => "ManifestImpact::StampEntitlements",
            "stamp-payload" => "ManifestImpact::StampPayload",
            "native-binary" => "ManifestImpact::NativeBinary",
            "metadata-only" => "ManifestImpact::MetadataOnly",
            "scoped" => "ManifestImpact::Scoped",
            other => panic!(
                "tools/browser/app.schema.json property `{scope}.{key}` has invalid `x-ios-impact`: {other:?}"
            ),
        };
        writeln!(out, "    ({key:?}, {variant}),").unwrap();
    }
    out.push_str("];\n\n");
}
