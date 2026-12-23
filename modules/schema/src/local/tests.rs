use super::*;
use std::fs;

struct App(PathBuf);
impl App {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!(
            "local-module-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        fs::create_dir(&root).unwrap();
        let app = Self(root);
        app.file(
            "app.json",
            r#"{"packages":["local/barcode","local/scanner"]}"#,
        );
        app.file("modules/barcode/module.contract", "type Code = {\n  value: string,\n  format: string,\n}\nmodule:\n  async decode(image: bytes) -> option<Code>\n");
        app.file(
            "modules/barcode/web/index.mjs",
            "export function decode() { return null }",
        );
        app.file(
            "modules/scanner/module.contract",
            r#"use Code from "local/barcode"

module:
  stream scans: Code lossless(12)
  value ready: boolean
  view barcode-scanner:
    prop paused: boolean = false
    event scanned(code: Code)
    command focus() once
"#,
        );
        app.file("modules/scanner/ios/Scanner.swift", "struct Scanner {}");
        app
    }
    fn file(&self, path: &str, value: &str) {
        let out = self.0.join(path);
        fs::create_dir_all(out.parent().unwrap()).unwrap();
        fs::write(out, value).unwrap();
    }
}
impl Drop for App {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap()
    }
}

#[test]
fn type_only_import_shares_the_contract_without_pulling_in_a_provider() {
    let app = App::new();
    let barcode = load(&app.0, "local/barcode", Target::Web).unwrap();
    assert_eq!(barcode.kind, ModuleKind::AppLocal);
    assert!(matches!(
        barcode.operations[0].args[0].ty,
        TypeRef::Bytes { .. }
    ));
    assert!(matches!(
        barcode.operations[0].result,
        TypeRef::Option { .. }
    ));
    let schema = load(&app.0, "local/scanner", Target::Ios).unwrap();
    assert_eq!(schema.shapes.len(), 1);
    assert_eq!(schema.shapes[0].name, "Code");
    assert!(schema.operations.is_empty());
    assert_eq!(
        schema.streams[0].contract,
        StreamContract::Lossless { capacity: 12 }
    );
    assert_eq!(schema.published_values[0].ty, TypeRef::Bool);
    assert_eq!(schema.views[0].name, "barcode-scanner");
    assert!(schema.views[0].props[0].optional);
    assert_eq!(schema.views[0].commands[0].replay, ViewReplayPolicy::Once);
    let exported: serde_json::Value =
        serde_json::from_str(&declaration(&app.0, "local/scanner").unwrap()).unwrap();
    assert_eq!(exported["shapeOrigins"]["Code"], "local/barcode");
    assert_eq!(
        exported["views"]["barcode-scanner"]["events"][0]["name"],
        "scanned"
    );
    assert!(inputs(&app.0, "local/scanner")
        .unwrap()
        .iter()
        .any(|p| p.ends_with("barcode/module.contract")));
    assert!(load(&app.0, "local/scanner", Target::Web)
        .unwrap_err()
        .contains("web"));
}

#[test]
fn swift_escapes_operation_keywords_without_renaming_exports() {
    let source = "module:
  async import(label: string) -> string
  present precedencegroup() -> unit
  async importFile() -> string
";
    let (module, _) = parse::read(source, "local/meter").unwrap();
    let schema = &module.schema;
    let swift = codegen::generate_swift6(schema, "core", "ExactModules").unwrap();
    assert_eq!(schema.operations[0].name, "import");
    assert!(swift
        .content
        .contains("func `import`(context: CallContext, args: LocalMeter_ImportArgs)"));
    assert!(swift.content.contains("func `precedencegroup`("));
    assert!(swift.content.contains("func importFile("));
}

#[test]
fn swift_escapes_keyword_fields_but_reports_the_declared_names() {
    let source = "type Reading = { class: string, Protocol: string }
module:
  async read(default: string) -> string
  async measure(await: number, self: number, switch: number, _self: number) -> Reading
";
    let (mut module, _) = parse::read(source, "local/meter").unwrap();
    module.schema.operations[1].args[2].optional = true;
    let swift = codegen::generate_swift6(&module.schema, "core", "ExactModules").unwrap();
    for expected in [
        "public let `default`: String",
        "public init(`default`: String)",
        "self.`default` = `default`",
        "public let `class`: String",
        "self.`class` = `class`",
        "public let `Protocol`: String",
        "`self` _self_: Double",
        "self.`self` = _self_",
        "`switch`: Double? = nil, _self: Double",
        "!`await`.isFinite",
        "!self.`self`.isFinite",
        "if let v = `switch`",
        "invalidArgument(field: \"switch\"",
    ] {
        assert!(
            swift.content.contains(expected),
            "missing {expected} in {}",
            swift.content
        );
    }
}

#[test]
fn seeded_ambiguous_identity_invalid_member_and_cycles_fail_at_the_source() {
    let app = App::new();
    for id in [
        "local/../scanner",
        "@exact/barcode",
        "local//scanner",
        "local/SCANNER",
    ] {
        assert!(declaration(&app.0, id).is_err(), "{id}");
    }
    for member in [
        "async read(value: Unknown) -> string",
        "async read() -> string\n  async read() -> string",
        "stream scans: string lossless(0)",
        "view wrong:\n    command focus() twice",
        "unknown read()",
    ] {
        app.file(
            "modules/barcode/module.contract",
            &format!("module:\n  {member}\n"),
        );
        let why = declaration(&app.0, "local/barcode").unwrap_err();
        assert!(why.contains("module.contract"), "{why}");
    }
    app.file(
        "modules/barcode/module.contract",
        "use Code from \"local/scanner\"\nmodule:\n  async read() -> Code\n",
    );
    assert!(declaration(&app.0, "local/scanner")
        .unwrap_err()
        .contains("cycle"));
}

