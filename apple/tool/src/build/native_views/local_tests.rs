#[path = "local_cache_tests.rs"]
mod cache;
#[path = "device_provider_tests.rs"]
mod device;
#[path = "name_tests.rs"]
mod names;
mod rebuild_tests;
use super::*;
use names::meter_bindings;

const READING_TYPES: &str = "type default = { self: number? }
type Report = {
  id: string,
  label: string?,
  flag: bool?,
  reading: default?,
  samples: number[]?,
  values: option<number>[],
}
";

#[test]
fn ios_check_and_build_identify_the_missing_photo_purpose() {
    let app = tempfile::tempdir().unwrap();
    let root = app.path();
    let dir = root.join("modules/scanner");
    fs::create_dir_all(dir.join("ios")).unwrap();
    fs::write(dir.join("ios/Scanner.swift"), "").unwrap();
    fs::write(
        dir.join("module.contract"),
        "module:\n  requires photos.library\n  view photo-card:\n    prop index: number\n",
    )
    .unwrap();
    let entry = root.join("app.contract");
    fs::write(
        &entry,
        r#"use photo-card from "local/scanner"
component App:
  view:
    photo-card index=1 width=100 height=100
"#,
    )
    .unwrap();
    let mut manifest = serde_json::json!({
        "app":{"name":"Reader","id":"org.example.reader"},
        "packages":["local/scanner"],"grants":["photos.library"]
    });
    fs::write(root.join("app.json"), manifest.to_string()).unwrap();
    let plan = contract::compile_path(&entry).unwrap();
    let check = crate::admit_ios_plan(&plan, root, false).unwrap_err();
    let [issue] = check.as_slice() else {
        panic!("{check:?}");
    };
    let key = "apple.permissions.NSPhotoLibraryUsageDescription";
    assert_eq!(issue.key.as_deref(), Some(key));
    assert!(issue.message.contains("photos.library"));
    let hint = issue.guidance.as_deref().unwrap();
    assert!(hint.contains("app.json") && hint.contains(key), "{hint}");

    let options = crate::build::Options {
        simulator: true,
        development: true,
        reference: false,
    };
    let build = crate::build::build_app_core_from(options, "reader", &entry)
        .unwrap_err()
        .outcome();
    let [finding] = build.findings.as_slice() else {
        panic!("{:?}", build.findings);
    };
    assert_eq!(finding.class, exact_diag::Class::Finding);
    assert_eq!(finding.actual, issue.key);
    assert_eq!(finding.expected, issue.guidance);
    assert_eq!(finding.message, issue.message);

    manifest["apple"]["permissions"]["NSPhotoLibraryUsageDescription"] = "Read a test album".into();
    fs::write(root.join("app.json"), manifest.to_string()).unwrap();
    crate::admit_ios_plan(&plan, root, false).unwrap();
}

#[test]
fn the_shared_module_header_omits_ios_presentation_retirement() {
    assert!(!super::super::calls::HEADER.contains("exact_app_modules_retire"));
}

#[test]
fn swift_dispatch_preserves_underscores_in_argument_types() {
    for (op, args) in [
        ("load_items", "LocalMeter_Load_itemsArgs"),
        ("loadItems", "LocalMeter_LoadItemsArgs"),
    ] {
        let bindings = meter_bindings(&format!("module:\n  async {op}(label: string) -> string\n"));
        for pattern in [
            format!("struct {args}:"),
            format!("func {op}(context: CallContext, args: {args})"),
            format!("extension {args}: Decodable"),
            format!("decode({args}.self,"),
            format!("(CallContext, {args}) async throws -> String = provider.{op}("),
        ] {
            let count = bindings.matches(&pattern).count();
            assert_eq!(count, 1, "expected one {pattern} in {bindings}");
        }
    }
}

#[test]
fn swift_checks_cancellation_before_encoding_a_task_record_with_bytes() {
    let bindings =
        meter_bindings("type Task = { payload: bytes }\nmodule:\n  async read() -> Task\n");
    let (call, reply) = bindings
        .split_once("try Swift.Task.checkCancellation()")
        .unwrap_or_else(|| panic!("{bindings}"));
    assert!(call.contains("try await call(context, args)"), "{bindings}");
    assert!(reply.contains("ExactByteLayout.record"), "{bindings}");
    assert!(reply.contains("JSONEncoder().encode(result)"), "{bindings}");
}

#[test]
fn ios_encodes_every_field_of_records_with_options() {
    let bindings = meter_bindings(&format!(
        "{READING_TYPES}module:\n  async report() -> Report\n"
    ));
    for key in [
        "`self`", "id", "label", "flag", "reading", "samples", "values",
    ] {
        assert!(
            bindings.contains(&format!("encode(self.{key}, forKey: .{key})")),
            "{bindings}"
        );
    }
}

#[test]
fn selects_a_live_provider_and_emits_an_ordered_subscription() {
    let app = tempfile::tempdir().unwrap();
    let root = app.path();
    let dir = root.join("modules/first");
    fs::create_dir_all(dir.join("ios")).unwrap();
    fs::write(dir.join("ios/Provider.swift"), "").unwrap();
    fs::write(
        root.join("app.json"),
        r#"{"app":{"id":"dev.exact.live","name":"Live"},"packages":["local/first"]}"#,
    )
    .unwrap();
    fs::write(
        dir.join("module.contract"),
        "module:\n  stream samples: string lossless(10)\n",
    )
    .unwrap();
    let entry = root.join("app.contract");
    fs::write(
        &entry,
        r#"use samples from "local/first"
component App:
  resource latest = samples() as shape string
  view:
    text latest
"#,
    )
    .unwrap();
    let plan = contract::compile_path(&entry).unwrap();
    let local = ios(&plan, root).unwrap();
    assert!(local.providers[0].bindings.contains("AsyncStream<String>"));
    assert_eq!(
        local.provider_archives(root),
        [root.join("libLocalFirst.a")]
    );
    assert!(local.calls);
    assert!(!local.background_calls);
}

#[test]
fn background_calls_selects_only_eligible_local_operations() {
    let cases = [
        (
            "stream-only",
            "module:\n  stream samples: string lossless(10)\n",
            "use samples from \"local/pkg\"\ncomponent App:\n  resource latest = samples() as shape string\n  view:\n    text latest\n",
            false,
        ),
        (
            "async-op",
            "module:\n  async fetch() -> string\n",
            "use fetch from \"local/pkg\"\ncomponent App:\n  mutation out as shape string\n  action run:\n    send out = fetch()\n  view:\n    button \"Go\" press=run\n",
            true,
        ),
        (
            "present-op",
            "module:\n  present scan() -> string\n",
            "use scan from \"local/pkg\"\ncomponent App:\n  mutation out as shape string\n  action run:\n    send out = scan()\n  view:\n    button \"Go\" press=run\n",
            true,
        ),
    ];
    for (label, module_src, app_src, expect_bg) in cases {
        let app = tempfile::tempdir().unwrap();
        let root = app.path();
        let dir = root.join("modules/pkg");
        fs::create_dir_all(dir.join("ios")).unwrap();
        fs::write(dir.join("ios/Provider.swift"), "").unwrap();
        fs::write(dir.join("module.contract"), module_src).unwrap();
        fs::write(
            root.join("app.json"),
            r#"{"app":{"id":"dev.exact.bg","name":"BG"},"packages":["local/pkg"]}"#,
        )
        .unwrap();
        let entry = root.join("app.contract");
        fs::write(&entry, app_src).unwrap();
        let plan = contract::compile_path(&entry).unwrap();
        let pkg = ios(&plan, root).unwrap();
        assert!(pkg.calls, "{label}: foreground calls should be enabled");
        assert_eq!(
            pkg.background_calls, expect_bg,
            "{label}: unexpected background_calls selection"
        );
    }
}

