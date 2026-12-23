use std::path::Path;

mod sdk;
#[cfg(any(windows, test))]
#[path = "../../hybrid/compile/windows.rs"]
pub mod windows_host;

const MIN_SDK: u32 = 31;
pub type Result<T> = std::result::Result<T, String>;

/// Check the hybrid APK verifier's tools. A source build also needs the
/// workspace's pinned Rust toolchain and Android target.
pub fn hybrid_preflight(from_source: bool, _app: Option<&Path>) -> Result<()> {
    let _tools = hybrid_sdk(from_source)?;
    #[cfg(windows)]
    if let (sdk, Some(root)) = &_tools {
        windows_host::check_source(root, sdk, _app)?;
    }
    Ok(())
}

pub fn check_plain_app(app: &Path) -> Result<()> {
    if app.join("app.ts").try_exists().map_err(|e| e.to_string())? {
        return Err("Windows Android builds do not support TypeScript.".into());
    }
    if crate::parse_app_worlds(app)?.is_some() {
        return Err("Windows Android builds do not support embedded worlds.".into());
    }
    Ok(())
}

const STAGED_HOST: &str = "unstripped/libexact_android.so";

const HOST_JARS: [&str; 2] = ["app-classes.jar", "kotlin-stdlib.jar"];

enum HostCode {
    Dex,
    Jars,
    Kotlin(std::path::PathBuf),
}

fn host_code(dir: &Path) -> Result<HostCode> {
    let absent = |name: &str| {
        dir.join(name)
            .symlink_metadata()
            .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
    };
    // Never fall back to another input when a higher priority set is incomplete.
    if !cfg!(windows) || !absent("dex") {
        return Ok(HostCode::Dex);
    }
    if !absent(HOST_JARS[0]) || !absent(HOST_JARS[1]) || absent("kotlin") {
        return Ok(HostCode::Jars);
    }
    kotlin_lib(&dir.join("kotlin")).map(HostCode::Kotlin)
}

fn kotlin_lib(dir: &Path) -> Result<std::path::PathBuf> {
    if !dir.join("ExactActivity.kt").is_file() {
        return Err(format!("Missing ExactActivity.kt in {}.", dir.display()));
    }
    let lib = std::env::var_os("KOTLIN_HOME")
        .map(std::path::PathBuf::from)
        .filter(|home| home.is_absolute())
        .map(|home| home.join("lib"))
        .filter(|lib| {
            ["kotlin-compiler.jar", "kotlin-stdlib.jar"]
                .iter()
                .all(|jar| lib.join(jar).is_file())
        })
        .ok_or("Set KOTLIN_HOME to the absolute path of a Kotlin compiler distribution.")?;
    sdk::executable(sdk::java_home()?.join("bin/jar"), "set JAVA_HOME to a JDK")?;
    Ok(lib)
}

/// Inspect a trusted stage without invoking any tools or opening an output.
pub fn check_stage(dir: &Path) -> Result<()> {
    let code: &[&str] = match host_code(dir)? {
        HostCode::Dex => &["dex/classes.dex"],
        HostCode::Jars => &HOST_JARS,
        HostCode::Kotlin(_lib) => &[],
    };
    for file in ["unsigned.apk"].iter().chain(code).chain([&STAGED_HOST]) {
        if !dir.join(file).is_file() {
            return Err(format!("Missing {file} in the Android host pack."));
        }
    }
    Ok(())
}

fn hybrid_sdk(needs_rust: bool) -> Result<(sdk::Sdk, Option<std::path::PathBuf>)> {
    let root = needs_rust.then(workspace).transpose()?;
    Ok((sdk::Sdk::for_verification(root.as_deref())?, root))
}

fn workspace() -> Result<std::path::PathBuf> {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .map_err(|error| format!("resolve Android tool workspace: {error}"))
}

/// Validate the same public client for Android admission and the APK.
pub fn account_provider(app: &Path) -> Result<contract::AuthManifest> {
    let auth = contract::Manifest::read(app)?
        .auth()?
        .ok_or("Android sign-in requires auth in app.json")?;
    let user_info = auth
        .user_info_endpoint
        .as_deref()
        .ok_or("Android sign-in requires auth.userInfoEndpoint")?;
    if [
        &auth.issuer,
        &auth.token_endpoint,
        &auth.authorization_endpoint,
        user_info,
    ]
    .iter()
    .any(|url| !url.starts_with("https://"))
        || auth.callback.contains('?')
    {
        return Err(
            "Android sign-in needs HTTPS endpoints and a private scheme callback without a query"
                .into(),
        );
    }
    Ok(auth)
}
