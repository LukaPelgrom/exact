//! Windows builds stamp a prebuilt program with the app's package (LLP 1271.001).
use super::{dev::watch::InputWatch, stage};
use exact_diag::{ids, Diagnostic};
use exact_op::{Outcome, Request};
use exact_plan::Plan;
use exact_toolchain_api::{plan_host_target, HostEnvironment, ReleasePlatform, Target, TARGET};
use exact_windows_api as api;
use serde_json::json;
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Child, Command},
    time::Duration,
};

const PACKAGE: &str = "app.exact";
const UNSIGNED: &str = "Windows can warn about it because it is unsigned.";

fn platform() -> Result<(), String> {
    let host = Target::parse(TARGET).map_err(|e| e.reason)?;
    plan_host_target(host, ReleasePlatform::Windows, HostEnvironment::default())
        .map_err(|e| e.reason)?;
    Ok(())
}

/// Find the installed program for `runner`. A release refuses a debug build of it.
fn probe(runner: api::Runner, release: bool) -> Result<PathBuf, String> {
    let program = runner.program();
    let (path, answer) = stage::installed(&format!("{program}{}", std::env::consts::EXE_SUFFIX));
    let protocol = api::protocol(runner);
    let fix = || {
        let features = match runner {
            api::Runner::Plain => "",
            api::Runner::Standard => " --features standard",
            api::Runner::Script => " --features script",
        };
        format!("In the Exact source, run `cargo build --release -p exact-windows-app --bin {program}{features}` and copy the program to {}.", path.display())
    };
    match answer
        .as_deref()
        .map(|a| a.strip_suffix(" debug").unwrap_or(a))
    {
        None => Err(format!(
            "{program} is not installed beside exact. {}",
            fix()
        )),
        Some(found) if found != protocol => {
            Err(format!("{program} is from another version. {}", fix()))
        }
        _ if release && answer.as_ref().is_some_and(|a| a.ends_with(" debug")) => {
            Err(format!("{program} is a debug build. {}", fix()))
        }
        _ => Ok(path),
    }
}

/// Every program an app can need is installed.
pub(super) fn setup() -> Result<(), String> {
    for runner in api::Runner::ALL {
        probe(runner, false)?;
    }
    Ok(())
}

pub(super) fn select_scroll_views(root: &Path, map: &contract::SourceMap, plan: &mut Plan) {
    let app = api::describe(root, false).unwrap_or_default();
    map.select_scroll_views(plan, |plan| api::scrolling(plan, &app));
}

/// What the runner would decline, in the order of the plan.
pub(super) fn check(root: &Path, map: &contract::SourceMap, plan: &Plan) -> Vec<api::Refusal> {
    let described = api::describe(root, false);
    let unnamed = described.as_ref().err().cloned();
    let app = described.unwrap_or_default();
    let mut refusals = match api::admit(plan, &app) {
        Ok(api::Runner::Script) => {
            let compiled = super::linux::compile_script(map, plan, &[], false);
            compiled.err().map(api::Refusal::from).into_iter().collect()
        }
        Ok(_) => Vec::new(),
        Err(refusals) => refusals,
    };
    refusals.extend(api::Art::collect(root, plan).err().unwrap_or_default());
    refusals.extend(unnamed.map(api::Refusal::from));
    refusals
}

struct Package {
    app: api::App,
    runner: api::Runner,
    /// It has a folder, which one process holds at a time.
    keeps: bool,
    bytes: Vec<u8>,
}

fn compile(root: &Path, dev: bool) -> Result<Package, String> {
    let compiled = contract::CompileSession::new()
        .compile_path_ported_for_target(&root.join("app.contract"), "windows")
        .map_err(|errors| contract::format_compile_errors(&errors))?;
    let contract::PortCompiled::Ordinary(mut plan, map) = compiled else {
        return Err(COLLECTION.into());
    };
    select_scroll_views(root, &map, &mut plan);
    let listed = |refusals: Vec<api::Refusal>| {
        let all: Vec<_> = refusals.into_iter().map(|r| r.message).collect();
        all.join("\n")
    };
    let mut app = api::describe(root, dev)?;
    let runner = api::admit(&plan, &app).map_err(listed)?;
    if runner == api::Runner::Script {
        app.module = super::linux::compile_script(&map, &plan, &[], !dev)?;
    }
    let art = api::Art::collect(root, &plan).map_err(listed)?;
    let bytes = api::encode(&app, &plan, &art)?;
    let keeps = api::keeps(&app, &plan);
    Ok(Package {
        app,
        runner,
        keeps,
        bytes,
    })
}

pub(super) const COLLECTION: &str = "Windows cannot open an app with a data collection yet.";

