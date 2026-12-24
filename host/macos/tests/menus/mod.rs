use super::{exercise_window, workspace_root};

#[test]
#[ignore = "builds a macOS app and checks the live AppKit menu bar offscreen"]
fn menu_commands_follow_the_key_window() {
    let ws = workspace_root();
    let out = ws.join("target/macos-menu-window");
    let _home = exercise_window(
        &ws.join("host/macos/tests/menus"),
        &out,
        "MenuCommands",
        include_str!("MenuWindow.swift"),
        false,
    );
    assert!(links_hide_others(&out, "MenuCommands"));
}

#[test]
#[ignore = "exercises native menu bar extras and the primary window while it is hidden"]
fn status_items_follow_the_primary_window() {
    let app = tempfile::tempdir().unwrap();
    std::fs::write(
        app.path().join("app.contract"),
        include_str!("status.contract"),
    )
    .unwrap();
    std::fs::write(
        app.path().join("app.json"),
        r#"{"app":{"name":"Extras","id":"org.example.extras"}}"#,
    )
    .unwrap();
    exercise_window(
        app.path(),
        &workspace_root().join("target/macos-extras-window"),
        "Extras",
        include_str!("StatusWindow.swift"),
        false,
    );
}

#[test]
#[ignore = "launches an accessory with its first window kept by an off-main status menu"]
fn accessory_status_window_on_worker() {
    accessory_window(true);
}

#[test]
#[ignore = "launches an accessory with no item and later removes the last way back"]
fn accessory_status_window_on_main() {
    accessory_window(false);
}

fn links_hide_others(out: &std::path::Path, name: &str) -> bool {
    let shipped = std::fs::read(out.join(format!("{name}.app/Contents/MacOS/{name}"))).unwrap();
    let name = b"hideOtherApplications:";
    shipped.windows(name.len()).any(|bytes| bytes == name)
}

fn accessory_window(worker: bool) {
    let app = tempfile::tempdir().unwrap();
    let name = if worker { "Agenda" } else { "Notes" };
    let mut source = include_str!("accessory.contract").to_owned();
    if !worker {
        source = source
            .replace("state show = true", "state show = false")
            .replace(
                "column width=",
                "column -exact-menu-remove=\"minimize status-quit\" width=",
            );
    }
    std::fs::write(app.path().join("app.contract"), source).unwrap();
    std::fs::write(
        app.path().join("app.json"),
        serde_json::json!({
            "lang":"ja", "app":{"name":name,"id":"org.example.accessory"},
            "host":{"macos":{"activationPolicy":"accessory", "workerEngine":worker,
                "window":{"keepRunning":true}}}
        })
        .to_string(),
    )
    .unwrap();
    let out = workspace_root().join(format!("target/macos-accessory-{worker}"));
    exercise_window(
        app.path(),
        &out,
        name,
        &include_str!("AccessoryWindow.swift").replace("expectsWorker", &worker.to_string()),
        false,
    );
    assert!(
        !links_hide_others(&out, name),
        "an accessory carries the menu bar"
    );
}

