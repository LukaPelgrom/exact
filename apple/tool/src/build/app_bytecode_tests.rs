use super::*;
use exact_plan::Value;

#[test]
fn packages_the_authored_import_and_never_rescues_a_failed_edit() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path();
    let source = dir.join("app.contract");
    fs::write(&source, "type Status = { label: string }\ncomponent App:\n  resource reading = readStatus() as shape Status else empty()\n  view:\n    text reading.label\n").unwrap();
    let (plan, map) = contract::compile_path_mapped(&source).unwrap();
    let resolve_here = || resolve(dir, &plan, &map, false, false);
    assert!(resolve_here().is_err());
    fs::write(dir.join("app.ibc"), b"legacy").unwrap();
    assert_eq!(resolve_here().unwrap().unwrap(), b"legacy");
    fs::remove_file(dir.join("app.ibc")).unwrap();
    fs::write(
        dir.join("app.ts"),
        "import { label } from './status'; export function readStatus() { return { label }; }",
    )
    .unwrap();
    let product = tempfile::tempdir().unwrap();
    for value in ["first", "second"] {
        fs::write(
            dir.join("status.ts"),
            format!("export const label = '{value}';"),
        )
        .unwrap();
        if exact_js_ts_build::Tools::resolve().is_err() {
            assert!(resolve_here().unwrap_err().contains("EXACT_TS_TOOLS_DIR"));
            return;
        }
        let bytecode = resolve_here().unwrap().unwrap();
        super::super::delivery::stage_bundle_assets(
            product.path(),
            Some(b"{}"),
            None,
            &plan.encode(),
            Some(&bytecode),
        )
        .unwrap();
        let installed = fs::read(product.path().join("app.ibc")).unwrap();
        let assets: std::collections::BTreeMap<String, exact_delivery::Blob> =
            serde_json::from_slice(&fs::read(product.path().join("delivery-assets.json")).unwrap())
                .unwrap();
        use sha2::{Digest, Sha256};
        assert_eq!(
            assets["app.ibc"].sha256,
            <[u8; 32]>::from(Sha256::digest(&installed))
        );
        let mut carrier = exact_js_ibex::IbexAppCarrier::from_bytes(
            &plan.encode(),
            installed,
            Default::default(),
        )
        .unwrap();
        let reply = carrier
            .invoke_bytes("readStatus", &Value::list(vec![]).to_bytes())
            .unwrap()
            .0;
        assert_eq!(
            Value::from_bytes(&reply).unwrap(),
            Value::record(vec![value.into()])
        );
        if value == "first" {
            assert!(!dir.join("app.ibc").exists());
            fs::write(dir.join("app.ibc"), bytecode).unwrap();
        }
    }
    fs::write(dir.join("status.ts"), "export const label = ;").unwrap();
    assert!(resolve_here().is_err());
    fs::write(&source, "component App:\n  view:\n    text \"Ready\"\n").unwrap();
    let (plain, map) = contract::compile_path_mapped(&source).unwrap();
    assert!(resolve(dir, &plain, &map, false, false).unwrap().is_none());
    super::super::delivery::stage_bundle_assets(
        product.path(),
        Some(b"{}"),
        None,
        &plain.encode(),
        None,
    )
    .unwrap();
    assert!(!product.path().join("app.ibc").exists());
}

#[test]
fn public_settings_share_contract_values_and_reach_bytecode() {
    if exact_js_ts_build::Tools::resolve().is_err() {
        return;
    }
    let root = tempfile::tempdir().unwrap();
    let dir = root.path();
    let write = |name: &str, text: &str| fs::write(dir.join(name), text).unwrap();
    write(
        "app.json",
        r#"{"app":{"id":"dev.exact.settings","name":"Settings"},"env":["EXACT_TEST_PUBLIC_API_BASE","EXACT_TEST_PUBLIC_LABEL","EXACT_TEST_PUBLIC_MISSING"]}"#,
    );
    write(
        "app.contract",
        r#"api demo:
  url "{env:EXACT_TEST_PUBLIC_API_BASE}"
  source ping() -> string:
    get "/ping"
component App:
  resource title = readTitle() as shape string
  view:
    text title
"#,
    );
    write(
        ".env",
        "EXACT_TEST_PUBLIC_API_BASE=https://api.example\nEXACT_TEST_PUBLIC_LABEL=old",
    );
    write("app.ts", "export { readTitle } from './title';");
    write(
        "title.ts",
        r#"export function readTitle() {
  return [
    import.meta.env.EXACT_TEST_PUBLIC_API_BASE,
    import.meta.env.EXACT_TEST_PUBLIC_LABEL,
    import.meta.env.EXACT_TEST_PUBLIC_MISSING ?? "unset",
  ].join(" ");
}"#,
    );
    let (plan, map) = contract::compile_path_mapped(&dir.join("app.contract")).unwrap();
    write(
        ".env",
        "EXACT_TEST_PUBLIC_API_BASE=https://changed.example\nEXACT_TEST_PUBLIC_LABEL=old",
    );
    for (dev, label) in [(false, "first"), (true, "second")] {
        write(".env.local", &format!("EXACT_TEST_PUBLIC_LABEL={label}"));
        let bytes = resolve(dir, &plan, &map, dev, false).unwrap().unwrap();
        let mut carrier =
            exact_js_ibex::IbexAppCarrier::from_bytes(&plan.encode(), bytes, Default::default())
                .unwrap();
        let reply = carrier
            .invoke_bytes("readTitle", &Value::list(vec![]).to_bytes())
            .unwrap()
            .0;
        assert_eq!(
            Value::from_bytes(&reply).unwrap(),
            Value::from(format!("https://api.example {label} unset"))
        );
    }
}