/// Write the package into `dir` and have the installed program read it. A new
/// copy of the program could wait half a minute for a virus scan.
fn pack(package: &Package, host: &Path, dir: &Path) -> Result<PathBuf, String> {
    let path = dir.join(PACKAGE);
    fs::write(&path, &package.bytes).map_err(|e| format!("{}: {e}", dir.display()))?;
    let output = Command::new(host)
        .arg("--verify")
        .arg(&path)
        .output()
        .map_err(|e| e.to_string())?;
    if output.status.success() {
        return Ok(path);
    }
    Err(format!(
        "the installed program refused this app. {}",
        String::from_utf8_lossy(&output.stderr).trim()
    ))
}

/// Write the package, and beside it the program under the app's name.
fn stamp(package: &Package, host: &Path, dir: &Path) -> Result<PathBuf, String> {
    pack(package, host, dir)?;
    let name = package.app.file_name();
    let program = dir.join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
    fs::copy(host, &program).map_err(|e| format!("{}: {e}", dir.display()))?;
    Ok(program)
}

/// Move a finished build to `dest`, unless the previous one is running. Windows
/// lets a running program's folder move, so ask to write to the program first.
fn publish(built: &Path, dest: &Path, program: &str) -> Result<(), String> {
    let mut old = None;
    if dest.exists() {
        let ours = |entry: &fs::DirEntry| {
            let name = entry.file_name();
            let file = entry.file_type().is_ok_and(|kind| kind.is_file());
            file && (name == PACKAGE || name == program)
        };
        let entries = fs::read_dir(dest).map_err(|e| format!("{}: {e}", dest.display()))?;
        if let Some(other) = entries.flatten().find(|e| !ours(e)) {
            return Err(format!(
                "{} is not part of the app's build. Move it or choose another --out.",
                other.path().display()
            ));
        }
        let busy = |e: std::io::Error| {
            format!(
                "{} is in use. Close {program} and build again. ({e})",
                dest.display()
            )
        };
        let running = dest.join(program);
        if running.exists() {
            fs::File::options()
                .write(true)
                .open(running)
                .map_err(busy)?;
        }
        let aside = tempfile::Builder::new()
            .prefix(".old-")
            .tempdir_in(dest.parent().unwrap())
            .map_err(|e| e.to_string())?;
        fs::rename(dest, aside.path().join("app")).map_err(busy)?;
        old = Some(aside);
    }
    fs::rename(built, dest).map_err(|e| {
        if let Some(old) = &old {
            let _ = fs::rename(old.path().join("app"), dest);
        }
        format!("{}: {e}", dest.display())
    })
}

/// Windows includes this archiver. It picks the format from the file name.
fn zip(folder: &Path) -> Result<PathBuf, String> {
    let mut path = folder.as_os_str().to_owned();
    path.push(".zip");
    let path = PathBuf::from(path);
    let system = std::env::var_os("SystemRoot").ok_or("SystemRoot is not set")?;
    let output = Command::new(Path::new(&system).join("System32").join("tar.exe"))
        .arg("-acf")
        .arg(&path)
        .arg("-C")
        .arg(folder.parent().unwrap())
        .arg(folder.file_name().unwrap())
        .output()
        .map_err(|e| format!("tar.exe: {e}"))?;
    if output.status.success() {
        return Ok(path);
    }
    let _ = fs::remove_file(&path);
    Err(String::from_utf8_lossy(&output.stderr).trim().to_owned())
}

pub(super) fn build(request: &Request) -> Outcome {
    build_inner(request).unwrap_or_else(|error| {
        Outcome::refused(vec![Diagnostic::new(
            ids::CHECK_FINDING,
            format!("Windows build: {error}"),
        )
        .lost("No package was produced.")])
    })
}

fn build_inner(request: &Request) -> Result<Outcome, String> {
    let release = request.flag("release");
    let package = compile(&request.cwd, false)?;
    let mut result = json!({
        "target": "windows",
        "release": release,
        "profile": "direct",
        "build_mode": "local-stamp",
        "signed": false,
        "permits_native_code_ota": false,
        "privacy_manifest": null,
        "symbol_archive": null,
        "host": {"runner": package.runner.program(), "protocol": api::protocol(package.runner)},
    });
    let host = platform().and_then(|()| probe(package.runner, release));
    if request.flag("plan") {
        let blocker = host.err();
        result["state"] = json!(blocker.as_ref().map_or("prepared", |_| "blocked"));
        result["blockers"] = json!(blocker.as_slice());
        let text = match blocker {
            None => "Windows x64 plan admitted".into(),
            Some(why) => format!("The app passes the Windows check. This build is blocked. {why}"),
        };
        return Ok(Outcome::new(result, text));
    }
    let host = host?;
    let name = package.app.file_name();
    let output = request.cwd.join(
        request
            .string("out")
            .unwrap_or("target/exact-windows/build"),
    );
    let staged = fs::create_dir_all(&output)
        .and_then(|()| tempfile::Builder::new().prefix(".app-").tempdir_in(&output))
        .map_err(|e| format!("{}: {e}", output.display()))?;
    let built = staged.path().join(&name);
    fs::create_dir(&built).map_err(|e| e.to_string())?;
    let program = stamp(&package, &host, &built)?;
    let program = program.file_name().unwrap().to_owned();
    let bundle = output.join(&name);
    publish(&built, &bundle, &program.to_string_lossy())?;
    let program = bundle.join(program);
    let mut text = format!("Run {}", program.display());
    if release {
        let archive = zip(&bundle)?;
        text.push_str(&format!("\nShare {}. {UNSIGNED}", archive.display()));
        result["archive"] = json!(archive);
    }
    result["bundle"] = json!(bundle);
    result["product_path"] = json!(program);
    Ok(Outcome::new(result, text))
}

