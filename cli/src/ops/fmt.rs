//! `exact fmt`: Contract Slate v1 formatter (`LLP 1248` D1–D2).

use exact_diag::{ids, revision, Applicability, Diagnostic, FileEdit, Fix, Range, Replacement};
use exact_op::{Outcome, Request};
use serde_json::json;

pub fn run(request: &Request) -> Outcome {
    let target = request.target.as_deref().unwrap_or("app.contract");
    let path = request.cwd.join(target);
    let io_error = |action, e| {
        let message = format!("cannot {action} `{target}`: {e}");
        Outcome::refused(vec![Diagnostic::new(ids::CLI_INTERNAL, message)])
    };
    let src = match std::fs::read_to_string(&path) {
        Ok(s) => s,
        Err(e) => return io_error("read", e),
    };
    let canonical = request.flag("canonical");
    let formatted = contract::format_source_at(&path, &src, canonical, |_| Ok(()));
    let formatted = match formatted {
        Ok(out) => out,
        Err(err) => {
            let mut diag =
                Diagnostic::new(ids::CHECK_FINDING, format!("[{}] {}", err.id, err.message))
                    .actual(format!("[{}]", err.id));
            if let Some((start, end)) = err
                .file
                .as_deref()
                .is_none_or(|source| source == path)
                .then(|| contract::edits::span_byte_range(&src, err.span))
                .flatten()
            {
                diag = diag.range(Range::in_text(target, &src, start, end));
            }
            let mut out = Outcome::new(
                json!({ "file": target, "changed": false, "formatted": null }),
                err.to_string(),
            );
            out.findings.push(diag);
            return out;
        }
    };
    let changed = formatted != src;
    if request.flag("check") {
        let mut out = Outcome::new(
            json!({ "file": target, "changed": changed, "formatted": null }),
            if changed {
                format!("{target}: needs formatting")
            } else {
                format!("{target}: formatted")
            },
        );
        if changed {
            let flag = if canonical { " --canonical" } else { "" };
            let diag = Diagnostic::new(
                ids::FMT_UNFORMATTED,
                format!("`{target}` is not formatted; run `exact fmt{flag} {target}`"),
            )
            .range(Range::in_text(target, &src, 0, src.len()))
            .fix(Fix::edit(
                format!("Format `{target}`"),
                Applicability::MachineApplicable,
                vec![FileEdit {
                    file: target.to_string(),
                    revision: revision(src.as_bytes()),
                    replacements: vec![Replacement {
                        start: 0,
                        end: src.len(),
                        text: formatted,
                    }],
                }],
            ));
            out.findings.push(diag);
        }
        return out;
    }
    if request.flag("stdout") {
        return Outcome::new(
            json!({ "file": target, "changed": changed, "formatted": formatted }),
            formatted,
        );
    }
    if changed {
        if let Err(e) = write_atomic_source(&path, formatted.as_bytes()) {
            return io_error("write", e);
        }
    }
    Outcome::new(
        json!({ "file": target, "changed": changed, "formatted": null }),
        if changed {
            format!("formatted {target}")
        } else {
            format!("{target}: unchanged")
        },
    )
}

pub(super) fn write_atomic_source(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write as _;

    // Replace a symlink's target, preserving both the link and the file mode.
    let path = std::fs::canonicalize(path)?;
    let permissions = std::fs::metadata(&path)?.permissions();
    let mut file =
        tempfile::NamedTempFile::new_in(path.parent().ok_or(std::io::ErrorKind::InvalidInput)?)?;
    file.write_all(bytes)?;
    file.as_file().set_permissions(permissions)?;
    file.as_file().sync_all()?;
    file.persist(path)?;
    Ok(())
}

#[cfg(test)]
#[path = "fmt_tests.rs"]
mod tests;
