//! Native macOS AppKit host and `.app` bundle builder (`LLP 1252`).
//!
//! Host-neutral configuration, plist emission, and Core-product recipe selection run on any
//! platform; `swiftc` linking and `.app` assembly require macOS with the Xcode macOS SDK.

pub mod admit;
#[cfg(test)]
mod admit_tests;
pub mod build;
mod bundle_plan;
pub mod calls;
mod launch;
pub mod links;
mod links_desktop;
mod links_optional;
mod menu_titles;
mod native_views;
pub mod package;
pub mod plist;
mod reader;
mod resources;
pub mod select;
mod workspace;
pub use build::build_app;
pub use workspace::WorkspaceConfig;

pub use admit::{admit_plan, format_refusal_guidance, MacosAdmissionRefusal};

use exact_apple_tool::reject_if;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Minimum macOS deployment target when `app.json` omits `host.macos.minimumOS`.
pub const DEFAULT_MIN_OS: &str = "14.0";

/// Default window geometry when `app.json` omits `host.macos.window`.
pub const DEFAULT_WINDOW: WindowConfig = WindowConfig {
    width: 900.0,
    height: 640.0,
    min_width: 320.0,
    min_height: 240.0,
    keep_running: false,
    compact_toolbar: false,
};

/// Window options parsed from `app.json` (`host.macos.window`).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowConfig {
    pub width: f64,
    pub height: f64,
    pub min_width: f64,
    pub min_height: f64,
    #[serde(default)]
    pub keep_running: bool,
    #[serde(default)]
    pub compact_toolbar: bool,
}

impl WindowConfig {
    fn dimensions(&self) -> [(&'static str, f64); 4] {
        [
            ("width", self.width),
            ("height", self.height),
            ("minWidth", self.min_width),
            ("minHeight", self.min_height),
        ]
    }

    /// Check the dimensions and minimum bounds (`P13`).
    pub fn validate(&self) -> Result<(), String> {
        for (name, value) in self.dimensions() {
            reject_if!(!value.is_finite() || value <= 0.0 =>
                "host.macos.window.{name} must be finite and positive, got {value}; fix app.json");
        }
        reject_if!(self.min_width > self.width || self.min_height > self.height =>
            "host.macos.window minWidth/minHeight ({}x{}) cannot exceed width/height ({}x{}); fix app.json",
            self.min_width, self.min_height, self.width, self.height);
        Ok(())
    }
}

/// Resolved macOS app metadata read from `app.json` (or synthesized cleanly when `app.json`
/// or its `host.macos` section is absent).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MacosAppConfig {
    pub name: String,
    pub bundle_id: String,
    pub version: String,
    pub build_number: String,
    pub minimum_os: String,
    /// The manifest's language, and the development region of the bundle.
    pub lang: String,
    pub start_url: String,
    pub window: WindowConfig,
    #[serde(default)]
    pub accessory: bool,
    #[serde(default)]
    pub store: bool,
    /// Bundle the stdio helper for a store that serves local MCP sessions.
    #[serde(default)]
    pub mcp_relay: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rust_package: Option<String>,
    /// Allow the engine worker when the release plan supports it.
    #[serde(default = "default_worker_engine")]
    pub worker_engine: bool,
    /// Prepare one unused local document view after first presentation.
    #[serde(default)]
    pub prewarm_reader: bool,
    /// In a mixed app only these calls run in the native store.
    #[serde(default)]
    pub store_sources: Vec<String>,
    /// Ordered app-owned modules to start before opening a session.
    #[serde(default)]
    pub launch: Vec<String>,
    pub tooltip_delays: [Option<u16>; 2],
    #[serde(default)]
    pub workspace: Option<WorkspaceConfig>,
    /// Suppress heuristic OTP AutoFill popup stalls on macOS fields unless an app opts out.
    pub explicit_otp_autofill: bool,
    /// Custom URL schemes declared via `protocol_handlers` in `app.json` (`CFBundleURLTypes`).
    #[serde(default)]
    pub url_schemes: Vec<String>,
}

// A client_mode list uses the first recognized preference.
fn launches_documents(manifest: &serde_json::Value) -> bool {
    let mode = &manifest["launch_handler"]["client_mode"];
    let list = mode.as_array().map(Vec::as_slice);
    for value in list.unwrap_or_else(|| std::slice::from_ref(mode)) {
        match value.as_str() {
            Some("navigate-new") => return true,
            Some("auto" | "navigate-existing" | "focus-existing") => return false,
            _ => {}
        }
    }
    false
}