#[test]
fn permission_requires_an_app_declared_purpose_for_the_selected_grant() {
    let app = tempfile::tempdir().unwrap();
    let root = app.path();
    let dir = root.join("modules/camera");
    fs::create_dir_all(dir.join("ios")).unwrap();
    fs::write(dir.join("ios/Provider.swift"), "").unwrap();
    let entry = root.join("app.contract");
    fs::write(
        &entry,
        r#"use scan from "local/camera"
component App:
  mutation answer as shape string
  action capture:
    send answer = scan()
  view:
    button "Scan" press=capture
"#,
    )
    .unwrap();
    let mut manifest =
        serde_json::json!({"app":{"name":"Scan","id":"test.scan"},"packages":["local/camera"]});
    for (grant, key, capture) in [
        ("media.camera", "NSCameraUsageDescription", true),
        ("media.microphone", "NSMicrophoneUsageDescription", true),
        ("geolocation", "NSLocationWhenInUseUsageDescription", false),
    ] {
        fs::write(
            dir.join("module.contract"),
            format!("module:\n  requires {grant}\n  present scan() -> string\n"),
        )
        .unwrap();
        manifest["grants"] = serde_json::json!([grant]);
        fs::write(root.join("app.json"), manifest.to_string()).unwrap();
        let plan = contract::compile_path(&entry).unwrap();
        let errors = crate::admit::admit_ios_plan(&plan, root, false).unwrap_err();
        let [refused] = errors.as_slice() else {
            panic!("expected a missing purpose for {grant}, got {errors:?}");
        };
        let field = format!("apple.permissions.{key}");
        assert_eq!(refused.key.as_deref(), Some(field.as_str()));
        assert!(refused.message.contains(grant), "{refused:?}");
        let hint = refused.guidance.as_deref().unwrap();
        assert!(hint.contains("app.json") && hint.contains(&field), "{hint}");
        manifest["apple"]["permissions"][key] = "Find an item.".into();
        fs::write(root.join("app.json"), manifest.to_string()).unwrap();
        let package = ios(&plan, root).unwrap();
        assert_eq!(package.purposes.len(), 1);
        assert_eq!(package.purposes[key], "Find an item.");
        assert_eq!(package.needs_capture_permission(), capture);
    }
    fs::write(
        dir.join("module.contract"),
        "module:\n  requires auth.redirect\n  present scan() -> string\n",
    )
    .unwrap();
    manifest["grants"] = serde_json::json!(["auth.redirect"]);
    fs::write(root.join("app.json"), manifest.to_string()).unwrap();
    let plan = contract::compile_path(&entry).unwrap();
    let refused = resolve(&plan, root, Target::Ios).err().unwrap();
    assert!(refused.contains("urlSchemes"), "{refused}");
    manifest["host"] = serde_json::json!({"ios":{"urlSchemes":["appauth"]}});
    fs::write(root.join("app.json"), manifest.to_string()).unwrap();
    let package = resolve(&plan, root, Target::Ios).unwrap();
    assert!(package.callbacks.contains("appauth") && package.purposes.is_empty());
    manifest["protocol_handlers"] = serde_json::json!([
        {"protocol":"sample","url":"/p/%s"},
        {"protocol":"appauth","url":"/unexpected/%s"}
    ]);
    fs::create_dir_all(dir.join("macos")).unwrap();
    fs::write(dir.join("macos/Provider.swift"), "").unwrap();
    fs::write(root.join("app.json"), manifest.to_string()).unwrap();
    let ios = resolve(&plan, root, Target::Ios).unwrap();
    assert_eq!(ios.url_schemes(), ["sample", "appauth"]);
    assert!(!ios.routes.contains_key("appauth"));
    let fallback = resolve(&plan, root, Target::Macos).unwrap();
    assert_eq!(fallback.callbacks.len(), 2);
    assert!(fallback.routes.is_empty());
    manifest["host"]["macos"] = serde_json::json!({"urlSchemes":["appauth"]});
    fs::write(root.join("app.json"), manifest.to_string()).unwrap();
    let mac = resolve(&plan, root, Target::Macos).unwrap();
    assert_eq!(mac.url_schemes(), ios.url_schemes());
    assert_eq!(mac.routes, ios.routes);
}

