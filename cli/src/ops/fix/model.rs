//! The result of `exact fix`: one [`Item`] per edit of every record,
//! consequences included, each with exactly one [`Outcome`]. Everything the
//! envelope carries (the file rows, the counts, the findings, the next
//! commands, the artifacts, the text) is derived here from the items and the
//! records, each by one function; nothing else assembles the result. The
//! verdict is the envelope's, from [`findings`].

use std::collections::BTreeMap;
use std::fmt::Write;
use std::path::{Path, PathBuf};

use exact_diag::{ids, Action, Applicability, Diagnostic, FileEdit, Fix, Id, Severity};
use exact_op::{Artifact, Next};
use serde_json::{json, Value};

/// A file an edit names: the path as written, and what it resolves to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct File {
    pub written: String,
    pub identity: PathBuf,
}

/// Why an item was not applied: a diagnostic id, and what was found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reason {
    pub id: Id,
    pub detail: String,
}

/// What a file's new content is, written or rehearsed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Written {
    pub revision: String,
    pub bytes: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Applied(Written),
    /// A dry run rehearsed every step but the rename.
    WouldApply(Written),
    Skipped(Reason),
    Failed(Reason),
}

impl Outcome {
    pub fn word(&self) -> &'static str {
        match self {
            Outcome::Applied(_) => "applied",
            Outcome::WouldApply(_) => "would-apply",
            Outcome::Skipped(_) => "skipped",
            Outcome::Failed(_) => "failed",
        }
    }

    pub fn reason(&self) -> Option<&Reason> {
        match self {
            Outcome::Skipped(r) | Outcome::Failed(r) => Some(r),
            Outcome::Applied(_) | Outcome::WouldApply(_) => None,
        }
    }

    fn reason_json(&self) -> Value {
        self.reason().map_or(
            Value::Null,
            |r| json!({ "id": r.id.name, "detail": r.detail }),
        )
    }
}

/// An edit of a record's fix, before its file is decided.
#[derive(Clone, Debug)]
pub struct Asked<'a> {
    /// The record's place among all records, depth first.
    pub record: usize,
    pub fix: &'a Fix,
    pub edit: &'a FileEdit,
    pub file: File,
}

/// An edit, and what became of it.
#[derive(Clone, Debug)]
pub struct Item<'a> {
    pub record: usize,
    pub fix: &'a Fix,
    pub edit: &'a FileEdit,
    pub file: File,
    pub outcome: Outcome,
}

impl<'a> Item<'a> {
    pub fn new(asked: Asked<'a>, outcome: Outcome) -> Item<'a> {
        Item {
            record: asked.record,
            fix: asked.fix,
            edit: asked.edit,
            file: asked.file,
            outcome,
        }
    }
}

/// The items of one file with one outcome: what a file row reports.
pub struct Row<'i, 'a> {
    pub path: &'i str,
    #[cfg(test)]
    pub identity: &'i Path,
    pub outcome: &'i Outcome,
    pub items: Vec<&'i Item<'a>>,
}

/// The items grouped by file and outcome, in order of first appearance. A
/// file has one row, or two when it holds both machine-applicable edits and
/// edits that need a reader.
pub fn rows<'i, 'a>(items: &'i [Item<'a>]) -> Vec<Row<'i, 'a>> {
    let (mut rows, mut by_file): (Vec<Row<'i, 'a>>, BTreeMap<&'i Path, Vec<usize>>) =
        (Vec::new(), BTreeMap::new());
    for item in items {
        let slots = by_file.entry(&item.file.identity).or_default();
        if let Some(&at) = slots.iter().find(|&&i| *rows[i].outcome == item.outcome) {
            rows[at].items.push(item);
        } else {
            slots.push(rows.len());
            rows.push(Row {
                path: &item.file.written,
                #[cfg(test)]
                identity: &item.file.identity,
                outcome: &item.outcome,
                items: vec![item],
            });
        }
    }
    rows
}

/// How many items had each outcome.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub applied: usize,
    pub would_apply: usize,
    pub skipped: usize,
    pub failed: usize,
}

