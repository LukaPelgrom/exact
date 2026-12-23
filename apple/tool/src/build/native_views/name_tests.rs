use super::*;
use crate::build::native_views::{calls, views};

pub(super) fn meter_bindings(contract: &str) -> String {
    let app = tempfile::tempdir().unwrap();
    let root = app.path();
    let dir = root.join("modules/meter");
    fs::create_dir_all(&dir).unwrap();
    fs::write(root.join("app.json"), r#"{"packages":["local/meter"]}"#).unwrap();
    fs::write(dir.join("module.contract"), contract).unwrap();
    let schema = local::interface(root, "local/meter").unwrap();
    let mut bindings = codegen::generate_swift6(&schema, "core", "ExactModules")
        .unwrap()
        .content;
    calls::adapter(&schema, "LocalMeter", "MeterModule", &mut bindings);
    views::emit(&schema, "LocalMeter", "MeterModule", &mut bindings);
    bindings
}

#[test]
fn contextual_names_keep_their_spelling_in_calls_and_commands() {
    let bindings = meter_bindings(
        "module:
  async any() -> string
  view meter-view:
    command Protocol(label: string) once
    command Type() once
",
    );
    for expected in [
        "func any(context:",
        "provider.any(context:args:)",
        "case Protocol(label: String)",
        "perform(.Protocol(label:",
        "case `Type`",
        "perform(.`Type`)",
    ] {
        assert!(
            bindings.contains(expected),
            "missing {expected} in {bindings}"
        );
    }
}

#[test]
#[ignore = "type-checks the provider adapters against both Apple SDKs"]
fn compile_provider_names() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let words = codegen::host_identifiers();
    let mut sources = Vec::new();
    for kind in ["value", "lossless(2)", "latest-value", "views"] {
        let mut contract = String::from("module:\n");
        let mut provider = String::from("@MainActor final class MeterModule: ExactModule {\n");
        if kind == "views" {
            // The generated event methods capitalize their first letter.
            for (index, upper) in [false, true].into_iter().enumerate() {
                let mut props = format!("  view meter-props{index}:\n");
                let mut events = format!("  view meter-events{index}:\n");
                let mut commands = format!("  view meter-commands{index}:\n");
                let mut units = format!("  view meter-unit{index}:\n");
                for &word in &words {
                    if word.as_bytes()[0].is_ascii_uppercase() != upper {
                        continue;
                    }
                    if word != "CodingKeys" {
                        writeln!(props, "    prop {word}: string").unwrap();
                    }
                    let arg = match word {
                        "CodingKeys" | "target" => "sample",
                        _ => word,
                    };
                    writeln!(commands, "    command {word}({arg}: string) once").unwrap();
                    writeln!(events, "    event {word}({word}: string)").unwrap();
                    writeln!(units, "    command {word}() once").unwrap();
                }
                contract.extend([props, events, commands, units]);
            }
        } else {
            for &word in &words {
                if kind == "value" {
                    if matches!(word, "context" | "destroy") {
                        continue;
                    }
                    writeln!(contract, "  value {word}: string").unwrap();
                    writeln!(provider, "  var `{word}`: String {{ {word:?} }}").unwrap();
                } else {
                    writeln!(contract, "  stream {word}: string {kind}").unwrap();
                    writeln!(provider, "  func `{word}`(context: CallContext) -> AsyncStream<String> {{ .init {{ $0.finish() }} }}").unwrap();
                }
            }
        }
        let source = format!(
            "import Foundation\nimport ExactAppModules\n{}\n{provider}}}\n",
            meter_bindings(&contract)
        );
        let path = format!("Provider{}.swift", sources.len());
        fs::write(dir.join(&path), source).unwrap();
        sources.push(path);
    }
    for (sdk, target) in [
        ("macosx", "arm64-apple-macos14"),
        ("iphoneos", "arm64-apple-ios17"),
    ] {
        let compile = |args: &[&str]| {
            let mut flags = strings(&[
                "--sdk",
                sdk,
                "swiftc",
                "-swift-version",
                "6",
                "-target",
                target,
                "-I",
                ".",
            ]);
            flags.extend(strings(args));
            crate::run_swift_in(dir, &flags, dir).unwrap();
        };
        for module in ["ExactModules", "ExactAppModules"] {
            let src = root().join(format!("modules/apple-runtime/{module}.swift"));
            compile(&[
                "-emit-module",
                "-module-name",
                module,
                src.to_str().unwrap(),
            ]);
        }
        for path in &sources {
            compile(&["-typecheck", path]);
        }
    }
}
