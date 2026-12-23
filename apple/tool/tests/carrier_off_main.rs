#![cfg(target_os = "macos")]
//! UIKit presents frames while an app call is pending and displays its answer.
use exact_apple_tool::{build, simulator::Simulator, Result};
use std::fs;

#[path = "carrier/http_symbols.rs"]
mod http_symbols;

const CONTRACT: &str = r#"component App:
  resource slow = slowAnswer() as shape string else empty()
  view:
    column:
      text slow
"#;

// Keep the call below the two-second runaway watchdog.
const APP: &str = r#"export function slowAnswer(): string {
  const end = Date.now() + 1500;
  while (Date.now() < end) {}
  return "done";
}
export const grants = "clock";
"#;

#[test]
#[ignore = "builds an app.ts app and opens it on an owned iOS simulator"]
fn a_slow_app_call_leaves_the_main_run_loop_turning() -> Result<()> {
    run("carrier-off-main", false)
}

#[test]
#[ignore = "links the standalone Canvas archive and exercises its drawing capabilities"]
fn a_drawing_session_delivers_app_worker_replies() -> Result<()> {
    run("canvas-carrier", true)
}

fn run(fixture: &str, canvas: bool) -> Result<()> {
    let name = &format!("{fixture}-{}", std::process::id());
    let app = tempfile::tempdir().unwrap();
    let mut contract = CONTRACT.to_owned();
    if canvas {
        std::os::unix::fs::symlink(
            exact_apple_tool::root().join("apple/tool/tests/canvas/resident/data"),
            app.path().join("data"),
        )
        .unwrap();
        contract.push_str("      canvas surface=rectangle(36, \"#d02020\") width=80 height=32\n");
    }
    let source = app.path().join("app.contract");
    fs::write(&source, contract).unwrap();
    fs::write(app.path().join("app.ts"), APP).unwrap();
    let options = build::Options {
        simulator: true,
        development: false,
        reference: false,
    };
    let product = if canvas {
        build::build_app_from(options, name, &source)?
    } else {
        build::build_app_core_from(options, name, &source)?
    };
    http_symbols::check(&product, false)?;
    let mut device = Simulator::fresh_named(name)?;
    let result = (|| -> Result<()> {
        device.install(&product)?;
        let probe = &["--main-stall-probe", "done"];
        let (tree, pid) = device.launch(&product, &format!("{name}.json"), probe)?;
        device.stop(pid)?;
        assert_eq!(tree["sessions"][0]["refusal"], "");
        assert!(tree["pendingFrames"].as_u64().unwrap() >= 2, "{tree}");
        let longest = tree["mainStallMs"].as_f64().expect("stall probe reported");
        assert!(longest < 500., "main thread stalled {longest} ms: {tree}");
        let nodes = tree["sessions"][0]["nodes"].as_array().unwrap();
        assert!(nodes.iter().any(|n| n["text"] == "done"), "{tree}");
        if !canvas {
            let ibc = product.bundle.join("app.ibc");
            let bytes = fs::read(&ibc).unwrap();
            fs::write(&ibc, &bytes[..1]).unwrap();
            let install = device.install(&product);
            fs::write(&ibc, bytes).unwrap();
            install?;
            let (bad, pid) = device.launch(&product, &format!("{name}-invalid.json"), probe)?;
            device.stop(pid)?;
            assert_eq!(
                bad["sessions"][0]["refusal"],
                "Cannot run the bundled app bytecode"
            );
        }
        Ok(())
    })();
    device.delete()?;
    result
}
