//! Standalone sessions that need code outside the prebuilt catalogues.
use super::{catalogue_flags, core_product, push_rustflags, rust_archive_in, swift_hooks};
use crate::{run, Failure, Result};
use exact_core_plan::host_facts::PRODUCTION;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct SessionArchive {
    pub gestures: bool,
    pub ibex_carrier: bool,
    pub select_control: bool,
    pub switch_control: bool,
    pub grouped_rows: bool,
    pub key_routes: bool,
    pub wall_clock: bool,
    pub markdown_runs: bool,
    pub bundle_version: bool,
    pub development: bool,
}

/// Opt-in pre-warm of the `ibex-carrier` staticlibs for full-stack apps (`LLP 1208`, `P9`).
/// Never run during default `prebuild` so pure Contract+Rust users pay zero Ibex build cost.
pub fn prebuild_ibex_carrier(simulator: bool) -> Result<()> {
    let target = super::catalogue::target(simulator);
    for piece in ["session", "shown", "images_shown"] {
        SessionArchive {
            ibex_carrier: true,
            ..Default::default()
        }
        .build(target, "rust-native", piece)?;
    }
    Ok(())
}

impl SessionArchive {
    pub(super) fn for_plan(
        plan: &exact_plan::Plan,
        ibex_carrier: bool,
        development_app: Option<&Path>,
    ) -> Option<Self> {
        let archive = Self {
            // An update can introduce the first read of the installed build flavor.
            development: development_app.is_some_and(|app| {
                plan.resources.iter().any(|row| {
                    plan.str(row.source) == "exactDelivery"
                        && plan.field_index(row.ty, PRODUCTION).is_some()
                }) || app.join("delivery.json").is_file()
            }),
            gestures: swift_hooks::needs_gesture_bridge(plan),
            ibex_carrier,
            select_control: crate::selection::select_control(plan, false, false),
            switch_control: crate::selection::switch_control(plan, false, false),
            grouped_rows: exact_core_plan::presentation::has_grouped_rows(plan),
            key_routes: crate::selection::window_keys(plan),
            markdown_runs: crate::selection::markdown_labels(plan),
            bundle_version: exact_core_plan::host_facts::reads_bundle_version(plan),
            wall_clock: exact_origin_state::time::reads_wall_clock(plan),
        };
        (archive != Self::default()).then_some(archive)
    }

    fn recipe(self, target: &str, catalogue: &str, piece: &str) -> (String, String, Vec<String>) {
        let mut dir = format!("target/skelios/{catalogue}");
        let mut features = Vec::new();
        let prefix = match piece {
            "session" | "image_reports" => "",
            _ => "exact-apple-session/",
        };
        if self.gestures {
            dir.push_str("-gestures");
            features.push(format!("{prefix}gestures"));
        }
        if self.ibex_carrier {
            dir.push_str("-ibex");
            features.push(format!("{prefix}ibex-carrier"));
        }

        // Computed timers select a per-app core before session archive selection.
        let mut flags = vec!["--cfg", "exact_literal_timers"];
        catalogue_flags(&mut flags, catalogue, false);
        for (needed, suffix, flag) in [
            (catalogue.ends_with("-images"), "", "exact_vector_images"),
            (self.markdown_runs, "-markdown", "exact_apple_markdown"),
            (self.development, "-development", super::IOS_DEVELOPMENT),
            (self.key_routes, "-keys", "exact_key_routes"),
            (self.select_control, "-select", "exact_select_control"),
            (self.switch_control, "-switch", "exact_switch_control"),
            (self.grouped_rows, "-grouped", "exact_grouped_rows"),
            (
                self.bundle_version,
                "-bundle-version",
                "exact_bundle_version",
            ),
            (self.wall_clock, "-wall-clock", "exact_wall_clock"),
        ] {
            if needed {
                dir.push_str(suffix);
                flags.extend(["--cfg", flag]);
            }
        }
        let package = format!("exact-apple-{}", piece.replace('_', "-"));
        let mut args = rust_archive_in(target, &dir, &package);
        if !features.is_empty() {
            args.extend(["--features".into(), features.join(",")]);
        }
        push_rustflags(&mut args, &flags);
        args.push("--message-format=json-render-diagnostics".into());
        (package, format!("exact_apple_{piece}"), args)
    }

    pub(super) fn build(self, target: &str, catalogue: &str, piece: &str) -> Result<PathBuf> {
        let (package, library, args) = self.recipe(target, catalogue, piece);
        let messages = run("cargo", &args)?;
        core_product::artifact_archive(&messages, &library)
            .ok_or_else(|| Failure::Internal(format!("Cargo did not report the {package} archive")))
    }
}

#[cfg(test)]
#[path = "session_archive_tests.rs"]
mod tests;
