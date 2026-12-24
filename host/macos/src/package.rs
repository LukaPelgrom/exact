//! Mac release publication (LLP 1258.002). All fallible packaging takes place
//! beside the destination before any previous product is exchanged.
use crate::{build::APPLE_SIGN_IN_PROFILE, MacosProduct};
use exact_apple_tool::reject_if;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    time::{Duration, Instant},
};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MacosPackage {
    pub dmg: PathBuf,
    pub dmg_bytes: u64,
    pub dsym_archive: Option<PathBuf>,
    pub hardened_runtime: bool,
}

#[derive(Default)]
pub struct ReleaseOptions<'a> {
    pub dmg: bool,
    pub notary_profile: Option<&'a str>,
    pub host_pack: Option<&'a Path>,
    pub export_host_pack: bool,
}

impl ReleaseOptions<'_> {
    /// Fill the planned product's artifact fields after successful publication.
    pub fn record(
        &self,
        result: &mut serde_json::Value,
        product: &MacosProduct,
        package: Option<&MacosPackage>,
        flavor: &str,
    ) -> String {
        use serde_json::json;
        let signed = if product.signed { "signed" } else { "unsigned" };
        let bundle = product.bundle.display();
        let mut summary = format!("build macos ({flavor}, {signed}): {bundle}");
        result["bundle"] = json!(bundle.to_string());
        result["signed"] = json!(product.signed);
        result["plan_digest"] = json!(product.plan_digest);
        result["distributable"] = json!(self.notary_profile.is_some());
        result["notarized"] = result["distributable"].clone();
        result["macos_host_pack"] = if self.export_host_pack {
            json!(product.bundle.parent().map(|dir| dir.join("MacHostPack")))
        } else {
            json!(self.host_pack)
        };
        let display = |p: &PathBuf| p.display().to_string();
        result["dsym_archive"] = json!(product.dsym_archive.as_ref().map(display));
        result["hardened_runtime"] =
            json!(package.map_or(product.hardened_runtime, |p| p.hardened_runtime));
        if let Some(package) = package {
            let dmg = package.dmg.display();
            result["dmg"] = json!(dmg.to_string());
            result["dmg_bytes"] = json!(package.dmg_bytes);
            summary.push_str(&format!(" + {dmg}"));
        }
        if let Some(path) = &product.entitlements_path {
            result["entitlements_path"] = json!(display(path));
            result["steps"] = json!([APPLE_SIGN_IN_PROFILE]);
            summary.push_str(&format!(" + {}\n{APPLE_SIGN_IN_PROFILE}", path.display()));
        }
        summary
    }
}

pub(super) fn private_stage(dir: &Path, prefix: &str) -> Result<tempfile::TempDir, String> {
    let mut stage = tempfile::Builder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        stage.permissions(fs::Permissions::from_mode(0o700));
    }
    stage
        .prefix(prefix)
        .tempdir_in(dir)
        .map_err(|e| format!("stage artifacts in {}: {e}", dir.display()))
}

// Preserve non-UTF-8 paths among the flags and check each tool's exit status.
macro_rules! run_tool {
    ($name:literal $(, $arg:expr)+ => $op:literal) => {
        $crate::package::checked(
            std::process::Command::new(concat!("/usr/bin/", $name))$(.arg($arg))+,
            $op,
        )
    };
}
pub(super) use run_tool;

pub(super) fn checked(cmd: &mut Command, op: &str) -> Result<Output, String> {
    let output = cmd
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("{op}: {e}"))?;
    reject_if!(!output.status.success() =>
        "{op} ({}): {}",
        output.status,
        String::from_utf8_lossy(&output.stderr).trim());
    Ok(output)
}

pub(super) const MCP_RELAY: &str = "Helpers/exact-mcp";

pub(super) fn sign_app(
    bundle: &Path,
    identity: Option<&str>,
    entitlements: Option<&Path>,
) -> Result<(), String> {
    let signer = || {
        let mut cmd = Command::new("/usr/bin/codesign");
        cmd.args(["--force", "--sign", identity.unwrap_or("-")]);
        if identity.is_some() {
            cmd.args(["--options", "runtime", "--timestamp"]);
        }
        cmd
    };
    let contents = bundle.join("Contents");
    let helper = contents.join(MCP_RELAY);
    reject_if!(contents.is_symlink() || contents.join("Helpers").is_symlink() || helper.is_symlink() =>
        "build a fresh app with a regular helper inside Contents/Helpers");
    if helper.try_exists().map_err(|e| e.to_string())? {
        checked(signer().arg(helper), "sign macOS MCP relay")?;
    }
    let mut app = signer();
    if let Some(file) = entitlements {
        app.arg("--entitlements").arg(file);
    }
    checked(app.arg(bundle), "sign macOS app")?;
    verify(bundle)
}

pub(super) fn verify(path: &Path) -> Result<(), String> {
    run_tool!("codesign", "--verify", "--deep", "--strict", path =>
        "verify signature with codesign")?;
    Ok(())
}

fn accepted(response: &[u8]) -> Result<(), String> {
    #[derive(Deserialize)]
    struct Submission {
        id: String,
        status: String,
    }
    let reply: Submission = serde_json::from_slice(response)
        .map_err(|e| format!("notarytool returned no usable submission result: {e}"))?;
    reject_if!(reply.id.trim().is_empty() || reply.status != "Accepted" =>
        "notarization status {} for submission {}. Inspect the submission with xcrun notarytool log",
        reply.status, reply.id);
    Ok(())
}

