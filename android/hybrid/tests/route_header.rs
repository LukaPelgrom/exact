//! Android draws no navigation bar, so a route's authored header stays painted and pressable
//! where a native host would put a bar over it.

#[cfg(exact_native)]
mod wire;

#[cfg(exact_native)]
mod route_header {
    use super::wire::{Mirror, COVERED};
    use exact_android::{FixedMeasure, Session};
    use exact_engine_api::{SafeAreaInsets, DEFAULT_VIEWPORT};

    const APP: &str = r##"
routes nav:
  chats "/":
    settings "/settings"

component App:
  action openSettings:
    nav = push(nav, "/settings")
  action back:
    nav = back(nav)
  view:
    main navigationKey=`${top(nav).id}` navigationBack="back" width="100%" height="100%":
      for e in stack(nav) key=e.id:
        if e.name == "chats":
          column navigationKey=`${e.id}` navigationScroll="chat-list" position="absolute" inset=0:
            header testId="chats-header":
              text "Chats" role="heading" aria-level=1
              button press=openSettings aria-label="Settings" testId="settings":
                text "Settings"
            list id="chat-list" flex=1:
              text "First"
        if e.name == "settings":
          column navigationKey=`${e.id}` navigationPresentation="modal" position="absolute" inset=0:
            header testId="settings-header":
              text "Settings" role="heading" aria-level=1
              button press=back testId="done":
                text "Done"
            text "Key" testId="settings-body"
"##;

    #[test]
    fn route_headers_stay_painted_and_open_the_next_route() {
        let plan = contract::compile(APP).unwrap().encode();
        let mut session = Session::boot(
            &plan,
            1,
            DEFAULT_VIEWPORT,
            SafeAreaInsets::default(),
            FixedMeasure,
        )
        .unwrap();
        let mut scene = Mirror::default();
        scene.apply(&session.take_and_acknowledge_delta().unwrap());
        let painted = |scene: &Mirror, test_id: &str| {
            let id = scene
                .by_test_id(test_id)
                .unwrap_or_else(|| panic!("{test_id}"));
            assert_eq!(scene.nodes[&id].flags & COVERED, 0, "{test_id} covered");
            assert!(scene.painted().contains(&id), "{test_id} not painted");
            id
        };
        painted(&scene, "chats-header");
        let gear = painted(&scene, "settings");
        assert!(session.press(scene.revision, gear, scene.nodes[&gear].generation, 1));
        while let Some(delta) = session.take_and_acknowledge_delta() {
            scene.apply(&delta);
        }
        painted(&scene, "settings-header");
        painted(&scene, "settings-body");
        let done = painted(&scene, "done");
        assert!(session.press(scene.revision, done, scene.nodes[&done].generation, 2));
        while let Some(delta) = session.take_and_acknowledge_delta() {
            scene.apply(&delta);
        }
        painted(&scene, "settings");
    }

    /// The engine's default, for a host that puts a native bar over the header, still
    /// covers it: the setter Android calls is what keeps it drawn.
    #[test]
    fn a_native_bar_host_covers_the_header() {
        use exact_engine_api::Engine;
        struct Fixed;
        impl exact_engine_api::StyledPlatform for Fixed {
            fn measure(&self, _: &exact_engine_api::Measurement<'_>) -> exact_engine_api::Metrics {
                exact_engine_api::Metrics {
                    width: 40.0,
                    height: 18.0,
                    baseline: 14.0,
                }
            }
        }
        let host = exact_core_engine::HostInputs {
            viewport: DEFAULT_VIEWPORT,
            platform: Box::new(Fixed),
            column: exact_core_plan::StyleColumn::Ios,
        };
        let mut engine =
            exact_core_engine::CoreEngine::new(contract::compile(APP).unwrap(), 1, host).unwrap();
        engine.open("/").unwrap();
        let revision = engine.take_revision().unwrap().unwrap();
        let mut scene = exact_scene::Snapshot::default();
        scene.apply(&revision).unwrap();
        let headers: Vec<u32> = scene
            .rows::<exact_scene::Chrome>()
            .values()
            .map(|(bar, _)| bar.header)
            .filter(|&header| header != 0)
            .collect();
        assert_eq!(headers.len(), 1);
        assert!(scene.row::<exact_scene::Covered>(headers[0]).is_some());
    }

