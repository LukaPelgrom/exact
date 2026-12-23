//! Exact 2 source migration (LLP 1209.008 D4).
use super::super::check::located;
use super::*;

pub fn migrate(request: &Request) -> Outcome {
    let inventory = request.flag("stability-inventory");
    let write = request.flag("write");
    let from_exact2 = write || (!inventory && request.flag("from-exact2"));
    let mut checklist = Vec::new();
    if write {
        if let Err(findings) = rewrite(request, &mut checklist) {
            return Outcome::refused(findings);
        }
    } else if !inventory {
        checklist.extend(include_str!("migration.txt").lines().map(String::from));
        if from_exact2 {
            let project = request.cwd.join(request.target.as_deref().unwrap_or("."));
            if let Err(error) = migration_checklist(&project, &mut checklist) {
                let message = format!("Cannot inspect {}: {error}", project.display());
                return Outcome::refused(vec![Diagnostic::new(ids::CHECK_FINDING, message)]);
            }
        }
    }
    let text = if inventory {
        let count = STABILITY_INVENTORY.len();
        format!("1.0 stability inventory: {count} surface families")
    } else {
        checklist.join("\n")
    };
    Outcome::new(
        json!({
            "from_exact2": from_exact2,
            "stability_inventory": inventory.then_some(STABILITY_INVENTORY),
            "os_support_policy": BETA_OS_SUPPORT_POLICY,
            "checklist": checklist,
        }),
        text,
    )
}

fn rewrite(request: &Request, checklist: &mut Vec<String>) -> Result<(), Vec<Diagnostic>> {
    let refuse = |reason| vec![Diagnostic::new(ids::CHECK_FINDING, reason)];
    let usage = || refuse("Run `exact migrate <file.contract> --write` on one source file.".into());
    let file = request.target.as_deref().ok_or_else(usage)?;
    if !file.ends_with(".contract") || request.flag("stability-inventory") {
        return Err(usage());
    }
    let path = request.cwd.join(file);
    let io = |e| refuse(format!("{file}: {e}"));
    let before = std::fs::read_to_string(&path).map_err(io)?;
    let mut session = contract::CompileSession::new();
    let after = session.migrate_path_source(&path, &before).map_err(|es| {
        let mut finding = located(file, &before);
        es.into_iter()
            .map(|e| finding(&e.into()))
            .collect::<Vec<_>>()
    })?;
    let action = if before == after {
        "unchanged"
    } else {
        super::super::fmt::write_atomic_source(&path, after.as_bytes()).map_err(io)?;
        "migrated"
    };
    checklist.push(format!("{file}: {action}"));
    if before.contains("task") {
        checklist.extend(session.migration_task_warnings(&path, [(path.clone(), before, after)]));
    }
    Ok(())
}

pub(super) fn migration_checklist(root: &Path, steps: &mut Vec<String>) -> std::io::Result<()> {
    let policy = contract::WorkspacePolicy::new(root, 16 * 1024 * 1024, usize::MAX)?;
    for issue in contract::Manifest::authored_diagnostics(&policy) {
        steps.push(format!("app.json#{}: {}", issue.pointer, issue.remedy));
    }
    let (_, files, truncated) = policy.list_contract_files(None, usize::MAX, 128, usize::MAX)?;
    let mut session = contract::CompileSession::with_workspace_policy(policy.clone());
    let mut edits = Vec::new();
    let mut has_tasks = false;
    for file in files {
        let (path, _, source) = policy.read_relative_file(&file, policy.max_file_bytes())?;
        has_tasks |= source.contains("task");
        let after = match session.migrate_path_source(&path, &source) {
            Ok(after) => after,
            Err(errors) => {
                steps.extend(contract::migration_refusals(&file, &source, errors));
                continue;
            }
        };
        let music = "the sampler, transport, MIDI and sequence playback are unavailable in the beta. Keep these features on Exact 2.";
        let start = steps.len();
        session.set_contract_overlay(&path, after.as_str());
        match session.compile_path_all(&path, false) {
            Ok((plan, _)) if uses_music(&plan) => steps.push(format!("{file}: {music}")),
            Ok(_) => {}
            Err(errors) => steps.extend(errors.into_iter().filter_map(|e| match e.id.as_str() {
                "contract-use-standard-unavailable" | "contract-module-stream-unsupported" => {
                    Some(format!("{file}: unavailable in the beta. {}", e.message))
                }
                "type-sound-undeclared" => Some(format!("{file}: {music}")),
                _ => None,
            })),
        }
        session.clear_contract_overlays();
        let status = if after == source {
            "unchanged"
        } else {
            edits.push((path, source, after));
            "ready for `exact migrate --write`."
        };
        if steps.len() == start {
            steps.push(format!("{file}: {status}"));
        }
    }
    if has_tasks {
        steps.extend(session.migration_task_warnings(policy.root(), edits));
    }
    if truncated {
        steps.push("The directory walk reached its depth limit. Run the checklist in the remaining subdirectory.".into());
    }
    Ok(())
}

fn uses_music(plan: &exact_plan::Plan) -> bool {
    let host = |name: &str| plan.module_named(name).is_none() && plan.fetch_named(name).is_none();
    let sampler = ["playSound", "playSounds", "stopSounds", "setSounds"];
    let midi = ["requestMIDIAccess", "sendMIDI"];
    let command = |name: &str, _| (sampler.contains(&name) || midi.contains(&name)) && host(name);
    let source = |name: &str| matches!(name, "exactTransport" | "exactMIDI") && host(name);
    !plan.sounds.is_empty()
        || !plan.sequences.is_empty()
        || plan.resources.iter().any(|r| source(plan.str(r.source)))
        || exact_core_plan::any_command(plan, command)
}
