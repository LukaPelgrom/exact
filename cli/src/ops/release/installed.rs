use super::{Path, PathBuf, Request};

#[cfg(windows)]
pub(super) fn windows_recipe(root: &Path, app: Option<&Path>) -> Result<(), String> {
    let missing =
        "Select a Windows toolchain with an android-builder part or use --host-pack STAGE.";
    let core = exact_toolchain::manifest(root).map_err(|e| format!("{e}. {missing}"))?;
    if !core.parts.contains_key("android-builder")
        || !core.files.contains_key("android/unsigned.apk")
    {
        return Err(missing.into());
    }
    super::android::check_installed(root, app)
}

// A plan only inspects the pin. The actual build resolves it against the
// origin and cache chosen by the bootstrap, before starting any host tools.
pub(super) fn builder(
    request: &Request,
    usage: exact_toolchain::Use,
) -> Result<Option<PathBuf>, String> {
    let unix_android = !cfg!(windows) && usage == exact_toolchain::Use::AndroidBuild;
    let Some(root) = std::env::var_os("EXACT_TOOLCHAIN_ROOT").map(PathBuf::from) else {
        return Ok(unix_android.then(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("..")));
    };
    let core = exact_toolchain::manifest(&root).map_err(|e| e.to_string())?;
    let &[name] = exact_toolchain::parts_for(usage) else {
        return Err("Expected a single native builder part.".into());
    };
    if !core.parts.contains_key(name) {
        if unix_android && root.join("android/hybrid/build.sh").is_file() {
            return Ok(Some(root));
        }
        return Err(format!(
            "This toolchain omits {name}. Select a toolchain release that includes {name}."
        ));
    }
    if request.flag("plan") {
        return Ok(None);
    }
    let mut installed = exact_toolchain::install_core_parts(&root, &core, usage, &request.cwd)
        .map_err(|e| e.to_string())?;
    installed
        .remove(name)
        .map(|part| Some(part.directory))
        .ok_or_else(|| format!("No installed {name} for this toolchain."))
}
