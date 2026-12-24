use super::{repo_root, xctest};

pub(super) fn check_native_fixture(
    name: &str,
    contract: &str,
    test: &str,
    source: &str,
) -> exact_apple_tool::Result<()> {
    use exact_apple_tool::{build, simulator::Simulator};
    let product = build::build_app_core_from(
        build::Options {
            simulator: true,
            development: false,
            reference: false,
        },
        name,
        &repo_root().join("apple/tool/tests").join(contract),
    )?;
    let mut device = Simulator::named(&format!("{name}-{}", std::process::id()))?;
    let result = device.install(&product).and_then(|()| {
        let source = source.replace("PRODUCT_IDENTIFIER", &product.identifier);
        xctest::run_xctest(&device, test, &source)
    });
    device.delete()?;
    result
}

#[test]
#[ignore = "drags a MapKit view on an owned iOS simulator"]
fn map_reports_a_pan_and_a_camera_change_across_the_date_line() -> exact_apple_tool::Result<()> {
    check_native_fixture(
        "map-camera",
        "../../../modules/packages/maps/tests/places/app.contract",
        "testMapCamera",
        include_str!("../../../../modules/packages/maps/tests/places/Observe.swift"),
    )
}

#[test]
fn seeded_map_registration_requires_a_placed_view_and_its_schema() {
    use exact_apple_tool::build::native_views::local;
    let dir = repo_root().join("modules/packages/maps/tests/places");
    let mut placed = contract::compile_path(&dir.join("app.contract")).unwrap();
    let hello = contract::compile("component App:\n  view:\n    text \"Hello\"\n").unwrap();
    for provider in [local::ios, local::macos] {
        let packages = provider(&placed, &dir).unwrap();
        assert!(packages.views && packages.selected() && !packages.calls);
        assert!(packages.purposes.is_empty());
        assert!(!provider(&hello, &dir).unwrap().selected());
    }
    use exact_module_schema::{local as schema, Target};
    let missing = tempfile::tempdir().unwrap();
    let error = schema::apple_provider(
        &dir,
        Target::Ios,
        &placed,
        schema::MAPS_PROVIDER,
        missing.path(),
        (
            exact_pkg_media::schema,
            exact_pkg_notifications::schema,
            exact_pkg_in_app_browser::schema,
        ),
    )
    .err()
    .unwrap();
    assert!(error.message.contains(schema::MAPS) && error.message.contains("MapProvider.swift"));
    placed.views[0].extension = placed.views[0].tag;
    for provider in [local::ios, local::macos] {
        assert!(provider(&placed, &dir).err().unwrap().contains("Recompile"));
    }
}

#[test]
#[ignore = "compiles the MapKit projection against the generated Swift types"]
fn map_viewport_bounds_and_invalid_geometry() -> exact_apple_tool::Result<()> {
    use exact_apple_tool::{build::native_views::local, run, run_swift, strings};
    let package = repo_root().join("modules/packages/maps");
    let app = package.join("tests/places");
    let plan = contract::compile_path(&app.join("app.contract")).unwrap();
    let temp = tempfile::tempdir()?;
    let out = temp.path();
    let sdk = run("xcrun", &strings(&["--sdk", "macosx", "--show-sdk-path"]))?;
    let ctx = local::Build {
        out,
        cache: out,
        resources: out,
        sdk: &sdk,
        sdk_name: "macosx",
        triple: "arm64-apple-macos14",
        has_exact_modules: false,
    };
    local::macos(&plan, &app)?.attach(&ctx, &mut vec![])?;
    let bin = out.join("viewport");
    run_swift(
        &strings(&[
            "swiftc",
            "-parse-as-library",
            "-swift-version",
            "6",
            "-I",
            out.to_str().unwrap(),
            "-L",
            out.to_str().unwrap(),
            "-lExactAppModules",
            "-lExactModules",
            out.join("ExactMapsBindings.swift").to_str().unwrap(),
            package.join("swift/MapProvider.swift").to_str().unwrap(),
            package.join("tests/Viewport.swift").to_str().unwrap(),
            "-o",
            bin.to_str().unwrap(),
        ]),
        out,
    )?;
    run(bin.to_str().unwrap(), &[])?;
    Ok(())
}