    #[test]
    fn native_top_bar_covers_header_emits_chrome_tail_and_insets_overlapping_scroll() {
        use exact_android::chrome_delta::{CHROME_TAIL_MAGIC, ITEM_FLAG_IS_BACK};
        let app = r##"
routes nav:
  tab chats "/":
    detail "/detail"
  tab settings "/settings"

component App:
  action openDetail:
    nav = push(nav, "/detail")
  action goBack:
    nav = back(nav)
  action pick(name: string):
    nav = select(nav, name)
  view:
    main navigationKey=`${top(nav).id}` navigationBack="back" width="100%" height="100%" display="flex" flex-direction="column":
      for tab in nav.tabs key=tab.name:
        column role="tabpanel" id=`panel-${tab.name}` flex=1 position="relative":
          for e in tab.stack key=e.id:
            if e.name == "chats":
              column navigationKey=`${e.id}` navigationBar="auto" navigationScroll="chat-list" position="absolute" inset=0 display="flex" flex-direction="column":
                header testId="chats-header":
                  h2 "Chats" testId="chats-title"
                  text "2026" testId="chats-sub"
                  button press=openDetail aria-label="Open detail" testId="open-detail":
                    text "Open"
                list id="chat-list" flex=1 testId="chat-list":
                  text "First" testId="first-row"
            if e.name == "detail":
              column navigationKey=`${e.id}` navigationBar="auto" navigationScroll="detail-list" position="absolute" inset=0 display="flex" flex-direction="column":
                header testId="detail-header":
                  h2 "Detail" testId="detail-title"
                list id="detail-list" flex=1 testId="detail-list":
                  text "Inside detail" testId="detail-row"
      row role="tablist" testId="tab-bar" height=56:
        button role="tab" aria-controls="panel-chats" aria-selected=(nav.tab == "chats") press=pick("chats") flex=1:
          text "Chats"
        button role="tab" aria-controls="panel-settings" aria-selected=(nav.tab == "settings") press=pick("settings") flex=1:
          text "Settings"
"##;
        let plan = contract::compile(app).unwrap().encode();
        let insets = SafeAreaInsets {
            top: 24.0,
            right: 0.0,
            bottom: 0.0,
            left: 0.0,
        };
        let mut session = Session::boot(&plan, 1, DEFAULT_VIEWPORT, insets, FixedMeasure).unwrap();
        assert!(session.set_native_top_bar(true));
        let delta = session.take_and_acknowledge_delta().unwrap();
        // Verify CHRM tail magic is present in the wire buffer.
        assert!(
            delta
                .windows(4)
                .any(|w| u32::from_le_bytes(w.try_into().unwrap()) == CHROME_TAIL_MAGIC),
            "expected CHRM tail when native top bar is enabled"
        );
        // Header is covered while tab bar stays drawn.
        let snap = session.snapshot();
        let chrome_bars = exact_android::chrome_delta::extract_chrome_bars(
            snap,
            &exact_android::entries_delta::extract_entries_with(snap, &[], None, None),
            false,
            false,
            &std::collections::HashMap::new(),
            #[cfg(exact_dynamic_colours)]
            None,
        );
        assert_eq!(chrome_bars.len(), 1);
        let root_bar = &chrome_bars[0];
        assert_eq!(root_bar.title, "Chats");
        assert_eq!(root_bar.subtitle, "2026");
        assert_eq!(root_bar.trailing.len(), 1);
        assert_eq!(root_bar.trailing[0].label, "Open detail");
        assert!(snap.row::<exact_scene::Covered>(root_bar.header_node_id).is_some());

        // First row inside chat-list starts at >= statusBar(24) + topBar(56) = 80dp.
        let scroll_item = snap.item(root_bar.scroll_node_id).unwrap();
        let first_child_id = scroll_item.children[0];
        let first_child = snap.item(first_child_id).unwrap();
        assert!(
            first_child.node.y >= 79.0,
            "expected overlapping scroll first child y >= 79dp, got {}",
            first_child.node.y
        );

        // Pressing trailing chrome item inside the covered header opens the pushed route.
        let open_item = &root_bar.trailing[0];
        assert!(session.press(
            snap.header.revision,
            open_item.node_id,
            open_item.generation,
            1
        ));
        while let Some(_d) = session.take_and_acknowledge_delta() {}
        let snap2 = session.snapshot();
        let entries2 = exact_android::entries_delta::extract_entries_with(snap2, &[], None, None);
        let bars2 = exact_android::chrome_delta::extract_chrome_bars(
            snap2,
            &entries2,
            false,
            false,
            &std::collections::HashMap::new(),
            #[cfg(exact_dynamic_colours)]
            None,
        );
        let detail_bar = bars2
            .iter()
            .find(|b| b.title == "Detail")
            .expect("pushed Detail chrome bar");
        assert!(
            detail_bar.leading.iter().any(|i| (i.flags & ITEM_FLAG_IS_BACK) != 0),
            "pushed route without custom leading item must synthesize Back"
        );
    }