#[cfg(unix)]
#[test]
fn seeded_symlink_and_unlisted_package_cannot_supply_a_provider() {
    let app = App::new();
    let entry = app.0.join("modules/barcode/web/index.mjs");
    fs::remove_file(&entry).unwrap();
    std::os::unix::fs::symlink(app.0.join("app.json"), &entry).unwrap();
    assert!(load(&app.0, "local/barcode", Target::Web).is_err());
    app.file("app.json", r#"{"packages":[]}"#);
    assert!(load(&app.0, "local/scanner", Target::Ios).is_err());
}

#[test]
fn platform_dependencies_are_inputs_and_permissions_need_app_approval() {
    let app = App::new();
    for name in [
        "Reader.kt",
        "Library.jar",
        "Camera.aar",
        "AndroidManifest.xml",
    ] {
        app.file(&format!("modules/barcode/android/{name}"), "");
    }
    let mut schema = load(&app.0, "local/barcode", Target::Android).unwrap();
    let name = "android.permission.CAMERA".to_owned();
    let requests = BTreeSet::from([(name.clone(), "Camera.aar!/AndroidManifest.xml".into())]);
    assert!(android_permissions(&app.0, &mut schema, &requests).is_err());
    app.file(
        "app.json",
        r#"{"packages":["local/barcode"],"android":{"permissions":["android.permission.CAMERA"]}}"#,
    );
    android_permissions(&app.0, &mut schema, &requests).unwrap();
    assert!(schema.slices[0]
        .contributions
        .contains(&BundleContribution::AndroidPermission { name }));
    let files = inputs(&app.0, "local/barcode").unwrap();
    for name in [
        "Reader.kt",
        "Library.jar",
        "Camera.aar",
        "AndroidManifest.xml",
    ] {
        assert!(files.iter().any(|p| p.ends_with(name)));
    }
}

#[test]
fn unused_implementations_stay_out_of_the_target_record_and_changed_libraries_require_rebuild() {
    let app = App::new();
    let apple = "modules/scanner/ios/SDK/Camera/Sources/Camera.swift";
    app.file(apple, "// first");
    let id = "local/scanner";
    let record = || release_for(&app.0, Target::Ios, "shop", &[id]).unwrap();
    let first = record();
    assert!(first
        .surface
        .entries
        .iter()
        .any(|r| r.symbol_name == "barcode-scanner"));
    assert!(!first
        .surface
        .entries
        .iter()
        .any(|r| r.package_id == "local/barcode"));
    app.file("modules/scanner/android/Other.kt", "// unrelated");
    assert_eq!(first, record());
    // The browser provider is ambiguous. This must not change a signed iOS build.
    app.file("modules/scanner/web/index.ts", "");
    app.file("modules/scanner/web/index.mjs", "");
    assert_eq!(first, record());
    assert!(load(&app.0, id, Target::Web).is_err());
    app.file(apple, "// second");
    assert!(first.check(&record()).is_err());
    let mut dropped = first.clone();
    dropped.surface.entries.clear();
    assert!(first.check(&dropped).is_ok());
    let mut private = first.clone();
    let mut symbol = private.surface.entries.first().unwrap().clone();
    symbol.symbol_name = "private".into();
    private.surface.entries.insert(symbol);
    assert!(first.check(&private).is_err());
    let mut extension = first.clone();
    extension.surface.artifact_id = "widget".into();
    assert!(first.check(&extension).is_err());
}

#[test]
fn imported_interfaces_are_validated_even_without_a_provider() {
    let app = App::new();
    app.file(
        "modules/barcode/module.contract",
        "type Code = {value: string}\nmodule:\n  async broken() -> Missing\n",
    );
    assert!(interface(&app.0, "local/scanner").is_err());
    assert_eq!(kotlin_package("when"), "exact.local.`when`");
}

#[cfg(unix)]
#[test]
fn versioned_framework_aliases_are_local_and_part_of_the_receipt() {
    use std::os::unix::fs::symlink;
    let app = App::new();
    let base = "modules/scanner/macos/Frameworks/macosx/Camera.framework";
    app.file("modules/scanner/macos/Camera.swift", "// adapter");
    for version in ["A", "B"] {
        app.file(&format!("{base}/Versions/{version}/Camera"), "image");
        app.file(
            &format!("{base}/Versions/{version}/Resources/Info.plist"),
            "resource",
        );
    }
    let dir = app.0.join(base);
    let current = dir.join("Versions/Current");
    symlink("A", &current).unwrap();
    for name in ["Camera", "Resources"] {
        symlink(format!("Versions/Current/{name}"), dir.join(name)).unwrap();
    }
    let record = || release_for(&app.0, Target::Macos, "shop", &["local/scanner"]);
    let first = record().unwrap();
    for alias in ["B", "Missing", "../../..", "../Versions/A"] {
        fs::remove_file(&current).unwrap();
        symlink(alias, &current).unwrap();
        if alias == "B" {
            assert!(first.check(&record().unwrap()).is_err());
        } else {
            assert!(record().is_err(), "{alias}");
        }
    }
    fs::remove_file(&current).unwrap();
    symlink("A", &current).unwrap();
    fs::remove_file(dir.join("Camera")).unwrap();
    symlink("Versions/A/Camera", dir.join("Camera")).unwrap();
    assert!(record().is_err());
}

#[test]
fn removing_a_swift_dependency_preserves_the_remaining_pins() {
    let app = App::new();
    let record = || release_for(&app.0, Target::Ios, "shop", &["local/scanner"]).unwrap();
    let file = "modules/Package.resolved";
    app.file("modules/scanner/ios/SDK/Camera/Package.swift", "// package");
    app.file(file,r#"{"pins":[{"identity":"vendor","state":{"revision":"abc"}},{"identity":"other","state":{"revision":"x"}}]}"#);
    let linked = record();
    app.file(
        file,
        r#"{"pins":[{"identity":"vendor","state":{"revision":"abc"}}]}"#,
    );
    assert!(linked.check(&record()).is_ok());
    app.file(
        file,
        r#"{"pins":[{"identity":"vendor","state":{"revision":"xyz"}}]}"#,
    );
    assert!(linked.check(&record()).is_err());
}

#[test]
fn android_library_source_and_locks_are_selected_but_gradle_outputs_are_not() {
    let app = App::new();
    let id = "local/barcode";
    let src = "modules/barcode/android/SDK";
    app.file("modules/barcode/android/Barcode.kt", "// adapter");
    let record = || release_for(&app.0, Target::Android, "shop", &[id]).unwrap();
    let baseline = record();
    for file in [
        "build.gradle.kts",
        "gradle.lockfile",
        "gradle/verification-metadata.xml",
        "src/main/java/app/Decoder.java",
    ] {
        app.file(&format!("{src}/{file}"), "pinned");
        assert!(
            inputs(&app.0, id)
                .unwrap()
                .iter()
                .any(|p| p.ends_with(file)),
            "{file}"
        );
    }
    let linked = record();
    assert!(baseline.check(&linked).is_err());
    app.file(&format!("{src}/build/outputs/classes.jar"), "temporary");
    app.file(&format!("{src}/.gradle/lock"), "temporary");
    assert_eq!(linked, record());
    app.file(
        &format!("{src}/src/main/java/com/build/Decoder.java"),
        "source",
    );
    assert!(linked.check(&record()).is_err());
    let linked = record();
    app.file(&format!("{src}/gradle.lockfile"), "changed");
    assert!(linked.check(&record()).is_err());
}

#[test]
fn apple_receipt_includes_only_the_used_permission_purposes_and_schemes() {
    let app = App::new();
    app.file(
        "modules/scanner/module.contract",
        "module:\n  requires media.camera\n  requires auth.redirect\n  present scan() -> string\n",
    );
    let manifest = |camera: &str, microphone: &str, scheme: &str| {
        let doc = serde_json::json!({
            "packages":["local/scanner"],"grants":["media.camera","auth.redirect"],
            "host":{"ios":{"urlSchemes":[scheme]}},
            "apple":{"permissions":{"NSCameraUsageDescription":camera,"NSMicrophoneUsageDescription":microphone}}
        });
        app.file("app.json", &doc.to_string());
    };
    let record = || release_for(&app.0, Target::Ios, "shop", &["local/scanner"]);
    manifest("Scan", "Input", "auth");
    let linked = record().unwrap();
    manifest("Scan", "Updated", "auth");
    assert_eq!(linked, record().unwrap());
    manifest("Scan", "Input", "changed");
    assert!(linked.check(&record().unwrap()).is_err());
    manifest("Other", "Input", "auth");
    assert!(linked.check(&record().unwrap()).is_err());
    manifest("", "Input", "auth");
    assert!(record().unwrap_err().contains("NSCameraUsageDescription"));
    manifest("Scan", "Input", "");
    assert!(record().unwrap_err().contains("host.ios.urlSchemes"));
}

#[test]
fn a_new_protocol_or_changed_destination_needs_a_new_native_release() {
    let app = App::new();
    let put = |routes: Value| {
        app.file(
            "app.json",
            &serde_json::json!({
                "packages":["local/scanner","local/barcode"], "protocol_handlers":routes
            })
            .to_string(),
        )
    };
    let record = || release_for(&app.0, Target::Ios, "shop", &["local/scanner"]);
    let original = record().unwrap();
    put(serde_json::json!([{"protocol":"Shop+Demo","url":"/receipt?from=%s"}]));
    let linked = record().unwrap();
    assert!(original.check(&linked).is_err());
    assert!(linked.check(&original).is_ok());
    put(serde_json::json!([{"protocol":"shop+demo","url":"/receipt?from=%s"}]));
    linked.check(&record().unwrap()).unwrap();
    put(serde_json::json!([{"protocol":"shop+demo","url":"/order/%s"}]));
    assert!(linked.check(&record().unwrap()).is_err());
    for bad in [
        "//domain/%s",
        "/open/%s#fragment",
        "/empty",
        "/%s/%s",
        "/\n%s",
    ] {
        put(serde_json::json!([{"protocol":"demo","url":bad}]));
        assert!(record().is_err(), "{bad:?}");
    }
    put(serde_json::json!([{"protocol":"Demo","url":"/%s"},{"protocol":"demo","url":"/other/%s"}]));
    assert!(record().is_err());
    put(serde_json::json!([{"protocol":"shop","url":"/%s","distribution_only":true}]));
    original.check(&record().unwrap()).unwrap();
}

#[test]
fn callback_schemes_are_disjoint_from_app_navigation() {
    let app = App::new();
    app.file(
        "modules/scanner/module.contract",
        "module:\n  requires auth.redirect\n  present scan() -> string\n",
    );
    app.file("modules/scanner/macos/Scanner.swift", "struct Scanner {}");
    for target in [Target::Ios, Target::Macos] {
        let record = |scheme: &str| {
            let doc = serde_json::json!({
                "packages":["local/scanner"],"grants":["auth.redirect"],
                "host":{(target.as_str()):{"urlSchemes":[scheme]}},
                "protocol_handlers":[{"protocol":"ret","url":"/callback/%s"},{"protocol":"shop","url":"/nav/%s"}]
            });
            app.file("app.json", &doc.to_string());
            release_for(&app.0, target, "shop", &["local/scanner"])
        };
        for invalid in ["http", "HTTPS", "auth/return", "1auth", ""] {
            assert!(record(invalid).is_err(), "{invalid:?}");
        }
        let linked = record("RET").unwrap();
        assert_eq!(
            linked.protocol_routes,
            BTreeMap::from([("shop".into(), "/nav/%s".into())])
        );
        assert_eq!(linked, record("ret").unwrap());
    }
}

#[test]
fn shared_swift_sources_bind_both_apple_receipts_and_neither_other_host() {
    let app = App::new();
    let id = "local/scanner";
    let record = |target| release_for(&app.0, target, "shop", &[id]).unwrap();
    app.file("modules/scanner/android/Scan.kt", "// Android");
    app.file("modules/scanner/web/index.mjs", "export {}");
    let android = record(Target::Android);
    let web = record(Target::Web);
    app.file("modules/scanner/apple/Code.swift", "// one");
    let ios = record(Target::Ios);
    let mac = record(Target::Macos);
    let ios_schema = load(&app.0, id, Target::Ios).unwrap();
    assert_eq!(
        ios_schema.slices[0].adapter_sources(Target::Ios).unwrap(),
        ["apple/Code.swift", "ios/Scanner.swift"]
    );
    app.file("modules/scanner/apple/Code.swift", "// two");
    assert!(ios.check(&record(Target::Ios)).is_err());
    assert!(mac.check(&record(Target::Macos)).is_err());
    assert_eq!(android, record(Target::Android));
    assert_eq!(web, record(Target::Web));
    app.file(
        "modules/scanner/apple/Scanner.swift",
        "// duplicate basename",
    );
    assert!(load(&app.0, id, Target::Ios).is_err());
    assert!(load(&app.0, id, Target::Macos).is_ok());
}

#[test]
fn seeded_linux_provider_needs_its_own_clipboard_grant() {
    let app = App::new();
    let id = "local/board";
    let source = "module:\n  requires clipboard.write\n  present copy(text: string) -> bool\n";
    app.file("modules/board/module.contract", source);
    app.file("modules/board/linux/lib.rs", "");
    app.file("modules/other/linux/lib.rs", "");
    app.file(
        "modules/other/module.contract",
        "module:\n  present pick() -> bool\n",
    );
    let release = || release_for(&app.0, Target::Linux, "test.app", &[id, "local/other"]);
    app.file("app.json", r#"{"packages":["local/board","local/other"]}"#);
    assert!(release().unwrap_err().contains("clipboard.write"));
    app.file(
        "app.json",
        r#"{"packages":["local/board","local/other"],"grants":["clipboard.write","media.camera"]}"#,
    );
    let receipt = release().unwrap();
    assert_eq!(receipt.grants.len(), 1);
    let load_board = || load(&app.0, id, Target::Linux).unwrap();
    let mut board = load_board();
    let mut other = load(&app.0, "local/other", Target::Linux).unwrap();
    assert!(crate::codegen::generate_linux(&board)
        .unwrap()
        .contains("WriteText"));
    let granted = receipt.linux_capabilities(&[&board, &other]).unwrap();
    assert_eq!(granted, ["clipboard.write".to_string()].into());
    let mut missing = receipt.clone();
    missing.grants.clear();
    assert!(missing.linux_capabilities(&[&board, &other]).is_err());
    let mut foreign = receipt.clone();
    let mut extra = foreign.surface.entries.first().unwrap().clone();
    extra.package_id = "local/foreign".into();
    foreign.surface.entries.insert(extra);
    assert!(foreign.linux_capabilities(&[&board, &other]).is_err());
    std::mem::swap(&mut board.slices[0].grants, &mut other.slices[0].grants);
    assert!(receipt.linux_capabilities(&[&board, &other]).is_err());
    for bad in [
        source.replace("clipboard.write", "clipboard.read"),
        source.replace("present copy", "async copy"),
        source.replace("-> bool", "-> string"),
    ] {
        app.file("modules/board/module.contract", &bad);
        assert!(
            crate::codegen::generate_linux(&load_board()).is_err(),
            "{bad}"
        );
    }
}

#[test]
fn seeded_linux_view_command_requires_a_single_delivery_and_typed_fields() {
    let app = App::new();
    app.file("app.json", r#"{"packages":["local/lens"]}"#);
    app.file("modules/lens/linux/lib.rs", "");
    app.file(
        "modules/lens/module.contract",
        "module:\n  view lens-finder:\n    command focus(delay: boolean) once\n    command reset() once\n",
    );
    let mut schema = load(&app.0, "local/lens", Target::Linux).unwrap();
    let generated = crate::codegen::generate_linux(&schema).unwrap();
    assert!(generated.contains("fn command(&mut self, command: Command)"));
    assert!(generated.contains("delay: bool"));
    assert!(generated.contains("Command::Reset"));
    schema.views[0].commands[0].replay = ViewReplayPolicy::ReplaySafe;
    assert!(crate::codegen::generate_linux(&schema).is_err());
    schema.views[0].commands[0].replay = ViewReplayPolicy::Once;
    schema.views[0].commands[0].args[0].optional = true;
    assert!(crate::codegen::generate_linux(&schema).is_err());
}

#[test]
fn seeded_linux_provider_camera_needs_a_press_and_its_own_grant() {
    let app = App::new();
    let id = "local/lens";
    let source = "module:\n  requires media.camera\n  present allow() -> bool\n  view lens-finder:\n    event scanned(value: string)\n";
    app.file("modules/lens/module.contract", source);
    app.file("modules/lens/linux/lib.rs", "");
    let release = || release_for(&app.0, Target::Linux, "test.lens", &[id]);
    app.file(
        "app.json",
        r#"{"packages":["local/lens"],"grants":["clipboard.write"]}"#,
    );
    assert!(release().is_err());
    app.file(
        "app.json",
        r#"{"packages":["local/lens"],"grants":["media.camera"]}"#,
    );
    let receipt = release().unwrap();
    let mut schema = load(&app.0, id, Target::Linux).unwrap();
    assert_eq!(
        receipt.linux_capabilities(&[&schema]).unwrap(),
        ["media.camera".to_string()].into()
    );
    let binding = crate::codegen::generate_linux(&schema).unwrap();
    assert!(binding.contains("RequestCamera<bool>"));
    assert!(binding.contains("pub fn camera("));
    schema.operations[0].requires_user_activation = false;
    assert!(crate::codegen::generate_linux(&schema).is_err());
    schema.operations[0].requires_user_activation = true;
    schema.operations[0].requires_foreground = false;
    assert!(crate::codegen::generate_linux(&schema).is_err());
    schema.operations[0].requires_foreground = true;
    let mut missing = schema.clone();
    missing.views.clear();
    assert!(crate::codegen::generate_linux(&missing).is_err());
    schema.operations[0].affinity = ExecutionAffinity::Pool;
    assert!(crate::codegen::generate_linux(&schema).is_err());
}

#[test]
fn seeded_linux_provider_result_must_be_a_closed_scalar_record() {
    let app = App::new();
    app.file("modules/barcode/linux/lib.rs", "");
    let generate = |field: &str| {
        app.file("modules/barcode/module.contract", &format!(
            "type Code = {{\n  value: string,\n  index: {field},\n}}\nmodule:\n  async read() -> Code\n"
        ));
        crate::codegen::generate_linux(&load(&app.0, "local/barcode", Target::Linux)?)
    };
    generate("number").unwrap();
    assert!(generate("bytes").is_err());
    app.file(
        "modules/barcode/module.contract",
        "module:\n  present pick() -> string\n",
    );
    let schema = load(&app.0, "local/barcode", Target::Linux).unwrap();
    crate::codegen::generate_linux(&schema).unwrap();
}

#[test]
fn seeded_linux_provider_is_one_rooted_source_bound_to_the_release() {
    let app = App::new();
    let id = "local/barcode";
    let linux = || load(&app.0, id, Target::Linux);
    let record = || release_for(&app.0, Target::Linux, "shop", &[id]).unwrap();
    assert!(linux().is_err());
    let file = "modules/barcode/linux/lib.rs";
    app.file(file, "pub struct First;");
    let schema = linux().unwrap();
    let binding = schema.providers[0]
        .targets
        .iter()
        .find(|t| t.target == Target::Linux)
        .unwrap();
    assert_eq!(binding.binding.as_deref(), Some("linux/lib.rs"));
    assert!(inputs(&app.0, id)
        .unwrap()
        .contains(&app.0.join(file).canonicalize().unwrap()));
    let original = record();
    app.file("modules/barcode/web/index.mjs", "// unrelated");
    assert_eq!(record(), original);
    app.file(file, "pub struct Second;");
    assert!(original.check(&record()).is_err());

    let dir = app.0.join("modules/barcode/linux");
    for extra in ["Cargo.toml", "build.rs", "other.rs", "extra/file"] {
        app.file(&format!("modules/barcode/linux/{extra}"), "");
        assert!(linux().is_err(), "{extra}");
        assert!(load(&app.0, id, Target::Web).is_ok());
        fs::remove_file(dir.join(extra)).unwrap();
    }
    assert!(linux().is_err());
    fs::remove_dir(dir.join("extra")).unwrap();
    fs::remove_file(dir.join("lib.rs")).unwrap();
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("../module.contract", dir.join("lib.rs")).unwrap();
        assert!(linux().is_err());
    }
}

const RECORDING: &str = "geolocation.background-updates";
const PURPOSE: &str = "NSLocationWhenInUseUsageDescription";
const BOTH: &str = "geolocation\n  requires geolocation.background-updates";

fn location_release(app: &App, requires: &str, doc: &Value) -> Result<Release, String> {
    app.file(
        "modules/scanner/module.contract",
        &format!("module:\n  requires {requires}\n  present start() -> bool\n"),
    );
    app.file("app.json", &doc.to_string());
    release_for(&app.0, Target::Ios, "map", &["local/scanner"])
}

fn location_manifest() -> Value {
    serde_json::json!({
        "packages":["local/scanner"], "grants":["geolocation", RECORDING],
        "apple":{"permissions":{(PURPOSE):"Record the route while locked."}}
    })
}

#[test]
fn seeded_ios_location_rejects_unpaired_or_unused_grants() {
    let app = App::new();
    let mut doc = location_manifest();
    for (requires, missing) in [
        (RECORDING, "requires geolocation"),
        ("geolocation", RECORDING),
    ] {
        let error = location_release(&app, requires, &doc).unwrap_err();
        assert!(error.contains(missing), "{error}");
    }
    for (only, missing) in [(RECORDING, "geolocation"), ("geolocation", RECORDING)] {
        doc["grants"] = serde_json::json!([only]);
        assert!(location_release(&app, BOTH, &doc)
            .unwrap_err()
            .contains(&format!("Add {missing} ")));
    }
}

#[test]
fn seeded_ios_location_recording_is_ios_only() {
    let app = App::new();
    location_release(&app, BOTH, &location_manifest()).unwrap();
    for path in ["macos/Scanner.swift", "android/Scanner.kt", "web/index.js"] {
        app.file(&format!("modules/scanner/{path}"), "");
    }
    for target in [Target::Macos, Target::Android, Target::Web] {
        let error = load(&app.0, "local/scanner", target).unwrap_err();
        assert!(
            error.contains(RECORDING) && error.contains("iOS"),
            "{error}"
        );
    }
}

#[test]
fn seeded_ios_location_refusals_explain_both_safe_configurations() {
    let app = App::new();
    for requires in ["geolocation", BOTH] {
        let mut doc = location_manifest();
        if requires == "geolocation" {
            doc["grants"] = serde_json::json!(["geolocation"]);
        }
        for field in [
            "NSLocationAlwaysUsageDescription",
            "NSLocationAlwaysAndWhenInUseUsageDescription",
            "host.ios.backgroundModes",
        ] {
            let mut other = doc.clone();
            if field == "host.ios.backgroundModes" {
                other["host"]["ios"]["backgroundModes"] = serde_json::json!(["location"]);
            } else {
                other["apple"]["permissions"][field] = "Track visits.".into();
            }
            let error = location_release(&app, requires, &other).unwrap_err();
            for hint in [
                field,
                "When In Use",
                RECORDING,
                "allowsBackgroundLocationUpdates",
                "terminates",
                PURPOSE,
            ] {
                assert!(error.contains(hint), "{error}");
            }
        }
        for blank in [Value::Null, "   ".into()] {
            doc["apple"]["permissions"][PURPOSE] = blank;
            assert!(location_release(&app, requires, &doc)
                .unwrap_err()
                .contains(PURPOSE));
        }
    }
    for grant in ["geolocation-background", "geolocation.always"] {
        let mut doc = location_manifest();
        doc["grants"] = serde_json::json!([grant]);
        assert!(location_release(&app, grant, &doc)
            .unwrap_err()
            .contains("When In Use"));
    }
}

#[test]
fn seeded_ios_location_pins_recording_and_purpose_to_the_binary() {
    let mut doc = location_manifest();
    let app = App::new();
    let reject = |binary: &Release, update: &Release| {
        assert!(binary.check(update).is_err());
        assert!(!update
            .delivery_capabilities()
            .is_subset(&binary.delivery_capabilities()));
    };
    let linked = location_release(&app, BOTH, &doc).unwrap();
    let mut missing = linked.clone();
    assert!(missing.grants.remove(&GrantSpec::Capability {
        name: RECORDING.into()
    }));
    reject(&missing, &linked);
    doc["apple"]["permissions"][PURPOSE] = "Another purpose.".into();
    let changed = location_release(&app, BOTH, &doc).unwrap();
    reject(&linked, &changed);
    doc["grants"] = serde_json::json!(["geolocation"]);
    let foreground = location_release(&app, "geolocation", &doc).unwrap();
    reject(&foreground, &changed);
    doc["apple"]["permissions"][PURPOSE] = "Center the map.".into();
    reject(
        &foreground,
        &location_release(&app, "geolocation", &doc).unwrap(),
    );
}

#[test]
fn ios_device_grants_select_only_the_approved_purpose() {
    let app = App::new();
    for (name, key) in [
        ("device.health-read", "NSHealthShareUsageDescription"),
        ("device.health-write", "NSHealthUpdateUsageDescription"),
        ("device.photos-add", "NSPhotoLibraryAddUsageDescription"),
    ] {
        let required = [GrantSpec::Capability { name: name.into() }];
        let access = |target| apple_access(&app.0, "local/scanner", target, &required);
        let mut doc = serde_json::json!({
            "grants": [name],
            "apple": {"permissions": {
                (key): "  ",
                "NSPhotoLibraryUsageDescription": "Browse albums."
            }}
        });
        app.file("app.json", &doc.to_string());
        let Err(error) = access(Target::Ios) else {
            panic!("accepted a blank purpose for {name}");
        };
        assert_eq!(error.missing_purpose, Some(key));
        assert!(error.message.contains(name));
        assert!(access(Target::Macos).unwrap().purposes.is_empty());

        doc["apple"]["permissions"][key] = "  Track a workout.  ".into();
        app.file("app.json", &doc.to_string());
        assert_eq!(
            access(Target::Ios).unwrap().purposes,
            BTreeMap::from([(key.into(), "Track a workout.".into())])
        );
    }
}

#[test]
fn apple_photo_reader_needs_a_declared_purpose_and_tracks_changes() {
    let app = App::new();
    app.file(
        "modules/scanner/module.contract",
        "module:\n  requires photos.library\n  present scan() -> string\n",
    );
    let record = |purpose: &str| {
        let doc = serde_json::json!({
            "packages":["local/scanner"],"grants":["photos.library"],
            "apple":{"permissions":{"NSPhotoLibraryUsageDescription":purpose}}
        });
        app.file("app.json", &doc.to_string());
        release_for(&app.0, Target::Ios, "shop", &["local/scanner"])
    };
    let reader = record("Read test album").unwrap();
    assert!(reader
        .check(&record("Read a different album").unwrap())
        .is_err());
    assert!(record("  ")
        .unwrap_err()
        .contains("NSPhotoLibraryUsageDescription"));
}

fn cards_schema() -> ModuleSchema {
    meter_schema(
        "type Moved = { card: Id<Card>, deck: Id<Deck> }
module:
  async move(card: Id<Card>, destination: Id<Deck>) -> Moved
",
    )
}

#[test]
fn string_ids_reach_swift_arguments_and_result_fields() {
    let schema = cards_schema();
    let export = export::export_declaration_json(&schema).unwrap();
    let doc: Value = serde_json::from_str(&export).unwrap();
    assert_eq!(doc["operations"][0]["options"]["card"]["type"], "Id<Card>");
    assert_eq!(doc["shapes"]["Moved"]["deck"]["type"], "Id<Deck>");
    let swift = codegen::generate_swift6(&schema, "core", "ExactModules")
        .unwrap()
        .content;
    for entity in ["Card", "Deck"] {
        assert_eq!(
            swift.matches(&format!("struct ExactId_{entity}:")).count(),
            1
        );
    }
    assert!(swift.contains("card: ExactId_Card"));
    assert!(swift.contains("destination: ExactId_Deck"));
    assert!(swift.contains("deck: ExactId_Deck"));
}

#[test]
fn only_swift_needs_declarations_for_string_ids() {
    let schema = meter_schema(
        "type Unused = { key: Id<Book> }\nmodule:\n  async read() -> option<Id<Card>[]>\n",
    );
    let kotlin = codegen::generate_kotlin_package(&schema, &["core"]).unwrap();
    assert_eq!(kotlin.len(), 1);
    assert!(kotlin[0].content.contains("List<String>?"));
    let swift = codegen::generate_swift6_package(&schema, &["core"], "ExactModules").unwrap();
    assert!(swift[0].content.contains("struct ExactId_Card:"));
    assert!(!swift[0].content.contains("ExactId_Book"));
    assert!(swift[1].content.contains("[ExactId_Card]?"));
    let schema = cards_schema();
    assert!(codegen::generate_typescript_dts(&schema)
        .content
        .contains("card: string"));
    assert!(codegen::generate_linux(&schema)
        .unwrap()
        .contains("pub card: String"));
}

#[test]
fn invalid_ids_and_swift_name_collisions_have_a_fix() {
    let numeric = "module:\n  async read() -> Id<Card, number>\n";
    let error = parse::read(numeric, "local/meter").err().unwrap();
    assert!(error.contains("Use `Id<Card>`"), "{error}");
    let mut schema = meter_schema(
        "type ExactId_Card = { card: Id<Card> }\nmodule:\n  async read() -> ExactId_Card\n",
    );
    let errors = schema.validate().unwrap_err();
    assert!(errors.iter().any(|e| e.message.contains("Swift")
        && e.message.contains("Id<Card>")
        && e.message.contains("ExactId_Card")));
    schema.shapes[0].fields[0].ty = TypeRef::Id {
        entity: "bad-name".into(),
    };
    let errors = schema.validate().unwrap_err();
    assert!(errors
        .iter()
        .any(|e| e.code == "module.schema.invalid-id" && !e.fix.is_empty()));
}

#[cfg(target_os = "macos")]
#[test]
fn swift_rejects_swapped_ids_and_round_trips_record_fields_as_strings() {
    use std::process::Command;

    let swift = codegen::generate_swift6(&cards_schema(), "core", "Foundation")
        .unwrap()
        .content;
    let source = swift
        + r#"
public protocol ExactModuleSlice {}
public struct CallContext {}
public struct Hashable {}
public struct RawRepresentable {}
extension Moved: Codable {}
let card = ExactId_Card(rawValue: "01")
let deck = ExactId_Deck(rawValue: "d1")
let args = LocalMeter_MoveArgs(card: card, destination: deck)
let moved = Moved(card: args.card, deck: args.destination)
let data = try JSONEncoder().encode(moved)
let wire = try JSONDecoder().decode([String: String].self, from: data)
precondition(wire == ["card": "01", "deck": "d1"])
let decoded = try JSONDecoder().decode(Moved.self, from: data)
precondition(decoded == moved)
"#;
    let app = App::new();
    let path = app.0.join("main.swift");
    fs::write(&path, &source).unwrap();
    let run = Command::new("swift").arg(&path).output().unwrap();
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    fs::write(
        &path,
        source.replace(
            "card: card, destination: deck",
            "card: deck, destination: card",
        ),
    )
    .unwrap();
    let bad = Command::new("swiftc")
        .arg("-typecheck")
        .arg(path)
        .output()
        .unwrap();
    let reason = String::from_utf8_lossy(&bad.stderr);
    assert!(
        !bad.status.success() && reason.contains("ExactId_Card") && reason.contains("ExactId_Deck"),
        "{reason}"
    );
}

#[test]
fn bindings_preserve_wire_names_and_refuse_ambiguous_fields() {
    let app = App::new();
    let file = "modules/barcode/module.contract";
    for (decl, key) in [
        ("async read(_: number) -> string", "_"),
        ("async read(__: string) -> string", "__"),
        (
            "async read(ModuleCallError: string, n: number) -> string",
            "ModuleCallError",
        ),
        ("async read(foo-bar: string) -> string", "foo-bar"),
        ("async read(validate: string) -> string", "validate"),
        (
            "async read(ModuleCallError: number) -> string",
            "ModuleCallError",
        ),
        ("view bar-code:\n    prop CodingKeys: string", "CodingKeys"),
        (
            "view bar-code:\n    command set(CodingKeys: string) once",
            "CodingKeys",
        ),
    ] {
        app.file(file, &format!("module:\n  {decl}\n"));
        let error = declaration(&app.0, "local/barcode").unwrap_err();
        assert!(
            error.contains("module.contract") && error.contains(key) && error.contains("fix:"),
            "{error}"
        );
    }
    for (decl, left, right) in [
        (
            "async read(fooBar: string, foo_bar: string) -> string",
            "fooBar",
            "foo_bar",
        ),
        (
            "async read(self: string, __self: string) -> string",
            "self",
            "__self",
        ),
        (
            "view bar-code:\n    prop fooBar: string\n    prop foo_bar: string",
            "fooBar",
            "foo_bar",
        ),
        (
            "view bar-code:\n    command set(self: number, __self: number) once",
            "self",
            "__self",
        ),
    ] {
        app.file(file, &format!("module:\n  {decl}\n"));
        let error = declaration(&app.0, "local/barcode").unwrap_err();
        for key in [left, right] {
            assert!(
                error.contains(&format!("`{key}`")) && error.contains("Rust"),
                "{error}"
            );
        }
    }
    app.file(
        file,
        "type default = { in: number }\nmodule:\n  async read(default: number) -> default\n",
    );
    let schema = interface(&app.0, "local/barcode").unwrap();
    let swift = codegen::generate_swift6(&schema, "core", "ExactModules")
        .unwrap()
        .content;
    assert!(swift.contains("struct `default`:") && swift.contains("throws -> `default`"));
    let kt = codegen::generate_kotlin(&schema, "core").unwrap().content;
    assert!(kt.contains("val `in`: Double"));
    let ts = codegen::generate_typescript_dts(&schema).content;
    assert!(ts.contains("read($default: number): Promise<$default>"));
}

fn meter_schema(source: &str) -> ModuleSchema {
    let mut schema = parse::read(source, "local/meter").unwrap().0.schema;
    schema.providers[0].targets = crate::tests::all_targets(&Target::ALL);
    schema
}

#[test]
fn result_names_only_conflict_with_types_the_bindings_use() {
    for name in [
        "Option",
        "Vec",
        "List",
        "ExactNativeInstance",
        "Some",
        "Ok",
        "Err",
        "Array",
        "Uint8Array",
        "ExactHandle",
        "Task",
        "AsyncStream",
        "CaseIterable",
        "CodingKeys",
        "UI",
        "VIEWS",
        "WriteText",
        "Editor",
        "Presentations",
        "Presenter",
        "Double",
    ] {
        let schema = meter_schema(&format!(
            "type {name} = {{ label: string }}\nmodule:\n  async read() -> {name}\n"
        ));
        let export = export::export_declaration_json(&schema).unwrap();
        let doc: Value = serde_json::from_str(&export).unwrap();
        assert_eq!(doc["operations"][0]["answers"], name);
        assert_eq!(doc["shapes"][name]["label"]["type"], "string");
    }
}

#[test]
fn working_identifiers_keep_their_exported_names() {
    for (words, declaration, key) in [
        (
            "receiver get TypeError tailrec fileprivate bool",
            "module:\n  async read($: string) -> string",
            "/operations/0/options/$",
        ),
        (
            "then JSONEncoder JSONDecoder target",
            "module:\n  async read($: number) -> string",
            "/operations/0/options/$",
        ),
        (
            "Copy later Error Json",
            "type Reading = { $: string }\nmodule:\n  async read(x: string) -> Reading",
            "/shapes/Reading/$",
        ),
        (
            "unavailable deinit Bool default_ __owned sliceName",
            "module:\n  view test-box:\n    command focus($: string) once",
            "/views/test-box/commands/0/args/0/name",
        ),
        (
            "extern noncopyable noDerivative fields derivative",
            "module:\n  view test-box:\n    command $(label: string) once",
            "/views/test-box/commands/0/name",
        ),
        (
            "nonsending setparam static tag number names",
            "module:\n  view test-box:\n    event $(payload: string)",
            "/views/test-box/events/0/name",
        ),
        (
            "objc reverse require Operations v companion",
            "module:\n  async $() -> string",
            "/operations/0/name",
        ),
        (
            "declare addressWithOwner func Editor LocalMeterCoreSlice dynamicType",
            "module:\n  view test-box:\n    prop $: number",
            "/views/test-box/props/0/name",
        ),
        (
            "RawValue Class Key Hashable NaN",
            "type $ = { label: string }\nmodule:\n  async read(x: string) -> $",
            "/operations/0/answers",
        ),
        (
            "dependsOn XCTest Option debugger this namespace",
            "module:\n  view test-box:\n    command $() once",
            "/views/test-box/commands/0/name",
        ),
    ] {
        for name in words.split_whitespace() {
            let schema = meter_schema(&declaration.replace('$', name));
            let export = export::export_declaration_json(&schema).unwrap();
            let doc: Value = serde_json::from_str(&export).unwrap();
            let value = doc.pointer(&key.replace('$', name)).expect(name);
            if key.ends_with('$') {
                assert!(value.is_object(), "{name}");
            } else {
                assert_eq!(value, name);
            }
        }
    }
}

#[test]
fn typescript_accepts_symbol_as_a_parameter() {
    let schema = meter_schema("module:\n  async read(symbol: string) -> string\n");
    let ts = codegen::generate_typescript_dts(&schema).content;
    assert!(
        ts.contains("export function read(symbol: string): Promise<string>;"),
        "{ts}"
    );
}

#[test]
fn linux_preserves_property_diagnostics_for_unescaped_fields() {
    let schema = meter_schema("module:\n  view test-box:\n    prop Editor: number\n");
    let linux = codegen::generate_linux(&schema).unwrap();
    assert!(
        linux.contains(
            r#"props.get("Editor").ok_or("missing editor")?.parse().map_err(|_| "invalid editor")"#
        ),
        "{linux}"
    );
}

#[test]
fn emitted_type_references_reserve_their_host_names() {
    for (host, name, member) in [
        ("Rust", "Vec", "async send(data: bytes) -> string"),
        ("Rust", "Vec", "async send(data: string[]) -> string"),
        (
            "Rust",
            "Option",
            "async send(value: option<string>) -> string",
        ),
        ("Kotlin", "List", "async send(data: string[]) -> string"),
        (
            "TypeScript",
            "Array",
            "async send(data: string[]) -> string",
        ),
        (
            "TypeScript",
            "Uint8Array",
            "async send(data: bytes) -> string",
        ),
        ("Swift", "Double", "async send(value: number) -> string"),
        ("Swift", "Double", "view test-box:\n    prop amount: number"),
        ("Swift", "Double", "stream values: number lossless(2)"),
        (
            "Swift",
            "CancellationError",
            "stream values: string latest-value",
        ),
        ("Swift", "AsyncStream", "stream values: string lossless(2)"),
        (
            "Swift",
            "ExactNativeInstance",
            "view test-box:\n    prop name: string",
        ),
        ("Rust", "Editor", "present show() -> string"),
        ("Rust", "Presenter", "present show() -> string"),
        ("Rust", "Presentations", "present show() -> string"),
    ] {
        let schema = meter_schema(&format!(
            "type {name} = {{ label: string }}\nmodule:\n  async read() -> {name}\n  {member}\n"
        ));
        let errors = schema.validate().expect_err(member);
        assert!(
            errors.iter().any(|e| e.path == format!("shapes.{name}")
                && e.message.contains(host)
                && e.message.contains(name)
                && !e.fix.is_empty()),
            "{member}: {errors:?}"
        );
    }
}
