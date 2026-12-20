//! Session caches, byte identity and concurrent overlay isolation (LLP 1243.003 D1–D4).

use contract::CompileSession;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

struct TempDir(PathBuf);
impl TempDir {
    fn new(label: &str) -> Self {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let id = SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "exact3-inc-session-{label}-{}-{id}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
    fn path(&self) -> &Path {
        &self.0
    }
}
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn write_multi_screen_app(dir: &Path, screens: usize) {
    let mut uses = String::new();
    let mut routes = String::from("routes nav\n");
    let view = String::from("component App\n  view\n    column\n      outlet\n");
    for i in 0..screens {
        let screen_file = format!("screen_{i}.contract");
        let comp = format!("Screen{i}");
        let route_name = format!("s{i}");
        let pattern = if i == 0 {
            "/".to_string()
        } else {
            format!("/s{i}")
        };
        uses.push_str(&format!("use {comp} from \"./{screen_file}\"\n"));
        routes.push_str(&format!("  {route_name} \"{pattern}\" {comp}\n"));
        let screen_src = format!(
            "component {comp}\n  state count = {i}\n  action inc\n    count = count + 1\n  view\n    column\n      text \"Screen {i}: ${{count}}\"\n      button \"+\" press=inc\n"
        );
        fs::write(dir.join(&screen_file), screen_src).unwrap();
    }
    let app_src = format!("{uses}\n{routes}\n{view}");
    fs::write(dir.join("app.contract"), app_src).unwrap();
}

/// W10 (`1243.003/warm-dev-and-preflight`): editing 1 file of a 128-screen app inside a warm
/// `CompileSession` parses **exactly 1** file (`file_misses == 1`, `file_hits == 128`) and
/// produces a `.plan` byte-for-byte identical to a fresh cold build.
#[test]
fn warm_session_parses_exactly_one_file_on_128_screen_edit_and_is_byte_identical() {
    let tmp = TempDir::new("w10-128");
    write_multi_screen_app(tmp.path(), 128);
    let entry = tmp.path().join("app.contract");

    let mut session = CompileSession::new();
    let cold_plan = session.compile_path(&entry).expect("cold compile");
    let cold_stats = session.cache_stats();
    assert_eq!(
        cold_stats.file_misses, 129,
        "cold compile parses 128 screens + app.contract"
    );
    assert_eq!(cold_stats.file_hits, 0);

    // Edit exactly 1 screen file (screen_42.contract) and rebuild in the same session.
    let edited_path = tmp.path().join("screen_42.contract");
    fs::write(
        &edited_path,
        "component Screen42\n  state count = 420\n  action inc\n    count = count + 2\n  view\n    column\n      text \"Edited Screen 42: ${count}\"\n      button \"+2\" press=inc\n",
    )
    .unwrap();

    session.reset_cache_stats();
    let warm_plan = session.compile_path(&entry).expect("warm compile");
    let warm_stats = session.cache_stats();
    assert_eq!(
        warm_stats.file_misses, 1,
        "1-file edit on 128-screen app must parse exactly 1 file (got {warm_stats:?})"
    );
    assert_eq!(
        warm_stats.file_hits, 128,
        "the 128 unchanged files must hit the Layer 1 cache (got {warm_stats:?})"
    );

    // Byte-for-byte identical to a completely fresh cold compile!
    let fresh_plan = CompileSession::new()
        .compile_path(&entry)
        .expect("fresh compile");
    assert_eq!(
        warm_plan.encode(),
        fresh_plan.encode(),
        "warm CompileSession plan must be byte-for-byte identical to a fresh build"
    );
    assert_ne!(
        warm_plan.encode(),
        cold_plan.encode(),
        "edit must actually change the compiled plan"
    );
}

/// W1 (`1243.003/incremental-byte-identity`): content-addressed invalidation holds across
/// inline `theme` edits, imported `fn`-body edits, `data` edits (even with unchanged file size),
/// cross-file `fn` name-collision edits, and failure-to-repair edits.
#[test]
fn warm_session_invalidates_honestly_across_theme_fn_collision_data_and_error_recovery() {
    let tmp = TempDir::new("w10-128");
    let entry = tmp.path().join("app.contract");
    let helper = tmp.path().join("helper.contract");
    let data_file = tmp.path().join("items.json");

    fs::write(&data_file, r#"["alpha","beta"]"#).unwrap();
    fs::write(&helper, "fn tag(s: string) -> string = `[${s}]`\n").unwrap();
    fs::write(
        &entry,
        "use tag from \"./helper.contract\"\ndata items: string[] from \"./items.json\"\ntheme\n  ink = #112233\ncomponent App\n  view\n    column\n      for it in items key=it\n        text tag(it) color=\"ink\"\n",
    )
    .unwrap();

    let mut session = CompileSession::new();
    let p0 = session.compile_path(&entry).expect("initial compile");
    let fresh0 = CompileSession::new().compile_path(&entry).unwrap();
    assert_eq!(p0.encode(), fresh0.encode());

    // 1. Imported fn-body edit.
    fs::write(&helper, "fn tag(s: string) -> string = `<${s}>`\n").unwrap();
    let p1 = session.compile_path(&entry).expect("after fn body edit");
    let fresh1 = CompileSession::new().compile_path(&entry).unwrap();
    assert_eq!(p1.encode(), fresh1.encode());
    assert_ne!(p1.encode(), p0.encode());

    // 2. Inline theme edit.
    fs::write(
        &entry,
        "use tag from \"./helper.contract\"\ndata items: string[] from \"./items.json\"\ntheme\n  ink = #445566\ncomponent App\n  view\n    column\n      for it in items key=it\n        text tag(it) color=\"ink\"\n",
    )
    .unwrap();
    let p2 = session
        .compile_path(&entry)
        .expect("after inline theme edit");
    let fresh2 = CompileSession::new().compile_path(&entry).unwrap();
    assert_eq!(p2.encode(), fresh2.encode());
    assert_ne!(p2.encode(), p1.encode());

    // 3. Static data file edit (same length, different bytes — catches mtime/size-only bugs).
    fs::write(&data_file, r#"["gamma","beta"]"#).unwrap();
    let p3 = session.compile_path(&entry).expect("after data edit");
    let fresh3 = CompileSession::new().compile_path(&entry).unwrap();
    assert_eq!(p3.encode(), fresh3.encode());
    assert_ne!(p3.encode(), p2.encode());

    // 4. Failure-to-repair edit: syntax error does not poison cache for subsequent repair.
    fs::write(&helper, "fn tag(s: string): string = `[\n").unwrap();
    assert!(
        session.compile_path(&entry).is_err(),
        "broken syntax must fail"
    );
    fs::write(&helper, "fn tag(s: string) -> string = `(${s})`\n").unwrap();
    let p4 = session.compile_path(&entry).expect("after repair");
    let fresh4 = CompileSession::new().compile_path(&entry).unwrap();
    assert_eq!(p4.encode(), fresh4.encode());
    assert_ne!(p4.encode(), p3.encode());

    // 5. Cross-file fn name-collision edit (both helper and entry declare a local helper).
    fs::write(
        &helper,
        "fn localHelper() -> string = \"from-helper\"\nfn tag(s: string) -> string = `${localHelper()}:${s}`\n",
    )
    .unwrap();
    fs::write(
        &entry,
        "use tag from \"./helper.contract\"\ndata items: string[] from \"./items.json\"\nfn localHelper() -> string = \"from-app\"\ncomponent App:\n  view:\n    column:\n      text localHelper()\n      for it in items key=it:\n        text tag(it)\n",
    )
    .unwrap();
    let p5 = session
        .compile_path(&entry)
        .expect("after cross-file fn collision");
    let fresh5 = CompileSession::new().compile_path(&entry).unwrap();
    assert_eq!(p5.encode(), fresh5.encode());
}

/// W1 (`1243.003/zero-compiler-thread-locals`): two concurrent `CompileSession` instances
/// with conflicting overlays on the same path produce independent, race-free results.
#[test]
fn concurrent_sessions_with_conflicting_overlays_stay_strictly_isolated() {
    let tmp = TempDir::new("w10-128");
    let entry = tmp.path().join("app.contract");
    fs::write(&entry, "component App\n  view\n    text \"disk\"\n").unwrap();

    let expected_a = contract::compile("component App\n  view\n    text \"overlay-A\"\n")
        .unwrap()
        .encode();
    let expected_b = contract::compile("component App\n  view\n    text \"overlay-B\"\n")
        .unwrap()
        .encode();
    assert_ne!(expected_a, expected_b);

    let entry_a = entry.clone();
    let entry_b = entry.clone();
    let t1 = std::thread::spawn(move || {
        let mut s = CompileSession::new();
        s.set_contract_overlay(&entry_a, "component App\n  view\n    text \"overlay-A\"\n");
        for _ in 0..16 {
            let p = s.compile_path(&entry_a).unwrap();
            assert_eq!(p.encode(), expected_a);
        }
    });
    let t2 = std::thread::spawn(move || {
        let mut s = CompileSession::new();
        s.set_contract_overlay(&entry_b, "component App\n  view\n    text \"overlay-B\"\n");
        for _ in 0..16 {
            let p = s.compile_path(&entry_b).unwrap();
            assert_eq!(p.encode(), expected_b);
        }
    });
    t1.join().unwrap();
    t2.join().unwrap();
}

/// W1 (`1243.003/zero-compiler-thread-locals`, `P12`): asserts that non-test production source
/// under `contract/{syntax,types,analyze,lower,cli}/src` contains **zero** `thread_local!`
/// statics (test-only `#[cfg(test)]` meters and `*tests.rs` files excluded).
#[test]
fn zero_non_test_compiler_thread_locals() {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let contract_root = manifest_dir
        .parent()
        .expect("contract/cli has contract/ parent");
    let crates = ["syntax", "types", "analyze", "lower", "cli"];
    let mut violations = Vec::new();
    for krate in crates {
        let src = contract_root.join(krate).join("src");
        collect_non_test_thread_locals(&src, &mut violations);
    }
    assert!(
        violations.is_empty(),
        "P12 violation: found non-test `thread_local!` under contract/: {violations:#?}"
    );
}

fn collect_non_test_thread_locals(dir: &Path, violations: &mut Vec<String>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_non_test_thread_locals(&path, violations);
            continue;
        }
        if path.extension().and_then(|e| e.to_str()) != Some("rs") {
            continue;
        }
        let fname = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default();
        if fname == "tests.rs" || fname.ends_with("_tests.rs") {
            continue;
        }
        let Ok(text) = fs::read_to_string(&path) else {
            continue;
        };
        let lines: Vec<&str> = text.lines().collect();
        let mut cfg_test_pending = false;
        let mut cfg_test_depth: Option<i32> = None;
        let mut brace_depth: i32 = 0;
        for (idx, line) in lines.iter().enumerate() {
            let trimmed = line.trim();
            if trimmed.starts_with("//") {
                continue;
            }
            if trimmed.starts_with("#[cfg(test)]") {
                cfg_test_pending = true;
            }
            let opens = line.matches('{').count() as i32;
            let closes = line.matches('}').count() as i32;
            if cfg_test_pending && opens > 0 && cfg_test_depth.is_none() {
                cfg_test_depth = Some(brace_depth);
                cfg_test_pending = false;
            }
            let in_test = cfg_test_depth.is_some() || cfg_test_pending;
            if !in_test && trimmed.contains("thread_local!") {
                violations.push(format!("{}:{}: {}", path.display(), idx + 1, trimmed));
            }
            brace_depth += opens - closes;
            if let Some(depth) = cfg_test_depth {
                if brace_depth <= depth {
                    cfg_test_depth = None;
                }
            }
            if cfg_test_pending && trimmed.ends_with(';') {
                cfg_test_pending = false;
            }
        }
    }
}

#[test]
fn imported_diagnostic_fixes_follow_the_checked_buffer_revision() {
    let tmp = TempDir::new("diagnostic-buffer");
    let entry = tmp.path().join("app.contract");
    let helper = tmp.path().join("helper.contract");
    let app = "use Child from \"./helper.contract\"\nuse Mark from \"./mark.contract\"\ncomponent App\n  view\n    Child()\n";
    let saved = "component Child\n  view\n    text \"saved\"\n";
    fs::write(&entry, app).unwrap();
    let mark = tmp.path().join("mark.contract");
    let mark_source = "component Mark\n  view\n    text \"mark\"\n";
    let policy = contract::WorkspacePolicy::new(tmp.path(), 16_384, 262_144).unwrap();
    let mut session = CompileSession::with_workspace_policy(policy);
    for (id, unsaved) in [
        (
            "syntax-method-form",
            "component Child\n\n  derive label = trim(\"edited\")\n  view\n    text label\n",
        ),
        (
            "contract-use-missing",
            "component Child\n\n  view\n    Mark()\n",
        ),
    ] {
        fs::write(&helper, unsaved).unwrap();
        fs::write(&mark, mark_source).unwrap();
        let reference = session.check_path_source(&entry, app);
        assert!(
            reference
                .diagnostics
                .iter()
                .any(|d| d.error.id == id && !d.fixes.is_empty()),
            "{reference:?}"
        );
        fs::write(&helper, saved).unwrap();
        let overlays = [(helper.clone(), unsaved.to_string())];
        let actual = session.check_path_source_with_overlays(&entry, app, &overlays);
        assert_eq!(actual.files, reference.files);
        assert_eq!(actual.to_json_value(), reference.to_json_value());
        assert!(session.check_path_source(&entry, app).ok);
        fs::remove_file(&helper).unwrap();
        fs::remove_file(&mark).unwrap();
        let never_saved = session.check_path_source_with_overlays(
            &entry,
            app,
            &[overlays[0].clone(), (mark.clone(), mark_source.to_string())],
        );
        assert_eq!(never_saved.files, reference.files);
        assert_eq!(never_saved.to_json_value(), reference.to_json_value());
    }
}

#[test]
fn loading_and_closing_an_unsaved_import_updates_the_session_graph() {
    let tmp = TempDir::new("unsaved-import");
    let entry = tmp.path().join("app.contract");
    let helper = tmp.path().join("helper.contract");
    let original = "component App\n  view\n    text \"original\"\n";
    let edited = "use label from \"./helper.contract\"\ncomponent App\n  view\n    text label()\n";
    let label = "fn label() -> string = \"extracted\"\n";
    fs::write(&entry, original).unwrap();
    let policy = contract::WorkspacePolicy::new(tmp.path(), 16_384, 262_144).unwrap();
    let mut session = CompileSession::with_workspace_policy(policy);
    let original_plan = session.compile_path(&entry).unwrap().encode();
    fs::create_dir(tmp.path().join("editor")).unwrap();
    let buffer = tmp.path().join("editor/../helper.contract");
    session.set_contract_overlays([(entry.clone(), edited), (buffer, label)]);
    let (plan, map) = session.compile_path_mapped(&entry).unwrap();
    let bytes = plan.encode();
    assert_ne!(bytes, original_plan);
    assert!(!helper.exists());

    fs::write(&entry, edited).unwrap();
    fs::write(&helper, label).unwrap();
    let (disk_plan, disk_map) = CompileSession::new().compile_path_mapped(&entry).unwrap();
    assert_eq!(disk_plan.encode(), bytes);
    assert_eq!(disk_map.json(&bytes), map.json(&bytes));
    fs::remove_file(&helper).unwrap();
    session.set_contract_overlays([(entry.clone(), edited)]);
    let Err(error) = session.compile_path(&entry) else {
        panic!("import survived closing the only buffer holding it");
    };
    assert_eq!(error.id, "contract-use-unreadable", "{error}");
}

#[cfg(unix)]
#[test]
fn unsaved_imports_refuse_dangling_links_and_paths_outside_the_app() {
    use std::os::unix::fs::symlink;

    let tmp = TempDir::new("unsaved-import-scope");
    let app = tmp.path().join("app");
    let outside = tmp.path().join("outside");
    fs::create_dir(&app).unwrap();
    fs::create_dir(&outside).unwrap();
    let entry = app.join("app.contract");
    fs::write(&entry, "component App\n  view\n    text \"original\"\n").unwrap();
    symlink(
        outside.join("dangling.contract"),
        app.join("dangling.contract"),
    )
    .unwrap();
    symlink(&outside, app.join("outside")).unwrap();
    let policy = contract::WorkspacePolicy::new(tmp.path(), 16_384, 262_144).unwrap();
    let mut session = CompileSession::with_workspace_policy(policy);
    let label = "fn label() -> string = \"outside\"\n";
    for (specifier, id) in [
        ("./dangling.contract", "contract-use-unreadable"),
        ("./outside/helper.contract", "contract-use-path"),
        ("../outside/helper.contract", "contract-use-path"),
    ] {
        let edited =
            format!("use label from \"{specifier}\"\ncomponent App\n  view\n    text label()\n");
        session.set_contract_overlays([
            (entry.clone(), edited.as_str()),
            (app.join(specifier), label),
        ]);
        let Err(error) = session.compile_path(&entry) else {
            panic!("an overlay admitted {specifier}");
        };
        assert_eq!(error.id, id, "{error}");
    }
}

#[test]
fn an_oversized_load_preserves_retained_parses_until_they_are_read() {
    const CACHE_SIZE: u64 = 1_024;
    let tmp = TempDir::new("over-cache-capacity");
    write_multi_screen_app(tmp.path(), CACHE_SIZE as usize + 1);
    let entry = tmp.path().join("app.contract");
    let last_screen = tmp.path().join(format!("screen_{CACHE_SIZE}.contract"));
    let mut session = CompileSession::new();
    let original = session.compile_path(&entry).unwrap().encode();
    session.set_contract_overlay(
        &last_screen,
        format!("component Screen{CACHE_SIZE}\n  view\n    text \"Edited\"\n"),
    );
    session.reset_cache_stats();
    let (plan, map) = session.compile_path_mapped(&entry).unwrap();
    let edited = plan.encode();
    let stats = session.cache_stats();
    assert_eq!(stats.file_hits, CACHE_SIZE - 1, "{stats:?}");
    assert_eq!(stats.file_misses, 3, "{stats:?}");
    assert_ne!(original, edited);
    session.reset_cache_stats();
    assert_eq!(session.compile_path(&entry).unwrap().encode(), edited);
    let stats = session.cache_stats();
    assert_eq!(stats.file_hits, CACHE_SIZE, "{stats:?}");
    assert_eq!(stats.file_misses, 2, "{stats:?}");
    session.clear_cache();
    let (fresh, fresh_map) = session.compile_path_mapped(&entry).unwrap();
    assert_eq!(fresh.encode(), edited);
    assert_eq!(map.json(&edited), fresh_map.json(&edited));

    session.set_contract_overlay(
        &last_screen,
        format!("component Screen{CACHE_SIZE}:\n  view:\n    when true:\n      text \"Broken\"\n"),
    );
    let diagnostics = |session: &mut CompileSession| match session.compile_path_all(&entry, false) {
        Ok(_) => panic!("malformed overlay compiled"),
        Err(errors) => errors
            .iter()
            .map(|error| error.to_json())
            .collect::<Vec<_>>(),
    };
    let warm_diagnostics = diagnostics(&mut session);
    session.clear_cache();
    assert_eq!(diagnostics(&mut session), warm_diagnostics);
}

#[test]
fn api_base_setting_changes_the_request_and_grant_on_a_cache_hit() {
    let tmp = TempDir::new("api-base");
    let entry = tmp.path().join("app.contract");
    let manifest = tmp.path().join("app.json");
    let local = tmp.path().join(".env.local");
    let source = r#"app App uses [http("https://stage.example"), http("https://api.example")]
api demo:
  url "{env:TEST_API_BASE}"
  source ping() -> string:
    get "/ping"
component App:
  resource pong = demo.ping()
  view:
    text(pong)
"#;
    let raw = contract::compile(source).unwrap_err();
    assert_eq!(raw.span.line, 3);
    assert!(raw.message.contains("TEST_API_BASE"));
    let declare = |env: &str| {
        fs::write(
            &manifest,
            format!(r#"{{"app":{{"id":"org.example.api","name":"API"}},"env":[{env}]}}"#),
        )
        .unwrap();
    };
    fs::write(&entry, source).unwrap();
    declare(r#""TEST_API_BASE""#);
    let mut session = CompileSession::new();
    for (file, origin) in [
        (".env", "https://stage.example"),
        (".env.local", "https://api.example"),
    ] {
        let base = format!("{origin}/v1/");
        fs::write(tmp.path().join(file), format!("TEST_API_BASE='{base}'")).unwrap();
        let (compiled, paths) = session.observe_source_paths(|s| s.compile_path(&entry));
        let plan = compiled.unwrap();
        for file in [".env", ".env.local"] {
            assert!(paths.contains(&tmp.path().canonicalize().unwrap().join(file)));
        }
        assert_eq!(plan.fetches.len(), 1);
        assert_eq!(plan.str(plan.fetches[0].url), format!("{origin}/v1/ping"));
        assert_eq!(plan.str(plan.fetches[0].origin), origin);
        let literal =
            contract::compile_path_source(&entry, &source.replace("{env:TEST_API_BASE}", &base))
                .unwrap();
        assert_eq!(plan.encode(), literal.encode());
    }
    assert_eq!(session.cache_stats().file_hits, 1);
    fs::write(&local, "TEST_API_BASE=https://other.example").unwrap();
    assert_eq!(
        session.compile_path(&entry).unwrap_err().id,
        "analyze-undeclared-capability"
    );

    let mut refused = || {
        let error = session.compile_path(&entry).unwrap_err();
        assert_eq!((error.span.line, error.span.col), (3, 3), "{error}");
        assert!(error.message.contains("TEST_API_BASE"), "{error}");
    };
    declare("");
    refused();
    declare(r#"{"name":"TEST_API_BASE","launch":true}"#);
    refused();
    declare(r#""TEST_API_BASE""#);
    for bad in [
        "",
        "/v1",
        "ftp://api.example",
        "https://api.example:bad",
        "https://user@api.example",
        "https://api.example/%xx",
        "https://api.example/{id}",
        "https://api.example?q",
        "https://api.example/#fragment",
    ] {
        fs::write(&local, format!("TEST_API_BASE={bad}")).unwrap();
        refused();
    }
    fs::remove_file(local).unwrap();
    fs::remove_file(tmp.path().join(".env")).unwrap();
    refused();
}

const TICK: &[u8] = include_bytes!("../../../semantics/corpus/actions/assets/tick.wav");

#[test]
fn warm_session_lowers_again_when_an_asset_it_read_changes() {
    let tmp = TempDir::new("assets");
    let entry = tmp.path().join("app.contract");
    let sound = tmp.path().join("assets/tap.wav");
    fs::create_dir_all(sound.parent().unwrap()).unwrap();
    fs::write(&sound, TICK).unwrap();
    let source = "sound \"assets/tap.wav\"\ncomponent App\n  action tap\n    playSound(\"assets/tap.wav\")\n  view\n    button \"Tap\" press=tap\n";
    fs::write(&entry, source).unwrap();
    let mut session = CompileSession::new();
    let first = session.compile_path(&entry).unwrap().encode();

    fs::write(&entry, format!("{source}// a comment\n")).unwrap();
    let commented = session.compile_path(&entry).unwrap().encode();
    assert_eq!(commented, first, "a comment edit keeps the plan");
    assert_eq!(session.cache_stats().plan_hits, 1);

    let mut changed = TICK.to_vec();
    *changed.last_mut().unwrap() ^= 1;
    fs::write(&sound, changed).unwrap();
    let warm = session.compile_path(&entry).unwrap().encode();
    let fresh = CompileSession::new().compile_path(&entry).unwrap().encode();
    assert_eq!(session.cache_stats().plan_hits, 1);
    assert_ne!(warm, first, "the edited sound changes the plan");
    assert_eq!(
        warm, fresh,
        "a warm build after an asset edit is a fresh build"
    );
}

#[cfg(unix)]
#[test]
fn warm_session_rechecks_asset_links_even_when_bytes_match() {
    use std::os::unix::fs::symlink;
    let tmp = TempDir::new("links");
    let app = tmp.path().join("app");
    fs::create_dir_all(app.join("assets")).unwrap();
    let entry = app.join("app.contract");
    for (name, declaration, bytes, error) in [
        (
            "face.ttf",
            "font \"Body\" =",
            &b"static"[..],
            "lower-font-unreadable",
        ),
        ("tap.wav", "sound", TICK, "lower-sound-unreadable"),
    ] {
        fs::write(
            &entry,
            format!("{declaration} \"assets/{name}\"\ncomponent App\n  view\n    text \"App\"\n"),
        )
        .unwrap();
        let link = app.join("assets").join(name);
        fs::write(app.join(name), bytes).unwrap();
        fs::write(tmp.path().join(name), bytes).unwrap();
        symlink(app.join(name), &link).unwrap();
        let mut session = CompileSession::new();
        session.compile_path(&entry).unwrap();
        fs::remove_file(&link).unwrap();
        symlink(tmp.path().join(name), &link).unwrap();
        assert_eq!(contract::compile_path(&entry).unwrap_err().id, error);
        assert_eq!(session.compile_path(&entry).unwrap_err().id, error);
    }
}

#[test]
fn web_plan_hits_keep_current_sources_and_observe_capture_mode() {
    let tmp = TempDir::new("publication");
    let path = tmp.path().join("app.contract");
    let source = "component App\n  view\n    image \"assets/picture.svg\"\n";
    fs::create_dir(tmp.path().join("assets")).unwrap();
    fs::write(
        tmp.path().join("assets/picture.svg"),
        "<svg><script/></svg>",
    )
    .unwrap();
    let mut session = CompileSession::new();
    let build = |session: &mut CompileSession| {
        let (plan, map) = session
            .compile_path_mapped_with_omissions(&path, true)
            .unwrap();
        let bytes = plan.encode();
        let json = map.json(&bytes);
        (bytes, json)
    };
    fs::write(&path, source).unwrap();
    let first = build(&mut session);
    fs::write(&path, format!("{source}// edit\n")).unwrap();
    let edited = build(&mut session);
    assert_eq!(edited.0, first.0);
    assert_ne!(edited.1, first.1);
    assert_eq!(edited, build(&mut CompileSession::new()));
    assert_eq!(session.cache_stats().plan_hits, 1);
    let mut warnings = Vec::new();
    session
        .compile_path_mapped_with_omissions_and_warnings(&path, true, &mut warnings)
        .unwrap();
    assert!(warnings.iter().any(|w| w.id == "lower-image-svg"));
    session.compile_path(&path).unwrap();
    assert_eq!(session.cache_stats().plan_hits, 1);
    assert_eq!(build(&mut session), edited);
    fs::write(&path, format!("// edit\n{source}")).unwrap();
    let moved = build(&mut session);
    assert_ne!(moved.1, first.1);
    assert_eq!(moved, build(&mut CompileSession::new()));
    session.clear_cache();
    assert_eq!(build(&mut session), moved);
    assert_eq!(session.cache_stats().plan_hits, 1);
}
