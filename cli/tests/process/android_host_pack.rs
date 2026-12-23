use std::process::Command;

#[cfg(windows)]
#[test]
#[ignore = "requires EXACT_ANDROID_INSTALLED_ORIGIN packed with Hello, Android SDK and JDK"]
fn seeded_installed_android_build() {
    installed_android(false);
}

#[cfg(windows)]
#[test]
#[ignore = "requires EXACT_ANDROID_INSTALLED_ORIGIN packed with plain, Android SDK and JDK"]
fn seeded_installed_android_plain() {
    installed_android(true);
}

#[cfg(windows)]
fn installed_android(plain: bool) {
    use std::{env, fs, path::PathBuf};
    let origin = PathBuf::from(env::var_os("EXACT_ANDROID_INSTALLED_ORIGIN").unwrap());
    let record: serde_json::Value =
        serde_json::from_slice(&fs::read(origin.join("pack.json")).unwrap()).unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let app = tmp.path().join("Hello");
    let cache = tmp.path().join("cache");
    fs::create_dir(&app).unwrap();
    let mut manifest: serde_json::Value =
        serde_json::from_str(include_str!("../../../apps/hello/app.json")).unwrap();
    manifest["toolchain"] = format!("sha256:{}", record["hash"].as_str().unwrap()).into();
    let config = app.join("app.json");
    fs::write(&config, manifest.to_string()).unwrap();
    let source = app.join("app.contract");
    let hello = include_str!("../../../apps/hello/app.contract");
    fs::write(&source, hello).unwrap();
    let run = |args: &[&str], success| {
        let output = Command::new(origin.join("exact-bootstrap.exe"))
            .current_dir(&app)
            .env(
                "PATH",
                PathBuf::from(env::var_os("SystemRoot").unwrap()).join("System32"),
            )
            .env_remove("KOTLIN_HOME")
            .args([&app, &origin, &cache])
            .args(["--airgapped-origin", "--"])
            .args(args)
            .arg("--json")
            .output()
            .unwrap();
        assert_eq!(output.status.success(), success, "{output:?}");
        serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap()
    };
    let plan = || run(&["build", "android", "--plan"], true)["result"]["state"].clone();
    let build = |success| run(&["build", "android"], success);
    let part = cache.join(record["parts"]["android-builder"]["hash"].as_str().unwrap());
    assert_eq!(
        run(&["setup", "--check"], true)["result"]["targets"]["android"]["ready"],
        true
    );
    assert_eq!(plan(), "prepared");
    manifest["id"] = "com.example.myapp".into();
    manifest["app"]["id"] = "com.example.myapp".into();
    fs::write(&config, manifest.to_string()).unwrap();
    assert_eq!(plan(), "prepared");
    manifest["host"]["android"]["minSdkVersion"] = 31.into();
    fs::write(&config, manifest.to_string()).unwrap();
    assert_eq!(plan(), "blocked");
    manifest["host"].as_object_mut().unwrap().remove("android");
    fs::write(&config, manifest.to_string()).unwrap();
    fs::write(
        &source,
        hello.replace("\"Hello world\"", "\"Hello world\" font-size=24"),
    )
    .unwrap();
    assert_eq!(plan(), "blocked");
    build(false);
    let counter = include_str!("../../../toolchain/android/counter.contract");
    let editor = include_str!("../../../toolchain/android/editor.contract");
    fs::write(&source, editor).unwrap();
    assert_eq!(plan(), if plain { "prepared" } else { "blocked" });
    if plain {
        fs::write(&source, counter.replace("Add one", "Increment")).unwrap();
        assert_eq!(plan(), "prepared");
        write_card(&app);
        assert_eq!(plan(), "prepared");
        fs::remove_file(app.join("assets/sample.png")).unwrap();
        assert_eq!(plan(), "blocked");
    }
    assert!(!part.exists());
    let apk = app.join(".exact/build/android/app.apk");
    assert!(!apk.exists());
    fs::write(&source, hello.replace("Hello world", "Installed")).unwrap();
    assert_eq!(build(true)["result"]["signing"], "local-test");
    let bytes = fs::read(&apk).unwrap();
    assert!(bytes.windows(9).any(|b| b == b"Installed"));
    assert!(bytes
        .windows(b"com.example.myapp".len())
        .any(|b| b == b"com.example.myapp"));
    let explicit = run(
        &[
            "build",
            "android",
            "--host-pack",
            part.to_str().unwrap(),
            "--link-resources",
            "--plan",
        ],
        true,
    );
    assert_eq!(explicit["result"]["state"], "blocked");
    assert!(explicit["result"]["blockers"]
        .to_string()
        .contains("Restage"));
    let bytes = if plain {
        fs::write(&source, counter.replace("Add one", "Increment")).unwrap();
        assert_eq!(plan(), "prepared");
        build(true);
        let counter_apk = fs::read(&apk).unwrap();
        assert!(counter_apk.windows(9).any(|b| b == b"Increment"));
        fs::write(&source, counter.replace("count + 1", "count + 2")).unwrap();
        assert_eq!(plan(), "blocked");
        build(false);
        assert_eq!(fs::read(&apk).unwrap(), counter_apk);
        fs::write(&source, editor.replace("Editing", "Typing")).unwrap();
        assert_eq!(build(true)["result"]["signing"], "local-test");
        let edited = fs::read(&apk).unwrap();
        assert!(edited.windows(6).any(|b| b == b"Typing"));
        fs::write(&source, editor.replace("draft = value", "draft = draft")).unwrap();
        assert_eq!(plan(), "blocked");
        build(false);
        assert_eq!(fs::read(&apk).unwrap(), edited);
        write_card(&app);
        assert_eq!(plan(), "prepared");
        build(true);
        let card = fs::read(&apk).unwrap();
        let asset = b"assets/app_assets/sample.png";
        assert!(card.windows(asset.len()).any(|b| b == asset));
        fs::write(part.join("card/dex/classes.dex"), b"damaged").unwrap();
        card
    } else {
        fs::write(part.join("dex/classes.dex"), b"damaged").unwrap();
        bytes
    };
    build(false);
    assert_eq!(fs::read(apk).unwrap(), bytes);
}

