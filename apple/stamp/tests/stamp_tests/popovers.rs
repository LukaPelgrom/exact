use super::*;

fn inspect_app(sdk: SdkTarget) -> impl Fn(&str) -> exact_apple_stamp::classify::PlanClassification {
    let app = TempDir::new().unwrap();
    write_hello_app(
        app.path(),
        serde_json::json!({"app":{"id":"com.example.menu","name":"Menu"}}),
    );
    let manifest = HostPackManifest::default_for(sdk);
    move |source| {
        fs::write(app.path().join("app.contract"), source).unwrap();
        classify(&ClassifyRequest {
            app_dir: app.path(),
            overrides: Default::default(),
            sdk,
            host_target: Target::LinuxX64,
            host_env: HostEnvironment::default(),
            development_host: Some(DevelopmentHost {
                manifest: &manifest,
                part_pin: None,
            }),
        })
        .unwrap()
    }
}

#[test]
fn seeded_popover_needs_a_supported_invoker_before_stamping() {
    let menu = r#"routes nav:
  home "/"
component App:
  state picked = false
  action pick:
    picked = true
  view:
    main:
      for e in stack(nav) key=e.id:
        column navigationKey=`${e.id}`:
          header:
            h2 "Page"
            row role="group":
              button "Add" popovertarget="picker"
          column id="picker" popover="auto" role="menu" position-area="right span-bottom":
            button "Photo" press=pick popovertarget="picker" popovertargetaction="hide"
"#;
    let panel = r#"component App:
  view:
    main:
      button "Open" popovertarget="details"
      column id="details" popover="auto" role="group" position-area="bottom span-right":
        text "Details"
"#;
    for sdk in [SdkTarget::Simulator, SdkTarget::Device] {
        let inspect = inspect_app(sdk);
        for source in [menu, panel] {
            let valid = inspect(source);
            assert!(valid.stampable, "{sdk:?} {:?}", valid.native_reasons);
        }
        let body = menu.replace("header:", "column:");
        for invalid in [
            body.replace(
                "button \"Add\" popovertarget",
                "button \"Add\" press=pick contextmenu=pick contextPopover",
            ),
            body,
            menu.replace("action=\"hide\"", "action=\"show\""),
        ] {
            let result = inspect(&invalid);
            assert!(
                !result.stampable && !result.module_link,
                "{sdk:?} {invalid}"
            );
            assert!(
                result
                    .native_reasons
                    .iter()
                    .any(|r| r.kind == "uikit_popover_unsupported"),
                "{:?}",
                result.native_reasons
            );
        }
    }
}

#[test]
fn an_action_shows_and_hides_a_unique_popover_from_its_source() {
    let tooltip = r#"component App:
  action showA:
    showPopover("tip", source="a")
  action showB:
    showPopover("tip", source="b")
  action hide:
    hidePopover("tip")
  view:
    main:
      button "A" id="a" press=showA
      button "B" id="b" press=showB
      button "Hide" press=hide
      column id="tip" popover="manual":
        text "Tooltip"
"#;
    let inspect = inspect_app(SdkTarget::Simulator);
    for source in [
        tooltip.to_owned(),
        tooltip.replace(", source=\"a\"", ""),
        tooltip.replace(
            "press=hide",
            "popovertarget=\"tip\" popovertargetaction=\"hide\"",
        ),
        tooltip.replace(
            "popover=\"manual\"",
            "popover=\"manual\" position-area=\"bottom\"",
        ),
    ] {
        let valid = inspect(&source);
        assert!(valid.stampable, "{source}: {:?}", valid.native_reasons);
    }
    let repeated = tooltip.replace(
        "      column id=\"tip\" popover=\"manual\":\n        text \"Tooltip\"\n",
        "      for n in [1, 2] key=n:\n        column id=\"tip\" popover=\"manual\":\n          text \"Tooltip\"\n",
    );
    for invalid in [
        repeated,
        tooltip.replace(
            "button \"A\"",
            "for n in [1, 2] key=n:\n        button \"A\"",
        ),
        tooltip.replace("id=\"b\"", "id=\"a\""),
        tooltip.replace("source=\"a\"", "source=\"tip\""),
        tooltip.replace("popover=\"manual\"", "popover=\"manual\" role=\"menu\""),
        tooltip
            .replace("showPopover(\"tip\", source=\"a\")", "hidePopover(\"tip\")")
            .replace("showPopover(\"tip\", source=\"b\")", "hidePopover(\"tip\")"),
    ] {
        assert_ne!(invalid, tooltip);
        let result = inspect(&invalid);
        assert!(!result.stampable, "{invalid}");
        assert!(
            result
                .native_reasons
                .iter()
                .any(|r| r.kind == "uikit_popover_unsupported"),
            "{invalid}: {:?}",
            result.native_reasons
        );
    }
}

#[test]
fn dynamic_ids_without_popover_commands_do_not_require_a_native_build() {
    let inspect = inspect_app(SdkTarget::Simulator);
    let result = inspect(
        r#"component App:
  view:
    main:
      for n in [1, 2] key=n:
        button "Row" id=`row-${n}`
"#,
    );
    assert!(result.stampable, "{:?}", result.native_reasons);
}
