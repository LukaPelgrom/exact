use super::*;

const APP: &str = r#"use { AddressEntry, findContacts } from "local/contacts"
use listFiles from "local/storage"
use addReminder from "local/reminders"
use { requestCamera, camera-preview } from "local/camera"
use { startListening, stopListening } from "local/speech"

component App:
  mutation names as shape string[]
  mutation people as shape AddressEntry[]
  mutation reminder as shape string
  mutation allowed as shape bool
  mutation listening as shape bool
  mutation words as shape string
  state message = ""
  action search:
    send names = listFiles(cache=false)
    send people = findContacts(query="Shop")
  action add:
    send reminder = addReminder(title="Read", timeZone="America/Los_Angeles", year=2028, month=2, day=29, hour=16, minute=30)
  action enable:
    send allowed = requestCamera()
  action listen:
    send listening = startListening(locale="en-US")
  action finish:
    send words = stopListening()
  action unavailable(reason: string):
    message = reason
  view:
    column:
      button "Search" press=search
      button "Remind" press=add
      button "Allow camera" press=enable
      button "Listen" press=listen
      button "Finish" press=finish
      camera-preview(width="100%", height=160, unavailable=unavailable)
      text message
"#;

fn installed(check: impl Fn(&str, &Packages)) {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path();
    for name in ["contacts", "reminders", "camera", "speech", "storage"] {
        let root = app.join("modules").join(name);
        for (file, content) in local::install::files(name).unwrap() {
            let path = root.join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, content).unwrap();
        }
    }
    let manifest = serde_json::json!({
        "app":{"name":"Device","id":"dev.exact.device"},
        "packages":["local/contacts", "local/reminders", "local/camera", "local/speech","local/storage"],
        "grants":["contacts.read","reminders.write","media.camera","speech.recognize","media.microphone","storage.files"],
        "apple":{"permissions":{
            "NSContactsUsageDescription":"Find a delivery contact.",
            "NSRemindersFullAccessUsageDescription":"Add shopping reminders.",
            "NSCameraUsageDescription":"Show a camera preview.",
            "NSMicrophoneUsageDescription":"Record a spoken note.",
            "NSSpeechRecognitionUsageDescription":"Transcribe notes."
        }}
    });
    let entry = app.join("app.contract");
    fs::write(app.join("app.json"), manifest.to_string()).unwrap();
    fs::write(&entry, APP).unwrap();
    for host in ["ios", "macos"] {
        let contract::PortCompiled::Ordinary(plan, _) =
            contract::compile_path_ported_for_target(&entry, host).unwrap()
        else {
            panic!()
        };
        let selected = if host == "ios" {
            ios(&plan, app)
        } else {
            macos(&plan, app)
        }
        .unwrap();
        assert_eq!(selected.providers.len(), 5);
        assert_eq!(selected.purposes.len(), 5);
        assert!(selected.calls && selected.views);
        check(host, &selected);
    }
}

#[test]
fn selects_each_device_provider_and_purpose() {
    installed(|_, _| {});
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "hourly: compiles the installed Swift device providers"]
fn builds_device_providers_for_both_apple_hosts() {
    installed(|host, pkg| {
        let (sdk_name, triple) = if host == "ios" {
            ("iphonesimulator", "arm64-apple-ios16.0-simulator")
        } else {
            ("macosx", "arm64-apple-macos14.0")
        };
        let sdk = crate::run("xcrun", &strings(&["--sdk", sdk_name, "--show-sdk-path"])).unwrap();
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

#[cfg(target_os = "macos")]
#[test]
fn storage_appends_without_losing_a_record_and_rejects_paths_and_links() {
    let dir = tempfile::tempdir().unwrap();
    let source = local::install::files("storage")
        .unwrap()
        .into_iter()
        .find(|(name, _)| name == "apple/Files.swift")
        .unwrap()
        .1;
    let cases = r#"let root = URL(fileURLWithPath: CommandLine.arguments[1], isDirectory: true)
let files = AppFiles(root: root)
let data = Data(repeating: 201, count: 120000)
try files.locked { try $0.write("photo.jpg", data, append: false) }
let saved = try files.locked {try $0.read("photo.jpg")}
precondition(saved == data)
DispatchQueue.concurrentPerform(iterations: 32) { i in
  try! files.locked { try $0.write("queue", Data([UInt8(i)]), append: true) }
}
let log = try files.locked { try $0.read("queue") }
precondition(log.sorted() == Array<UInt8>(0..<32))
try FileManager.default.createSymbolicLink(at: root.appendingPathComponent("escape"), withDestinationURL: root.appendingPathComponent("queue"))
for name in ["escape", "../bad", ".hidden", "bad\\x", "/tmp/test", "", "a\n"] {
    let accepted = try? files.locked { try $0.write(name, data, append: false); return true }
    precondition(accepted == nil)
}
let names = try files.locked {try $0.list()}
precondition(names == ["photo.jpg", "queue"])
let migrated = AppFiles(root: root.deletingLastPathComponent().appendingPathComponent("new"))
let missing = try? migrated.importIfAbsent(from: root, keys: ["queue", "missing"])
precondition(missing == nil && !FileManager.default.fileExists(atPath: migrated.root.path))
let link = try? migrated.importIfAbsent(from: root, keys: ["escape"])
precondition(link == nil)
let first = try migrated.importIfAbsent(from: root, keys: ["queue", "photo.jpg"])
precondition(first)
try migrated.locked {
    let copy = try $0.read("photo.jpg")
    precondition(copy == data)
    try $0.write("queue", data, append: false)
}
let repeated = try migrated.importIfAbsent(from: root, keys: ["queue", "photo.jpg"])
precondition(!repeated)
let kept = try migrated.read("queue")
let original = try files.read("queue")
precondition(kept == data && original == log)
let removed = try files.locked { try $0.remove("photo.jpg") }
precondition(removed)
let again = try files.locked { try $0.remove("photo.jpg") }
precondition(!again)

"#;
    // One Swift module holds this source and the host's own reader of saved files.
    // The app may give its file any name, such as that of the type.
    let module = dir.path().join("AppFiles.swift");
    fs::write(&module, source).unwrap();
    let main = dir.path().join("main.swift");
    fs::write(&main, format!("import Foundation\n{cases}")).unwrap();
    let host = crate::root().join("apple/image-pipeline/ExactAppFiles.swift");
    let program = dir.path().join("files-test");
    let mut compile = std::process::Command::new("xcrun");
    compile.args(["swiftc", "-o"]).arg(&program);
    compile.args([main, module, host]);
    let mut run = std::process::Command::new(&program);
    run.arg(dir.path().join("files"));
    for command in [&mut compile, &mut run] {
        let result = command.output().unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
    }
}