pub(super) fn notarize(item: &Path, profile: &str) -> Result<(), String> {
    let is_app = item.extension().is_some_and(|x| x == "app");
    let mut upload = item.to_owned();
    if is_app {
        upload.set_extension("zip");
        run_tool!("ditto", "-c", "-k", "--keepParent", item, &upload =>
            "prepare app for notarization")?;
    }
    let result = run_tool!("xcrun", "notarytool", "submit", &upload, "--keychain-profile", profile,
        "--wait", "--timeout", "30m", "--output-format", "json" =>
        "submit for notarization")?;
    accepted(&result.stdout)?;
    for action in ["staple", "validate"] {
        run_tool!("xcrun", "stapler", action, item =>
            "apply and validate notarization ticket")?;
    }
    verify(item)
}

// A missing disk image service can leave hdiutil waiting indefinitely.
// Keep stderr off the pipe so it cannot hold up either side.
fn run_disk_image(cmd: &mut Command, workspace: &Path, timeout: Duration) -> Result<(), String> {
    let log = workspace.join("disk-image.log");
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(fs::File::create(&log).map_err(|e| e.to_string())?)
        .spawn()
        .map_err(|e| format!("start hdiutil: {e}"))?;
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => return Ok(()),
            Ok(Some(status)) => {
                let detail = fs::read_to_string(log).unwrap_or_default();
                return Err(format!("hdiutil failed ({status}): {}", detail.trim()));
            }
            Ok(None) if start.elapsed() < timeout => {
                std::thread::sleep(Duration::from_millis(100));
            }
            result => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(match result {
                    Err(e) => format!("wait for hdiutil: {e}"),
                    _ => format!(
                        "hdiutil timed out after {} seconds. Check disk image services or omit --dmg",
                        timeout.as_secs()
                    ),
                });
            }
        }
    }
}

pub(super) fn identity(value: Option<&str>) -> Option<&str> {
    value.map(str::trim).filter(|id| !id.is_empty())
}

/// Also used by callers that already built a signed bundle.
pub fn package_dmg(
    product: &MacosProduct,
    out_dir: &Path,
    signing_identity: Option<&str>,
) -> Result<MacosPackage, String> {
    stage_image(product, out_dir, identity(signing_identity), None)
}

pub(super) fn stage_image(
    product: &MacosProduct,
    out_dir: &Path,
    identity: Option<&str>,
    notary: Option<&str>,
) -> Result<MacosPackage, String> {
    reject_if!(!cfg!(target_os = "macos") =>
        "packaging a macOS .dmg requires macOS");
    reject_if!(product.entitlements_path.is_some() && identity.is_some() =>
        crate::build::BuildError::AppleSignIn.to_string());
    let stem = product
        .bundle
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .ok_or("invalid .app bundle path")?;
    fs::create_dir_all(out_dir).map_err(|e| e.to_string())?;
    let tmp = private_stage(out_dir, ".package-")?;
    let stage = tmp.path().join("contents");
    fs::create_dir(&stage).map_err(|e| e.to_string())?;
    let staged_app = stage.join(format!("{stem}.app"));
    run_tool!("ditto", &product.bundle, &staged_app =>
        "stage app for disk image")?;
    if product.signed || product.hardened_runtime {
        verify(&staged_app)?;
    }
    if let Some(id) = identity.filter(|_| !product.hardened_runtime) {
        sign_app(&staged_app, Some(id), None)?;
    }
    #[cfg(unix)]
    std::os::unix::fs::symlink("/Applications", stage.join("Applications"))
        .map_err(|e| format!("create Applications link: {e}"))?;
    let image = tmp.path().join(format!("{stem}.dmg"));
    let dmg = out_dir.join(format!("{stem}.dmg"));
    // Write HFS+ without attaching a temporary volume. The usual create
    // -srcfolder needs a mount and may hang in a headless build session.
    let raw = tmp.path().join(".source.dmg");
    let hdiutil = |args: &[&str], paths: &[&Path]| {
        let mut cmd = Command::new("/usr/bin/hdiutil");
        cmd.args(args).args(paths);
        run_disk_image(&mut cmd, tmp.path(), Duration::from_secs(120))
    };
    let hybrid = ["makehybrid", "-hfs", "-hfs-volume-name", stem, "-o"];
    hdiutil(&hybrid, &[&raw, &stage])?;
    hdiutil(&["convert", "-format", "UDZO", "-o"], &[&image, &raw])?;
    hdiutil(&["verify"], &[&image])?;
    if let Some(id) = identity {
        run_tool!("codesign", "--force", "--timestamp", "--sign", id, &image =>
            "sign disk image")?;
        verify(&image)?;
    }
    if let Some(profile) = notary {
        notarize(&image, profile)?;
    }
    let dmg_bytes = fs::metadata(&image).map_err(|e| e.to_string())?.len();
    fs::rename(&image, &dmg).map_err(|e| format!("publish disk image: {e}"))?;
    Ok(MacosPackage {
        dmg,
        dmg_bytes,
        dsym_archive: product.dsym_archive.clone(),
        hardened_runtime: product.hardened_runtime || identity.is_some(),
    })
}

pub use package_dmg as package_release;

#[cfg(test)]
#[path = "package_tests.rs"]
mod tests;