#[test]
fn only_reachable_providers_supply_views_on_the_selected_host() {
    let app = tempfile::tempdir().unwrap();
    let root = app.path();
    let mut plan = contract::compile("component App:\n  view:\n    text \"Hello\"\n").unwrap();
    fs::write(root.join("app.json"), r#"{"app":{"id":"dev.exact.providers"},"packages":["local/first","local/other","local/unused"]}"#).unwrap();
    assert!(resolve(&plan, root, Target::Ios)
        .unwrap()
        .providers
        .is_empty());
    for slug in ["first", "other"] {
        let dir = root.join("modules").join(slug);
        let package = format!("local/{slug}");
        let tag = format!("local-s5-{slug}-map-view");
        plan.add_view(&tag, (&package, &package), false, &[], "");
        fs::create_dir_all(dir.join("ios")).unwrap();
        fs::write(
            dir.join("module.contract"),
            "module:\n  view map-view:\n    prop city: string\n",
        )
        .unwrap();
        fs::write(dir.join("ios/Provider.swift"), "").unwrap();
    }
    let providers = resolve(&plan, root, Target::Ios).unwrap();
    assert_eq!(providers.providers.len(), 2);
    assert!(providers.independent_providers());
    let sibling = root.join("modules/other/ios/Provider.swift");
    fs::write(&sibling, "import LocalFirst").unwrap();
    assert!(!providers.independent_providers());
    fs::remove_file(&sibling).unwrap();
    assert!(!providers.independent_providers());
    fs::write(sibling, "").unwrap();
    assert!(providers.providers[0].bindings.contains("FirstModule.self"));
    assert!(providers.providers[1].bindings.contains("OtherModule.self"));
    assert!(resolve(&plan, root, Target::Macos).is_err());
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(
            root.join("app.json"),
            root.join("modules/first/ios/Other.swift"),
        )
        .unwrap();
        assert!(resolve(&plan, root, Target::Ios).is_err());
    }
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "builds a transitive SwiftPM graph and runs two AppKit providers"]
fn isolated_swift_targets_share_one_runtime_and_retire_each_mount() {
    let temp = tempfile::tempdir().unwrap();
    let app = temp.path();
    let mut plan = contract::compile("component App:\n  view:\n    text \"Hello\"\n").unwrap();
    fs::write(
        app.join("app.json"),
        r#"{"app":{"id":"dev.exact.providers"},"packages":["local/one","local/two"],
           "grants":["media.camera","auth.redirect"],
           "apple":{"permissions":{"NSCameraUsageDescription":"Scan item codes."}},
           "protocol_handlers":[{"protocol":"appauth","url":"/authorize?url=%s"}]}"#,
    )
    .unwrap();
    for (name, title) in [("one", "One"), ("two", "Two")] {
        let package = format!("local/{name}");
        plan.add_view(
            &local::view_tag(&package, "tap-view"),
            (&package, &package),
            false,
            &[],
            "",
        );
        let dir = app.join("modules").join(name);
        let sdk = dir.join("macos/SDK").join(format!("{title}Reader"));
        let sources = sdk.join("Sources").join(format!("{title}Reader"));
        fs::create_dir_all(&sources).unwrap();
        if name == "one" {
            let shared = sdk.join("Dependencies/Shared/Sources/Shared");
            fs::create_dir_all(&shared).unwrap();
            fs::write(shared.join("Marker.txt"), title).unwrap();
            fs::write(
                shared.join("Shared.swift"),
                "import Foundation\npublic func marker() -> Bundle { Bundle.module }",
            )
            .unwrap();
            fs::write(
                sdk.join("Dependencies/Shared/Package.swift"),
                r#"// swift-tools-version: 6.0
import PackageDescription
let package = Package(name:"Shared", products:[.library(name:"Shared",targets:["Shared"])],
  targets:[.target(name:"Shared",resources:[.copy("Marker.txt")])])
"#,
            )
            .unwrap();
            fs::write(
                sdk.join("Package.swift"),
                r#"// swift-tools-version: 6.0
import PackageDescription
let package = Package(name:"Reader", products:[.library(name:"Reader",targets:["Reader"])],
  dependencies:[.package(path:"Dependencies/Shared")],
  targets:[.target(name:"Reader",dependencies:[.product(name:"Shared",package:"Shared")])])
"#
                .replace("Reader", &format!("{title}Reader")),
            )
            .unwrap();
        } else {
            fs::write(
                sdk.join("Package.swift"),
                r#"// swift-tools-version: 6.0
import PackageDescription
let package = Package(name:"TwoReader", products:[.library(name:"TwoReader",targets:["TwoReader"])],
  targets:[.target(name:"TwoReader")])
"#,
            )
            .unwrap();
        }
        fs::write(
            sources.join("Reader.swift"),
            format!("public func readLabel() -> String {{ \"{title}\" }}"),
        )
        .unwrap();
        fs::write(
            dir.join("module.contract"),
            format!(
                "{READING_TYPES}type Task = {{ title: string }}
type Row = {{ id: int, exactCheckedIntegers: boolean }}
type Deadline = {{ due: number?, day: string }}
type exactCheckedIntegers = {{ encoder: int, fields: int, checked: int }}
module:
  requires media.camera
  requires auth.redirect
  async read(default: string) -> string
  async echo(value: bytes) -> bytes
  async reading(self: number?) -> default
  async report(input: Report) -> Report
  async latest() -> Row
  async deadline(present: bool) -> Deadline
  async exactCheckedIntegers(exactCheckedIntegers: exactCheckedIntegers) -> int
  value self: string
  stream init: Task latest-value
  view tap-view:
    prop class: string
    event import(value: string)
    command default(inout: string) once
"
            ),
        )
        .unwrap();
        fs::write(
            dir.join("macos/Provider.swift"),
            include_str!("../../../tests/native_views/Provider.swift").replace("NAME", title),
        )
        .unwrap();
    }
    let packages = macos(&plan, app).unwrap();
    let mut sources = vec![];
    let sdk = crate::run("xcrun", &strings(&["--sdk", "macosx", "--show-sdk-path"])).unwrap();
    let links = packages
        .attach(
            &Build {
                out: app,
                cache: app,
                resources: app,
                sdk: &sdk,
                sdk_name: "macosx",
                triple: "arm64-apple-macos14",
                has_exact_modules: false,
            },
            &mut sources,
        )
        .unwrap();
    assert!(app.join("ExactModules.json").is_file());
    assert!(app.join("Shared_Shared.bundle").is_dir());
    rebuild_tests::rebuild_provider(app);
    let main = app.join("Exercise.swift");
    fs::write(&main,r##"import AppKit
import LocalOne
import LocalTwo
import enum ExactModules.ModuleCallError
import struct ExactModules.CallContext
typealias SceneNativeEvent = ExactNativeAction
@MainActor final class SessionView: NSView {
    let session = UnsafeMutableRawPointer(bitPattern: 1)
    func take() { fatalError("reply after retirement") }
}
func exact_app_modules_take(
    _ session: UnsafeMutableRawPointer, _ owner: UnsafeMutableRawPointer,
    _ activated: Bool,
    _ issue: (UnsafeMutableRawPointer?, UInt64, UInt64, UInt64, UInt64, Bool, UInt32, UInt32,
              UnsafePointer<UInt8>?, Int, UnsafePointer<UInt8>?, Int) -> Void,
    _ cancel: (UnsafeMutableRawPointer?, UInt64) -> Void
) {
    let name: StaticString = "local/one.read"
    let args: StaticString = #"{"default":"retired"}"#
    issue(owner, 42, 1, 1, 1, false, 0, 0, name.utf8Start, name.utf8CodeUnitCount,
          args.utf8Start, args.utf8CodeUnitCount)
}
func exact_app_modules_live(_ session: UnsafeMutableRawPointer, _ id: UInt64) -> Bool { false }
func exact_app_modules_publish(_ session: UnsafeMutableRawPointer, _ id: UInt64,
    _ data: UnsafePointer<UInt8>?, _ size: Int) -> Bool { fatalError("late sample") }
func exact_app_modules_reply(_ session: UnsafeMutableRawPointer, _ id: UInt64, _ ok: Bool,
    _ data: UnsafePointer<UInt8>?, _ size: Int) -> Bool { fatalError("late reply") }
@main struct Exercise {
  @MainActor static func main() async throws {
    let host = NSView()
    let manager = AppModuleHost.owned(by: host)
    let context = CallContext(sessionId: 1, generation: 1, owner: 1, requestId: 1, origin: .app, userActivation: false, foreground: true)
    let module = manager.module(LocalOneProvider())!
    let bytes = try await LocalOneInvoke(module, "read", context, Data(#"{"default":"fallback"}"#.utf8))
    precondition(String(decoding: bytes, as: UTF8.self) == #""Onefallback""#)
    func checkRecord(_ reply: Data, _ expected: Data) throws {
      let actual = try JSONSerialization.jsonObject(with: reply) as! NSDictionary
      let record = try JSONSerialization.jsonObject(with: expected) as! NSDictionary
      precondition(actual == record)
    }
    for (present, due) in [(true, "978307200000"), (false, "null")] {
      let request = Data(#"{"present":\#(present)}"#.utf8)
      let reply = try await LocalOneInvoke(module, "deadline", context, request)
      try checkRecord(reply, Data(#"{"due":\#(due),"day":"2024-02-29"}"#.utf8))
    }
    let row = try await LocalOneInvoke(module, "latest", context, Data("{}".utf8))
    try checkRecord(row, Data(#"{"id":1,"exactCheckedIntegers":true}"#.utf8))
    let args = Data(#"{"exactCheckedIntegers":{"encoder":1,"fields":2,"checked":3}}"#.utf8)
    let count = try await LocalOneInvoke(module, "exactCheckedIntegers", context, args)
    precondition(count == Data("6".utf8))
    let reads = (module as! OneModule).pending
    var heldReads = reads.stream.makeAsyncIterator()
    let stale = Swift.Task { @MainActor in
      defer { reads.continuation.finish() }
      return try await LocalOneInvoke(module, "reading", context, Data(#"{"self":-1}"#.utf8))
    }
    let held = await heldReads.next()!
    stale.cancel()
    for reading in [#"{"self":42}"#, #"{"self":null}"#] {
      let input = Data(reading.utf8)
      let reply = try await LocalOneInvoke(module, "reading", context, input)
      try checkRecord(reply, input)
    }
    // JSONEncoder rejects NaN if the adapter starts encoding the cancelled read.
    held.resume(returning: .nan)
    do {
      _ = try await stale.value
      fatalError("cancelled read returned a reply")
    } catch is CancellationError {}
    for report in [
      #"{"id":"a","label":null,"flag":null,"reading":null,"samples":null,"values":[1,null]}"#,
      #"{"id":"b","label":"","flag":false,"reading":{"self":null},"samples":[0],"values":[]}"#
    ] {
      let input = Data(#"{"input":\#(report)}"#.utf8)
      let reply = try await LocalOneInvoke(module, "report", context, input)
      try checkRecord(reply, Data(report.utf8))
    }
    let echo = try await LocalOneInvoke(module, "echo", context, Data(#"{"value":"YWJj"}"#.utf8))
    precondition(String(decoding: echo, as: UTF8.self) == #""YWJj""#)
    do {
      _ = try await LocalOneInvoke(module, "echo", context, Data(#"{"value":"AB=="}"#.utf8))
      fatalError("noncanonical base64 was accepted")
    } catch {}
    let sdk = ExactSDKHost(anchor: host)
    let owner = module.context
    let request = CallContext(sessionId: 1, generation: 7, owner: 1, requestId: 2, origin: .userGesture, userActivation: true, foreground: true)
    let other = CallContext(sessionId: 1, generation: 7, owner: 2, requestId: 3, origin: .userGesture, userActivation: true, foreground: true)
    sdk.begin(request, live: { true })
    sdk.begin(other, live: { true })
    sdk.bind(owner, request, grants: [])
    sdk.bind(owner, other, grants: [])
    do {
      _ = try await owner.request(.camera,for:request)
      fatalError("camera request skipped grant check")
    } catch {}
    do {
      let _: String = try await owner.present(request) { _,_ in fatalError("presentation without a window") }
      fatalError("headless presentation")
    } catch {}
    let started=AsyncStream<Void>.makeStream()
    var pending: ExactSDKReply<String>?
    var revoked = 0
    let task = Swift.Task { @MainActor in
      try await owner.withSDKResult(request, facility: "reader") { (reply: ExactSDKReply<String>) in
        pending = reply
        started.continuation.yield(())
        return { revoked += 1 }
      }
    }
    for await _ in started.stream { break }
    precondition(pending != nil)
    do {
      let _: String = try await owner.withSDKResult(other, facility: "reader") { _ in fatalError("overlap") }
      fatalError("duplicate facility reservation")
    } catch {}
    sdk.retire(2)
    let cancelled = await task.result
    if case .success = cancelled { fatalError("retired result delivered") }
    precondition(revoked == 1 && pending!.send("late") == false)
    let answer: String = try await owner.withSDKResult(other, facility: "reader") { reply in
      precondition(reply.send("fresh") && !reply.send("duplicate"))
      return {}
    }
    precondition(answer == "fresh")
    do {
      let _: String = try await owner.withSDKResult(other, facility:"reader") { reply in
        precondition(reply.send("already queued"))
        sdk.retire(3)
        return {}
      }
      fatalError("result resumed after retirement")
    } catch ModuleCallError.cancelled(let id) { precondition(id == 3) }
    sdk.begin(other, live: { true })
    sdk.bind(owner, other, grants: [])
    do {
      let _: String = try await owner.withSDKResult(other, facility:"reader") { reply in
        precondition(reply.fail(ModuleCallError.busy(resource: "late")))
        sdk.retire(3)
        return {}
      }
      fatalError("error resumed after retirement")
    } catch ModuleCallError.cancelled(let id) { precondition(id == 3) }
    sdk.close()
    var samples = [String]()
    let latest=ExactLatestSamples<String>(module.context) { samples.append($0) }
    latest.offer("first")
    latest.offer("second")
    precondition(samples.isEmpty)
    latest.flush()
    latest.offer("third")
    latest.finish(flushing:true)
    latest.offer("late")
    latest.flush()
    precondition(samples == ["second","third"])
    let stopped=ExactLatestSamples<String>(module.context) { samples.append($0) }
    stopped.offer("cancelled")
    stopped.finish(flushing:false)
    stopped.flush()
    precondition(samples == ["second","third"])
    let status = try await LocalOneInvoke(module, "self", context, Data())
    precondition(status == Data(#""status""#.utf8))
    var published: Data?
    let terminal = try await LocalOneInvoke(module, "init", context, Data()) { sample in
      published = sample
      return true
    }
    let expected = Data(#"{"title":"last"}"#.utf8)
    precondition(published == expected && terminal == expected)
    let mount = NativeMount()
    var received = [String]()
    func show(_ name: String, _ generation: UInt32) {
      try! mount.configure(owner: host, parent: host, node: 1, generation: generation, payload: "local-s3-\(name)-tap-view\0{\"@exact:id\":\"panel\",\"class\":\"initial\"}") {
        _, value in received.append(value)
      }
    }
    show("one", 0)
    mount.instance!.events.message("uncommitted")
    precondition(received.isEmpty)
    manager.applied(false)
    precondition(host.subviews.isEmpty)
    show("one", 1)
    manager.applied(true)
    let old = mount.instance!
    let focus = manager.capture(tag: "local-s3-one-tap-view", id: "panel", command: "default", args: ["inout": "focus"])
    precondition(focus())
    show("one", 1)
    precondition(old === mount.instance)
    show("one", 2)
    manager.applied(true)
    precondition(old !== mount.instance && !focus())
    old.events.message("late")
    show("two", 2)
    manager.applied(true)
    let next = mount.instance!
    next.events.message("fresh")
    mount.teardown()
    next.events.message("late")
    AppModuleHost.detach(from: host)
    let event = try JSONSerialization.jsonObject(with: Data(received[0].utf8)) as! [String: Any]
    precondition(event["exact:event"] as? String == "import" && event["args"] as? [String] == ["focus"])
    precondition(received.dropFirst() == ["fresh"] && host.subviews.isEmpty)
    precondition(manager.module(LocalTwoProvider()) == nil)
    let retired = SessionView()
    retired.pumpAppModules()
    let late = AppModuleHost.attached(to: retired)!
    await late.requests[42]!.value
    precondition(late.requests.isEmpty)
    AppModuleHost.detach(from: retired)

    let first = NSView(), second = NSView()
    let a = NativeMount(), b = NativeMount()
    let tag = "local-s3-one-tap-view"
    var deliveries: [Int] = []
    func bind(_ mount: NativeMount, _ owner: NSView, _ id: String, _ node: UInt32) {
      try! mount.configure(owner: owner, parent: owner, node: node, generation: 1,
          payload: tag + "\0{\"@exact:id\":\"\(id)\",\"class\":\"initial\"}") {
        _,_ in deliveries.append(Int(node))
      }
      AppModuleHost.owned(by: owner).applied(true)
    }
    func target(_ owner: NSView, _ id: String) -> () -> Bool {
      AppModuleHost.owned(by: owner).capture(tag: tag, id: id, command: "default", args: ["inout": "focus"])
    }
    bind(a, first, "box", 1)
    bind(b, second, "box", 2)
    let before = target(first, "box")
    precondition(before() && target(second, "box")() && deliveries == [1,2])
    bind(a, first, "renamed", 1)
    precondition(!before() && !target(first, "box")(), "old ID still accepted")
    let current = target(first, "renamed")
    precondition(current() && deliveries == [1,2,1])
    bind(b, first, "renamed", 2)
    precondition(!target(second, "box")() && !current() && !target(first, "renamed")(), "ambiguous ID")
    b.teardown()
    precondition(target(first, "renamed")() && deliveries == [1,2,1,1])
    a.teardown()
    AppModuleHost.detach(from: first)
    AppModuleHost.detach(from: second)
  }
}
"##).unwrap();
    let bin = app.join("exercise");
    let mut command = strings(&[
        "swiftc",
        "-target",
        "arm64-apple-macos14",
        "-parse-as-library",
        "-I",
        &app.display().to_string(),
        "-o",
        &bin.display().to_string(),
    ]);
    sources.push(root().join("apple/native-views/LatestSamples.swift"));
    sources.push(main);
    command.extend(sources.iter().map(|p| p.display().to_string()));
    command.extend(links);
    run_swift(&command, app).unwrap();
    crate::run(bin.to_str().unwrap(), &[]).unwrap();
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "executes the Swift frame dispatcher with a reentrant session shutdown"]
fn cancelling_a_timer_or_frame_prevents_queued_callbacks() {
    let app = tempfile::tempdir().unwrap();
    let file = app.path().join("Frames.swift");
    let source = include_str!("../../../../../modules/apple-runtime/ExactAppModules.swift");
    fs::write(
        &file,
        source.to_owned()
            + r#"
extension ExactModuleContext {
    func verify() async {
        var fired = [String]()
        let timer = after(60000) { fired.append("timer") }
        timers.values.first!.fire()
        timer.stop()
        let frame = frames { _ in fired.append("frame") }
        frame.stop()
        fireFrames(timestamp: 1)
        await withCheckedContinuation { continuation in
            Task { @MainActor in continuation.resume() }
        }
        precondition(fired.isEmpty, "delivered after stop: \(fired)")
        var count = 0
        let tickets = (0..<2).map { _ in
            frames { _ in
                count += 1
                self.close()
            }
        }
        withExtendedLifetime(tickets) { fireFrames(timestamp: 1) }
        precondition(count == 1, "callback ran after the owner closed")
    }
}
@main struct Exercise {
    @MainActor static func main() async { await ExactModuleContext().verify() }
}
"#,
    )
    .unwrap();
    let bin = app.path().join("frames");
    run_swift(
        &strings(&[
            "swiftc",
            "-swift-version",
            "6",
            "-parse-as-library",
            "-target",
            "arm64-apple-macos14",
            file.to_str().unwrap(),
            "-o",
            bin.to_str().unwrap(),
        ]),
        app.path(),
    )
    .unwrap();
    crate::run(bin.to_str().unwrap(), &[]).unwrap();
}

#[test]
fn ios_hatches_discover_legacy_module_without_selecting_arranged_panes_or_other_platforms() {
    let app = tempfile::tempdir().unwrap();
    let root = app.path();
    let entry = root.join("app.contract");
    fs::write(
        &entry,
        "component App:\n  view:\n    column hatch=\"marker\":\n      text \"Hi\"\n",
    )
    .unwrap();
    fs::write(
        root.join("app.json"),
        r#"{"app":{"id":"dev.exact.hatch","name":"Hatch"},"hatches":{"marker":["ios"],"unused":["ios"]}}"#,
    )
    .unwrap();
    let plan = contract::compile_path(&entry).unwrap();
    assert_eq!(reachable_ios_app_hatches(&plan), vec!["marker"]);
    // Without modules/apple/*.swift, hatches stay a zero-cost no-op (P9).
    let absent = resolve(&plan, root, Target::Ios).unwrap();
    assert!(!absent.has_hatches() && !absent.views && !absent.selected());

    fs::create_dir_all(root.join("modules/apple")).unwrap();
    fs::write(root.join("modules/apple/Hatch.swift"), "").unwrap();
    let ios = resolve(&plan, root, Target::Ios).unwrap();
    assert_eq!(ios.hatches, vec!["marker"]);
    assert!(ios.has_hatches() && !ios.views && ios.selected() && ios.legacy.len() == 1);
    let mac = resolve(&plan, root, Target::Macos).unwrap();
    assert!(!mac.has_hatches() && !mac.views && !mac.selected());

    // macOS legacy custom-view apps must never receive UIKit's ExactHatchProvider.swift.
    let mac_app = tempfile::tempdir().unwrap();
    let mac_root = mac_app.path();
    fs::write(
        mac_root.join("app.json"),
        r#"{"app":{"id":"dev.exact.macview","name":"MacView"},"modules":["sample-panel"]}"#,
    )
    .unwrap();
    fs::write(
        mac_root.join("app.contract"),
        "component App:\n  view:\n    sample-panel\n",
    )
    .unwrap();
    fs::create_dir_all(mac_root.join("modules/apple")).unwrap();
    fs::write(
        mac_root.join("modules/apple/Panel.swift"),
        "import AppKit\nfinal class MacPanelModule: ExactModule {}\nlet exactModule: ExactModule.Type = MacPanelModule.self\n",
    )
    .unwrap();
    let mac_view_plan = contract::compile_path(&mac_root.join("app.contract")).unwrap();
    let mac_views = resolve(&mac_view_plan, mac_root, Target::Macos).unwrap();
    assert!(mac_views.views && !mac_views.has_hatches() && !mac_views.legacy.is_empty());
    let mac_out = tempfile::tempdir().unwrap();
    let mut mac_sources = Vec::new();
    let mac_ctx = Build {
        out: mac_out.path(),
        cache: mac_out.path(),
        resources: mac_out.path(),
        sdk: "",
        sdk_name: "macosx",
        triple: "arm64-apple-macos14.0",
        has_exact_modules: false,
    };
    let _ = mac_views.attach(&mac_ctx, &mut mac_sources).unwrap();
    assert!(
        !mac_sources
            .iter()
            .any(|s| s.ends_with("ExactHatchProvider.swift")),
        "macOS legacy custom views must not link UIKit ExactHatchProvider.swift: {mac_sources:?}"
    );
    #[cfg(target_os = "macos")]
    {
        let tc = std::process::Command::new("xcrun")
            .args([
                "--sdk",
                "macosx",
                "swiftc",
                "-typecheck",
                "-parse-as-library",
                "-swift-version",
                "5",
            ])
            .args(
                mac_sources
                    .iter()
                    .filter(|p| !p.ends_with("NativeMount.swift")),
            )
            .output()
            .expect("typecheck macOS legacy panel sources");
        assert!(
            tc.status.success(),
            "macOS legacy panel sources failed native macOS typecheck:\n{}",
            String::from_utf8_lossy(&tc.stderr)
        );
    }

    // Unused declared iOS hatch words must not select modules/apple or hatch hooks.
    fs::write(
        &entry,
        "component App:\n  view:\n    column:\n      text \"Plain\"\n",
    )
    .unwrap();
    let unused_plan = contract::compile_path(&entry).unwrap();
    assert!(reachable_ios_app_hatches(&unused_plan).is_empty());
    let unused = resolve(&unused_plan, root, Target::Ios).unwrap();
    assert!(!unused.has_hatches() && !unused.selected());

    // Non-iOS and arranged-panes hatches must not select app hatch hooks.
    fs::write(
        root.join("app.json"),
        r#"{"app":{"id":"dev.exact.hatch","name":"Hatch"},"hatches":{"web-only":["web"],"mac-only":["macos"],"arranged-panes":["ios"]}}"#,
    )
    .unwrap();
    fs::write(
        &entry,
        "component App:\n  view:\n    column hatch=\"arranged-panes\":\n      text \"Hi\" hatch=\"web-only\"\n",
    )
    .unwrap();
    let non_app = contract::compile_path(&entry).unwrap();
    assert!(reachable_ios_app_hatches(&non_app).is_empty());
    let skipped = resolve(&non_app, root, Target::Ios).unwrap();
    assert!(!skipped.has_hatches() && !skipped.views && !skipped.selected());
}

#[cfg(target_os = "macos")]
#[test]
fn mixed_local_view_and_legacy_hatch_emits_and_typechecks_sdk_imports() {
    let app = tempfile::tempdir().unwrap();
    let root = app.path();
    let pkg = root.join("modules/panel");
    fs::create_dir_all(pkg.join("ios")).unwrap();
    fs::write(
        pkg.join("module.contract"),
        "module:\n  view panel-box:\n    prop label: string?\n",
    )
    .unwrap();
    fs::write(
        pkg.join("ios/PanelBox.swift"),
        "import ExactAppModules\nimport UIKit\n\
         @MainActor final class PanelBoxView: ExactNativeInstance {\n\
           private let label = UILabel()\n\
           override var view: ExactNativeView { label }\n\
           override func setProps(_ props: [String: String]) throws { label.text = props[\"label\"] }\n\
         }\n\
         @MainActor public final class PanelModule: ExactModule {\n\
           public override class var views: [String: ExactNativeFactory] {\n\
             [\"panel-box\": ExactNativeFactory(for: PanelModule.self) { _, _, events in PanelBoxView(events: events) }]\n\
           }\n\
         }\n\
         @MainActor public let exactModule: ExactModule.Type = PanelModule.self\n",
    )
    .unwrap();
    fs::create_dir_all(root.join("modules/apple")).unwrap();
    fs::write(
        root.join("modules/apple/LegacyHatch.swift"),
        "import UIKit\n\
         @MainActor final class LegacyHatchModule: ExactModule, ExactHatchProvider {\n\
           func updateHatch(_ name: String, view: UIView, data: [String: String]) {}\n\
         }\n\
         @MainActor let exactModule: ExactModule.Type = LegacyHatchModule.self\n",
    )
    .unwrap();
    fs::write(
        root.join("app.json"),
        r#"{"app":{"id":"dev.exact.mixed","name":"Mixed"},"packages":["local/panel"],"hatches":{"marker":["ios"]}}"#,
    )
    .unwrap();
    let entry = root.join("app.contract");
    fs::write(
        &entry,
        "use panel-box from \"local/panel\"\ncomponent App:\n  view:\n    column hatch=\"marker\":\n      panel-box label=\"ok\"\n",
    )
    .unwrap();

    let plan = contract::compile_path(&entry).unwrap();
    let resolved = resolve(&plan, root, Target::Ios).unwrap();
    assert!(resolved.views && resolved.has_hatches() && !resolved.providers.is_empty());

    let sdk_out = std::process::Command::new("xcrun")
        .args(["--sdk", "iphonesimulator", "--show-sdk-path"])
        .output()
        .expect("iphonesimulator sdk path");
    assert!(sdk_out.status.success());
    let sdk = String::from_utf8(sdk_out.stdout).unwrap();
    let out = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    let mut sources = Vec::new();
    let ctx = Build {
        out: out.path(),
        cache: cache.path(),
        resources: out.path(),
        sdk: sdk.trim(),
        sdk_name: "iphonesimulator",
        triple: "arm64-apple-ios16.0-simulator",
        has_exact_modules: false,
    };
    let _ = resolved.attach(&ctx, &mut sources).unwrap();
    assert!(sources
        .iter()
        .any(|s| s.ends_with("ExactHatchProvider.swift")));
    assert!(sources.iter().any(|s| s.ends_with("AppModules.swift")));
    let (scene_h_src, scene_swift_src) =
        exact_scene::optional_headers((false, true, false, false, false, false));
    let scene_h = out.path().join("Scene.h");
    let scene_swift = out.path().join("Scene.swift");
    let probe_swift = out.path().join("Probe.swift");
    fs::write(&scene_h, scene_h_src).unwrap();
    fs::write(&scene_swift, scene_swift_src).unwrap();
    fs::write(
        &probe_swift,
        r#"import ExactAppModules
@MainActor func checkGeneratedHatchLookup() -> Bool {
  exactAppHatch("marker") == LegacyHatchModule.self && exactAppHatch("undeclared") == nil
}
"#,
    )
    .unwrap();
    sources.push(scene_swift);
    sources.push(probe_swift);

    let tc = std::process::Command::new("xcrun")
        .args([
            "--sdk",
            "iphonesimulator",
            "swiftc",
            "-typecheck",
            "-parse-as-library",
            "-swift-version",
            "5",
            "-target",
            "arm64-apple-ios16.0-simulator",
            "-import-objc-header",
        ])
        .arg(&scene_h)
        .arg("-I")
        .arg(out.path())
        .args(&sources)
        .output()
        .expect("typecheck mixed local view + legacy hatch sources");
    assert!(
        tc.status.success(),
        "mixed local/* view + legacy hatch sources failed typecheck:\n{}",
        String::from_utf8_lossy(&tc.stderr)
    );

    // Compile and execute the unmodified emitted AppModules.swift exactAppHatch(_:) lookup.
    let app_modules = sources
        .iter()
        .find(|s| s.ends_with("AppModules.swift"))
        .cloned()
        .unwrap();
    let hatch_proto = sources
        .iter()
        .find(|s| s.ends_with("ExactHatchProvider.swift"))
        .cloned()
        .unwrap();
    let legacy_hatch = root.join("modules/apple/LegacyHatch.swift");
    let runtime = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("modules/apple-runtime/ExactAppModules.swift");
    let mac_sdk = String::from_utf8(
        std::process::Command::new("xcrun")
            .args(["--sdk", "macosx", "--show-sdk-path"])
            .output()
            .unwrap()
            .stdout,
    )
    .unwrap();
    let ios_support = std::path::PathBuf::from(mac_sdk.trim()).join("System/iOSSupport");
    let arch = if cfg!(target_arch = "aarch64") {
        "arm64"
    } else {
        "x86_64"
    };
    let cat_target = format!("{arch}-apple-ios17.0-macabi");
    let cat_dir = tempfile::tempdir().unwrap();
    let base_flags = |cmd: &mut std::process::Command| {
        cmd.args([
            "--sdk",
            "macosx",
            "swiftc",
            "-parse-as-library",
            "-swift-version",
            "5",
            "-target",
            &cat_target,
            "-I",
        ])
        .arg(cat_dir.path())
        .arg("-Fsystem")
        .arg(ios_support.join("System/Library/Frameworks"))
        .arg("-L")
        .arg(ios_support.join("usr/lib"));
    };
    let panel_bridge = cat_dir.path().join("LocalPanelBridge.swift");
    fs::write(
        &panel_bridge,
        "import ExactAppModules\n@MainActor public func LocalPanelProvider() -> ExactModule.Type { exactModule }\n",
    )
    .unwrap();
    for (mod_name, srcs, obj_name) in [
        (
            "ExactAppModules",
            vec![runtime.as_path()],
            "ExactAppModules.o",
        ),
        (
            "LocalPanel",
            vec![
                pkg.join("ios/PanelBox.swift").as_path(),
                panel_bridge.as_path(),
            ],
            "LocalPanel.o",
        ),
    ] {
        let mut cmd = std::process::Command::new("xcrun");
        base_flags(&mut cmd);
        let st = cmd
            .args([
                "-whole-module-optimization",
                "-module-name",
                mod_name,
                "-emit-module",
                "-emit-object",
            ])
            .arg("-emit-module-path")
            .arg(cat_dir.path().join(format!("{mod_name}.swiftmodule")))
            .arg("-o")
            .arg(cat_dir.path().join(obj_name))
            .args(srcs)
            .output()
            .expect("build catalyst module");
        assert!(
            st.status.success(),
            "build {mod_name} failed:\n{}",
            String::from_utf8_lossy(&st.stderr)
        );
    }
    let run_main = cat_dir.path().join("LookupMain.swift");
    fs::write(
        &run_main,
        r#"import Foundation
@main struct LookupMain {
  @MainActor static func main() {
    guard exactAppHatch("marker") == LegacyHatchModule.self else { exit(1) }
    guard exactAppHatch("undeclared") == nil else { exit(2) }
    exit(0)
  }
}
"#,
    )
    .unwrap();
    let bin = cat_dir.path().join("lookup_probe");
    let mut link = std::process::Command::new("xcrun");
    base_flags(&mut link);
    let compile_run = link
        .arg(&hatch_proto)
        .arg(&legacy_hatch)
        .arg(&app_modules)
        .arg(&run_main)
        .arg(cat_dir.path().join("ExactAppModules.o"))
        .arg(cat_dir.path().join("LocalPanel.o"))
        .arg("-o")
        .arg(&bin)
        .output()
        .expect("compile generated exactAppHatch runtime probe");
    assert!(
        compile_run.status.success(),
        "compile generated exactAppHatch runtime probe failed:\n{}",
        String::from_utf8_lossy(&compile_run.stderr)
    );
    let exec = std::process::Command::new(&bin)
        .output()
        .expect("run generated exactAppHatch runtime probe");
    assert!(
        exec.status.success(),
        "generated exactAppHatch lookup failed: {:?}",
        exec.status
    );
}

#[test]
fn recording_alone_selects_only_foreground_calls() {
    use local::media::{PACKAGE_ID, START};
    let app = tempfile::tempdir().unwrap();
    let entry = app.path().join("app.contract");
    fs::write(
        &entry,
        format!(
            r#"use {START} from "{PACKAGE_ID}"
component App:
  action record:
    {START}()
  view:
    button "Record" press=record
"#
        ),
    )
    .unwrap();
    let manifest = app.path().join("app.json");
    let mut app_json = serde_json::json!({
        "app":{"name":"Voice","id":"dev.exact.voice"},"packages":[PACKAGE_ID],
        "grants":["media.microphone"],
        "apple":{"permissions":{"NSMicrophoneUsageDescription":"Record a voice note."}}
    });
    fs::write(&manifest, app_json.to_string()).unwrap();
    let contract::PortCompiled::Ordinary(plan, _) =
        contract::compile_path_ported_for_target(&entry, "ios").unwrap()
    else {
        panic!("expected an ordinary app")
    };
    let pkg = ios(&plan, app.path()).unwrap();
    assert!(pkg.calls && pkg.temporary_files);
    assert!(!pkg.background_calls);

    app_json["apple"]["permissions"] = serde_json::json!({});
    fs::write(manifest, app_json.to_string()).unwrap();
    let issues = crate::admit_ios_plan(&plan, app.path(), false).unwrap_err();
    assert_eq!(issues.len(), 1);
    assert_eq!(
        issues[0].key.as_deref(),
        Some("apple.permissions.NSMicrophoneUsageDescription")
    );
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "encodes a voice note and retries it in an installed iOS simulator app"]
fn local_provider_retries_a_recording() -> crate::Result<()> {
    use crate::{
        build,
        simulator::{simctl, Simulator},
    };
    let fixture = root().join("modules/packages/media/tests/ios");
    let product = build::build_simulator_app("recording", &fixture.join("app.contract"))?;
    let mut device = Simulator::fresh_named("w-recording-ios")?;
    let result = (|| -> crate::Result<_> {
        device.install(&product)?;
        simctl(&[
            "privacy",
            &device.id,
            "grant",
            "microphone",
            &product.identifier,
        ])?;
        let pid = device.start(&product, &[])?;
        device.tree(&product, "recording.json", pid)
    })();
    device.delete()?;
    let report = result?;
    assert_eq!(report["status"], "Recognized", "{report}");
    eprintln!(
        "Both reads matched all {} bytes of the finalized recording.",
        report["bytes"]
    );
    Ok(())
}

#[test]
fn seeded_ios_location_follows_the_selected_recorder() {
    use exact_apple_stamp::plist::{render_info_plist, PlistOptions};
    let probe = root().join("apple/tool/tests/fixtures/track-probe");
    let temp = tempfile::tempdir().unwrap();
    let app = temp.path();
    let entry = app.join("app.contract");
    for path in [
        "app.contract",
        "modules/recorder/module.contract",
        "modules/recorder/ios/Recorder.swift",
    ] {
        let dest = app.join(path);
        fs::create_dir_all(dest.parent().unwrap()).unwrap();
        fs::copy(probe.join(path), dest).unwrap();
    }
    let mut manifest = contract::Manifest::read(&probe).unwrap();
    let key = "NSLocationWhenInUseUsageDescription";
    let grant = "geolocation.background-updates";
    let compile = |doc: &serde_json::Value| {
        fs::write(app.join("app.json"), doc.to_string()).unwrap();
        contract::compile_path(&entry).unwrap()
    };
    let plist = |packages: &Packages, manifest: &contract::Manifest| {
        let mut opts = PlistOptions::minimal(&manifest.id, &manifest.name)
            .with_background_tasks(manifest)
            .unwrap();
        packages.apply_plist(&mut opts);
        render_info_plist(&opts)
    };
    let recorder = ios(&compile(&manifest.json), app).unwrap();
    let xml = plist(&recorder, &manifest);
    assert!(xml.contains("<key>UIBackgroundModes</key><array><string>location</string></array>"));
    assert!(!xml.contains("BGTaskSchedulerPermittedIdentifiers"));
    assert!(!recorder.needs_capture_permission());
    assert!(recorder.providers[0]
        .bindings
        .contains("case \"start\":\n    guard context.userActivation && context.foreground"));

    let map = app.join("modules/map");
    fs::create_dir_all(map.join("ios")).unwrap();
    fs::write(map.join("ios/Map.swift"), "").unwrap();
    fs::write(
        map.join("module.contract"),
        "module:\n  requires geolocation\n  async locate() -> bool\n",
    )
    .unwrap();
    manifest.json["packages"] = serde_json::json!(["local/map", "local/recorder"]);
    manifest.json["link"] = serde_json::json!(["local/map"]);
    manifest.json["apple"]["permissions"][key] = "  Record the route while locked.  ".into();
    manifest.json["background_tasks"] = serde_json::json!([
        {"id":"sync","kind":"refresh","handler":"sync"},
        {"id":"upload","kind":"processing","handler":"upload"}
    ]);
    let both = ios(&compile(&manifest.json), app).unwrap();
    let xml = plist(&both, &manifest);
    assert!(xml.contains(&format!(
        "<key>{key}</key><string>Record the route while locked.</string>"
    )));
    assert!(xml.contains(
        "<key>UIBackgroundModes</key><array><string>fetch</string>\
         <string>location</string><string>processing</string></array>"
    ));
    assert!(xml.contains(
        "<key>BGTaskSchedulerPermittedIdentifiers</key><array>\
         <string>org.example.trackprobe.processing.network</string>\
         <string>org.example.trackprobe.refresh</string></array>"
    ));

    manifest
        .json
        .as_object_mut()
        .unwrap()
        .remove("background_tasks");
    fs::write(&entry, "component App:\n  view:\n    text \"Map\"\n").unwrap();
    for link in [serde_json::json!([]), serde_json::json!(["local/map"])] {
        manifest.json["link"] = link;
        let unused = compile(&manifest.json);
        let errors = crate::admit_ios_plan(&unused, app, false).unwrap_err();
        assert!(
            errors.iter().any(|e| e.message.contains(grant)),
            "{errors:?}"
        );
    }
    manifest.json["grants"] = serde_json::json!(["geolocation"]);
    let remaining = ios(&compile(&manifest.json), app).unwrap();
    let mut expected = PlistOptions::minimal(&manifest.id, &manifest.name);
    expected
        .usage_descriptions
        .insert(key.into(), "Record the route while locked.".into());
    assert_eq!(plist(&remaining, &manifest), render_info_plist(&expected));
    assert_eq!(remaining.providers.len(), 1);
    assert_eq!(remaining.providers[0].module, "LocalMap");
    let release = |p: &Packages| {
        serde_json::from_slice::<local::Release>(p.receipt.as_ref().unwrap()).unwrap()
    };
    let (full, subset) = (release(&both), release(&remaining));
    full.check(&subset).unwrap();
    assert!(subset
        .delivery_capabilities()
        .is_subset(&full.delivery_capabilities()));
}

#[test]
fn standalone_reminders_link_only_the_local_notification_slice() {
    check_reminder_providers(|_, _| {});
}

fn check_reminder_providers(check: impl Fn(&str, &Packages)) {
    use exact_pkg_notifications::PACKAGE_ID;
    let app = tempfile::tempdir().unwrap();
    let entry = app.path().join("app.contract");
    fs::write(
        &entry,
        format!(
            r#"use scheduleLocal from "{PACKAGE_ID}"
component App:
  action remind:
    scheduleLocal(id="review", title="Read", body="Chapter 3", requestPermission=true)
  view:
    button "Notify" press=remind
"#
        ),
    )
    .unwrap();
    let manifest = app.path().join("app.json");
    let granted = serde_json::json!({
        "app":{"name":"Read","id":"dev.exact.read"},
        "packages":[PACKAGE_ID],
        "grants":["notifications.deliver"]
    })
    .to_string();
    for host in ["ios", "macos"] {
        fs::write(&manifest, &granted).unwrap();
        let contract::PortCompiled::Ordinary(plan, _) =
            contract::compile_path_ported_for_target(&entry, host).unwrap()
        else {
            panic!("expected an ordinary app")
        };
        let load = || {
            if host == "ios" {
                ios(&plan, app.path())
            } else {
                macos(&plan, app.path())
            }
        };
        let pkg = load().unwrap();
        assert!(pkg.calls && !pkg.temporary_files);
        assert_eq!(pkg.operations.len(), 1);
        assert_eq!(pkg.operations[0].name, "scheduleLocal");
        assert!(!pkg.push_notifications());
        check(host, &pkg);
        fs::write(&manifest, granted.replace("\"notifications.deliver\"", "")).unwrap();
        assert!(load().err().unwrap().contains("notifications.deliver"));
    }
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "hourly: compiles both Swift providers with Xcode"]
fn standalone_reminders_compile_for_both_apple_hosts() {
    check_reminder_providers(|host, pkg| {
        let (sdk_name, triple) = if host == "ios" {
            ("iphonesimulator", "arm64-apple-ios17.0-simulator")
        } else {
            ("macosx", "arm64-apple-macos14.0")
        };
        let sdk = std::process::Command::new("xcrun")
            .args(["--sdk", sdk_name, "--show-sdk-path"])
            .output()
            .unwrap();
        let sdk = String::from_utf8(sdk.stdout).unwrap();
        let out = tempfile::tempdir().unwrap();
        let ctx = Build {
            out: out.path(),
            cache: out.path(),
            resources: out.path(),
            sdk: sdk.trim(),
            sdk_name,
            triple,
            has_exact_modules: false,
        };
        pkg.attach(&ctx, &mut Vec::new()).unwrap();
    });
}

#[test]
fn apns_registration_needs_its_own_grant_and_can_share_local_reminders() {
    use exact_pkg_notifications::PACKAGE_ID;
    let app = tempfile::tempdir().unwrap();
    let entry = app.path().join("app.contract");
    let manifest = app.path().join("app.json");
    for local in [false, true] {
        let (additional, schedule) = if local {
            (
                ", scheduleLocal",
                "    scheduleLocal(id=\"test\", title=\"Ready\")\n",
            )
        } else {
            ("", "")
        };
        let source = format!(
            r#"use PushSubscription, subscribePush, unsubscribePush{additional} from "{PACKAGE_ID}"
component App:
  mutation registered as shape PushSubscription
  action enable:
{schedule}    send registered = subscribePush()
  action disable:
    unsubscribePush()
  view:
    column:
      button "Enable" press=enable
      button "Disable" press=disable
"#
        );
        fs::write(&entry, source).unwrap();
        let mut grants = vec!["notifications.push"];
        if local {
            grants.push("notifications.deliver");
        }
        let mut json = serde_json::json!({
            "app":{"name":"Reader","id":"dev.exact.reader"},
            "packages":[PACKAGE_ID], "grants":grants
        });
        fs::write(&manifest, json.to_string()).unwrap();
        let contract::PortCompiled::Ordinary(plan, _) =
            contract::compile_path_ported_for_target(&entry, "ios").unwrap()
        else {
            panic!()
        };
        let package = ios(&plan, app.path()).unwrap();
        assert!(package.push_notifications());
        assert_eq!(package.operations.len(), if local { 3 } else { 2 });
        assert!(package
            .operations
            .iter()
            .any(|op| op.name == "subscribePush"));
        json["grants"] = serde_json::json!(["notifications.deliver"]);
        fs::write(&manifest, json.to_string()).unwrap();
        assert!(ios(&plan, app.path())
            .err()
            .unwrap()
            .contains("notifications.push"));
    }
}
