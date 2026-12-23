use super::*;
use crate::{export, tests::all_targets, Target};
use serde_json::{json, Value as Json};

fn fixture() -> ModuleSchema {
    let field = json!({"name":"sample", "type":{"kind":"int", "min":0}});
    let flag = json!({"kind":"named","name":"Flag"});
    serde_json::from_value(json!({
        "package_id":"local/meter", "kind":"app-local",
        "slices":[{"name":"core"}],
        "providers":[{"name":"default","targets":all_targets(&Target::ALL)}],
        "enums":[{"name":"Flag","members":["ready"]}],
        "shapes":[{"name":"Reading","fields":[field,{"name":"stateOfMeter","type":flag}]}],
        "operations":[{"slice":"core","name":"read","args":[field],"affinity":"pool",
                       "result":{"kind":"named","name":"Reading"}}],
        "published_values":[{"slice":"core","name":"latest","type":flag}],
        "streams":[{"slice":"core","name":"feed","item":flag,"contract":{"kind":"lossless","capacity":1}}],
        "views":[{"name":"meter-view","slice":"core","props":[field],
                  "commands":[{"name":"reset","args":[field],"replay":"once"}],
                  "events":[{"name":"changed","payload":flag}]}]
    })).unwrap()
}

fn fixture_reserves_type(name: &str) -> bool {
    matches!(
        name,
        "CaseIterable"
            | "AsyncStream"
            | "CancellationError"
            | "ExactNativeEvents"
            | "ExactNativeFactory"
            | "ExactNativeInstance"
    ) || conflict(name, Type).is_some()
}

#[test]
fn every_host_name_keeps_its_wire_key_or_has_a_field_diagnostic() {
    let original = serde_json::to_value(fixture()).unwrap();
    for word in host_identifiers().into_iter().chain(["_", "foo-bar"]) {
        for (pointer, path, code) in [
            (
                "/operations/0/args/0/name",
                "operations.read.args.",
                "field",
            ),
            ("/shapes/0/fields/0/name", "shapes.Reading.", "field"),
            ("/enums/0/members/0", "enums.Flag.", "enum-member"),
            (
                "/views/0/commands/0/name",
                "views.meter-view.commands.",
                "view-command",
            ),
            (
                "/views/0/commands/0/args/0/name",
                "views.meter-view.commands.reset.args.",
                "field",
            ),
            ("/views/0/props/0/name", "views.meter-view.props.", "field"),
            (
                "/views/0/events/0/name",
                "views.meter-view.events.",
                "view-event",
            ),
            ("/operations/0/name", "operations.", "operation"),
            ("/published_values/0/name", "published_values.", "published"),
            ("/streams/0/name", "streams.", "stream"),
            ("/shapes/0/name", "shapes.", "shape"),
            ("/enums/0/name", "enums.", "enum"),
        ] {
            let mut data = original.clone();
            *data.pointer_mut(pointer).unwrap() = json!(word);
            if path == "shapes." {
                data["operations"][0]["result"]["name"] = json!(word);
            }
            if path == "enums." {
                data["shapes"][0]["fields"][1]["type"]["name"] = json!(word);
                data["published_values"][0]["type"]["name"] = json!(word);
                data["streams"][0]["item"]["name"] = json!(word);
                data["views"][0]["events"][0]["payload"]["name"] = json!(word);
            }
            let schema: ModuleSchema = serde_json::from_value(data).unwrap();
            let invalid = word == "_" || (word == "foo-bar" && code != "enum-member");
            if path == "enums." && word == "CodingKeys" {
                let errors = schema.validate().unwrap_err();
                assert!(errors
                    .iter()
                    .any(|e| e.path == "shapes.Reading.stateOfMeter"
                        && e.message.contains(word)
                        && !e.fix.is_empty()));
                continue;
            }
            let reserved = match path {
                "shapes." if matches!(word, "From" | "Default") => true,
                "enums." if matches!(word, "Props" | "Command") => true,
                "shapes." | "enums." => fixture_reserves_type(word),
                "operations." => matches!(word, "calls" | "destroy"),
                "published_values." => matches!(word, "context" | "destroy"),
                "operations.read.args." => {
                    matches!(word, "validate" | "ModuleCallError" | "CodingKeys")
                }
                "views.meter-view.commands.reset.args." => matches!(word, "target" | "CodingKeys"),
                "enums.Flag." => matches!(word, "rawValue" | "allCases" | "RawValue" | "AllCases"),
                _ => code == "field" && word == "CodingKeys",
            };
            if invalid || reserved {
                let want = if reserved { "reserved" } else { code };
                let errors = schema.validate().unwrap_err();
                assert!(
                    errors
                        .iter()
                        .any(|e| e.code == format!("module.schema.{want}")
                            && e.path == format!("{path}{word}")
                            && !e.fix.is_empty()),
                    "{path}{word}: {errors:?}"
                );
                continue;
            }
            let doc: Json =
                serde_json::from_str(&export::export_declaration_json(&schema).unwrap()).unwrap();
            let view = &doc["views"]["meter-view"];
            let op = &doc["operations"][0];
            let key = match path {
                "shapes." => &doc["shapes"][word],
                "enums." => &doc["enums"][word],
                "operations." => &op["name"],
                "published_values." => &doc["publishedValues"][word],
                "streams." => &doc["streams"][word],
                "operations.read.args." => &op["options"][word],
                "shapes.Reading." => &doc["shapes"]["Reading"][word],
                "enums.Flag." => &doc["enums"]["Flag"][0],
                "views.meter-view.commands.reset.args." => &view["commands"][0]["args"][0]["name"],
                "views.meter-view.commands." => &view["commands"][0]["name"],
                "views.meter-view.events." => &view["events"][0]["name"],
                _ => &view["props"][0]["name"],
            };
            assert!(
                match path {
                    "published_values." => key == "core",
                    "enums." => key == &json!(["ready"]),
                    "shapes." | "streams." | "operations.read.args." | "shapes.Reading." =>
                        key.is_object(),
                    _ => key == word,
                },
                "{path}{word}: {key}"
            );
        }
    }
}