#[test]
fn checks_locate_the_android_minimum_and_respect_the_installed_ndk() {
    let tmp = tempfile::tempdir().unwrap();
    let app = tmp.path();
    let sdk = app.join("Android SDK");
    std::fs::write(
        app.join("app.contract"),
        "component App:\n  view:\n    text \"Hi\"\n",
    )
    .unwrap();
    let check = |value: &str, world, bounds: &[&str]| {
        let worlds = if world {
            r#","worlds":{"world":"exact-game-plant-life"}"#
        } else {
            ""
        };
        let text = format!(
            r#"{{"app":{{"id":"org.sample","name":"λ 30.0"}},
            "host":{{"android":{{"minSdkVersion": {value}}}}}{worlds}}}"#
        );
        std::fs::write(app.join("app.json"), &text).unwrap();
        for args in [&["check"][..], &["check", "android"]] {
            let output = Command::new(env!("CARGO_BIN_EXE_exact"))
                .current_dir(app)
                .env("ANDROID_HOME", &sdk)
                .args(args)
                .arg("--json")
                .output()
                .unwrap();
            let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
            assert_eq!(
                output.status.success(),
                bounds.is_empty(),
                "{args:?} {text} {json}"
            );
            if !bounds.is_empty() {
                let finding = &json["findings"][0];
                let message = finding["message"].as_str().unwrap();
                for part in bounds.iter().copied().chain(["host.android.minSdkVersion"]) {
                    assert!(message.contains(part), "{message}");
                }
                let range = &finding["range"];
                assert_eq!(range["file"], "app.json", "{finding}");
                let start = range["start"].as_u64().unwrap() as usize;
                let end = range["end"].as_u64().unwrap() as usize;
                assert_eq!(&text[start..end], value);
            }
        }
    };
    check("36", false, &[]);
    check("33", true, &[]);
    for value in ["30.0", "28", "37", r#""30""#, "null", "false", "30.5"] {
        check(value, false, &["29", "36", "integer"]);
    }
    for value in ["30", "34", "33.0"] {
        check(value, true, &["33", "world"]);
    }
    let meta = sdk.join("ndk/27.1.12297006/meta");
    std::fs::create_dir_all(&meta).unwrap();
    std::fs::write(meta.join("platforms.json"), r#"{"min":21,"max":35}"#).unwrap();
    check("35", false, &[]);
    check("36", false, &["29", "35", "NDK"]);
}

