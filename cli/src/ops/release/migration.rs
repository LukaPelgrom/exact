//! Exact 2 source migration (LLP 1209.008 D4).
use super::*;

pub fn migrate(request: &Request) -> Outcome {
    if request.flag("write") {
        return match rewrite(request) {
            Ok(checklist) => report(true, checklist),
            Err(message) => Outcome::refused(vec![Diagnostic::new(ids::CHECK_FINDING, message)]),
        };
    }
    if request.flag("stability-inventory") {
        return Outcome::new(
            json!({
                "from_exact2": false,
                "stability_inventory": STABILITY_INVENTORY,
                "os_support_policy": BETA_OS_SUPPORT_POLICY,
                "checklist": [],
            }),
            format!(
                "1.0 stability inventory: {} surface families",
                STABILITY_INVENTORY.len()
            ),
        );
    }
    let from_exact2 = request.flag("from-exact2");
    let general = [
        "contract: on a copy, run `exact migrate <file.contract> --write` for retired syntax and record copies. Run `exact check <host>` for each target.",
        "data-layer: on all five hosts, replace `answer` with one named export per app source in `app.ts`. Declare HTTP requests in Contract `source` blocks. For account reads, web uses cookies on the site origin or `auth.web.origin`. Standalone iOS supports TypeScript and images in an account app. iOS and single-window macOS account builds fill `{secret:name}` headers. Linux allows only GET /api/me at the issuer. Android refuses account reads.",
        "collection: macOS and Linux admit local rows. iOS, single-window macOS and Linux admit account rows. Web and Android refuse collections. Local iOS rows require a qualification build.",
        "streams: web supports declared SSE via `event_streams` (LLP 1016.000). WebSocket actors are planned for web, iOS and Android (LLP 1209.001 D3).",
        "packages: run `exact check <host>` for each target. Web supports selected standard package calls. Native hosts support the `writeText` statement. Standalone iOS supports audio recording through `@exact/media` and push registration through `@exact/notifications`.",
        "persist: declare root settings on web, iOS, Android and macOS. Linux resets them at launch. Exact 2 migration by declaration is planned (LLP 1209.008 D4).",
        "secret.keep: allow for sign-in again. Preserving Exact 2 credentials under the same app ID in Apple Keychain and Android Keystore is planned (LLP 1209.008 D4).",
        "storage.fs: use `exact module install storage` on iOS, macOS or Android and `import.meta.storage.fs` on the web. No host copies Exact 2 files automatically.",
        "storage.sqlite: no host ships an importer. The native `@exact/migrate-v2` reader and web export scripts are planned (LLP 1209.008 D4).",
        "ota: ship a new mobile binary. The iOS standalone build can bundle `delivery.json`. The Android hybrid builder omits it. Automatic trust handoff and cleanup of Exact 2 updates are planned (LLP 1209.008 D4).",
    ];
    let mut checklist: Vec<String> = general.into_iter().map(String::from).collect();
    if from_exact2 {
        let project = request.cwd.join(request.target.as_deref().unwrap_or("."));
        if let Err(error) = migration_checklist(&project, &mut checklist) {
            return Outcome::refused(vec![Diagnostic::new(
                ids::CHECK_FINDING,
                format!("Cannot inspect {}: {error}", project.display()),
            )]);
        }
    }
    report(from_exact2, checklist)
}

fn report(from_exact2: bool, checklist: Vec<String>) -> Outcome {
    let text = checklist.join("\n");
    Outcome::new(
        json!({
            "from_exact2": from_exact2,
            "stability_inventory": null,
            "os_support_policy": BETA_OS_SUPPORT_POLICY,
            "checklist": checklist,
        }),
        text,
    )
}

fn rewrite(request: &Request) -> Result<Vec<String>, String> {
    let usage = "Run `exact migrate <file.contract> --write` on one source file.";
    let file = request.target.as_deref().ok_or(usage)?;
    if !file.ends_with(".contract") || request.flag("stability-inventory") {
        return Err(usage.into());
    }
    let path = request.cwd.join(file);
    let before = std::fs::read_to_string(&path).map_err(|e| format!("{file}: {e}"))?;
    let mut session = contract::CompileSession::new();
    let render = |error| format!("{file}:{error}");
    let after = session
        .migrate_path_source(&path, &before)
        .map_err(|errors| {
            errors
                .into_iter()
                .map(render)
                .collect::<Vec<_>>()
                .join("\n")
        })?;
    let action = if before == after {
        "unchanged"
    } else {
        super::super::fmt::write_atomic_source(&path, after.as_bytes())
            .map_err(|e| format!("{file}: {e}"))?;
        "migrated"
    };
    let mut checklist = vec![format!("{file}: {action}")];
    if before.contains("task") {
        checklist.extend(session.migration_task_warnings(&path, [(path.clone(), before, after)]));
    }
    Ok(checklist)
}

pub(super) fn migration_checklist(
    project: &Path,
    checklist: &mut Vec<String>,
) -> std::io::Result<()> {
    let policy = contract::WorkspacePolicy::new(project, 16 * 1024 * 1024, usize::MAX)?;
    for issue in contract::Manifest::authored_diagnostics(&policy) {
        checklist.push(format!("app.json#{}: {}", issue.pointer, issue.remedy));
    }
    let (_, files, truncated) = policy.list_contract_files(None, usize::MAX, 128, usize::MAX)?;
    let mut session = contract::CompileSession::with_workspace_policy(policy.clone());
    let mut edits = Vec::new();
    let mut has_tasks = false;
    for file in files {
        let (path, _, source) = policy.read_relative_file(&file, policy.max_file_bytes())?;
        has_tasks |= source.contains("task");
        match session.migrate_path_source(&path, &source) {
            Ok(after) if after != source => {
                checklist.push(format!("{file}: ready for `exact migrate --write`."));
                edits.push((path, source, after));
            }
            Err(errors) => checklist.extend(errors.into_iter().map(|e| format!("{file}:{e}"))),
            Ok(_) => checklist.push(format!("{file}: unchanged")),
        }
    }
    if has_tasks {
        checklist.extend(session.migration_task_warnings(policy.root(), edits));
    }
    if truncated {
        checklist.push("The directory walk reached its depth limit. Run the checklist in the remaining subdirectory.".into());
    }
    Ok(())
}
