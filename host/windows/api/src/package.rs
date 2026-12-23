//! `app.exact`: a SHA-256 of the rest, one line of JSON, the plan, its functions, then
//! its pictures and drawings (LLP 1271.000 D2).
use crate::{admit, art, protocol, Art, Refusal};
use exact_plan::Plan;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::path::Path;

/// A window's content size in layout units.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct Window {
    pub width: f64,
    pub height: f64,
    pub min_width: f64,
    pub min_height: f64,
}

impl Default for Window {
    fn default() -> Self {
        Self {
            width: 960.,
            height: 720.,
            min_width: 320.,
            min_height: 240.,
        }
    }
}

impl Window {
    fn checked(mut self) -> Result<Self, String> {
        for (name, value) in [
            ("width", self.width),
            ("height", self.height),
            ("minWidth", self.min_width),
            ("minHeight", self.min_height),
        ] {
            if !(1.0..=16384.0).contains(&value) {
                return Err(format!(
                    "host.windows.window.{name} is a number from 1 to 16384"
                ));
            }
        }
        self.width = self.width.max(self.min_width);
        self.height = self.height.max(self.min_height);
        Ok(self)
    }
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct App {
    pub id: String,
    pub name: String,
    pub version: String,
    /// The route a fresh window opens.
    pub start: String,
    pub window: Window,
    /// Development keeps its data apart from the built app's.
    #[serde(default)]
    pub dev: bool,
    /// What app.json lets the page do outside its window.
    #[serde(default)]
    pub grants: Vec<String>,
    /// Sample rows that the installed copy can edit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local: Option<exact_linux_api::Binding>,
    /// The app has functions in app.ts.
    #[serde(default)]
    pub script: bool,
    /// Their bytecode, once the build has compiled them.
    #[serde(skip)]
    pub module: Vec<u8>,
}

#[derive(Deserialize, Serialize)]
struct Header {
    protocol: String,
    app: App,
    /// The plan's length.
    plan: usize,
    /// The bytecode's length.
    #[serde(default)]
    module: usize,
    art: art::Index,
}

impl App {
    /// The name of the app's program and folder. Windows refuses some
    /// characters, a final dot or space, and the names of devices.
    pub fn file_name(&self) -> String {
        let name = self
            .name
            .replace(['<', '>', ':', '"', '/', '\\', '|', '?', '*'], "-");
        let name = name.trim_end_matches(['.', ' ']);
        let stem = name.split('.').next().unwrap_or_default().trim_end();
        match name.is_empty() || device(stem) {
            true => format!("{name}-app"),
            false => name.into(),
        }
    }
}

/// The id of an app without an `app.json`. Many apps can have it.
pub(crate) const UNNAMED: &str = "local.exact.app";

/// Read the app's identity and window from `app.json`.
pub fn describe(root: &Path, dev: bool) -> Result<App, String> {
    let json = match std::fs::read(root.join("app.json")) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| format!("app.json: {e}"))?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Value::Null,
        Err(e) => return Err(format!("app.json: {e}")),
    };
    let declared = json["app"]["id"].as_str();
    if !json.is_null() && declared.is_none() {
        return Err("set app.id in app.json to a unique dotted id".into());
    }
    let id = declared.unwrap_or(UNNAMED);
    if !valid_id(id) {
        return Err(format!(
            "app.id {id:?} needs letters, digits, dots, hyphens or underscores"
        ));
    }
    let name = json["app"]["name"].as_str().unwrap_or("Exact").trim();
    if name.is_empty() || name.len() > 100 || name.chars().any(char::is_control) {
        return Err("app.name needs 1 to 100 printable characters".into());
    }
    let window = match json.pointer("/host/windows/window") {
        Some(value) => serde_json::from_value::<Window>(value.clone())
            .map_err(|e| format!("host.windows.window: {e}"))?
            .checked()?,
        None => Window::default(),
    };
    let local = match json.pointer("/host/windows/local") {
        Some(_) if declared.is_none() => return Err("local data needs an app.id".into()),
        Some(value) => Some(exact_linux_api::Binding::read(root, value)?),
        None => None,
    };
    let grants = json["grants"].as_array().into_iter().flatten();
    let grants = grants.filter_map(|g| g.as_str().map(str::to_owned));
    Ok(App {
        local,
        grants: grants.collect(),
        id: id.into(),
        name: name.into(),
        version: json["app"]["version"].as_str().unwrap_or("0.0.0").into(),
        start: json["start_url"].as_str().unwrap_or("/").into(),
        window,
        dev,
        script: root.join("app.ts").is_file(),
        module: Vec::new(),
    })
}