#[test]
fn refuses_unsupported_inputs_before_packaging() {
    let app = tempfile::tempdir().unwrap();
    let refuse = |args: &[&str], reason: &str| {
        let output = Command::new(env!("CARGO_BIN_EXE_exact"))
            .current_dir(app.path())
            .args(["build", "android", "--json", "--host-pack", "missing"])
            .args(args)
            .output()
            .unwrap();
        let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(output.status.code(), Some(2), "{json}");
        assert!(
            json["findings"][0]["message"]
                .as_str()
                .unwrap()
                .contains(reason),
            "{json}"
        );
    };
    for host in ["android", "web", "ios"] {
        let result = Command::new(env!("CARGO_BIN_EXE_exact"))
            .current_dir(app.path())
            .args(["build", host, "--link-resources", "--json"])
            .output()
            .unwrap();
        assert_eq!(result.status.code(), Some(2));
        assert!(String::from_utf8(result.stdout)
            .unwrap()
            .contains("requires android --host-pack"));
    }
    for option in ["--store-input", "--expect"] {
        refuse(&[option, "input"], "store exports");
    }
    if cfg!(windows) {
        refuse(&["--profile", "app-drop"], "direct profile");
        refuse(&["--release"], "development build");
        std::fs::write(
            app.path().join("app.contract"),
            include_str!("../../../apps/hello/app.contract"),
        )
        .unwrap();
        let manifest = app.path().join("app.json");
        std::fs::write(
            &manifest,
            include_bytes!("../../../apps/plant-life/app.json"),
        )
        .unwrap();
        refuse(&["--plan"], "embedded worlds");
        refuse(&[], "embedded worlds");
        std::fs::write(manifest, "{}").unwrap();
        std::fs::write(app.path().join("app.ts"), "").unwrap();
        refuse(&[], "TypeScript");
    } else {
        refuse(&[], "Windows development build");
    }
}

#[cfg(windows)]
#[test]
#[ignore = "requires the Android SDK, JDK and EXACT_ANDROID_HELLO_STAGE"]
fn windows_preserves_last_apk_on_stale_plan() {
    let pack = std::env::var_os("EXACT_ANDROID_HELLO_STAGE").unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let app = tmp.path();
    let source = include_str!("../../../apps/hello/app.contract");
    std::fs::write(
        app.join("app.json"),
        include_bytes!("../../../apps/hello/app.json"),
    )
    .unwrap();
    std::fs::write(app.join("app.contract"), source).unwrap();
    let build = |args: &[&str], exit| {
        let output = Command::new(env!("CARGO_BIN_EXE_exact"))
            .current_dir(app)
            .env_remove("EXACT_TOOLCHAIN_ROOT")
            .env(
                "PATH",
                std::path::PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32"),
            )
            .args(["build", "android", "--json", "--host-pack"])
            .arg(&pack)
            .args(["--out", "APK output"])
            .args(args)
            .output()
            .unwrap();
        let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(output.status.code(), Some(exit), "{json}");
        json
    };
    let out = app.join("APK output");
    assert_eq!(build(&["--plan"], 0)["result"]["state"], "prepared");
    assert!(!out.exists());
    let result = build(&[], 0);
    let path = out.join("app.apk");
    let apk = std::fs::read(&path).unwrap();
    assert_eq!(
        result["artifacts"][0]["revision"],
        exact_toolchain::digest(&apk)
    );
    assert_eq!(result["result"]["signing"], "local-test");
    std::fs::write(
        app.join("app.contract"),
        source.replace("Hello world", "Changed"),
    )
    .unwrap();
    let refused = build(&[], 1);
    assert_eq!(refused["findings"][0]["id"], "build.android-refused");
    assert!(refused["findings"][0]["message"]
        .as_str()
        .unwrap()
        .contains("app.plan"));
    assert_eq!(std::fs::read(&path).unwrap(), apk);
    assert_eq!(
        build(&["--plan", "--link-resources"], 0)["result"]["state"],
        "prepared"
    );
    build(&["--link-resources"], 0);
    let rebuilt = std::fs::read(&path).unwrap();
    assert!(rebuilt.windows(7).any(|bytes| bytes == b"Changed"));
    std::fs::write(
        app.join("app.contract"),
        source.replace("    text ", "    column:\n      text "),
    )
    .unwrap();
    assert_eq!(
        build(&["--plan", "--link-resources"], 0)["result"]["state"],
        "blocked"
    );
    let changed = build(&["--link-resources"], 1);
    assert!(
        changed["findings"][0]["message"]
            .as_str()
            .unwrap()
            .contains("Restage"),
        "{changed}"
    );
    assert_eq!(std::fs::read(path).unwrap(), rebuilt);
}

