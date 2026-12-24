use super::*;
use exact_module_schema::closure::SurfaceEntry;
use resvg::tiny_skia::Pixmap;

#[test]
fn seeded_bundled_svg_images_keep_their_paths_and_gradient_pixels() {
    let app = TempDir::new().unwrap();
    let pack = TempDir::new().unwrap();
    let out = TempDir::new().unwrap();
    let sdk = SdkTarget::Simulator;
    build_host_pack(pack.path(), sdk, COMMIT_A, "interim");
    write_hello_app(
        app.path(),
        serde_json::json!({"app":{"id":"com.example.marks","name":"Marks"}}),
    );
    fs::write(
        app.path().join("app.contract"),
        r#"component App:
  state wide = false
  view:
    row:
      image "assets/marks/path.svg" width=28 height=28
      image (wide ? "./assets/marks/wide.svg" : "assets/marks/gradient.SVG") width=28 height=28
      image "assets/marks/path.png"
      image "assets/marks/raster.svg"
      text "assets/marks/unused.svg"
"#,
    )
    .unwrap();
    let dir = app.path().join("assets/marks");
    fs::create_dir_all(&dir).unwrap();
    let plain = include_str!("../marks/path.svg");
    let gradient = include_str!("../marks/gradient.svg");
    fs::write(dir.join("path.svg"), plain).unwrap();
    fs::write(dir.join("gradient.SVG"), gradient).unwrap();
    let wide = plain.replace("width=\"28\"", "width=\"800\"");
    fs::write(dir.join("wide.svg"), &wide).unwrap();
    fs::write(dir.join("unused.svg"), plain).unwrap();
    let sibling = Pixmap::new(1, 1).unwrap().encode_png().unwrap();
    for name in ["path.png", "raster.svg"] {
        fs::write(dir.join(name), &sibling).unwrap();
    }
    let req = StampRequest {
        app_dir: app.path(),
        host_pack_dir: pack.path(),
        out_dir: out.path(),
        sdk,
        host_target: Target::LinuxX64,
        host_env: HostEnvironment::default(),
        expected_commit: Some(COMMIT_A),
        allow_unpinned_host_pack: false,
        bundle_id_override: None,
        version_override: None,
        build_number_override: None,
        part_pin: None,
    };
    let bundle = stamp(&req, |_| {}).unwrap().bundle_path;
    let original = bundle.join("assets/marks");
    assert_eq!(
        fs::read_to_string(original.join("path.svg")).unwrap(),
        plain
    );
    assert_eq!(fs::read(original.join("path.png")).unwrap(), sibling);
    let images = bundle.join("ExactImages/assets/marks");
    let path = Pixmap::load_png(images.join("path.svg.3x.png")).unwrap();
    assert_eq!((path.width(), path.height()), (84, 84));
    assert_eq!(path.pixel(20, 40).unwrap().red(), 204);
    assert_eq!(path.pixel(60, 40).unwrap().alpha(), 0);
    let gradient = Pixmap::load_png(images.join("gradient.SVG.3x.png")).unwrap();
    let left = gradient.pixel(8, 42).unwrap();
    let right = gradient.pixel(75, 42).unwrap();
    assert!(left.red() > 220 && left.blue() < 35);
    assert!(right.blue() > 220 && right.red() < 35);
    assert_eq!(
        Pixmap::load_png(images.join("wide.svg.png"))
            .unwrap()
            .width(),
        800
    );
    assert_eq!(fs::read_dir(images).unwrap().count(), 3);

    fs::write(
        dir.join("wide.svg"),
        plain.replace("width=\"28\"", "width=\"4097\""),
    )
    .unwrap();
    let rejected = stamp(&req, |_| {}).unwrap_err();
    assert_eq!(rejected.code, "stamp.svg-bake-failed");
    assert!(rejected.message.contains("wide.svg") && rejected.message.contains("4096"));
    assert_eq!(fs::read_to_string(original.join("wide.svg")).unwrap(), wide);
}

