//! Create the smallest callable app-local package (LLP 1172.008.003 D1).
use exact_diag::{ids, Diagnostic};
use exact_module_schema::local::{install, slug};
use exact_op::{Outcome, Request};
use serde_json::{json, Value};
use std::{
    fs,
    io::{Seek, Write},
    path::Path,
};

pub fn run(request: &Request) -> Outcome {
    let app = request.cwd.join(request.string("app").unwrap_or("."));
    let name = request.string("name").unwrap_or_default();
    let package = format!("local/{name}");
    if request.target.as_deref() == Some("inspect") {
        return inspect(&app, name, request).unwrap_or_else(|reason| {
            if let Some(findings) = contract::module_findings(&app, name) {
                return Outcome::refused(findings);
            }
            Outcome::refused(vec![Diagnostic::new(ids::CLI_ARGUMENT_MALFORMED, reason)
                .lost("No module receipt was written.")
                .expected("a checked app and one of ios, macos, android or web")
                .fix(super::help::step("module", "Check module arguments"))])
        });
    }
    let result = match (request.target.as_deref(), request.string("receipt")) {
        (Some("new"), None) => create(&app, &package, install::starter(name)),
        (Some("install"), None) => {
            install::files(name).and_then(|files| create(&app, &package, files))
        }
        _ => {
            Err("Use module new <slug>, module install <provider> or module inspect <host>.".into())
        }
    };
    match result {
        Ok(files) => Outcome::new(json!({"package":package,"files":files}), {
            let mut text = format!("Created {package} in modules/{name}/.\n");
            if let Some(root) = std::env::var_os("EXACT_TOOLCHAIN_ROOT") {
                let guide = Path::new(&root).join("examples/modules/AUTHORING.md");
                if guide.is_file() {
                    text.push_str(&format!("Guide and examples: {}\n", guide.display()));
                }
            }
            text
        }),
        Err(reason) => Outcome::refused(vec![Diagnostic::new(ids::CLI_ARGUMENT_MALFORMED, reason)
            .lost("No package was added to app.json.")
            .expected("an unused lowercase slug in an app directory")
            .fix(super::help::step(
                "module",
                "Check module creation arguments",
            ))]),
    }
}

fn inspect(app: &Path, name: &str, request: &Request) -> Result<Outcome, String> {
    use exact_module_schema::{local, Target};
    let target = match name {
        "ios" => Target::Ios,
        "macos" => Target::Macos,
        "android" => Target::Android,
        "web" => Target::Web,
        _ => return Err(format!("No app-owned provider host for {name:?}")),
    };
    let plan = contract::compile_path(&app.join("app.contract")).map_err(|e| e.message)?;
    let release = local::inspect(app, &plan, target)?;
    let manifest = contract::Manifest::read(app)?;
    let linked = manifest.linked_locals().collect::<Vec<_>>();
    let id = &release.surface.artifact_id;
    let mut text = format!("App modules for {id} on {name}\n");
    for package in &linked {
        text.push_str(&format!("  {package} selected by app.json link\n"));
    }
    for row in &release.surface.entries {
        text.push_str(&format!(
            "  {}  {} {}\n",
            row.package_id, row.symbol_kind, row.symbol_name
        ));
        for command in &row.view_commands {
            text.push_str(&format!("    command {command}\n"));
        }
    }
    if release.surface.entries.is_empty() {
        text.push_str("  No local packages selected.\n");
    }
    for (scheme, route) in &release.protocol_routes {
        text.push_str(&format!("  {scheme} opens {route}\n"));
    }
    if release.background_audio {
        text.push_str("  UIBackgroundModes includes audio\n");
    }
    for grant in &release.grants {
        text.push_str(&format!("  requires {}\n", json!(grant)));
    }
    let mut files = Vec::new();
    if let Some(output) = request.string("receipt") {
        if target == Target::Web {
            return Err("web providers are pinned in the publication".into());
        }
        let path = request.cwd.join(output);
        let mut file =
            tempfile::NamedTempFile::new_in(path.parent().ok_or("Missing receipt directory")?)
                .map_err(|e| e.to_string())?;
        serde_json::to_writer_pretty(&mut file, &release).map_err(|e| e.to_string())?;
        file.persist_noclobber(&path)
            .map_err(|e| format!("{output}: {}", e.error))?;
        files.push(output);
        text.push_str(&format!("Wrote {output}\n"));
    }
    Ok(Outcome::new(
        json!({"target":name,"link":linked,"linked_capabilities":release.delivery_capabilities(),"surface":release,"files":files}),
        text,
    ))
}