#[cfg(windows)]
#[test]
fn kotlin_plan_requires_a_complete_compiler_and_jdk() {
    use std::{fs, path::Path};
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    fs::write(
        root.join("app.json"),
        include_bytes!("../../../apps/hello/app.json"),
    )
    .unwrap();
    fs::write(
        root.join("app.contract"),
        include_bytes!("../../../apps/hello/app.contract"),
    )
    .unwrap();
    let sdk = root.join("sdk");
    super::android::install(root, &sdk);
    for name in [
        "sdk/platforms/android-37/android.jar",
        "pack/unsigned.apk",
        "pack/unstripped/libexact_android.so",
        "pack/kotlin/ExactActivity.kt",
    ] {
        let path = root.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, []).unwrap();
    }
    let plan = |home: Option<&Path>, missing: Option<&str>| {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_exact"));
        super::android::configure(&mut cmd, root);
        cmd.current_dir(root)
            .env_remove("EXACT_TOOLCHAIN_ROOT")
            .env("ANDROID_HOME", &sdk)
            .env_remove("KOTLIN_HOME");
        if let Some(home) = home {
            cmd.env("KOTLIN_HOME", home);
        }
        let output = cmd
            .args([
                "build",
                "android",
                "--host-pack",
                "pack",
                "--plan",
                "--json",
            ])
            .output()
            .unwrap();
        let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert!(output.status.success(), "{json}");
        let result = &json["result"];
        if let Some(reason) = missing {
            assert_eq!(result["state"], "blocked", "{json}");
            assert!(
                result["blockers"][0].as_str().unwrap().contains(reason),
                "{json}"
            );
        } else {
            assert_eq!(result["state"], "prepared", "{json}");
        }
        assert!(!root.join("jdk/invoked").exists());
    };
    let kotlin = root.join("Kotlin compiler");
    let lib = kotlin.join("lib");
    fs::create_dir_all(&lib).unwrap();
    let jar = super::android::executable(&root.join("jdk/bin/jar"));
    let compiler = lib.join("kotlin-compiler.jar");
    let runtime = lib.join("kotlin-stdlib.jar");
    fs::write(&compiler, []).unwrap();
    fs::write(&runtime, []).unwrap();
    let home = Some(kotlin.as_path());
    plan(home, None);
    plan(None, Some("KOTLIN_HOME"));
    plan(Some(Path::new("Kotlin compiler")), Some("KOTLIN_HOME"));
    for (file, reason) in [
        (compiler, "KOTLIN_HOME"),
        (runtime, "KOTLIN_HOME"),
        (jar, "jar.exe"),
    ] {
        let hidden = file.with_extension("off");
        fs::rename(&file, &hidden).unwrap();
        plan(home, Some(reason));
        fs::rename(hidden, file).unwrap();
    }
}

#[cfg(windows)]
#[test]
#[ignore = "requires Windows Android SDK, JDK, Kotlin, pinned Rust target and offline Cargo dependencies"]
fn windows_builds_hello_without_a_pack() {
    build_source_fixture(false);
}

#[cfg(windows)]
#[test]
#[ignore = "requires Windows Android SDK, JDK, Kotlin, pinned Rust target and offline Cargo dependencies"]
fn windows_builds_card_without_a_pack() {
    build_source_fixture(true);
}

fn write_card(root: &std::path::Path) {
    let card = include_str!("../../../toolchain/android/card.contract");
    std::fs::create_dir_all(root.join("assets")).unwrap();
    std::fs::write(
        root.join("assets/sample.png"),
        include_bytes!("../../../apps/apple-images/assets/sample.png"),
    )
    .unwrap();
    std::fs::write(root.join("app.contract"), card).unwrap();
}