/// The installed program and the package it shows. `dir` holds the package.
struct Product {
    _dir: tempfile::TempDir,
    host: PathBuf,
    package: PathBuf,
    keeps: bool,
}

impl stage::Product for Product {
    fn launch(&self, _: &Path) -> Result<Child, String> {
        let mut command = Command::new(&self.host);
        command.arg("--dev").arg(&self.package);
        stage::launch(&mut command, Duration::from_secs(15), "Windows")
    }

    /// The old process must let go of the app's folder first.
    fn overlaps(&self) -> bool {
        !self.keeps
    }
}

pub(super) fn dev(request: &Request) -> Outcome {
    match develop(request) {
        Ok((rebuilds, path)) => Outcome::new(
            json!({"host": "windows", "url": null, "rebuilds": rebuilds, "simulator": null, "interactive": false, "product_path": path}),
            path.map_or_else(
                || format!("Windows dev completed {rebuilds} build(s)"),
                |p| format!("Run {}", p.display()),
            ),
        ),
        Err(e) => Outcome::refused(vec![Diagnostic::new(ids::DEV_REFUSED, e)]),
    }
}

fn develop(request: &Request) -> Result<(u64, Option<PathBuf>), String> {
    if request.flag("lan") {
        return Err(
            "Windows dev has no web server. Run `exact dev --lan` to share the web preview.".into(),
        );
    }
    if request.flag("pick") || request.string("sim").is_some() || request.integer("port").is_some()
    {
        return Err("Windows dev takes no simulator, picker or port".into());
    }
    platform()?;
    let root = &request.cwd;
    let compile = || {
        let package = compile(root, true)?;
        let host = probe(package.runner, false)?;
        let output = root.join("target/exact-windows/dev");
        let dir = fs::create_dir_all(&output)
            .and_then(|()| tempfile::Builder::new().prefix("app-").tempdir_in(&output))
            .map_err(|e| format!("{}: {e}", output.display()))?;
        Ok::<_, String>((package, host, dir))
    };
    if request.flag("once") {
        let (package, host, dir) = compile()?;
        let program = stamp(&package, &host, dir.path())?;
        let _ = dir.keep();
        return Ok((1, Some(program)));
    }
    let build = || {
        let (built, host, dir) = compile()?;
        let package = pack(&built, &host, dir.path())?;
        Ok(Product {
            _dir: dir,
            host,
            package,
            keeps: built.keeps,
        })
    };
    let inputs = InputWatch::new(root);
    let current = build()?;
    Ok((
        stage::develop(root, "Windows", inputs, current, build)?,
        None,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(root: &Path, name: &str, text: &str) -> PathBuf {
        let dir = root.join(name);
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join(PACKAGE), text).unwrap();
        fs::write(dir.join("Notes.exe"), text).unwrap();
        dir
    }

    #[test]
    fn seeded_a_build_replaces_only_a_folder_it_made() {
        let root = tempfile::tempdir().unwrap();
        let dest = folder(root.path(), "Notes", "old");
        let next = folder(root.path(), "next", "new");
        publish(&next, &dest, "Notes.exe").unwrap();
        assert_eq!(fs::read_to_string(dest.join(PACKAGE)).unwrap(), "new");
        assert_eq!(fs::read_dir(root.path()).unwrap().count(), 1);

        // A running program refuses to be written, as one held this way does.
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            let program = dest.join("Notes.exe");
            let shared = 1 | 4;
            let held = fs::File::options()
                .read(true)
                .share_mode(shared)
                .open(&program);
            let next = folder(root.path(), "busy", "newer");
            let error = publish(&next, &dest, "Notes.exe").unwrap_err();
            assert!(error.contains("Close Notes.exe"), "{error}");
            assert_eq!(fs::read_to_string(&program).unwrap(), "new");
            drop(held);
        }

        fs::write(dest.join("letter.txt"), "mine").unwrap();
        let next = folder(root.path(), "next", "newer");
        let error = publish(&next, &dest, "Notes.exe").unwrap_err();
        assert!(error.contains("letter.txt"), "{error}");

        // A folder can have the name of a file that a build writes.
        let dest = root.path().join("Other");
        fs::create_dir_all(dest.join(PACKAGE)).unwrap();
        fs::write(dest.join(PACKAGE).join("letter.txt"), "mine").unwrap();
        publish(&folder(root.path(), "last", "new"), &dest, "Notes.exe").unwrap_err();
        assert!(dest.join(PACKAGE).join("letter.txt").exists());
    }
}