#[test]
fn collisions_name_both_sources_in_the_emitting_scope() {
    for (path, left, right, host, emitted) in [
        ("/operations", "fooBar", "foo_bar", "Rust", "foo_bar"),
        (
            "/views/0/events",
            "default",
            "default_",
            "Swift",
            "emitDefault",
        ),
        (
            "/views/0/events",
            "fooBar",
            "foo_bar",
            "Swift",
            "emitFooBar",
        ),
        (
            "/views/0/events",
            "fooBar",
            "foo_bar",
            "Rust",
            "emit_foo_bar",
        ),
        ("/views/0/commands", "foo", "Foo", "Rust", "Foo"),
        ("/shapes/0/fields", "fooBar", "foo_bar", "Rust", "foo_bar"),
        ("/operations/0/args", "self", "__self", "Rust", "__self"),
    ] {
        let mut data = serde_json::to_value(fixture()).unwrap();
        let scope = data.pointer_mut(path).unwrap().as_array_mut().unwrap();
        scope[0]["name"] = json!(left);
        scope.push(scope[0].clone());
        scope.last_mut().unwrap()["name"] = json!(right);
        let schema: ModuleSchema = serde_json::from_value(data).unwrap();
        let errors = schema.validate().expect_err(path);
        assert!(
            errors.iter().any(|e| e.message.contains(host)
                && [left, right, emitted]
                    .iter()
                    .all(|name| e.message.contains(&format!("`{name}`")))
                && !e.fix.is_empty()),
            "{path}: {errors:?}"
        );
    }
}