#[cfg(windows)]
fn build_source_fixture(images: bool) {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path();
    std::fs::write(
        app.join("app.json"),
        include_bytes!("../../../apps/hello/app.json"),
    )
    .unwrap();
    let source = app.join("app.contract");
    let hello = include_str!("../../../apps/hello/app.contract");
    if images {
        write_card(app);
    } else {
        std::fs::write(&source, hello.replace("Hello world", "Native Windows")).unwrap();
    }
    let build = || {
        let output = Command::new(env!("CARGO_BIN_EXE_exact"))
            .current_dir(app)
            .env_remove("EXACT_TOOLCHAIN_ROOT")
            .args(["build", "android", "--json", "--out", "test output"])
            .output()
            .unwrap();
        serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap()
    };
    let result = build();
    assert_eq!(result["verdict"], "pass", "{result}");
    let path = app.join("test output/app.apk");
    let apk = std::fs::read(&path).unwrap();
    assert_eq!(
        result["artifacts"][0]["revision"],
        exact_toolchain::digest(&apk)
    );
    let contains = |key: &[u8]| apk.windows(key.len()).any(|bytes| bytes == key);
    assert!(contains(if images { b"Card" } else { b"Native Windows" }));
    assert_eq!(contains(b"assets/app_assets/sample.png"), images);
    assert_eq!(contains(b"Lexact/android/images/ImageDiskCache;"), images);
    std::fs::write(
        source,
        hello.replace("    text ", "    column:\n      if true:\n        text "),
    )
    .unwrap();
    let refused = build();
    assert_eq!(
        refused["findings"][0]["id"], "build.android-refused",
        "{refused}"
    );
    assert_eq!(std::fs::read(path).unwrap(), apk);
    assert_eq!(
        std::fs::read_dir(app.join("test output")).unwrap().count(),
        1
    );
    let export = if images {
        "EXACT_ANDROID_CARD_APK"
    } else {
        "EXACT_ANDROID_TEST_APK"
    };
    if let Some(output) = std::env::var_os(export) {
        use std::io::Write;
        std::fs::File::create_new(output)
            .unwrap()
            .write_all(&apk)
            .unwrap();
    }
}

