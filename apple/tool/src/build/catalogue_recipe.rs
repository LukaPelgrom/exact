pub(super) const RELEASE_CONFIG: &str = "toolchain/device/release.toml";
pub(super) const REMAP_WRAPPER: &str = "toolchain/device/remap-rustc";

pub(super) fn names(simulator: bool) -> (&'static str, &'static str, &'static str) {
    if simulator {
        ("simulator", "iphonesimulator", "cache:apple-simulator")
    } else {
        ("device", "iphoneos", "cache:apple-device")
    }
}

pub(super) fn target(simulator: bool) -> &'static str {
    if simulator {
        "aarch64-apple-ios-sim"
    } else {
        "aarch64-apple-ios"
    }
}

pub(super) fn declared_build_environment(name: &str) -> bool {
    // The build-script output records for the catalogue's Cargo units.
    matches!(
        name,
        "EXACT_CORE_LINKS"
            | "EXACT_ORIGIN_CODE"
            | "ICU4X_DATA_DIR"
            | "LIBC_BUILD_VERBOSE"
            | "RUSTC_BOOTSTRAP"
            | "RUST_LIBC_UNSTABLE_FREEBSD_VERSION"
    )
}

pub(super) fn build_environment(name: &std::ffi::OsStr) -> bool {
    let Some(name) = name.to_str() else {
        return false;
    };
    declared_build_environment(name)
        || [
            "CARGO_PROFILE_",
            "CARGO_TARGET_",
            "CARGO_BUILD_",
            "CARGO_CFG_",
            "CARGO_FEATURE_",
            "RUSTC_",
            "RUSTFLAGS",
            "RUSTDOCFLAGS",
            "SOURCE_DATE_EPOCH",
            "CARGO_ENCODED_RUSTFLAGS",
            "MACOSX_DEPLOYMENT_TARGET",
            "IPHONEOS_DEPLOYMENT_TARGET",
            "CC_",
            "CFLAGS",
            "AR_",
            "CXX_",
            "CXXFLAGS",
            "LDFLAGS",
        ]
        .into_iter()
        .any(|prefix| name.starts_with(prefix))
            && !matches!(
                name,
                "CARGO_TARGET_DIR" | "CARGO_BUILD_JOBS" | "CARGO_BUILD_TARGET_DIR"
            )
        || matches!(name, "RUSTC" | "CC" | "AR" | "CXX" | "CARGO_INCREMENTAL")
}

pub(super) fn frame(hash: &mut sha2::Sha256, value: &[u8]) {
    use sha2::Digest;
    hash.update((value.len() as u64).to_le_bytes());
    hash.update(value);
}

/// What `input-check` reads, where Cargo's records of the host recipes put it.
#[derive(Debug, PartialEq)]
pub struct HostInputs {
    pub check: PathBuf,
    pub session: PathBuf,
    pub development: PathBuf,
}

pub(super) fn run_recipe_command(
    workspace: &Path,
    command: std::process::Command,
    program: &str,
    args: &[String],
) -> Result<String> {
    let output = run_recipe_output(workspace, command, program, args)?;
    Ok(String::from_utf8_lossy(&output.stdout).trim().into())
}

fn run_recipe_output(
    workspace: &Path,
    mut command: std::process::Command,
    program: &str,
    args: &[String],
) -> Result<std::process::Output> {
    let output = command
        .current_dir(workspace)
        .args(args)
        .output()
        .map_err(|error| {
            Failure::environment(format!(
                "cannot start {program}: {error}; check the pinned toolchain"
            ))
        })?;
    if !output.status.success() {
        return Err(Failure::Internal(format!(
            "{program} {} refused ({}):\n{}\n{}",
            args.join(" "),
            output.status,
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )));
    }
    Ok(output)
}
