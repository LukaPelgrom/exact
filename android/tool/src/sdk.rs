use crate::{Result, MIN_SDK};
pub(super) use exact_toolchain_api::android_sdk::resolve_platform_jar;
use exact_toolchain_api::android_sdk::NDK;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::{env, fs, process::Command};

pub(crate) const RUST_TARGET: &str = "aarch64-linux-android";
const BUILD_TOOLS: &str = "37.0.0";

pub(crate) struct Sdk {
    java_home: PathBuf,
    child_path: OsString,
    pub jar: PathBuf,
    pub aapt2: PathBuf,
    pub d8: PathBuf,
    pub zipalign: PathBuf,
    pub apksigner: PathBuf,
    pub javac: PathBuf,
    pub keytool: PathBuf,
    pub clang: PathBuf,
    pub ar: PathBuf,
    pub strip: PathBuf,
    pub nm: PathBuf,
    pub readelf: PathBuf,
    pub zip: PathBuf,
    pub rust: Option<RustTools>,
}

pub(crate) struct RustTools {
    pub cargo: PathBuf,
    pub channel: String,
}

fn rust_tools(paths: &[PathBuf], source: Option<(&Path, bool)>) -> Result<Option<RustTools>> {
    let Some((workspace, needs_rust_src)) = source else {
        return Ok(None);
    };
    Ok(Some(RustTools {
        cargo: on_path(paths, "cargo")?,
        channel: rust_channel(workspace, needs_rust_src)?,
    }))
}

#[test]
fn only_a_source_build_or_world_verification_requires_cargo() {
    assert!(rust_tools(&[], None).unwrap().is_none());
    for needs_src in [false, true] {
        assert!(rust_tools(&[], Some((Path::new("."), needs_src))).is_err());
    }
}

impl Sdk {
    pub fn resolve(workspace: &Path, needs_rust_src: bool) -> Result<Self> {
        if cfg!(windows) {
            return Err(
                "Hello and game tooling requires Linux or macOS. On Windows use build reference."
                    .into(),
            );
        }
        Self::resolve_with_platform(Some((workspace, needs_rust_src)), false)
    }

    pub fn for_verification(world_workspace: Option<&Path>) -> Result<Self> {
        Self::resolve_with_platform(world_workspace.map(|path| (path, false)), true)
    }

    fn resolve_with_platform(
        source: Option<(&Path, bool)>,
        allow_newer_platform: bool,
    ) -> Result<Self> {
        let sdk = exact_toolchain_api::android_sdk::root()
            .ok_or("Android SDK is missing; set ANDROID_HOME to the SDK directory")?;
        if !sdk.is_dir() {
            return Err(format!(
                "Android SDK is missing at {}; set ANDROID_HOME to the SDK directory",
                sdk.display()
            ));
        }
        // Java 21 cannot load JARs through the Windows \\?\ prefix added by canonicalize.
        let sdk = std::path::absolute(&sdk).map_err(|e| format!("resolve Android SDK: {e}"))?;
        let sdk = tool_path(&sdk)?;
        let jar = resolve_platform_jar(&sdk, allow_newer_platform)?;
        let tools = sdk.join("build-tools").join(BUILD_TOOLS);
        let build_tools = format!("run sdkmanager 'build-tools;{BUILD_TOOLS}'");
        let ndk = format!("run sdkmanager 'ndk;{NDK}'");
        let host = match env::consts::OS {
            "windows" => "windows-x86_64",
            "macos" => "darwin-x86_64",
            _ => "linux-x86_64",
        };
        let ndk_bin = sdk.join(format!("ndk/{NDK}/toolchains/llvm/prebuilt/{host}/bin"));
        let java_home = java_home()?;
        let java_bin = java_home.join("bin");
        let jdk_fix = "set JAVA_HOME to a JDK 17 or newer";
        executable(java_bin.join("java"), jdk_fix)?;
        let cwd = env::current_dir().map_err(|error| format!("resolve PATH: {error}"))?;
        let paths: Vec<_> = env::split_paths(&env::var_os("PATH").unwrap_or_default())
            .map(|dir| cwd.join(dir))
            .collect();
        let child_path = env::join_paths(std::iter::once(&java_bin).chain(&paths))
            .map_err(|error| format!("put the JDK bin on PATH: {error}"))?;
        Ok(Self {
            java_home,
            child_path,
            jar,
            aapt2: executable(tools.join("aapt2"), &build_tools)?,
            d8: executable(tools.join("d8"), &build_tools)?,
            zipalign: executable(tools.join("zipalign"), &build_tools)?,
            apksigner: executable(tools.join("apksigner"), &build_tools)?,
            javac: executable(java_bin.join("javac"), jdk_fix)?,
            keytool: executable(java_bin.join("keytool"), jdk_fix)?,
            clang: executable(ndk_bin.join(format!("{RUST_TARGET}{MIN_SDK}-clang")), &ndk)?,
            ar: executable(ndk_bin.join("llvm-ar"), &ndk)?,
            strip: executable(ndk_bin.join("llvm-strip"), &ndk)?,
            nm: executable(ndk_bin.join("llvm-nm"), &ndk)?,
            readelf: executable(ndk_bin.join("llvm-readelf"), &ndk)?,
            zip: if cfg!(windows) {
                executable(tools.join("aapt"), &build_tools)?
            } else {
                on_path(&paths, "zip")?
            },
            rust: rust_tools(&paths, source)?,
        })
    }