pub(super) fn check_source_build(
    root: &std::path::Path,
    sdk: &std::path::Path,
    run: &dyn Fn(&[&str]) -> (i32, serde_json::Value),
) {
    let lib = root.join("kotlinc/lib");
    std::fs::create_dir_all(&lib).unwrap();
    for jar in ["kotlin-compiler.jar", "kotlin-stdlib.jar"] {
        std::fs::write(lib.join(jar), []).unwrap();
    }
    super::android::executable(&root.join("jdk/bin/jar"));
    std::fs::write(
        root.join("app.json"),
        include_bytes!("../../../apps/hello/app.json"),
    )
    .unwrap();
    let clang = sdk.join("ndk/27.1.12297006/toolchains/llvm/prebuilt/windows-x86_64/bin/aarch64-linux-android29-clang.cmd");
    std::fs::write(&clang, []).unwrap();
    let hello = "component Hello:\n  view:\n    text \"Hello world\"\n";
    let source = root.join("app.contract");
    std::fs::write(&source, hello.replace("Hello world", "Windows")).unwrap();
    let plan = run(&["build", "android", "--plan"]).1;
    assert_eq!(plan["result"]["state"], "prepared", "{plan}");
    assert_eq!(
        run(&["setup", "--check"]).1["result"]["targets"]["android"]["ready"],
        true
    );
    for (tool, remedy) in [
        (lib.join("kotlin-compiler.jar"), "KOTLIN_HOME"),
        (lib.join("kotlin-stdlib.jar"), "KOTLIN_HOME"),
        (root.join("jdk/bin/jar.exe"), "JAVA_HOME"),
    ] {
        std::fs::remove_file(&tool).unwrap();
        let setup = run(&["setup", "--check"]).1;
        let android = &setup["result"]["targets"]["android"];
        assert_eq!(android["ready"], false, "{setup}");
        let reason = android["remedy"].as_str().unwrap();
        assert!(reason.contains(remedy), "{reason}");
        super::assert_android_blocked(run, reason);
        std::fs::write(tool, []).unwrap();
    }
    let manifest = root.join("app.json");
    let original = std::fs::read(&manifest).unwrap();
    let mut app: serde_json::Value = serde_json::from_slice(&original).unwrap();
    let selected = clang.with_file_name("aarch64-linux-android30-clang.cmd");
    let mut raised = app.clone();
    raised["host"]["android"]["minSdkVersion"] = 30.into();
    std::fs::write(&manifest, raised.to_string()).unwrap();
    let missing = run(&["build", "android", "--plan"]).1;
    assert_eq!(missing["result"]["state"], "blocked", "{missing}");
    assert!(
        missing["result"]["blockers"][0]
            .as_str()
            .unwrap()
            .contains("android30-clang.cmd"),
        "{missing}"
    );
    std::fs::rename(&clang, &selected).unwrap();
    let present = run(&["build", "android", "--plan"]).1;
    assert_eq!(present["result"]["state"], "prepared", "{present}");
    std::fs::rename(&selected, &clang).unwrap();
    std::fs::write(&manifest, &original).unwrap();
    app["worlds"] = serde_json::json!({"world": "exact-game-plant-life"});
    for (name, contents, reason) in [
        ("app.ts", String::new(), "TypeScript"),
        ("app.json", app.to_string(), "embedded worlds"),
    ] {
        std::fs::write(root.join(name), contents).unwrap();
        let blocked = run(&["build", "android", "--plan"]).1;
        assert_eq!(blocked["result"]["state"], "blocked", "{blocked}");
        assert!(
            blocked["result"]["blockers"][0]
                .as_str()
                .unwrap()
                .contains(reason),
            "{blocked}"
        );
        std::fs::remove_file(root.join(name)).unwrap();
    }
    std::fs::write(manifest, original).unwrap();
    for args in [&["--release"][..], &["--profile", "app-drop"]] {
        let mut command = vec!["build", "android", "--plan"];
        command.extend_from_slice(args);
        assert_eq!(run(&command).1["result"]["state"], "blocked");
    }
    std::fs::write(
        &source,
        hello.replace("\"Hello world\"", "\"Hello world\" color=\"CanvasText\""),
    )
    .unwrap();
    let plan = run(&["build", "android", "--plan"]).1;
    assert_eq!(plan["result"]["state"], "prepared", "{plan}");
    std::fs::write(
        &source,
        hello.replace(
            "    text ",
            "    text:\n      text \"Nested \"\n      text ",
        ),
    )
    .unwrap();
    let plan = run(&["build", "android", "--plan"]).1;
    assert_eq!(plan["result"]["state"], "prepared", "{plan}");
    write_card(root);
    let plan = run(&["build", "android", "--plan"]).1;
    assert_eq!(plan["result"]["state"], "prepared", "{plan}");
    std::fs::write(root.join("assets/sample.png"), []).unwrap();
    for invalid in [
        std::fs::read_to_string(&source).unwrap(),
        hello.replace(
            "    text ",
            "    text:\n      text \"Nested \" padding=18\n      text ",
        ),
        hello.replace(
            "    text ",
            "    text:\n      text \"Nested \" background-color=\"#ffff00\"\n      text ",
        ),
        hello.replace(
            "    text ",
            "    text:\n      text \"Nested \" line-height=80\n      text ",
        ),
        hello.replace("    text ", "    column:\n      if true:\n        text "),
    ] {
        std::fs::write(&source, invalid).unwrap();
        let plan = run(&["build", "android", "--plan"]).1;
        assert_eq!(plan["result"]["state"], "blocked", "{plan}");
        let refused = run(&["build", "android", "--out", "new output"]).1;
        assert!(
            refused.to_string().contains("build.android-refused"),
            "{refused}"
        );
        assert!(!root.join("new output").exists());
    }
    std::fs::write(&source, hello).unwrap();
    std::fs::remove_file(clang).unwrap();
    let missing = run(&["setup", "--check"]).1;
    let reason = missing["result"]["targets"]["android"]["remedy"]
        .as_str()
        .unwrap();
    assert!(reason.contains("android29-clang"), "{reason}");
    super::assert_android_blocked(run, reason);
    assert!(!root.join(".exact").exists());
}