fn default_worker_engine() -> bool {
    true
}

fn sanitized_name(raw: &str, extra: char, fallback: &str) -> String {
    let mut name: String = raw
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == extra)
        .collect();
    if name.is_empty() {
        name.push_str(fallback);
    }
    name
}

impl MacosAppConfig {
    /// Load and validate macOS app configuration from `app_dir/app.json`, falling back to
    /// deterministic defaults derived from the directory name when `app.json` is absent.
    pub fn load(app_dir: &Path) -> Result<Self, String> {
        let fallback_slug = app_dir
            .file_name()
            .and_then(|s| s.to_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("exact-app");
        let manifest_path = app_dir.join("app.json");
        if !manifest_path.is_file() {
            return Ok(Self::defaults_for(fallback_slug));
        }
        let text = std::fs::read_to_string(&manifest_path)
            .map_err(|e| format!("read {}: {e}", manifest_path.display()))?;
        Self::parse_json(&text, fallback_slug)
    }

    /// Parse `app.json` contents with deterministic defaults for omitted fields.
    pub fn parse_json(text: &str, fallback_slug: &str) -> Result<Self, String> {
        let value: serde_json::Value =
            serde_json::from_str(text).map_err(|e| format!("parse app.json: {e}"))?;
        let mut config = Self::defaults_for(fallback_slug);
        config.rust_package = value["rust"]["module"]["package"]
            .as_str()
            .map(str::to_owned);
        let tips = contract::TooltipSettings::from_manifest(&value)
            .map_err(|why| format!("Check web_tooltips in app.json. {why}"))?;
        config.tooltip_delays = [tips.hover_delay_ms, tips.focus_delay_ms];
        let app = &value["app"];
        let macos = &value["host"]["macos"];
        let field = |key: &str| app.get(key).unwrap_or_else(|| &value[key]);
        let build_number = field("buildNumber");
        for (source, target) in [
            (field("name"), &mut config.name),
            (field("id"), &mut config.bundle_id),
            (field("version"), &mut config.version),
            (build_number, &mut config.build_number),
            (&macos["minimumOS"], &mut config.minimum_os),
            (&value["lang"], &mut config.lang),
        ] {
            if let Some(text) = source.as_str().filter(|s| !s.trim().is_empty()) {
                *target = text.to_owned();
            }
        }
        if let Some(number) = build_number.as_u64() {
            config.build_number = number.to_string();
        }
        for handler in value["protocol_handlers"].as_array().into_iter().flatten() {
            let Some(protocol) = handler["protocol"].as_str() else {
                continue;
            };
            let protocol = protocol.trim();
            let scheme = protocol.trim_end_matches(':');
            if !protocol.is_empty() && !config.url_schemes.iter().any(|s| s == scheme) {
                config.url_schemes.push(scheme.to_owned());
            }
        }
        if let Some(start) = value["start_url"].as_str().filter(|s| !s.is_empty()) {
            config.start_url = start.to_owned();
        }
        let names = |value: &serde_json::Value, key: &str| {
            Vec::<String>::deserialize(value).map_err(|e| format!("invalid {key}: {e}"))
        };
        if let Some(launch) = value.get("launch") {
            config.launch = names(launch, "launch")?;
        }
        if let Some(policy) = macos.get("activationPolicy") {
            let policy = policy.as_str();
            reject_if!(!matches!(policy, Some("regular" | "accessory")) =>
                "host.macos.activationPolicy must be regular or accessory");
            config.accessory = policy == Some("accessory");
            reject_if!(config.accessory && launches_documents(&value) =>
                "manifest-accessory-documents: accessory apps cannot use navigate-new");
        }
        for (path, flag) in [
            ("/prewarmReader", &mut config.prewarm_reader),
            ("/workerEngine", &mut config.worker_engine),
            ("/store", &mut config.store),
            ("/mcpRelay", &mut config.mcp_relay),
            ("/window/keepRunning", &mut config.window.keep_running),
            ("/window/compactToolbar", &mut config.window.compact_toolbar),
        ] {
            if let Some(value) = macos.pointer(path) {
                *flag = value.as_bool().ok_or_else(|| {
                    format!("host.macos{} must be a boolean", path.replace('/', "."))
                })?;
            }
        }
        if let Some(store) = macos.get("storeSources") {
            config.store_sources = names(store, "host.macos.storeSources")?;
            reject_if!(config.store_sources.is_empty() =>
                "List the native sources or omit host.macos.storeSources");
        }
        config.workspace = macos
            .get("workspace")
            .map(WorkspaceConfig::deserialize)
            .transpose()
            .map_err(|e| format!("invalid host.macos.workspace: {e}"))?;
        if let Some(win) = macos.get("window") {
            let w = &mut config.window;
            let size = |key: &str, fallback| win[key].as_f64().unwrap_or(fallback);
            w.width = size("width", w.width);
            w.height = size("height", w.height);
            w.min_width = size("minWidth", w.min_width);
            w.min_height = size("minHeight", w.min_height);
        }
        config.validate()?;
        Ok(config)
    }

    pub fn defaults_for(slug: &str) -> Self {
        let clean = sanitized_name(slug, '.', "app");
        Self {
            name: slug.to_owned(),
            bundle_id: format!("com.exact.{clean}"),
            version: "1.0.0".to_owned(),
            build_number: "1".to_owned(),
            minimum_os: DEFAULT_MIN_OS.to_owned(),
            lang: "en".to_owned(),
            start_url: "/".to_owned(),
            window: DEFAULT_WINDOW,
            accessory: false,
            store: false,
            mcp_relay: false,
            rust_package: None,
            store_sources: Vec::new(),
            launch: Vec::new(),
            tooltip_delays: [None; 2],
            workspace: None,
            worker_engine: default_worker_engine(),
            prewarm_reader: false,
            explicit_otp_autofill: true,
            url_schemes: Vec::new(),
        }
    }

    /// Executable filename inside `Contents/MacOS/` (ASCII alphanumeric/dash/underscore only).
    pub fn executable_name(&self) -> String {
        sanitized_name(&self.name, '_', "ExactApp")
    }

    pub fn validate(&self) -> Result<(), String> {
        reject_if!(self.name.trim().is_empty() =>
            "app name must be nonempty; set `name` in app.json");
        let valid = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_');
        reject_if!(self.bundle_id.trim().is_empty() || !self.bundle_id.chars().all(valid) =>
            "invalid CFBundleIdentifier `{}`; use ASCII letters, digits, `.`, `-`, or `_`",
            self.bundle_id);
        launch::validate(&self.launch)?;
        reject_if!(self.mcp_relay && !self.store =>
            "host.macos.mcpRelay requires host.macos.store. Supply a store.rs that opens LocalMcp or remove mcpRelay.");
        reject_if!(self.mcp_relay && matches!(self.bundle_id.as_str(), "." | "..") =>
            "Set an app.id that names a private directory for host.macos.mcpRelay.");
        let mut seen = std::collections::BTreeSet::new();
        for name in &self.store_sources {
            reject_if!(!self.store
                || name.is_empty()
                || name.contains(char::is_whitespace)
                || !seen.insert(name.as_str()) =>
                "host.macos.storeSources requires store=true and distinct, nonempty names");
        }
        if let Some(workspace) = &self.workspace {
            workspace.validate()?;
        }
        self.window.validate()
    }
}

/// Options for building a native macOS `.app` bundle.
#[derive(Clone, Debug, Default)]
pub struct MacosBuildOptions {
    pub release: bool,
    pub unsigned: bool,
    pub out_dir: Option<PathBuf>,
    pub bundle_id_override: Option<String>,
    pub version_override: Option<String>,
    pub build_number_override: Option<String>,
    /// Optional code-signing identity for hardened-runtime `--release` signing (`LLP 1258.002` D3).
    pub signing_identity: Option<String>,
}

/// Output record of a completed macOS `.app` build.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MacosProduct {
    pub bundle: PathBuf,
    pub executable: PathBuf,
    pub identifier: String,
    pub catalogue: String,
    pub piece: String,
    pub no_std: bool,
    pub signed: bool,
    pub hardened_runtime: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub entitlements_path: Option<PathBuf>,
    pub dsym_archive: Option<PathBuf>,
    pub executable_bytes: u64,
    pub bundle_bytes: u64,
    pub plan_digest: String,
}