    pub fn dex(&self, dir: &Path, api: u32, output: &str) -> Command {
        let mut cmd = self.command(&self.d8);
        cmd.current_dir(dir)
            .args(["--release", "--min-api", &api.to_string(), "--lib"])
            .arg(&self.jar)
            .args(["--output", output]);
        cmd
    }

    pub fn dynamic_exports(&self, library: &Path, step: &str) -> Result<String> {
        run(
            self.command(&self.nm)
                .args(["--dynamic", "--defined-only", "--format=posix"])
                .arg(library),
            step,
        )
    }

    pub fn dynamic_section(&self, library: &Path, step: &str) -> Result<String> {
        run(
            self.command(&self.readelf).arg("--dynamic").arg(library),
            step,
        )
    }

    pub fn command(&self, executable: &Path) -> Command {
        // Pass paths directly to Java. The SDK batch files reinterpret command arguments.
        let mut command =
            if cfg!(windows) && (executable == self.d8 || executable == self.apksigner) {
                let mut java = Command::new(self.java_home.join("bin/java.exe"));
                if executable == self.d8 {
                    java.arg("-cp")
                        .arg(executable)
                        .arg("com.android.tools.r8.D8");
                } else {
                    java.arg("-jar").arg(executable);
                }
                java
            } else {
                Command::new(executable)
            };
        command.env("JAVA_HOME", &self.java_home);
        command.env("PATH", &self.child_path);
        command
    }
}

// Java 21 loses characters outside the system code page in arguments. AAPT can
// silently omit the payload even when only its working directory has such a name.
pub(crate) fn tool_path(path: &Path) -> Result<PathBuf> {
    #[cfg(windows)]
    if !path.as_os_str().is_ascii() {
        use std::os::windows::ffi::{OsStrExt, OsStringExt};
        use windows_sys::Win32::Storage::FileSystem::GetShortPathNameW;
        let wide: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
        let mut buf = vec![0; 32768];
        // The input is terminated and the output capacity is in UTF-16 code units.
        let len = unsafe { GetShortPathNameW(wide.as_ptr(), buf.as_mut_ptr(), buf.len() as u32) }
            as usize;
        if len == 0 || len >= buf.len() || !buf[..len].iter().all(|&c| c < 128) {
            return Err(format!(
                "Use an ASCII directory for Android tools. No short path for {}.",
                path.display()
            ));
        }
        return Ok(OsString::from_wide(&buf[..len]).into());
    }
    Ok(path.into())
}

#[cfg(windows)]
fn can_execute(path: &Path) -> bool {
    path.is_file()
}

#[cfg(unix)]
fn can_execute(path: &Path) -> bool {
    path.is_file()
        && std::ffi::CString::new(path.as_os_str().as_encoded_bytes()).is_ok_and(|path| {
            // The terminated path stays live for the permission query.
            unsafe { libc::access(path.as_ptr(), libc::X_OK) == 0 }
        })
}

pub(crate) fn executable(path: PathBuf, fix: &str) -> Result<PathBuf> {
    #[cfg(windows)]
    let path = match path.file_name().and_then(|s| s.to_str()) {
        Some(name @ ("apksigner" | "d8")) => path.with_file_name("lib").join(format!("{name}.jar")),
        Some(name) if name.ends_with("-clang") => path.with_extension("cmd"),
        _ => path.with_extension("exe"),
    };
    if !can_execute(&path) {
        return Err(format!(
            "{} is missing or not executable; {fix}",
            path.display()
        ));
    }
    Ok(path)
}

fn on_path(paths: &[PathBuf], name: &str) -> Result<PathBuf> {
    let file = format!("{name}{}", env::consts::EXE_SUFFIX);
    paths
        .iter()
        .map(|dir| dir.join(&file))
        .find(|path| can_execute(path))
        .ok_or_else(|| {
            format!("{name} is missing or not executable; install {name} and add it to PATH")
        })
}

