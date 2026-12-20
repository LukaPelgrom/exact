use super::*;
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