    #[test]
    fn native_top_bar_authored_back_button_inside_covered_header_is_pressable() {
        use exact_android::chrome_delta::ITEM_FLAG_IS_BACK;
        let app = r##"
routes nav:
  home "/":
    editor "/editor"

component App:
  action openEditor:
    nav = push(nav, "/editor")
  action goBack:
    nav = back(nav)
  view:
    main navigationKey=`${top(nav).id}` navigationBack="back" width="100%" height="100%" display="flex" flex-direction="column":
      for e in stack(nav) key=e.id:
        if e.name == "home":
          column navigationKey=`${e.id}` navigationBar="auto" position="absolute" inset=0 display="flex" flex-direction="column":
            header:
              h2 "Home"
              button press=openEditor testId="open-editor":
                text "Edit"
            text "Root body"
        if e.name == "editor":
          column navigationKey=`${e.id}` navigationBar="auto" position="absolute" inset=0 display="flex" flex-direction="column":
            header:
              button id="back" press=goBack aria-label="Back" testId="editor-back":
                text "Back"
              h2 "Editor"
            text "Editor body"
"##;
        let plan = contract::compile(app).unwrap().encode();
        let mut session =
            Session::boot(&plan, 1, DEFAULT_VIEWPORT, SafeAreaInsets::default(), FixedMeasure)
                .unwrap();
        assert!(session.set_native_top_bar(true));
        while session.take_and_acknowledge_delta().is_some() {}

        // Open Editor via trailing header button.
        let snap1 = session.snapshot();
        let entries1 = exact_android::entries_delta::extract_entries_with(snap1, &[], None, None);
        let bars1 = exact_android::chrome_delta::extract_chrome_bars(
            snap1,
            &entries1,
            false,
            false,
            &std::collections::HashMap::new(),
            #[cfg(exact_dynamic_colours)]
            None,
        );
        let open_item = &bars1[0].trailing[0];
        assert!(session.press(
            snap1.header.revision,
            open_item.node_id,
            open_item.generation,
            1
        ));
        while session.take_and_acknowledge_delta().is_some() {}

        // Press the authored `button id="back"` projected onto the native top bar.
        let snap2 = session.snapshot();
        let entries2 = exact_android::entries_delta::extract_entries_with(snap2, &[], None, None);
        let bars2 = exact_android::chrome_delta::extract_chrome_bars(
            snap2,
            &entries2,
            false,
            false,
            &std::collections::HashMap::new(),
            #[cfg(exact_dynamic_colours)]
            None,
        );
        let editor_bar = bars2
            .iter()
            .find(|b| b.title == "Editor")
            .expect("pushed Editor chrome bar");
        let back_item = editor_bar
            .leading
            .iter()
            .find(|i| (i.flags & ITEM_FLAG_IS_BACK) != 0)
            .expect("authored back item in Editor leading chrome");
        assert_ne!(back_item.node_id, 0, "authored back item must carry node_id");
        assert!(
            session.press(
                snap2.header.revision,
                back_item.node_id,
                back_item.generation,
                2
            ),
            "pressing authored button id=back inside covered header must succeed"
        );
        while session.take_and_acknowledge_delta().is_some() {}

        // Verify navigation returned to Home.
        let snap3 = session.snapshot();
        let entries3 = exact_android::entries_delta::extract_entries_with(snap3, &[], None, None);
        let bars3 = exact_android::chrome_delta::extract_chrome_bars(
            snap3,
            &entries3,
            false,
            false,
            &std::collections::HashMap::new(),
            #[cfg(exact_dynamic_colours)]
            None,
        );
        assert!(
            bars3.iter().all(|b| b.title != "Editor"),
            "Editor route should have popped after pressing authored back button"
        );
    }

