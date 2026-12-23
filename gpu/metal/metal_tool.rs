//! Runs the Metal tools used by the build script.
use std::{ffi::OsString, path::Path, process::Command};

/// Runs `args`, a tool's name and its arguments, through `xcrun`, or from
/// `EXACT_METAL_TOOLCHAIN`'s directory with `SDKROOT` from `EXACT_METAL_SDK_<SDK>`.
/// `env` reads one environment variable.
pub fn run(sdk: &str, args: &[&str], env: impl Fn(&str) -> Option<OsString>) -> Result<(), String> {
    let toolchain = env("EXACT_METAL_TOOLCHAIN");
    let mut command = match &toolchain {
        Some(tools) => {
            let key = format!("EXACT_METAL_SDK_{}", sdk.to_uppercase());
            println!("cargo:rerun-if-env-changed={key}");
            let root = env(&key).ok_or_else(|| {
                format!(
                    "EXACT_METAL_TOOLCHAIN is set and {key} is not; \
                     fix: set it to `xcrun --sdk {sdk} --show-sdk-path`"
                )
            })?;
            let (tool, rest) = args.split_first().expect("Metal tool name");
            let mut command = Command::new(Path::new(tools).join(tool));
            command.args(rest).env("SDKROOT", root);
            command
        }
        None => {
            let mut command = Command::new("xcrun");
            command.args(["--sdk", sdk]).args(args);
            command
        }
    };
    let output = command.output().map_err(|e| {
        let program = command.get_program();
        if toolchain.is_none() {
            return format!(
                "failed to run {program:?} for Metal tool {sdk} {args:?}: {e}\n\
                 Check that Xcode is installed and `xcrun` is on PATH, \
                 then run `xcrun --sdk {sdk} metal --version`."
            );
        }
        let tool = args[0];
        format!(
            "failed to run {program:?} from EXACT_METAL_TOOLCHAIN: {e}\n\
             Set EXACT_METAL_TOOLCHAIN to the absolute path of the directory that holds `metal` \
             and `metallib`. Check it with `\"$EXACT_METAL_TOOLCHAIN/{tool}\" --version` \
             or unset EXACT_METAL_TOOLCHAIN to use `xcrun`."
        )
    })?;
    if !output.status.success() {
        return Err(format!(
            "Metal tool --sdk {sdk} {} failed ({}): {}",
            args.join(" "),
            output.status,
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    Ok(())
}
