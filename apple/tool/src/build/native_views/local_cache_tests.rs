use super::*;

#[test]
fn seeded_mac_provider_emits_the_module_with_the_object_when_supported() {
    let flag = "-no-emit-module-separately-wmo";
    let flags = |sdk, help| development_flags(sdk, Path::new("cache"), help);
    assert_eq!(
        flags("macosx", "-no-emit-module-separately-wmo-other"),
        ["-Onone"]
    );
    assert_eq!(flags("iphonesimulator", flag), ["-Osize"]);
    assert_eq!(flags("macosx", flag), ["-Onone", flag]);
}

#[cfg(unix)]
#[test]
fn private_imports_keep_the_simulator_graph_in_the_product() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("modules/apple");
    let out = temp.path().join("product");
    fs::create_dir_all(&root).unwrap();
    fs::create_dir(&out).unwrap();
    fs::write(out.join("Scene.h"), "#pragma once").unwrap();
    let provider = root.join("Provider.swift");
    fs::write(&provider, "struct Example {}").unwrap();
    let packages = Packages {
        legacy: vec![provider.clone()],
        legacy_root: Some(root.clone()),
        ..Default::default()
    };
    let jobs = || packages.simulator_jobs(&out, "dev.exact.fixture").unwrap();
    assert!(jobs().is_some());
    for private in ["SDK", "Frameworks"] {
        let path = root.join(private);
        fs::create_dir(&path).unwrap();
        assert!(jobs().is_none());
        fs::remove_dir(path).unwrap();
    }
    for capture in ["#filePath", "#file", "#sourceLocation()"] {
        fs::write(&provider, capture).unwrap();
        assert!(jobs().is_none());
    }
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "builds and links SwiftPM providers against the Mac and iOS SDKs"]
fn seeded_provider_imports_transitive_system_headers() {
    let temp = tempfile::tempdir().unwrap();
    let app = temp.path();
    let package = app.join("SDK/Lexicon");
    let write = |path: &str, text: &str| {
        let path = package.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    };
    write(
        "Package.swift",
        r#"// swift-tools-version: 6.0
import PackageDescription
let package = Package(name: "Lexicon",
  products: [.library(name: "Lexicon", targets: ["Lexicon"])],
  targets: [
    .systemLibrary(name: "CSQL"),
    .target(name: "MacHeaders"), .target(name: "PhoneHeaders"),
    .target(name: "Words", dependencies: [
      "CSQL",
      .target(name: "MacHeaders", condition: .when(platforms: [.macOS])),
      .target(name: "PhoneHeaders", condition: .when(platforms: [.iOS]))
    ], linkerSettings: [.linkedLibrary("sqlite3")]),
    .target(name: "Lexicon", dependencies: ["Words"])
  ])
"#,
    );
    for name in ["MacHeaders", "PhoneHeaders"] {
        write(
            &format!("Sources/{name}/include/word.h"),
            "typedef int WordID;",
        );
        write(&format!("Sources/{name}/word.c"), "#include <word.h>");
    }
    write(
        "Sources/CSQL/module.modulemap",
        r#"module CSQL [system] { header "shim.h" export * }"#,
    );
    let header = |field: &str| {
        let shim = format!(
            "#include <word.h>
typedef struct {{ WordID {field}; }} Row;
int sqlite3_libversion_number(void);
"
        );
        write("Sources/CSQL/shim.h", &shim);
    };
    write(
        "Sources/Words/Words.swift",
        "import CSQL
public typealias Word = Row
public func version() -> Int32 { sqlite3_libversion_number() }",
    );
    write(
        "Sources/Lexicon/Lexicon.swift",
        "import Words
public func lookup() -> Word { Word() }
public func number() -> Int32 { version() }",
    );
    let source = app.join("Provider.swift");
    fs::write(
        &source,
        "import Lexicon\npublic func readWord() -> Int32 { lookup().spelling + number() }",
    )
    .unwrap();
    let main = app.join("main.swift");
    fs::write(&main, "import LocalWords\nprecondition(readWord() > 0)").unwrap();
    let mut packages = Packages {
        providers: vec![Provider {
            directory: app.to_owned(),
            module: "LocalWords".into(),
            sources: vec![source],
            bindings: String::new(),
            view_package: None,
        }],
        lock: app.join("Package.resolved"),
        ..Default::default()
    };
    packages.graph.select(app).unwrap();
    for (sdk_name, triple, excluded) in [
        ("macosx", "arm64-apple-macos14.0", "PhoneHeaders"),
        (
            "iphonesimulator",
            "arm64-apple-ios16.0-simulator",
            "MacHeaders",
        ),
        ("iphoneos", "arm64-apple-ios16.0", "MacHeaders"),
    ] {
        let out = app.join(sdk_name);
        let sdk = crate::run("xcrun", &strings(&["--sdk", sdk_name, "--show-sdk-path"])).unwrap();
        let ctx = Build {
            out: &out,
            resources: &out,
            cache: app,
            sdk: &sdk,
            sdk_name,
            triple,
            has_exact_modules: false,
        };
        fs::create_dir(&out).unwrap();
        header("spelling");
        let mut sources = vec![];
        let links = packages.attach(&ctx, &mut sources).unwrap();
        assert!(!links.iter().any(|s| s.contains(excluded)), "{links:?}");
        let exe = out.join("Read");
        let driver = strings(&["swiftc", "-sdk", &sdk, "-target", triple]);
        let mut args = driver.clone();
        args.extend(strings(&[
            "-I",
            out.to_str().unwrap(),
            "-swift-version",
            "5",
        ]));
        sources.push(main.clone());
        args.extend(sources.iter().map(|p| p.display().to_string()));
        if sdk_name == "macosx" {
            args.extend(strings(&[
                "-Osize",
                "-whole-module-optimization",
                "-emit-object",
            ]));
            let object =
                swift_link::compile_macos_release(&packages, false, true, &out, args, &links)
                    .unwrap();
            args = driver;
            args.extend(object);
        }
        args.extend(links);
        args.extend(strings(&["-o", exe.to_str().unwrap()]));
        run_swift(&args, app).unwrap();
        if sdk_name == "macosx" {
            crate::run(exe.to_str().unwrap(), &[]).unwrap();
        }
        let develop = || packages.attach_development(&ctx, &mut vec![]);
        develop().unwrap();
        assert!(out.join("ExactRegistration.swiftinterface").is_file());
        header("readings");
        let err = develop().unwrap_err();
        assert!(err.contains("no member 'spelling'"), "{err}");
    }
}