pub fn counts(items: &[Item]) -> Counts {
    let mut c = Counts::default();
    for item in items {
        *match item.outcome {
            Outcome::Applied(_) => &mut c.applied,
            Outcome::WouldApply(_) => &mut c.would_apply,
            Outcome::Skipped(_) => &mut c.skipped,
            Outcome::Failed(_) => &mut c.failed,
        } += 1;
    }
    c
}

/// The error records, at any depth, that have no edit at all: no item
/// repairs them, and no file row reports them.
pub fn without_edits<'r>(items: &[Item], records: &[&'r Diagnostic]) -> Vec<&'r Diagnostic> {
    let mut edited = vec![false; records.len()];
    for item in items {
        if let Some(slot) = edited.get_mut(item.record) {
            *slot = true;
        }
    }
    records
        .iter()
        .copied()
        .zip(edited)
        .filter_map(|(d, has)| (!has && d.severity == Severity::Error).then_some(d))
        .collect()
}

/// Every command fix of every record, in order, each exact duplicate once.
/// `fix` runs none; each is a next command with its applicability.
pub fn next(records: &[&Diagnostic]) -> Vec<Next> {
    let mut next: Vec<Next> = Vec::new();
    for d in records {
        for fix in &d.fixes {
            let Action::Command { argv } = &fix.action else {
                continue;
            };
            let seen = next
                .iter()
                .any(|n| &n.argv == argv && n.applicability == fix.applicability);
            if !seen {
                next.push(Next {
                    argv: argv.clone(),
                    why: format!("{}: {}", d.id, fix.title),
                    applicability: fix.applicability,
                });
            }
        }
    }
    next
}

/// One file per applied row, with what was written.
pub fn artifacts(rows: &[Row<'_, '_>]) -> Vec<Artifact> {
    rows.iter()
        .filter_map(|row| match row.outcome {
            Outcome::Applied(w) => Some(Artifact {
                path: row.path.to_string(),
                revision: w.revision.clone(),
                bytes: w.bytes,
            }),
            _ => None,
        })
        .collect()
}

fn help_step(title: &str) -> Fix {
    Fix::command(title, Applicability::None, ["exact", "help", "fix"])
}

/// The record of a row that was not applied.
fn not_applied(row: &Row, reason: &Reason, producer: &Option<Vec<String>>) -> Diagnostic {
    let path = row.path;
    let (message, expected, fixes) = match reason.id {
        id if id == ids::FIX_STALE_REVISION => {
            let mut revisions = row.items.iter().map(|i| &i.edit.revision);
            let expected = revisions.find(|r| **r != reason.detail).cloned();
            let fix = match producer {
                Some(argv) => Fix::command(
                    "Run again the command that produced the records",
                    Applicability::PossiblyWrong,
                    argv.clone(),
                ),
                None => help_step("Produce the records again, with the command that made them"),
            };
            let message = format!("`{path}` changed after its fix was computed");
            (message, expected.unwrap_or_default(), vec![fix])
        }
        id if id == ids::FIX_EDIT_INVALID => (
            format!("the edits to `{path}` do not fit it"),
            "replacements inside the file, on character boundaries, that do not overlap".into(),
            vec![help_step("Correct the records, or produce them again")],
        ),
        id if id == ids::FIX_NOT_MACHINE_APPLICABLE => {
            let mut fixes: Vec<Fix> = Vec::new();
            for item in &row.items {
                if !fixes.contains(item.fix) {
                    fixes.push(item.fix.clone());
                }
            }
            let n = row.items.len();
            let verb = if n == 1 { "needs" } else { "need" };
            let message = format!("{n} {} to `{path}` {verb} a reader", edits_word(n));
            (message, "a machine-applicable edit".into(), fixes)
        }
        _ => (
            format!("cannot replace `{path}`"),
            "a regular file with one link, in a directory the process may write".into(),
            vec![help_step(
                "Make the file replaceable, or apply the edit by hand",
            )],
        ),
    };
    // A file's other edits may still apply; only these are known not to.
    let lost = if reason.id == ids::FIX_NOT_MACHINE_APPLICABLE {
        let n = row.items.len();
        format!(
            "{} not applied.",
            if n == 1 { "It was" } else { "They were" }
        )
    } else {
        format!("`{path}` was not changed.")
    };
    let mut d = Diagnostic::new(reason.id, message)
        .lost(lost)
        .expected(expected)
        .actual(&reason.detail);
    d.fixes = fixes;
    d
}

