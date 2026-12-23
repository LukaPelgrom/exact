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
    let_or_return!(Some(name) = name.to_str() => false);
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

pub(super) fn metadata_args(manifest: Option<&str>) -> Vec<String> {
    // The workspace graph can include packages that building the CLI did not cache.
    let mut args = strings(&["metadata", "--locked", "--format-version", "1"]);
    if let Some(manifest) = manifest {
        args.extend(strings(&["--manifest-path", manifest]));
    }
    args
}

pub(super) fn metadata_failure(error: Failure) -> Failure {
    let_or_return!(Failure::Internal(message) = error => error);
    // Cargo reports dependency failures on stderr, even with JSON metadata.
    let fetch_failed = message.contains("offline mode")
        || message.contains("failed to download")
        || message.contains("download of ")
        || message.contains("failed to fetch")
        || message.contains("network failure");
    return_if!(!fetch_failed => Failure::Internal(message));
    Failure::environment(format!(
        "{message}\nIf packages are missing, run `cargo fetch --locked` online from the Exact checkout."
    ))
}

pub(super) fn source_args<'a>(
    workspace: &Path,
    roots: impl IntoIterator<Item = &'a Path>,
) -> Vec<String> {
    let mut args = strings(&[
        "-C",
        &workspace.to_string_lossy(),
        "ls-files",
        "--cached",
        "--others",
        "--exclude-standard",
        "-z",
        "--",
    ]);
    args.extend(roots.into_iter().map(|p| p.display().to_string()));
    args
}

pub(super) fn hash_cargo_config(
    hash: &mut sha2::Sha256,
    workspace: &Path,
    cargo_home: Option<&Path>,
    read: impl Fn(&Path) -> std::io::Result<Vec<u8>>,
    allow_non_directory: bool,
    mut inspect: impl FnMut(&[u8]),
) -> Result<()> {
    for (depth, dir) in workspace
        .ancestors()
        .enumerate()
        .map(|(d, p)| (Some(d), p.join(".cargo")))
        .filter(|(_, p)| Some(p.as_path()) != cargo_home)
        .chain(cargo_home.map(|p| (None, p.to_path_buf())))
    {
        for file in ["config", "config.toml"] {
            match read(&dir.join(file)) {
                Ok(bytes) => {
                    match depth {
                        Some(d) => frame(hash, &(d as u64).to_le_bytes()),
                        None => frame(hash, b"user"),
                    }
                    frame(hash, file.as_bytes());
                    frame(hash, &bytes);
                    inspect(&bytes);
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) if allow_non_directory && e.kind() == std::io::ErrorKind::NotADirectory => {}
                Err(e) => return Err(format!("read Cargo configuration: {e}").into()),
            }
        }
    }
    Ok(())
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
    reject_if!(!output.status.success() =>
        "{program} {} refused ({}):\n{}\n{}",
        args.join(" "),
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr));
    Ok(output)
}
