use crate::reflect::TRANSLATOR;
use exact_gpu_manifest::{MANIFEST_VERSION, MetalAbi, MetalMathMode, MetalTarget};
use std::{
    fs, io,
    path::{Path, PathBuf},
    process::Command,
};

pub(crate) const MSL_VERSION: (u8, u8) = (2, 4);
/// Reads one environment variable.
pub(crate) type Env<'a> = &'a dyn Fn(&str) -> Option<std::ffi::OsString>;

struct TempDir(PathBuf);
impl TempDir {
    fn new() -> io::Result<Self> {
        for n in 0.. {
            let path =
                std::env::temp_dir().join(format!("exact-gpu-bake-{}-{n}", std::process::id()));
            match fs::create_dir(&path) {
                Ok(()) => return Ok(Self(path)),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e),
            }
        }
        unreachable!()
    }
}
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// What the bake reads from the environment. Only a bake running inside the iOS
/// Simulator, which is the Simulator runner's test processes, reads the toolchain from
/// the environment; every other build runs `xcrun` and reads nothing there, so the
/// toolchain and SDK a manifest a product could ship was compiled with are `xcrun`'s,
/// which the ABI record's compiler version names.
#[cfg(target_env = "sim")]
pub(crate) const ROUTE: Env = &|key| std::env::var_os(key);
#[cfg(not(target_env = "sim"))]
pub(crate) const ROUTE: Env = &|_| None;

/// Runs a Metal tool through `xcrun`, or from `EXACT_METAL_TOOLCHAIN`'s directory
/// with `SDKROOT` from `EXACT_METAL_SDK_<SDK>`, as `xcrun` would set it: a process
/// inside the iOS Simulator cannot reach the service `xcrun` finds the toolchain by.
fn xcrun(dir: &Path, sdk: &str, args: &[&str], env: Env) -> Result<String, String> {
    let mut command = match env("EXACT_METAL_TOOLCHAIN") {
        Some(tools) => {
            let key = format!("EXACT_METAL_SDK_{}", sdk.to_uppercase());
            let root = env(&key).ok_or_else(|| {
                format!(
                    "EXACT_METAL_TOOLCHAIN is set and {key} is not; \
                     fix: set it to `xcrun --sdk {sdk} --show-sdk-path`"
                )
            })?;
            let (tool, rest) = args.split_first().ok_or("a Metal tool to run")?;
            let mut command = Command::new(Path::new(&tools).join(tool));
            command.args(rest).env("SDKROOT", root);
            command
        }
        None => {
            let mut command = Command::new("xcrun");
            command.args(["--sdk", sdk]).args(args);
            command
        }
    };
    let output = command
        .current_dir(dir)
        .output()
        .map_err(|e| format!("xcrun {sdk} {args:?}: {e}"))?;
    if !output.status.success() {
        return Err(format!(
            "xcrun --sdk {sdk} {} ({}): {}",
            args.join(" "),
            output.status,
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Compiles each entry's source to a library of its own, in the sources' order.
pub(crate) fn compile(
    sources: &[String],
    target: MetalTarget,
    math_mode: MetalMathMode,
) -> Result<(MetalAbi, Vec<Vec<u8>>), String> {
    compile_in(sources, target, math_mode, ROUTE)
}
pub(crate) fn compile_in(
    sources: &[String],
    target: MetalTarget,
    math_mode: MetalMathMode,
    env: Env,
) -> Result<(MetalAbi, Vec<Vec<u8>>), String> {
    let (sdk, deployment, min_os) = match target {
        // The executor's admitted minimum systems (LLP 1187 Summary).
        MetalTarget::MacOs => ("macosx", "macosx", "13.0"),
        MetalTarget::Ios => ("iphoneos", "ios", "16.0"),
        MetalTarget::IosSimulator => ("iphonesimulator", "ios-simulator", "16.0"),
        MetalTarget::Tvos => ("appletvos", "tvos", "16.0"),
        MetalTarget::TvosSimulator => ("appletvsimulator", "tvos-simulator", "16.0"),
        MetalTarget::VisionOs => ("xros", "xros", "1.0"),
        MetalTarget::VisionOsSimulator => ("xrsimulator", "xros-simulator", "1.0"),
    };
    let dir = TempDir::new().map_err(|e| e.to_string())?;
    let dir = &dir.0;
    let compiler = xcrun(dir, sdk, &["metal", "--version"], env)?;
    let compiler_version = compiler
        .lines()
        .next()
        .ok_or("missing Metal compiler version")?
        .into();
    let metal: Vec<_> = (0..sources.len())
        .map(|i| format!("entry{i}.metal"))
        .collect();
    for (file, msl) in metal.iter().zip(sources) {
        fs::write(dir.join(file), msl).map_err(|e| e.to_string())?;
    }
    let platform = if target == MetalTarget::MacOs {
        "macos"
    } else {
        "ios"
    };
    let lang = format!("-std={platform}-metal{}.{}", MSL_VERSION.0, MSL_VERSION.1);
    let deployment = match target {
        MetalTarget::VisionOs => format!("--target=air64-apple-xros{min_os}"),
        MetalTarget::VisionOsSimulator => format!("--target=air64-apple-xros{min_os}-simulator"),
        _ => format!("-m{deployment}-version-min={min_os}"),
    };
    let mut args = Vec::with_capacity(sources.len() + 6);
    args.extend(["metal", &lang, &deployment, "-fpreserve-invariance"]);
    if math_mode == MetalMathMode::Safe {
        args.push("-fno-fast-math");
    }
    args.push("-c");
    args.extend(metal.iter().map(String::as_str));
    xcrun(dir, sdk, &args, env)?;
    let mut libraries = Vec::with_capacity(sources.len());
    for i in 0..sources.len() {
        let air = format!("entry{i}.air");
        let library = format!("entry{i}.metallib");
        xcrun(dir, sdk, &["metallib", &air, "-o", &library], env)?;
        libraries.push(fs::read(dir.join(&library)).map_err(|e| e.to_string())?);
    }
    let abi = MetalAbi {
        manifest_version: MANIFEST_VERSION,
        target,
        min_os: min_os.into(),
        msl_version: MSL_VERSION,
        math_mode,
        preserve_invariance: true,
        bounds_check_policy: "restrict".into(),
        translator_version: TRANSLATOR.into(),
        compiler_version,
    };
    Ok((abi, libraries))
}

#[cfg(all(test, target_os = "macos"))]
#[path = "compiler_tests.rs"]
mod tests;