fn edits_word(n: usize) -> &'static str {
    if n == 1 {
        "edit"
    } else {
        "edits"
    }
}

/// The findings: one record per file row not applied, then one per error
/// record that has no edit. Each is a finding; the envelope's verdict is
/// therefore findings exactly when an item was skipped or failed, or an
/// error record is left that no applied item repairs.
pub fn findings(
    items: &[Item],
    rows: &[Row<'_, '_>],
    records: &[&Diagnostic],
    producer: &Option<Vec<String>>,
) -> Vec<Diagnostic> {
    let mut out: Vec<Diagnostic> = rows
        .iter()
        .filter_map(|row| Some(not_applied(row, row.outcome.reason()?, producer)))
        .collect();
    for record in without_edits(items, records) {
        let mut d = Diagnostic::new(
            ids::FIX_UNREPAIRED,
            format!("`{}` has no edit to apply, and remains", record.id),
        )
        .lost("The problem it reports remains.")
        .expected("a machine-applicable edit")
        .actual(&record.message);
        d.range = record.range.clone();
        for fix in &record.fixes {
            d = d.fix(fix.clone());
        }
        if d.fixes.is_empty() {
            d = d.fix(help_step("Repair it by hand; `fix` applies only edits"));
        }
        out.push(d);
    }
    out
}

/// The result, as the row's output schema describes it.
pub fn result(
    items: &[Item],
    rows: &[Row<'_, '_>],
    records: &[&Diagnostic],
    dry_run: bool,
) -> Value {
    let items_json: Vec<Value> = items
        .iter()
        .map(|i| {
            json!({ "record": records[i.record].id, "fix": i.fix.title, "file": i.file.written,
                    "outcome": i.outcome.word(), "reason": i.outcome.reason_json() })
        })
        .collect();
    let files: Vec<Value> = rows
        .iter()
        .map(|r| {
            json!({ "path": r.path, "outcome": r.outcome.word(),
                    "reason": r.outcome.reason_json(), "items": r.items.len() })
        })
        .collect();
    let c = counts(items);
    json!({
        "dry_run": dry_run,
        "items": items_json,
        "files": files,
        "counts": { "applied": c.applied, "would_apply": c.would_apply,
                    "skipped": c.skipped, "failed": c.failed },
    })
}

/// The result for a terminal: a line per file row, then the counts.
pub fn text(items: &[Item], rows: &[Row<'_, '_>]) -> String {
    let mut out = String::with_capacity(rows.len() * 48 + 64);
    for row in rows {
        let (word, n) = (row.outcome.word(), row.items.len());
        let _ = write!(out, "{word:<11}  {}  {n} {}", row.path, edits_word(n));
        if let Some(r) = row.outcome.reason() {
            let _ = write!(out, "  {}: {}", r.id.name, r.detail);
        }
        out.push('\n');
    }
    let c = counts(items);
    if items.is_empty() {
        out.push_str("No edit to apply.\n");
    } else {
        let n = items.len();
        let _ = writeln!(
            out,
            "{n} {}: {} applied, {} would apply, {} skipped, {} failed.",
            edits_word(n),
            c.applied,
            c.would_apply,
            c.skipped,
            c.failed
        );
    }
    out
}

#[cfg(test)]
#[path = "model_tests.rs"]
mod tests;
