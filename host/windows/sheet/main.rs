#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]

use exact_plan::{Plan, Value};
#[cfg(any(windows, test))]
use exact_windows::DocumentChoice;
use std::path::Path;

#[cfg(test)]
#[path = "../tests/sheet/app.rs"]
mod tests;

fn plan() -> Result<Plan, String> {
    Plan::decode(include_bytes!(concat!(env!("OUT_DIR"), "/sheet.plan")))
        .map_err(|e| format!("Cannot load Sheet: {e:?}"))
}

#[path = "../script_file.rs"]
mod file;
type Table = file::Document;

const ROOT_GRID: Option<&str> = Some("selection");
const INPUTS: usize = 2;
#[cfg(feature = "button-access")]
const LIST_BUTTONS: bool = false;
const FIND_KEYS: bool = false;
const CTRL_ENTER: Option<(&str, &str)> = Some(("draft", "commit"));
const INPUT: &str = "tableText";
const EXPORT: &str = "calculate";
const SOURCES: &[&str] = &[EXPORT, "sortRows", INPUT];
const MANIFEST: &str = include_str!("../../../apps/sheet/app.json");
const MODULE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/sheet.ibc"));

struct Source {
    text: String,
    csv: bool,
}

impl file::Snapshot for Source {
    fn value(&self) -> Value {
        Value::record(vec![Value::str(&self.text), Value::Bool(self.csv)])
    }
}

fn read(path: &Path) -> Result<Source, String> {
    let ext = path.extension().unwrap_or_default();
    let csv = ext.eq_ignore_ascii_case("csv");
    if !csv && !ext.eq_ignore_ascii_case("tsv") {
        return Err("Choose a .tsv or .csv file.".into());
    }
    let bytes = exact_windows::snapshot(path, 64 * 1024, "Open a table of at most 64 KiB.")?;
    let text = String::from_utf8(bytes).map_err(|_| "Save the table as UTF-8.")?;
    Ok(Source { text, csv })
}

#[cfg(any(windows, test))]
fn table(
    paths: impl Iterator<Item = std::path::PathBuf>,
    choose: impl FnOnce() -> Result<DocumentChoice, String>,
) -> Result<Option<Source>, String> {
    Ok(match file::one_path(paths, choose)? {
        DocumentChoice::Open(path) => Some(read(&path)?),
        DocumentChoice::New => Some(Source {
            text: "\t\t\t\t\t\n".repeat(20),
            csv: false,
        }),
        DocumentChoice::Cancel => None,
    })
}

#[cfg(windows)]
fn launch() -> Result<(), String> {
    let Some(source) = table(file::paths(), || {
        exact_windows::choose_file_or_new(
            "Open or create a table",
            ("Tables", "*.tsv;*.csv"),
            "New blank table",
        )
        .map_err(|e| e.to_string())
    })?
    else {
        return Ok(());
    };
    let plan = plan()?;
    let calls = Table::new(&plan, source)?;
    exact_windows::run_with_calls(plan, calls)
}

#[cfg(windows)]
fn main() -> Result<(), String> {
    exact_windows::run_desktop("Sheet", launch)
}

#[cfg(not(windows))]
fn main() -> Result<(), String> {
    Err("Run Sheet on Windows.".into())
}