#[test]
fn seeded_svg_choices_prepare_only_complete_paths_that_can_be_drawn() {
    let app = TempDir::new().unwrap();
    let (_, map) = contract::compile_path_source_mapped(
        &app.path().join("app.contract"),
        r#"component App:
  state names = ["assets/marks/first.svg", "assets/marks/later.SVG", "assets/marks/bad.svg", "assets/marks/huge.svg"]
  view:
    column:
      image (match names.at(0) { case some(name) => name, case none => "assets/marks/fallback.svg" })
      for file in ["assets/marks/row.svg"] key=file:
        image file
"#,
    )
    .unwrap();
    let bundle = TempDir::new().unwrap();
    let dir = bundle.path().join("assets/marks");
    fs::create_dir_all(&dir).unwrap();
    let files = ["first.svg", "fallback.svg", "later.SVG", "row.svg"];
    for name in files.into_iter().chain(["unrelated.svg"]) {
        fs::write(dir.join(name), include_str!("../marks/path.svg")).unwrap();
    }
    fs::write(dir.join("bad.svg"), "<svg bad").unwrap();
    let huge = include_str!("../marks/path.svg").replace("width=\"28\"", "width=\"4097\"");
    fs::write(dir.join("huge.svg"), huge).unwrap();
    exact_apple_stamp::stamp::bake_svg_images(bundle.path(), &map).unwrap();
    let images = bundle.path().join("ExactImages/assets/marks");
    assert_eq!(fs::read_dir(&images).unwrap().count(), files.len());
    for name in files {
        let png = Pixmap::load_png(images.join(format!("{name}.3x.png"))).unwrap();
        assert_eq!(png.pixel(20, 40).unwrap().red(), 204, "{name}");
    }
}

#[test]
fn interpolated_names_do_not_select_other_staged_files() {
    let app = TempDir::new().unwrap();
    let (_, map) = contract::compile_path_source_mapped(
        &app.path().join("app.contract"),
        r#"component App:
  view:
    column:
      for name in ["a", "b"] key=name:
        image `assets/icons/${name}.svg`
"#,
    )
    .unwrap();
    let icons = app.path().join("assets/icons");
    fs::create_dir_all(&icons).unwrap();
    fs::write(icons.join("a.svg"), include_str!("../marks/path.svg")).unwrap();
    fs::write(icons.join("unrelated.svg"), "<svg bad").unwrap();
    exact_apple_stamp::stamp::bake_svg_images(app.path(), &map).unwrap();
    assert!(!app.path().join("ExactImages").exists());
}

#[test]
fn ancestry_and_vector_sites_cross_compiled_once_component_and_arm_boundaries() {
    let source = r##"component App:
  state show = true
  action tap:
    show = !show
  view:
    column:
      button appearance="none" press=tap:
        Icon(label="a")
      button appearance="none" press=tap:
        Icon(label="b")
      button appearance="none" press=tap:
        Icon(label="c")
      box aria-hidden="true":
        Icon(label="d")
      box aria-hidden="true":
        Icon(label="e")
      column:
        FieldSlot():
          input value="" aria-label="Prompt"
      column:
        FieldSlot():
          input value="" aria-label="Prompt2"
      if show:
        svg viewBox="0 0 10 10" width="10" height="10":
          path d="M0 0 L10 10" stroke="#000" stroke-width=2

component Icon(label: string):
  derive caption = `${label}!`
  view:
    row:
      text caption
      image "https://example.com/icon.png" alt="icon"

component FieldSlot:
  slot
  view:
    column:
      box role="alertdialog":
        children
      box:
        children
"##;
    let plan = contract::compile_at_tier(source, contract::ComponentTier::Frames).unwrap();
    assert!(!plan.component_defs.is_empty() && !plan.component_uses.is_empty());
    // Also verify a dual-slot framed component emits `component_slots` and traverses slot fills
    // through `component_use_frames.slot_arm -> component_slots` to enclosing component nodes.
    let slot_src = r#"component App:
  view:
    column:
      W0():
        input value="" aria-label="Prompt"
      W0():
        text "B"
      svg width=24 height=24:
        path d="M0 0 L10 10"

component W0:
  slot
  view:
    column:
      W1():
        children
      W1():
        children

component W1:
  slot
  view:
    row:
      children
      children
"#;
    let slot_plan = contract::compile_at_tier(slot_src, contract::ComponentTier::Frames).unwrap();
    use exact_apple_stamp::classify::{ancestor_nodes, vector_sites};
    use exact_plan::{BindingKind, NodesId, Plan};
    use exact_schema::{NodeType, PropId};

    let repeated = slot_src.replace(
        "        path d=",
        "        for i in range(2) key=i:\n          path d=",
    );
    let keyed = contract::compile_at_tier(&repeated, contract::ComponentTier::Frames).unwrap();
    assert!(keyed.regions.iter().any(|r| r
        .parent
        .is_some_and(|id| keyed.node(id).node_type == NodeType::Svg as u8)));
    assert!(!keyed.component_use_frames.is_empty());
    for (plan, sites) in [
        (&plan, vector_sites(&plan)),
        (&slot_plan, vector_sites(&slot_plan)),
        (
            &keyed,
            exact_apple_stamp::classify::authored_vector_sites(&keyed),
        ),
    ] {
        assert_eq!(sites.len(), 2);
        for (i, node) in plan.nodes.iter().enumerate() {
            let svg =
                node.node_type == NodeType::Svg as u8 || node.node_type == NodeType::SvgPath as u8;
            assert_eq!(sites.contains(&(i as u32)), svg);
        }
    }

    fn ancestors(plan: &Plan, kind: NodeType) -> impl Iterator<Item = NodesId> + '_ {
        plan.nodes
            .iter()
            .enumerate()
            .filter(move |(_, node)| node.node_type == kind as u8)
            .flat_map(move |(i, _)| ancestor_nodes(plan, Some(NodesId(i as u32)), None))
    }

    assert!(
        ancestors(&slot_plan, NodeType::TextInput).any(|id| {
            slot_plan
                .component_slots
                .iter()
                .any(|slot| slot.parent == Some(id))
        }),
        "slot input must reach a compiled slot's parent"
    );
    assert!(
        ancestors(&plan, NodeType::Image).any(|id| {
            let kind = plan.node(id).node_type;
            kind == NodeType::Control as u8 || kind == NodeType::Pressable as u8
        }),
        "icon image must reach a button"
    );
    assert!(
        ancestors(&plan, NodeType::TextInput).any(|id| {
            plan.node(id)
                .bindings
                .iter()
                .map(|b| plan.binding(b))
                .any(|b| b.kind == BindingKind::Prop && b.id == PropId::AccessibilityRole as u16)
        }),
        "field must reach the alert dialog"
    );
    assert!(
        exact_apple_stamp::classify::uikit_style_refusals(&plan).is_empty(),
        "SVG stroke styles inside conditional arm must not be refused as UIKit styles"
    );
}