fn create(app: &Path, package: &str, files: Vec<(String, String)>) -> Result<Vec<String>, String> {
    let name = slug(package)?;
    let manifest = app.join("app.json");
    let info = manifest
        .symlink_metadata()
        .map_err(|e| format!("app.json: {e}"))?;
    if !info.is_file() {
        return Err("Expected a regular app.json file.".into());
    }
    // Keep the original inode locked through rename. A waiter on the previous
    // revision will detect the replacement at the final comparison below.
    let mut file = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(&manifest)
        .map_err(|e| e.to_string())?;
    file.lock().map_err(|e| e.to_string())?;
    let locked = file
        .try_clone()
        .and_then(same_file::Handle::from_file)
        .map_err(|e| e.to_string())?;
    let mut original = vec![];
    std::io::Read::read_to_end(&mut file, &mut original).map_err(|e| e.to_string())?;
    let mut doc: Value = serde_json::from_slice(&original).map_err(|e| format!("app.json: {e}"))?;
    let packages = doc
        .as_object_mut()
        .ok_or("Expected an object in app.json.")?
        .entry("packages")
        .or_insert(Value::Null);
    match packages {
        Value::Null => *packages = json!([package]),
        Value::Array(ids) if !ids.iter().any(|v| v == package) => ids.push(json!(package)),
        Value::Object(map) if !map.contains_key(package) => {
            map.insert(package.into(), json!({}));
        }
        Value::Array(_) | Value::Object(_) => {
            return Err(format!("app.json already declares {package}"))
        }
        _ => return Err("app.json packages must be an array or object".into()),
    }
    let modules = app.join("modules");
    if !modules.try_exists().map_err(|e| e.to_string())? {
        fs::create_dir(&modules).map_err(|e| e.to_string())?;
    }
    if !modules.symlink_metadata().is_ok_and(|m| m.is_dir()) {
        return Err("Expected a modules directory inside the app.".into());
    }
    let dir = modules.join(name);
    let mut next = tempfile::NamedTempFile::new_in(app).map_err(|e| e.to_string())?;
    next.as_file()
        .set_permissions(info.permissions())
        .map_err(|e| e.to_string())?;
    writeln!(next, "{doc:#}").map_err(|e| e.to_string())?;
    // Reserving the directory first makes concurrent creators refuse an existing package.
    fs::create_dir(&dir).map_err(|e| format!("modules/{name}: {e}"))?;
    let write = || -> Result<(), String> {
        for (file, source) in &files {
            let path = dir.join(file);
            fs::create_dir_all(path.parent().unwrap()).map_err(|e| e.to_string())?;
            fs::File::create_new(path)
                .and_then(|mut f| f.write_all(source.as_bytes()))
                .map_err(|e| e.to_string())?;
        }
        // Windows refuses to read a locked file through a second handle. Compare
        // identities to catch a replacement and read edits through `file`.
        let current = same_file::Handle::from_path(&manifest).map_err(|e| e.to_string())?;
        let mut now = vec![];
        file.rewind().map_err(|e| e.to_string())?;
        std::io::Read::read_to_end(&mut file, &mut now).map_err(|e| e.to_string())?;
        if current != locked || now != original {
            return Err("app.json changed during module creation".into());
        }
        // `fs::rename` can replace a file that is open on Windows. `persist` cannot.
        let mut next = next.into_temp_path();
        fs::rename(&next, &manifest).map_err(|e| e.to_string())?;
        next.disable_cleanup(true);
        Ok(())
    };
    if let Err(error) = write() {
        let _ = fs::remove_dir_all(dir);
        return Err(error);
    }
    Ok(files
        .iter()
        .map(|(file, _)| format!("modules/{name}/{file}"))
        .collect())
}
