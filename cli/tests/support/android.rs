//! The installed APK builder needs the SDK tools without a Rust installation.
use std::fs;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

pub fn executable(path: &Path) -> PathBuf {
    #[cfg(windows)]
    let path = &path.with_extension(match path.file_name().unwrap().to_str().unwrap() {
        "d8" | "apksigner" => "bat",
        "aarch64-linux-android31-clang" => "cmd",
        _ => "exe",
    });
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    #[cfg(windows)]
    fs::write(path, "@echo invoked > \"%JAVA_HOME%\\invoked\"\nexit /b 82").unwrap();
    #[cfg(unix)]
    fs::write(path, "#!/bin/sh\n: > \"$JAVA_HOME/invoked\"\nexit 82\n").unwrap();
    #[cfg(unix)]
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    path.to_owned()
}

/// Return one tool from each package and the remedy for its absence.
pub fn install(root: &Path, sdk: &Path) -> [(PathBuf, &'static str); 4] {
    let host = if cfg!(windows) {
        "windows-x86_64"
    } else if cfg!(target_os = "macos") {
        "darwin-x86_64"
    } else {
        "linux-x86_64"
    };
    let tools = sdk.join("build-tools/37.0.0");
    let ndk = sdk.join(format!(
        "ndk/27.1.12297006/toolchains/llvm/prebuilt/{host}/bin"
    ));
    let jdk = root.join("jdk");
    let aapt = executable(&tools.join("aapt2"));
    let dex = executable(&tools.join("d8"));
    for name in ["zipalign", "apksigner"] {
        executable(&tools.join(name));
    }
    let clang = executable(&ndk.join("aarch64-linux-android31-clang"));
    for name in ["llvm-ar", "llvm-strip", "llvm-nm"] {
        executable(&ndk.join(name));
    }
    let javac = executable(&jdk.join("bin/javac"));
    for name in ["java", "keytool"] {
        executable(&jdk.join("bin").join(name));
    }
    fs::write(jdk.join("release"), "JAVA_VERSION=\"17.0.1\"\n").unwrap();
    executable(&root.join("bin/zip"));
    [
        (aapt, "sdkmanager 'build-tools;37.0.0'"),
        (dex, "sdkmanager 'build-tools;37.0.0'"),
        (clang, "sdkmanager 'ndk;27.1.12297006'"),
        (javac, "JAVA_HOME"),
    ]
}

pub fn configure(command: &mut std::process::Command, root: &Path) {
    command
        .env("JAVA_HOME", root.join("jdk"))
        .env("RUSTUP_HOME", root.join("rustup"))
        .env("PATH", root.join("bin"));
}