#[test]
#[ignore = "loads a bundled image and a vector into native status items without a dialog"]
fn status_icons_follow_the_source_image() {
    let app = tempfile::tempdir().unwrap();
    std::fs::create_dir(app.path().join("assets")).unwrap();
    std::fs::copy(
        workspace_root().join("apps/apple-images/assets/sample.png"),
        app.path().join("assets/sample.png"),
    )
    .unwrap();
    std::fs::write(app.path().join("app.contract"), r#"component App:
  state visible = true
  action toggle:
    visible = !visible
  view:
    column width="100%" height="100%":
      button -exact-menu="status" press=toggle aria-label="Shape" testId="shape":
        svg width=16 height=16 viewBox="0 0 16 16":
          path d="M2 2H14V14H2Z"
      button -exact-menu="status" press=toggle aria-label="Photo" testId="photo" display=(visible ? "flex" : "none"):
        image "assets/sample.png" width=16 height=16
"#).unwrap();
    std::fs::write(
        app.path().join("app.json"),
        r#"{"app":{"name":"Icons","id":"org.example.icons"}}"#,
    )
    .unwrap();
    exercise_window(
        app.path(),
        &workspace_root().join("target/macos-icons-window"),
        "Icons",
        include_str!("IconWindow.swift"),
        false,
    );
}

#[test]
fn menu_names_and_sections_keep_the_existing_placement_rules() {
    let source = include_str!("app.contract");
    contract::compile(source).expect("named menu with sections and a Dock command");
    for invalid in [
        "message",
        "menu()",
        "menu(  )",
        "menu(File)",
        "menu(Broken",
        "menu(Foo)edit",
        "menu(A) menu(B)",
        "file menu(Message)",
        "status menu(Message)",
        "separator",
        "separator none",
        "separator dock",
        "file separator separator",
        "dock dock menu(Message)",
    ] {
        let bad = source.replace("separator menu(Message)", invalid);
        assert!(contract::compile(&bad).is_err(), "admitted {invalid}");
    }
}

#[test]
fn dock_callback_follows_the_placement_token() {
    use exact_macos::{
        build::{emit_links, select_for_plan},
        MacosAppConfig,
    };
    for (placement, dock) in [
        ("dock", true),
        ("file dock", true),
        ("dock menu(Move To…)", true),
        ("menu(Move To…) dock", true),
        ("menu(Move dock here)", false),
        ("menu(dock)", false),
        ("status", false),
        ("menu(status)", false),
        ("menu(Show status)", false),
        ("file", false),
        ("none", false),
    ] {
        let plan = contract::compile(&format!(
            r#"component App:
  state marked = false
  action mark:
    marked = !marked
  view:
    button -exact-menu="{placement}" aria-keyshortcuts="Meta+K" press=mark:
      text "Mark"
"#
        ))
        .unwrap();
        let selected = select_for_plan(&plan, &MacosAppConfig::defaults_for("Menu"), true);
        let (_, links) = emit_links(&selected);
        assert_eq!(links.contains("applicationDockMenu"), dock, "{placement}");
        assert_eq!(
            links.contains("NSStatusBar.system"),
            placement == "status",
            "{placement}"
        );
    }
}

#[test]
fn only_a_reusable_host_reads_the_accessory_setting_at_launch() {
    use exact_macos::{
        build::{emit_links, select_for_plan},
        MacosAppConfig,
    };
    let plan = contract::compile("component App:\n  view:\n    text \"Panel\"\n").unwrap();
    for (accessory, release, value) in [
        (false, true, "false"),
        (true, true, "true"),
        (true, false, "Bundle.main.object("),
    ] {
        let mut config = MacosAppConfig::defaults_for("Panel");
        config.accessory = accessory;
        let (_, links) = emit_links(&select_for_plan(&plan, &config, release));
        assert!(links.contains(&format!("let macAccessory = {value}")));
    }
}

#[test]
fn only_an_app_with_text_to_select_links_the_services_menu() {
    use exact_macos::{
        build::{emit_links, select_for_plan},
        MacosAppConfig,
    };
    for (view, services) in [
        ("text \"Panel\"", false),
        ("text \"Panel\" user-select=\"text\"", true),
        ("input value=\"\" aria-label=\"Search\"", true),
    ] {
        let plan = contract::compile(&format!("component App:\n  view:\n    {view}\n")).unwrap();
        let selected = select_for_plan(&plan, &MacosAppConfig::defaults_for("Panel"), true);
        let (_, links) = emit_links(&selected);
        assert_eq!(links.contains("NSApp.servicesMenu"), services, "{view}");
    }
}

#[test]
fn standard_menu_settings_work_without_an_authored_command() {
    use exact_macos::{build::select_for_plan, MacosAppConfig};
    for attr in [
        r#"-exact-menu-remove="minimize""#,
        r#"-exact-menu-keys="close-window=none""#,
    ] {
        let plan = contract::compile(&format!(
            "component App:\n  view:\n    column {attr}:\n      text \"Panel\"\n"
        ))
        .unwrap();
        let selected = select_for_plan(&plan, &MacosAppConfig::defaults_for("Panel"), true);
        assert!(selected.native_hints && selected.menus, "{attr}");
        assert!(!selected.shortcuts);
    }
}

#[test]
#[ignore = "stamps three menu configurations into the same cached macOS development host"]
fn cached_window_menus_follow_the_current_plan() {
    let ws = workspace_root();
    let cache = ws.join("target/macos-menu-dev");
    let app = tempfile::tempdir().unwrap();
    for (attr, keys, removed) in [
        (
            r#"-exact-menu-keys="close-window=Control+Meta+&""#,
            true,
            false,
        ),
        (r#"-exact-menu-remove="minimize""#, false, true),
        ("", false, false),
    ] {
        std::fs::write(
            app.path().join("app.contract"),
            format!("component App:\n  view:\n    column {attr}:\n      text \"Window\"\n"),
        )
        .unwrap();
        let window = if keys {
            serde_json::json!({"keepRunning": true})
        } else if removed {
            serde_json::json!({"keepRunning": false})
        } else {
            serde_json::json!({})
        };
        std::fs::write(
            app.path().join("app.json"),
            serde_json::json!({
                "app":{"name":"Window","id":"org.example.window"},
                "host":{"macos":{"window":window,
                    "activationPolicy": if removed { "accessory" } else { "regular" }}}
            })
            .to_string(),
        )
        .unwrap();
        let host = exact_macos::build::build_or_stamp_dev_host(app.path(), &cache).unwrap();
        let plist = std::fs::read_to_string(host.bundle.join("Contents/Info.plist")).unwrap();
        assert_eq!(plist.contains("<key>LSUIElement</key>"), removed);
        assert_eq!(plist.contains("<key>keepRunning</key>"), keys);
        assert_eq!(plist.contains("<key>ExactMenuKeys</key>"), keys);
        assert_eq!(plist.contains("close-window=Control+Meta+&amp;"), keys);
        assert_eq!(plist.contains("<key>ExactMenuRemove</key>"), removed);
        assert_eq!(plist.contains("<string>minimize</string>"), removed);
        let probe = super::run_with_probe(&host.executable, &cache.join("menu.json"));
        assert!(super::probe_texts(&probe).contains(&"Window"));
        assert_eq!(probe["window_count"], 1);
        assert_eq!(probe["window_width"], 900);
        assert_eq!(probe["window_height"], 640);
    }
}

#[test]
fn a_title_selects_tooltips_independently_of_menus() {
    use exact_macos::{
        build::{emit_links, select_for_plan},
        MacosAppConfig,
    };

    for (attr, help) in [(r#" title="Save this note""#, true), ("", false)] {
        let plan = contract::compile(&format!(
            "component App:\n  view:\n    text \"Save\"{attr}\n"
        ))
        .unwrap();
        let selected = select_for_plan(&plan, &MacosAppConfig::defaults_for("title"), true);
        assert!(!selected.menus);
        let (_, links) = emit_links(&selected);
        assert_eq!(links.contains("SceneTable.advisorytitle"), help);
        assert!(!links.contains("ExactSceneMenuCommand"));
        assert!(!links.contains("applicationDockMenu"));
    }
}

#[test]
fn menu_shortcut_hooks_follow_projected_buttons_and_command_arrows() {
    use exact_macos::{build::select_for_plan, links::emit_links, MacosAppConfig};
    let config = MacosAppConfig::defaults_for("Links");
    let keys = r#"aria-keyshortcuts="Meta+Shift+S""#;
    let arrow = r#"aria-keyshortcuts="Meta+Shift+ArrowDown""#;
    for (header, body, style, bar, needed) in [
        ("", arrow, "", "auto", true),
        (keys, "", "", "auto", true),
        ("", keys, "", "auto", false),
        ("", "", "", "auto", false),
        (keys, "", r#"appearance="none""#, "auto", false),
        (keys, "", "", "none", false),
    ] {
        let source = format!(
            r#"routes nav:
  home "/"

component App:
  state n = 0
  action share:
    n = n + 1
  view:
    main navigationKey=`${{top(nav).id}}`:
      column navigationKey=`${{top(nav).id}}` navigationBar="{bar}":
        header {style}:
          h1 "Notes"
          button "Share" {header} press=share
        button "Body" -exact-menu="file" {body} press=share
"#
        );
        let plan = contract::compile(&source).unwrap();
        let selected = select_for_plan(&plan, &config, true);
        assert!(selected.menus && selected.nav_chrome);
        let (_, links) = emit_links(&selected);
        assert_eq!(links.contains("func macBarShortcut("), needed);
        assert_eq!(links.contains("func macEditorArrow("), needed);
    }
}

#[test]
fn links_select_window_support_only_when_the_target_can_open_a_window() {
    use exact_macos::{build::select_for_plan, MacosAppConfig};
    let app = include_str!("links/app.contract");
    let config = MacosAppConfig::defaults_for("Links");
    let plain = app
        .replace(r#" target="_blank""#, "")
        .replace(r#" target="compose""#, "")
        .replace(r#" target="cover""#, "")
        .replace(r#" target="settings""#, "");
    let local = "/preferences";
    for (href, target, windows) in [
        (local, "", true),
        (local, r#" target="settings""#, true),
        (local, r#" target="compose""#, true),
        (local, r#" target="_top""#, false),
        ("https://example.org/", "", false),
        (local, r#" target="_self""#, false),
        (local, r#" target="_blank""#, true),
        (
            local,
            r#" target=(top(nav).name == "home" ? "_blank" : "_self")"#,
            true,
        ),
        (local, r#" window="new""#, true),
        (local, r#" window="reuse""#, true),
        (local, r#" window="auto""#, true),
        ("https://example.org/", r#" target="_blank""#, false),
    ] {
        let source = plain
            .replacen(r#"href="/preferences""#, &format!(r#"href="{href}""#), 1)
            .replacen(
                " aria-keyshortcuts",
                &format!("{target} aria-keyshortcuts"),
                1,
            );
        let plan = contract::compile(&source).unwrap();
        assert!(plan.route_windows.is_empty());
        let selected = select_for_plan(&plan, &config, true);
        assert_eq!(selected.multi_window, windows, "{href} {target:?}");
        let (header, _) = exact_macos::links::emit_links(&selected);
        assert_eq!(header.contains("exact_app_for_window("), windows);
    }
    let no_names = app
        .replace("name: string", "platform: string")
        .replace("page.name", "page.platform");
    let plan = contract::compile(&no_names).unwrap();
    let selected = select_for_plan(&plan, &config, true);
    assert!(selected.multi_window);
    let (header, _) = exact_macos::links::emit_links(&selected);
    assert!(!header.contains("exact_app_for_window("));
    for (shortcut, windows) in [
        ("Meta+P", false),
        ("Meta+Shift+,", false),
        ("Meta+P Command+Comma", true),
    ] {
        let plan = contract::compile(&plain.replace("Meta+,", shortcut)).unwrap();
        assert_eq!(
            select_for_plan(&plan, &config, true).multi_window,
            windows,
            "{shortcut}"
        );
    }
}

#[test]
fn only_a_japanese_app_or_the_shared_host_links_menu_titles() {
    use exact_macos::{
        build::{emit_links, select_for_plan},
        plist::render_info_plist,
        select::dynamic_dev_selection,
        MacosAppConfig, DEFAULT_MIN_OS,
    };
    let plan = contract::compile("component App:\n  view:\n    text \"Hi\"\n").unwrap();
    let mut config = MacosAppConfig::defaults_for("Titles");
    for (lang, linked) in [("en", false), ("fr", false), ("ja", true), ("ja-JP", true)] {
        config.lang = lang.to_owned();
        let (_, links) = emit_links(&select_for_plan(&plan, &config, true));
        assert_eq!(links.contains("ExactMenuTitles"), linked, "{lang}");
        let plist = render_info_plist(&config).unwrap();
        assert_eq!(plist.contains("<string>編集</string>"), linked, "{lang}");
        assert!(plist.contains(&format!("<string>{lang}</string>")));
    }
    let shared = dynamic_dev_selection(DEFAULT_MIN_OS);
    assert!(emit_links(&shared).1.contains("ExactMenuTitles"));
}

#[test]
#[ignore = "reads Japanese standard menus across two offscreen AppKit windows"]
fn a_japanese_app_keeps_one_edit_menu_across_windows() {
    let ws = workspace_root();
    let _home = exercise_window(
        &ws.join("host/macos/tests/menus/localized"),
        &ws.join("target/macos-localized-menus"),
        "LocalMenus",
        include_str!("localized/LocalizedMenu.swift"),
        false,
    );
}

#[test]
#[ignore = "exercises link activation and target reuse in offscreen AppKit windows"]
fn settings_link_opens_and_reuses_its_own_window() {
    let ws = workspace_root();
    let _home = exercise_window(
        &ws.join("host/macos/tests/menus/links"),
        &ws.join("target/macos-link-window"),
        "Links",
        include_str!("links/LinkWindow.swift"),
        false,
    );
}

#[test]
#[ignore = "presents an AppKit status popover on a logged-in Mac"]
fn status_popover_follows_its_button() {
    status_popover_window(false);
}

#[test]
#[ignore = "presents an AppKit status popover on a logged-in Mac with a worker session"]
fn status_popover_on_worker() {
    status_popover_window(true);
}

fn status_popover_window(worker: bool) {
    let app = tempfile::tempdir().unwrap();
    std::fs::write(
        app.path().join("app.contract"),
        include_str!("popover.contract"),
    )
    .unwrap();
    std::fs::write(
        app.path().join("app.json"),
        serde_json::json!({
            "app":{"name":"Panel","id":"org.example.panel"},
            "grants":["clipboard.write"],
            "host":{"macos":{"activationPolicy":"accessory","workerEngine":worker}}
        })
        .to_string(),
    )
    .unwrap();
    exercise_window(
        app.path(),
        &workspace_root().join(format!("target/macos-status-popover-{worker}")),
        "Panel",
        &include_str!("PopoverWindow.swift").replace("expectsWorker", &worker.to_string()),
        true,
    );
}

#[test]
#[ignore = "runs a release AppKit window with a direct session"]
fn popover_commands_on_main() {
    popover_window(false);
}

#[test]
#[ignore = "runs a release AppKit window with a worker session"]
fn popover_commands_on_worker() {
    popover_window(true);
}

fn popover_window(worker: bool) {
    let app = tempfile::tempdir().unwrap();
    std::fs::write(
        app.path().join("app.contract"),
        include_str!("popover_commands.contract"),
    )
    .unwrap();
    std::fs::write(
        app.path().join("app.json"),
        serde_json::json!({
            "app":{"name":"Popover","id":"org.example.popover"},
            "host":{"macos":{"workerEngine":worker}}
        })
        .to_string(),
    )
    .unwrap();
    exercise_window(
        app.path(),
        &workspace_root().join(format!("target/macos-popover-{worker}")),
        "Popover",
        &include_str!("PopoverCommandsWindow.swift").replace("expectsWorker", &worker.to_string()),
        false,
    );
}

#[test]
#[ignore = "presents tooltip popovers in a release AppKit window"]
fn interestfor_window() {
    let app = tempfile::tempdir().unwrap();
    std::fs::write(
        app.path().join("app.contract"),
        include_str!("interest.contract"),
    )
    .unwrap();
    std::fs::write(
        app.path().join("app.json"),
        r#"{"app":{"name":"Hints","id":"org.example.hints"},"web_tooltips":{"hover_delay_ms":200}}"#,
    ).unwrap();
    exercise_window(
        app.path(),
        &workspace_root().join("target/macos-interest-window"),
        "Hints",
        include_str!("InterestWindow.swift"),
        true,
    );
}