#[test]
fn generated_names_depend_on_the_bindings_in_scope() {
    for (name, host, binding) in [
        ("Destroy", "Rust", "destroy"),
        ("From", "Rust", "From"),
        ("Default", "Rust", "Default"),
        ("MeterModule", "Swift", "local/meter"),
        ("ReadArgs", "Rust", "read"),
        ("LocalMeter_ReadArgs", "Swift", "read"),
    ] {
        let mut schema = fixture();
        if name == "Destroy" {
            schema.operations[0].name = name.into();
        } else {
            schema.shapes[0].name = name.into();
            schema.operations[0].result = TypeRef::Named { name: name.into() };
        }
        let errors = schema.validate().expect_err(name);
        assert!(
            errors.iter().any(
                |e| [name, host, binding].iter().all(|s| e.message.contains(s))
                    && !e.fix.is_empty()
            ),
            "{name}: {errors:?}"
        );
    }
}

#[test]
fn working_names_remain_available_outside_the_conflicting_scope() {
    let mut schema = fixture();
    schema.views.clear();
    schema.shapes[0].name = "Props".into();
    schema.operations[0].result = TypeRef::Named {
        name: "Props".into(),
    };
    let field = &mut schema.operations[0].args[0];
    field.ty = TypeRef::String { max_bytes: None };
    field.name = "ModuleCallError".into();
    let mut arg = field.clone();
    arg.name = "_0".into();
    schema.operations[0].args.push(arg);
    schema.validate().unwrap();
    let mut view = fixture().views.remove(0);
    view.props[0].name = "_foo".into();
    let mut prop = view.props[0].clone();
    prop.name = "_self".into();
    view.props.push(prop);
    schema.views.push(view.clone());
    view.name = "other-meter".into();
    schema.views.push(view);
    let events = &mut schema.views[0].events;
    events[0].name = "default".into();
    let mut other = events[0].clone();
    other.name = "default_".into();
    other.payload = TypeRef::Unit;
    events.push(other);
    schema.validate().unwrap();
}

#[test]
fn linux_validation_names_the_key_before_rust_escaping() {
    let mut schema = fixture();
    schema.published_values.clear();
    schema.streams.clear();
    let op = &mut schema.operations[0];
    op.result = TypeRef::Unit;
    op.args[0].name = "Self".into();
    op.args[0].ty = TypeRef::Float {
        min: None,
        max: None,
    };
    let view = &mut schema.views[0];
    view.commands.clear();
    view.events.clear();
    view.props[0].name = "type".into();
    view.props[0].ty = TypeRef::Bool;
    let linux = generate_linux(&schema).unwrap();
    assert!(linux.contains("Self: must be finite"));
    assert!(linux.contains("missing type") && linux.contains("invalid type"));
}

// Keep every legal use in the compiler input, even when the same name is
// reserved in another position. Each package has its own type namespace.
fn compiler_cases() -> impl Iterator<Item = (usize, &'static str, ModuleSchema)> {
    let words = host_identifiers();
    // Offset the enum names so the two type declarations never shadow each other.
    let mut enums = Vec::from_iter(words.iter().copied());
    enums.rotate_left(1);
    words
        .into_iter()
        .zip(enums)
        .enumerate()
        .map(|(i, (word, variant))| {
            let mut schema = fixture();
            schema.package_id = format!("local/meter{i}");
            let op = &mut schema.operations[0];
            let shape = &mut schema.shapes[0];
            let assign = |name: &mut String, at| {
                let blocked = match at {
                    Type => fixture_reserves_type(word) || conflict(word, RecordResult).is_some(),
                    Argument => conflict(word, Validation).is_some(),
                    Operation => conflict(&snake_ident(word), Method).is_some(),
                    _ => false,
                };
                if !blocked && conflict(word, at).is_none() {
                    *name = word.to_owned();
                }
            };
            assign(&mut shape.name, Type);
            assign(&mut shape.fields[0].name, Field);
            assign(&mut op.name, Operation);
            assign(&mut op.args[0].name, Argument);
            assign(&mut schema.enums[0].members[0], Case);
            op.result = TypeRef::Named {
                name: shape.name.clone(),
            };
            if !fixture_reserves_type(variant)
                && !matches!(variant, "Props" | "Command" | "CodingKeys")
            {
                schema.enums[0].name = variant.into();
                let ty = TypeRef::Named {
                    name: variant.into(),
                };
                shape.fields[1].ty = ty.clone();
                schema.published_values[0].ty = ty.clone();
                schema.streams[0].item = ty.clone();
                schema.views[0].events[0].payload = ty;
            }
            schema.validate().unwrap();
            (i, word, schema)
        })
}