#[test]
fn stock_dice_requires_the_features_linked_in_each_template() {
    let app = TempDir::new().unwrap();
    write_hello_app(
        app.path(),
        serde_json::json!({"app":{"id":"org.exact.dicecheck","name":"Dice"}}),
    );
    fs::write(app.path().join("app.contract"), r#"component App:
  action roll:
    haptic("success")
  view:
    column gesture="swipe(both, knee=64, commit=110, resistance=0.2)" swiperight=roll swipeleft=roll:
      text "20" font-family="DejaVu Sans"
      image "assets/sample.png" width=80 height=40 aria-label="Die"
      svg width=64 height=64 viewBox="0 0 64 64":
        path d="M4 4H28V28H4Z"
"#).unwrap();
    for sdk in [SdkTarget::Device, SdkTarget::Simulator] {
        let current = HostPackManifest::default_for(sdk);
        for (field, reason) in [
            ("", ""),
            ("gesture_bridge", "gesture_bridge_unsupported"),
            ("svg_vectors", "svg_vectors_unsupported"),
            ("images", "images_unsupported"),
            ("custom_fonts", "custom_fonts_unsupported"),
        ] {
            let mut data = serde_json::to_value(&current).unwrap();
            if !field.is_empty() {
                data["hosts"][0]
                    .as_object_mut()
                    .unwrap()
                    .remove(field)
                    .unwrap();
            }
            let manifest = serde_json::from_value(data).unwrap();
            let result = classify_template(app.path(), sdk, &manifest);
            let missing =
                !field.is_empty() && (sdk == SdkTarget::Device || field == "gesture_bridge");
            assert_eq!(
                result.stampable, !missing,
                "{sdk:?} without {field}: {:?}",
                result.native_reasons
            );
            if missing {
                assert!(result.native_reasons.iter().any(|r| r.kind == reason));
            }
            if sdk == SdkTarget::Device && field == "images" {
                check_legacy_image_exports(app.path(), manifest);
            }
        }
    }
}

fn check_legacy_image_exports(app: &Path, mut host: HostPackManifest) {
    for (package, symbol, supported) in [
        ("exact/images", "image", true),
        ("exact/images", "other", false),
        ("other/images", "image", false),
    ] {
        host.hosts[0].surface_set.entries = BTreeSet::from([SurfaceEntry {
            package_id: package.into(),
            provider: "ios".into(),
            slice: "default".into(),
            symbol_kind: "view".into(),
            symbol_name: symbol.into(),
            view_commands: vec![],
            target_schema_digest: "0".repeat(64),
        }]);
        let result = classify_template(app, SdkTarget::Device, &host);
        assert_eq!(result.stampable, supported, "{package} {symbol}");
        if !supported {
            assert!(result
                .native_reasons
                .iter()
                .any(|r| r.kind == "images_unsupported"));
        }
    }
}