// The id names a folder, so it cannot be a path or a reserved device name.
fn valid_id(id: &str) -> bool {
    id.len() <= 128
        && id.contains('.')
        && id.split('.').all(|part| {
            !part.is_empty()
                && part
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        })
        && !device(id.split('.').next().unwrap())
}

fn device(stem: &str) -> bool {
    let stem = stem.to_ascii_lowercase();
    let port = stem.strip_prefix("com").or(stem.strip_prefix("lpt"));
    matches!(stem.as_str(), "con" | "prn" | "aux" | "nul")
        || port.is_some_and(|n| n.len() == 1 && n.as_bytes()[0].is_ascii_digit())
}

/// Whether the app needs a folder. Its processes then share one at a time.
pub fn keeps(app: &App, plan: &Plan) -> bool {
    app.local.is_some() || plan.root_settings_required() || writes(plan)
}

/// Whether the plan sends anything that a server could act on.
pub fn writes(plan: &Plan) -> bool {
    let mut requests = plan.fetches.iter();
    requests.any(|request| plan.str(request.method) != "GET")
}

fn first(refusals: Vec<Refusal>) -> String {
    refusals.into_iter().next().map_or_else(
        || "the plan was refused without a reason".into(),
        |r| r.message,
    )
}

pub fn encode(app: &App, plan: &Plan, art: &Art) -> Result<Vec<u8>, String> {
    let runner = admit(plan, app).map_err(first)?;
    let encoded = plan.encode();
    let header = Header {
        protocol: protocol(runner),
        app: app.clone(),
        plan: encoded.len(),
        module: app.module.len(),
        art: art.index(),
    };
    let mut bytes = vec![0; 32];
    serde_json::to_writer(&mut bytes, &header).map_err(|e| e.to_string())?;
    bytes.push(b'\n');
    bytes.extend_from_slice(&encoded);
    bytes.extend_from_slice(&app.module);
    art.write(&mut bytes);
    let digest = Sha256::digest(&bytes[32..]);
    bytes[..32].copy_from_slice(&digest);
    Ok(bytes)
}

/// Check the digest, then the protocol, and only then the plan.
pub fn decode(bytes: &[u8], runner: crate::Runner) -> Result<(App, Plan, Art), String> {
    let (digest, body) = bytes
        .split_at_checked(32)
        .ok_or("app.exact is truncated. Build the app again.")?;
    if digest != &Sha256::digest(body)[..] {
        return Err("app.exact is damaged. Build the app again.".into());
    }
    let split = body
        .iter()
        .position(|&b| b == b'\n')
        .ok_or("app.exact has no header")?;
    let mut header: Header =
        serde_json::from_slice(&body[..split]).map_err(|e| format!("app.exact: {e}"))?;
    if header.protocol != protocol(runner) {
        return Err("app.exact was built for another version of this program. Build the app again with the installed toolchain.".into());
    }
    let (plan, rest) = body[split + 1..]
        .split_at_checked(header.plan)
        .ok_or("app.exact is incomplete. Build the app again.")?;
    let (module, rest) = rest
        .split_at_checked(header.module)
        .ok_or("app.exact is incomplete. Build the app again.")?;
    header.app.module = module.into();
    let art = Art::read(header.art, rest).ok_or("app.exact is incomplete. Build the app again.")?;
    let plan = Plan::decode(plan).map_err(|e| format!("app.exact: {e:?}"))?;
    if admit(&plan, &header.app).map_err(first)? != runner {
        return Err("app.exact names the wrong program for its plan".into());
    }
    Ok((header.app, plan, art))
}