#[test]
fn keyword_spellings_are_confined_to_source_identifiers() {
    for (_, word, schema) in compiler_cases() {
        let op = &schema.operations[0];
        let arg = &op.args[0].name;
        let case = &schema.enums[0].members[0];
        let swift = generate_swift6(&schema, "core", "ExactModules")
            .unwrap()
            .content;
        let kt = generate_kotlin(&schema, "core").unwrap().content;
        let ts = generate_typescript_dts(&schema).content;
        assert!(swift.contains(&format!("case {} = {case:?}", swift_member(case))));
        assert!(swift.contains(&format!("invalidArgument(field: {arg:?},")));
        assert!(kt.contains(&format!("require({} >= 0L)", kotlin(arg))));
        assert!(kt.contains(&format!("\"{arg}: below minimum 0\"")));
        let flag = &schema.enums[0].name;
        if TYPESCRIPT.keywords.contains(&flag.as_str()) || TYPESCRIPT.reserves(flag, TypeKeyword) {
            assert!(ts.contains(&format!("type ${flag} = ")));
            assert!(ts.contains(&format!("stateOfMeter: ${flag};")));
        }
        if TYPESCRIPT.reserves(word, TypeKeyword) {
            assert!(
                ts.contains(&format!("export function {word}({word}: number)")),
                "{ts}"
            );
        }
        if TYPESCRIPT.keywords.contains(&word) {
            assert!(ts.contains(&format!("function ${word}(${word}: number)")));
            assert!(ts.contains(&format!("export {{ ${word} as {word} }};")));
        }
    }
}