fn rust_channel(workspace: &Path, needs_rust_src: bool) -> Result<String> {
    let pin = fs::read_to_string(workspace.join("rust-toolchain.toml"))
        .map_err(|error| format!("read workspace rust-toolchain.toml: {error}"))?;
    let pin: toml::Value = toml::from_str(&pin)
        .map_err(|error| format!("read workspace Rust toolchain pin: {error}"))?;
    let channel = pin
        .get("toolchain")
        .and_then(|table| table.get("channel"))
        .and_then(toml::Value::as_str)
        .ok_or("workspace Rust toolchain channel is missing; set it in rust-toolchain.toml")?;
    let rustup = env::var_os("RUSTUP_HOME")
        .map(PathBuf::from)
        .or_else(|| env::home_dir().map(|home| home.join(".rustup")))
        .ok_or("Rust toolchains are missing; set RUSTUP_HOME to the rustup directory")?;
    let host = match env::consts::OS {
        "windows" => "pc-windows-msvc",
        "macos" => "apple-darwin",
        _ => "unknown-linux-gnu",
    };
    let toolchain = workspace
        .join(rustup)
        .join(format!("toolchains/{channel}-{}-{host}", env::consts::ARCH));
    let fix = format!("run rustup toolchain install {channel}");
    executable(toolchain.join("bin/cargo"), &fix)?;
    executable(toolchain.join("bin/rustc"), &fix)?;
    let lib = toolchain.join(format!("lib/rustlib/{RUST_TARGET}/lib"));
    let installed = lib.read_dir().is_ok_and(|files| {
        files.flatten().any(|file| {
            let name = file.file_name();
            name.as_encoded_bytes().starts_with(b"libstd-")
                && name.as_encoded_bytes().ends_with(b".rlib")
                && file.path().is_file()
        })
    });
    if !installed {
        return Err(format!(
            "Rust target {RUST_TARGET} is missing for {channel}; run rustup target add --toolchain {channel} {RUST_TARGET}"
        ));
    }
    if needs_rust_src {
        check_rust_src(&toolchain.join("lib/rustlib/src/rust/library"), channel)?;
    }
    Ok(channel.to_owned())
}

pub(super) fn check_rust_src(library: &Path, channel: &str) -> Result<()> {
    check_rust_src_with(library, channel, |file| fs::File::open(file))
}

pub(super) fn check_rust_src_with(
    library: &Path,
    channel: &str,
    mut open: impl FnMut(&Path) -> std::io::Result<fs::File>,
) -> Result<()> {
    let mut readable = |name| {
        let file = library.join(name);
        file.is_file() && open(&file).is_ok()
    };
    if !readable("Cargo.lock") || !readable("std/Cargo.toml") {
        return Err(format!(
            "rust-src is missing for {channel}; run rustup component add rust-src --toolchain {channel}"
        ));
    }
    Ok(())
}

pub(super) fn java_home() -> Result<PathBuf> {
    let fix = "Java JDK 17 or newer is missing; set JAVA_HOME to a JDK 17 or newer";
    let mut candidates = Vec::new();
    if let Some(path) = env::var_os("JAVA_HOME") {
        candidates.push(PathBuf::from(path));
    } else if cfg!(target_os = "macos") {
        for prefix in ["/opt/homebrew", "/usr/local"] {
            candidates
                .push(Path::new(prefix).join("opt/openjdk@17/libexec/openjdk.jdk/Contents/Home"));
        }
        let registered = "Library/Java/JavaVirtualMachines";
        let directories = [
            Path::new("/").join(registered),
            env::home_dir().unwrap_or_default().join(registered),
        ];
        for directory in directories {
            candidates.extend(installations(&directory).map(|root| root.join("Contents/Home")));
        }
    } else if !cfg!(windows) {
        candidates.extend(installations(Path::new("/usr/lib/jvm")));
    }
    candidates
        .into_iter()
        .filter_map(|path| path.canonicalize().ok())
        .find(|path| {
            fs::read_to_string(path.join("release")).is_ok_and(|release| {
                release
                    .lines()
                    .find_map(|line| line.strip_prefix("JAVA_VERSION=\""))
                    .and_then(|version| version.split(['.', '"', '-']).next()?.parse::<u32>().ok())
                    .is_some_and(|major| major >= 17)
            })
        })
        .ok_or_else(|| fix.into())
}

fn installations(directory: &Path) -> impl Iterator<Item = PathBuf> {
    directory
        .read_dir()
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
}

pub(crate) fn run(command: &mut Command, step: &str) -> Result<String> {
    let output = command
        .output()
        .map_err(|error| format!("{step}: {error}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stdout = String::from_utf8_lossy(&output.stdout);
        return Err(format!(
            "{step} failed ({}): {}{}",
            output.status, stderr, stdout
        ));
    }
    String::from_utf8(output.stdout).map_err(|error| format!("{step}: {error}"))
}
