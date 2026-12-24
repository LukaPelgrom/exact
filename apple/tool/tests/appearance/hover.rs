use super::{appearance_lease, appearance_source, hourly};
use exact_apple_tool::{
    build::{self, Options},
    simulator::Simulator,
    Result,
};
use std::{fs, path::PathBuf};

#[test]
#[ignore = "reads the final interaction gates of a styled UIKit hover product"]
fn styled_labels_keep_their_hover_gate() -> Result<()> {
    let _lease = appearance_lease()?;
    hourly::catalogue(true)?;
    let path = styled_hover_source()?;
    let mut products = Vec::new();
    for development in [false, true] {
        products.push((
            development,
            build::build_app_from(
                Options {
                    simulator: true,
                    development,
                    reference: false,
                },
                "apple-appearance",
                &path,
            )?,
        ));
    }
    let mut simulator =
        Simulator::named_for_automation(&format!("styled-hover-{}", std::process::id()))?;
    let result = (|| -> Result<()> {
        for (development, product) in products {
            let seeds = if development {
                &["control", "style-drops-hover-label"][..]
            } else {
                &["control"][..]
            };
            simulator.install(&product)?;
            for seed in seeds {
                let arguments = [
                    "--appearance-suite",
                    "--appearance-hover",
                    "--applier-seed",
                    seed,
                ];
                let _ = fs::remove_file(simulator.documents(&product)?.join("appearance.json"));
                let pid = simulator.start(&product, &arguments)?;
                let row = simulator.tree(&product, "appearance.json", pid);
                simulator.stop(pid)?;
                let row = row?;
                assert_eq!(row["comparisons"], 4, "{row}");
                let expected = if *seed == "control" {
                    serde_json::json!([])
                } else {
                    serde_json::json!(["stage 0 Enabled hover"])
                };
                assert_eq!(row["failures"], expected, "{development} {seed}");
            }
        }
        Ok(())
    })();
    let deleted = simulator.delete();
    result?;
    deleted
}

#[test]
#[ignore = "checks the UIKit hit target over a Tier-2 button label"]
fn glyph_text_passes_hits_to_its_button_with_hover_and_visual_style() -> Result<()> {
    let _lease = appearance_lease()?;
    let path = appearance_source(include_str!("hover-button.contract"))?;
    let product = build::build_app_from(
        Options {
            simulator: true,
            development: true,
            reference: false,
        },
        "apple-appearance",
        &path,
    )?;
    let mut device =
        Simulator::named_for_automation(&format!("hover-button-{}", std::process::id()))?;
    device.install(&product)?;
    for (seed, expected) in [
        ("control", serde_json::json!([])),
        ("touching-labels", serde_json::json!(["stage 0 button hit"])),
    ] {
        let _ = fs::remove_file(device.documents(&product)?.join("appearance.json"));
        let pid = device.start(
            &product,
            &[
                "--appearance-suite",
                "--hover-button",
                "--applier-seed",
                seed,
            ],
        )?;
        let row = device.tree(&product, "appearance.json", pid)?;
        device.stop(pid)?;
        assert_eq!(row["comparisons"], 3, "{seed}: {row}");
        assert_eq!(row["failures"], expected, "{seed}: {row}");
    }
    device.delete()
}

pub(super) fn styled_hover_source() -> Result<PathBuf> {
    appearance_source(include_str!("hover.contract"))
}