#[test]
#[ignore = "requires the macOS and iOS SDKs, kotlinc, tsc and rustc"]
fn compile_host_names() {
    use std::{fs, process::Command};
    let dir = std::env::temp_dir().join(format!("module-names-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let run = |cmd: &mut Command| {
        let output = cmd.current_dir(&dir).output().unwrap();
        assert!(
            output.status.success(),
            "{cmd:?}\n{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    };
    let runtime = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap();
    let mut kotlinc = Command::new("kotlinc");
    kotlinc.arg(runtime.join("android-runtime/ExactModules.kt"));
    let mut kt = String::from("fun main() {\n");
    let mut ts = String::new();
    let mut client = String::new();
    let mut swift = String::from(
        r#"import ExactModules
import Foundation

func check<R: Codable, A: Decodable>(_ record: R.Type, _ args: A.Type,
    _ key: String, _ member: String, _ argument: String, _ validate: (A) throws -> Void) throws {
    let wire: [String: Any] = [key: 1, "stateOfMeter": member]
    let input = try JSONSerialization.data(withJSONObject: wire)
    let value = try JSONDecoder().decode(record, from: input)
    let output = try JSONEncoder().encode(value)
    let decoded = try JSONSerialization.jsonObject(with: output) as! NSDictionary
    precondition(decoded == wire as NSDictionary)
    let bad = try JSONSerialization.data(withJSONObject: [argument: -1])
    do {
        try validate(JSONDecoder().decode(args, from: bad))
        fatalError("accepted a negative argument")
    } catch ModuleCallError.invalidArgument(let field, _) {
        precondition(field == argument)
    }
}
"#,
    );
    let mut rust = String::new();
    for (i, _, schema) in compiler_cases() {
        let file = format!("Meter{i}.kt");
        fs::write(
            dir.join(&file),
            generate_kotlin(&schema, "core").unwrap().content,
        )
        .unwrap();
        kotlinc.arg(file);
        let op = &schema.operations[0];
        let arg = &op.args[0].name;
        let record = &schema.shapes[0];
        let field = &record.fields[0].name;
        let member = &schema.enums[0].members[0];
        let package = format!("exact.modules.local_meter{i}");
        let class = kotlin(&record.name);
        let flag = kotlin(&schema.enums[0].name);
        writeln!(
            kt,
            r#"    val value{i} = {package}.{class}(1L, {package}.{flag}.values().single())
    check(value{i}.javaClass.getDeclaredField("{field}").name == "{field}")
    check(value{i}.stateOfMeter.wire == "{member}")"#
        )
        .unwrap();
        ts.push_str(&generate_typescript_dts(&schema).content);
        writeln!(
            client,
            r#"import {{ {} as call{i}, {} as Record{i} }} from "{}";
const answer{i}: Promise<Record{i}> = call{i}(1);
answer{i}.then(value => value.{field}.toFixed());"#,
            op.name, record.name, schema.package_id
        )
        .unwrap();
        writeln!(
            rust,
            "mod meter{i} {{\n{}\n}}",
            generate_rust(&schema, "core").unwrap().content
        )
        .unwrap();
        let code = generate_swift6(&schema, "core", "ExactModules")
            .unwrap()
            .content;
        let shape = swift_type_name(&record.name);
        let flag = swift_type_name(&schema.enums[0].name);
        let args = args_name(&schema, op);
        let body = code.split_once("import ExactModules").unwrap().1;
        writeln!(
            swift,
            r#"enum Meter{i} {{
{body}
}}
extension Meter{i}.{shape}: Codable {{}}
extension Meter{i}.{flag}: Codable {{}}
extension Meter{i}.{args}: Decodable {{}}
extension Meter{i} {{
    static func verify() throws {{
        typealias Payload = {shape}
        try check(Payload.self, {args}.self, "{field}", "{member}", "{arg}") {{ try $0.validate() }}
    }}
}}
try Meter{i}.verify()"#
        )
        .unwrap();
    }
    fs::write(dir.join("Main.kt"), kt + "}\n").unwrap();
    fs::write(dir.join("client.ts"), client).unwrap();
    fs::write(dir.join("names.rs"), rust).unwrap();
    fs::write(dir.join("names.d.ts"), ts).unwrap();
    fs::write(dir.join("names.swift"), swift).unwrap();
    run(Command::new("rustc").args([
        "--edition=2024",
        "--crate-type=lib",
        "--emit=metadata",
        "names.rs",
    ]));
    run(Command::new("tsc").args([
        "--strict",
        "--noEmit",
        "--target",
        "es2022",
        "names.d.ts",
        "client.ts",
    ]));
    run(kotlinc.args(["Main.kt", "-include-runtime", "-d", "meter.jar"]));
    run(Command::new("java").args(["-jar", "meter.jar"]));
    for (sdk, target) in [
        ("macosx", "arm64-apple-macos14"),
        ("iphoneos", "arm64-apple-ios17"),
    ] {
        let flags = [
            "--sdk",
            sdk,
            "swiftc",
            "-swift-version",
            "6",
            "-target",
            target,
        ];
        let mut compiler = Command::new("xcrun");
        compiler.args(flags);
        if sdk == "macosx" {
            compiler.args(["-emit-library", "-o", "libExactModules.dylib"]);
        }
        run(compiler
            .args(["-emit-module", "-module-name", "ExactModules"])
            .arg(runtime.join("apple-runtime/ExactModules.swift")));
        run(Command::new("xcrun")
            .args(flags)
            .args(["-typecheck", "-I", ".", "names.swift"]));
        if sdk == "macosx" {
            run(Command::new("swift").args([
                "-swift-version",
                "6",
                "-I",
                ".",
                "-L",
                ".",
                "-lExactModules",
                "names.swift",
            ]));
        }
    }

    fs::remove_dir_all(dir).unwrap();
}