    #[test]
    fn native_top_bar_synthesizes_close_for_modal_without_leading_item() {
        use exact_android::chrome_delta::ITEM_FLAG_IS_BACK;
        let app = r##"
routes nav:
  home "/":
    details "/details" modal

component App:
  action openDetails:
    nav = push(nav, "/details")
  view:
    main navigationKey=`${top(nav).id}` navigationBack="back" width="100%" height="100%" display="flex" flex-direction="column":
      for e in stack(nav) key=e.id:
        if e.name == "home":
          column navigationKey=`${e.id}` navigationBar="auto" position="absolute" inset=0 display="flex" flex-direction="column":
            header:
              h2 "Home"
              button press=openDetails testId="open-details":
                text "Details"
            text "Root"
        if e.name == "details":
          column navigationKey=`${e.id}` navigationPresentation="modal" navigationBar="auto" position="absolute" inset=0 display="flex" flex-direction="column":
            header:
              h2 "Details"
            text "Modal body"
"##;
        let plan = contract::compile(app).unwrap().encode();
        let mut session =
            Session::boot(&plan, 1, DEFAULT_VIEWPORT, SafeAreaInsets::default(), FixedMeasure)
                .unwrap();
        assert!(session.set_native_top_bar(true));
        while session.take_and_acknowledge_delta().is_some() {}

        let snap1 = session.snapshot();
        let entries1 = exact_android::entries_delta::extract_entries_with(snap1, &[], None, None);
        let bars1 = exact_android::chrome_delta::extract_chrome_bars(
            snap1,
            &entries1,
            false,
            false,
            &std::collections::HashMap::new(),
            #[cfg(exact_dynamic_colours)]
            None,
        );
        let open_item = &bars1[0].trailing[0];
        assert!(session.press(
            snap1.header.revision,
            open_item.node_id,
            open_item.generation,
            1
        ));
        while session.take_and_acknowledge_delta().is_some() {}

        let snap2 = session.snapshot();
        let back_top = snap2
            .entries()
            .iter()
            .find(|(e, _)| e.presentation != 0)
            .map(|(e, _)| e.visit);
        let entries2 =
            exact_android::entries_delta::extract_entries_with(snap2, &[], None, back_top);
        let bars2 = exact_android::chrome_delta::extract_chrome_bars(
            snap2,
            &entries2,
            false,
            false,
            &std::collections::HashMap::new(),
            #[cfg(exact_dynamic_colours)]
            None,
        );
        let details_bar = bars2
            .iter()
            .find(|b| b.title == "Details")
            .expect("modal Details chrome bar");
        let close_item = details_bar
            .leading
            .iter()
            .find(|i| (i.flags & ITEM_FLAG_IS_BACK) != 0)
            .expect("modal route without leading item must synthesize Close");
        assert_eq!(close_item.node_id, 0);
        assert_eq!(close_item.label, "Close");
    }

