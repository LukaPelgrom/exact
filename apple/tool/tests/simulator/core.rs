//! Hello on the incremental core beside Hello on the current engine, both linked by the
//! core product's recipe (LLP 1190 C8): one first frame and the same presented ink, one
//! frame after a text size change, and launch to the first frame by the reading a phone's
//! launch shares (`src/launch.rs`), which the core must not lengthen.
use super::{check, geometry, ink, label_region, named, presented_screenshot, rect, Check};
use exact_apple_tool::{
    build::{self, Options, Product},
    launch::{self, Arm, Mark},
    root,
    simulator::Simulator,
    Result,
};
use serde_json::{json, Value};

/// The first session's label is on screen where its scene puts it, at the first revision.
fn label(tree: &Value) -> Check {
    let session = &tree["sessions"][0];
    let node = &session["nodes"][0];
    check(
        node["class"] == "UILabel" && node["text"] == "Hello world",
        "tree has no hello label",
    )?;
    check(
        node["sceneFrame"] == node["frame"],
        "label frame differs from the scene",
    )?;
    check(session["revision"] == 1, "first revision is not 1")
}

#[test]
#[ignore = "launches a release through the deferred session constructor on a simulator"]
fn applier_fixtures_literal_with_web_hatch_opens_on_first_layout() -> Result<()> {
    crate::hourly::catalogue(true)?;
    let app = tempfile::tempdir().unwrap();
    let hello = root().join("apps/hello");
    let source = app.path().join("app.contract");
    std::fs::copy(hello.join("app.contract"), &source).unwrap();
    let mut manifest: Value =
        serde_json::from_slice(&std::fs::read(hello.join("app.json")).unwrap()).unwrap();
    manifest["hatches"] = json!({"badge": ["web"]});
    std::fs::write(app.path().join("app.json"), manifest.to_string()).unwrap();

    let mut device = Simulator::named("literal-hatch")?;
    let mut first = None;
    for (name, contract) in [
        ("literal-hatch", source),
        ("literal-root", hello.join("app.contract")),
    ] {
        let product = build::build_app_from(
            Options {
                simulator: true,
                development: false,
                reference: false,
            },
            name,
            &contract,
        )?;
        device.install(&product)?;
        let (tree, pid) = device.launch(&product, &format!("{name}.json"), &[])?;
        device.stop(pid)?;
        let session = &tree["sessions"][0];
        let node = &session["nodes"][0];
        assert_eq!(session["revision"], 1, "{name} {session}");
        assert_eq!(node["class"], "UILabel");
        assert_eq!(node["text"], "Hello world");
        let scale = tree["scale"].as_f64().unwrap();
        let mut frame = rect(&node["sceneFrame"])?;
        frame[3] = (frame[3] * scale).ceil() / scale;
        assert_eq!(rect(&node["frame"])?, frame);
        if let Some(expected) = first.replace(node.clone()) {
            assert_eq!(node, &expected);
        }
    }
    device.delete()
}

/// The two engines' first frames: the same nodes, viewport and ink inside the label, and
/// none outside it.
fn same_frame(core: (&Value, &std::path::Path), current: (&Value, &std::path::Path)) -> Check {
    let (a, b) = (&core.0["sessions"][0], &current.0["sessions"][0]);
    check(
        a["nodes"] == b["nodes"] && a["viewport"] == b["viewport"],
        &format!(
            "the core presents {} in {}; the current engine {} in {}",
            a["nodes"], a["viewport"], b["nodes"], b["viewport"]
        ),
    )?;
    let on_core = ink(core.1, core.0, &[label_region(a)?])?;
    let on_current = ink(current.1, current.0, &[label_region(b)?])?;
    check(
        on_core.0[0] > 10 && on_core == on_current && on_core.1 == 0,
        &format!("the core's ink is {on_core:?}; the current engine's {on_current:?}"),
    )
}

/// A launched product's tree and its settled screenshot. A newly created simulator can
/// show a system banner over the app, so the capture is taken again while anything but the
/// label is inked; the last capture is returned for the check to judge.
fn first_frame(
    device: &mut Simulator,
    product: &Product,
    name: &str,
) -> Result<(Value, std::path::PathBuf)> {
    let mut attempts = 0;
    loop {
        let (tree, pid) = device.launch(product, &format!("{name}.json"), &[])?;
        let shot = presented_screenshot(device, &format!("{name}.png"))?;
        device.stop(pid)?;
        let label = label_region(&tree["sessions"][0]);
        let clean = label.and_then(|label| ink(&shot, &tree, &[label]));
        attempts += 1;
        if attempts == 4 || clean.is_ok_and(|(_, outside)| outside == 0) {
            return Ok((tree, shot));
        }
        std::thread::sleep(std::time::Duration::from_secs(5));
    }
}

fn products() -> Result<(Product, Product)> {
    let options = Options {
        simulator: true,
        development: false,
        reference: false,
    };
    Ok((
        build::build_core(options)?,
        build::build_core_seed(options)?,
    ))
}

#[test]
#[ignore = "builds Hello on both engines and launches them in a simulator"]
fn hello_on_the_core_presents_and_launches_as_the_current_engines_hello() {
    let (core, current) = products().unwrap();
    let mut device = Simulator::create().unwrap();
    device.install(&core).unwrap();
    device.install(&current).unwrap();
    let mut cases = Vec::new();
    let (tree, shot) = first_frame(&mut device, &core, "core").unwrap();
    named("the_cores_label_is_its_scenes", label(&tree), &mut cases);
    let (current_tree, current_shot) = first_frame(&mut device, &current, "current").unwrap();
    named(
        "both_engines_present_one_first_frame",
        same_frame((&tree, &shot), (&current_tree, &current_shot)),
        &mut cases,
    );
    geometry::text_size(&mut device, &core, &current, &tree, &mut cases);
    let reading = launch::read(|arm, name| {
        let product = match arm {
            Arm::Core => &core,
            Arm::Current => &current,
        };
        let (tree, pid) = device.launch(product, &format!("{name}.json"), &[])?;
        device.stop(pid)?;
        // The app wrote that document under the launch's own name.
        Mark::read(&tree, arm.product(), name)
    })
    .unwrap();
    named(
        "the_core_launches_no_later_than_the_pairs_scatter",
        launch::not_slower(&reading),
        &mut cases,
    );
    let evidence =
        json!({"cases": cases, "core": core, "current": current, "launchProxy": reading});
    let path = root().join("target/skelios/evidence/core-hello.json");
    std::fs::write(&path, serde_json::to_vec_pretty(&evidence).unwrap()).unwrap();
    println!(
        "{}",
        serde_json::to_string(&evidence["launchProxy"]).unwrap()
    );
    let failed: Vec<_> = cases.iter().filter(|c| c["pass"] == false).collect();
    assert!(failed.is_empty(), "{failed:#?}");
}
