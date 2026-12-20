//! Workspace identity (`workspaceId`), ephemeral/sandbox detection, and per-user standing consent
//! for `exact feedback` (zero process-wide mutable state, P12).

use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ConsentMode {
    Ask,
    Local,
    /// The default: running `exact feedback send` is the request to send.
    #[default]
    Always,
    Never,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ProjectConsent {
    pub mode: ConsentMode,
    #[serde(default)]
    pub include_surface: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cohort_project_id: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct FeedbackConfigFile {
    #[serde(default)]
    pub projects: BTreeMap<String, ProjectConsent>,
    #[serde(default)]
    pub allow_source_disclosure: bool,
}

pub fn sha256_hex(data: &[u8]) -> String {
    let digest = Sha256::digest(data);
    hex_encode(&digest)
}

pub fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

pub fn mint_uuid_v4() -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut b = [0u8; 16];
    let _ = getrandom::fill(&mut b);
    (b[6], b[8]) = ((b[6] & 0x0f) | 0x40, (b[8] & 0x3f) | 0x80);
    let (mut out, mut pos) = ([b'-'; 36], 0);
    for (i, &byte) in b.iter().enumerate() {
        pos += usize::from(matches!(i, 4 | 6 | 8 | 10));
        (out[pos], out[pos + 1]) = (HEX[(byte >> 4) as usize], HEX[(byte & 0x0f) as usize]);
        pos += 2;
    }
    String::from_utf8(out.to_vec()).expect("ascii uuid")
}

fn non_empty_env(name: &str) -> Option<PathBuf> {
    env::var(name)
        .ok()
        .filter(|v| !v.trim().is_empty())
        .map(PathBuf::from)
}

pub fn config_root_dir() -> PathBuf {
    non_empty_env("EXACT3_FEEDBACK_CONFIG_DIR")
        .or_else(|| non_empty_env("XDG_CONFIG_HOME"))
        .or_else(|| non_empty_env("HOME").map(|h| h.join(".config")))
        .unwrap_or_else(|| env::temp_dir().join("exact3-config"))
}

pub fn consent_config_path() -> PathBuf {
    config_root_dir().join("exact3").join("feedback.json")
}

pub fn salt_file_path() -> PathBuf {
    config_root_dir().join("expo-feedback").join("salt")
}

pub fn is_globally_disabled() -> bool {
    env::var("EXACT3_FEEDBACK").is_ok_and(|v| {
        let t = v.trim();
        ["0", "false", "off", "never"]
            .iter()
            .any(|w| t.eq_ignore_ascii_case(w))
    })
}

pub fn is_ephemeral_env() -> bool {
    const MARKERS: &[&str] = &[
        "CI",
        "GITHUB_ACTIONS",
        "KUBERNETES_SERVICE_HOST",
        "BUILDKITE",
        "CIRCLECI",
        "GITLAB_CI",
        "EXACT3_SANDBOX",
    ];
    MARKERS.iter().any(|k| is_marked(k))
        || Path::new("/.dockerenv").exists()
        || Path::new("/run/.containerenv").exists()
}

/// Whether the environment asks for sends to be held. CI and containers alone do not: an agent
/// often works in one, and `is_ephemeral_env` labels its diary.
pub fn is_agent_sandbox_env() -> bool {
    is_marked("EXACT3_SANDBOX") || is_marked("EXACT3_AGENT_SANDBOX")
}

fn is_marked(key: &str) -> bool {
    env::var(key).is_ok_and(|v| {
        let v = v.trim();
        !v.is_empty() && v != "0" && !v.eq_ignore_ascii_case("false")
    })
}

fn git_rev_parse(project_dir: &Path, flag: &str) -> Option<PathBuf> {
    let out = Command::new("git")
        .args(["rev-parse", flag])
        .current_dir(project_dir)
        .output()
        .ok()?;
    let raw = out
        .status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_owned())?;
    (!raw.is_empty()).then(|| PathBuf::from(raw))
}

pub fn git_common_dir(project_dir: &Path) -> Option<PathBuf> {
    git_rev_parse(project_dir, "--git-common-dir")
}

pub fn git_toplevel(project_dir: &Path) -> Option<PathBuf> {
    git_rev_parse(project_dir, "--show-toplevel")
}

pub fn canonical_project_key(project_dir: &Path) -> String {
    if let Some(common) = git_common_dir(project_dir) {
        let abs = if common.is_absolute() {
            common
        } else {
            project_dir.join(common)
        };
        if let Ok(canon) = fs::canonicalize(&abs) {
            return canon.to_string_lossy().into_owned();
        }
        return abs.to_string_lossy().into_owned();
    }
    fs::canonicalize(project_dir)
        .unwrap_or_else(|_| project_dir.to_path_buf())
        .to_string_lossy()
        .into_owned()
}

fn write_new_salt(path: &Path) -> Result<String, String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("create salt dir: {e}"))?;
    }
    let mut raw = [0u8; 32];
    getrandom::fill(&mut raw).map_err(|e| format!("getrandom failed: {e}"))?;
    let hex = hex_encode(&raw);
    fs::write(path, hex.as_bytes()).map_err(|e| format!("write salt: {e}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
    }
    Ok(hex)
}

pub fn load_or_create_machine_salt() -> Result<Vec<u8>, String> {
    let path = salt_file_path();
    if let Ok(bytes) = fs::read(&path) {
        if bytes.len() >= 16 {
            return Ok(bytes);
        }
    }
    write_new_salt(&path).map(String::into_bytes)
}

pub fn reset_machine_salt() -> Result<String, String> {
    write_new_salt(&salt_file_path()).map(|hex| hex[..12].to_owned())
}

pub fn compute_workspace_id_for(key: &str) -> String {
    let salt = load_or_create_machine_salt().unwrap_or_else(|_| b"fallback-salt".to_vec());
    let mut hasher = Sha256::new();
    hasher.update(&salt);
    hasher.update(b"|");
    hasher.update(key.as_bytes());
    hex_encode(&hasher.finalize()[..6])
}

pub fn load_config() -> FeedbackConfigFile {
    fs::read_to_string(consent_config_path())
        .ok()
        .and_then(|s| serde_json::from_str::<FeedbackConfigFile>(&s).ok())
        .unwrap_or_default()
}

pub fn save_config(cfg: &FeedbackConfigFile) -> Result<(), String> {
    let path = consent_config_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("create feedback config dir: {e}"))?;
    }
    let body = serde_json::to_vec_pretty(cfg).map_err(|e| e.to_string())?;
    fs::write(&path, body).map_err(|e| format!("write feedback config: {e}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

fn disabled_consent() -> ProjectConsent {
    ProjectConsent {
        mode: ConsentMode::Never,
        include_surface: false,
        cohort_project_id: None,
    }
}

pub fn effective_consent(project_dir: &Path) -> ProjectConsent {
    if is_globally_disabled() {
        return disabled_consent();
    }
    effective_consent_for(&load_config(), &canonical_project_key(project_dir))
}

pub fn effective_consent_for(cfg: &FeedbackConfigFile, key: &str) -> ProjectConsent {
    if is_globally_disabled() {
        return disabled_consent();
    }
    if let Some(pc) = cfg.projects.get(key) {
        return pc.clone();
    }
    if let Some(wild) = cfg.projects.get("*") {
        return ProjectConsent {
            mode: wild.mode.clone(),
            include_surface: false,
            cohort_project_id: None,
        };
    }
    ProjectConsent::default()
}