    #[test]
    fn native_top_bar_maps_plain_back_text_to_back_icon_and_keeps_cancel_text() {
        use exact_android::chrome_delta::ITEM_FLAG_IS_BACK;
        let app = r##"
routes nav:
  home "/":
    detail "/detail"
    sheet "/sheet" modal

component App:
  action openDetail:
    nav = push(nav, "/detail")
  action openSheet:
    nav = push(nav, "/sheet")
  action goBack:
    nav = back(nav)
  view:
    main navigationKey=`${top(nav).id}` navigationBack="back" width="100%" height="100%" display="flex" flex-direction="column":
      for e in stack(nav) key=e.id:
        if e.name == "home":
          column navigationKey=`${e.id}` navigationBar="auto" position="absolute" inset=0 display="flex" flex-direction="column":
            header:
              h2 "Home"
              button press=openDetail testId="open-detail":
                text "Detail"
              button press=openSheet testId="open-sheet":
                text "Sheet"
            text "Root"
        if e.name == "detail":
          column navigationKey=`${e.id}` navigationBar="auto" position="absolute" inset=0 display="flex" flex-direction="column":
            header:
              button id="back" press=goBack aria-label="Back" testId="detail-back":
                text "Back"
              h2 "Detail"
            text "Body"
        if e.name == "sheet":
          column navigationKey=`${e.id}` navigationPresentation="modal" navigationBar="auto" position="absolute" inset=0 display="flex" flex-direction="column":
            header:
              button id="back" press=goBack aria-label="Cancel" testId="sheet-cancel":
                text "Cancel"
              h2 "Sheet"
            text "Modal"
"##;
        let plan = contract::compile(app).unwrap().encode();
        let mut session =
            Session::boot(&plan, 1, DEFAULT_VIEWPORT, SafeAreaInsets::default(), FixedMeasure)
                .unwrap();
        assert!(session.set_native_top_bar(true));
        while session.take_and_acknowledge_delta().is_some() {}

        let snap1 = session.snapshot();
        let entries1 = exact_android::entries_delta::extract_entries_with(snap1, &[], None, None);
        let bars1 = exact_android::chrome_delta::extract_chrome_bars(
            snap1,
            &entries1,
            false,
            false,
            &std::collections::HashMap::new(),
            #[cfg(exact_dynamic_colours)]
            None,
        );
        let open_detail = &bars1[0].trailing[0];
        assert!(session.press(snap1.header.revision, open_detail.node_id, open_detail.generation, 1));
        while session.take_and_acknowledge_delta().is_some() {}

        let snap2 = session.snapshot();
        let entries2 = exact_android::entries_delta::extract_entries_with(snap2, &[], None, None);
        let bars2 = exact_android::chrome_delta::extract_chrome_bars(
            snap2,
            &entries2,
            false,
            false,
            &std::collections::HashMap::new(),
            #[cfg(exact_dynamic_colours)]
            None,
        );
        let detail_bar = bars2.iter().find(|b| b.title == "Detail").expect("Detail bar");
        let back_item = detail_bar
            .leading
            .iter()
            .find(|i| (i.flags & ITEM_FLAG_IS_BACK) != 0)
            .expect("Detail leading back item");
        assert_eq!(back_item.label, "Back");
        #[cfg(exact_canvas_images)]
        {
            assert!(
                back_item.icon_vec.starts_with("exact-vec:"),
                "plain text Back button must synthesize back arrow vector"
            );
            assert!(back_item.title.is_empty(), "icon-backed Back must clear duplicate text title");
        }

        // Go back and open sheet with explicit "Cancel" text action.
        assert!(session.press(snap2.header.revision, back_item.node_id, back_item.generation, 2));
        while session.take_and_acknowledge_delta().is_some() {}
        let snap3 = session.snapshot();
        let entries3 = exact_android::entries_delta::extract_entries_with(snap3, &[], None, None);
        let bars3 = exact_android::chrome_delta::extract_chrome_bars(
            snap3,
            &entries3,
            false,
            false,
            &std::collections::HashMap::new(),
            #[cfg(exact_dynamic_colours)]
            None,
        );
        let open_sheet = &bars3[0].trailing[1];
        assert!(session.press(snap3.header.revision, open_sheet.node_id, open_sheet.generation, 3));
        while session.take_and_acknowledge_delta().is_some() {}

        let snap4 = session.snapshot();
        let entries4 = exact_android::entries_delta::extract_entries_with(snap4, &[], None, None);
        let bars4 = exact_android::chrome_delta::extract_chrome_bars(
            snap4,
            &entries4,
            false,
            false,
            &std::collections::HashMap::new(),
            #[cfg(exact_dynamic_colours)]
            None,
        );
        let sheet_bar = bars4.iter().find(|b| b.title == "Sheet").expect("Sheet bar");
        let cancel_item = sheet_bar
            .leading
            .iter()
            .find(|i| (i.flags & ITEM_FLAG_IS_BACK) != 0)
            .expect("Sheet Cancel item");
        assert_eq!(cancel_item.title, "Cancel");
        assert!(cancel_item.icon_vec.is_empty(), "explicit Cancel label must stay text");
    }
}
