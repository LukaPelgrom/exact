#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]

#[path = "../script_file.rs"]
mod file;
use exact_plan::Plan;
type History = file::Document;

#[cfg(test)]
#[path = "../tests/chat/app.rs"]
mod tests;

#[cfg(feature = "paired-arrows")]
const ROOT_GRID: Option<&str> = None;
const INPUTS: usize = 1;
const LIST_BUTTONS: bool = true;
const FIND_KEYS: bool = true;
const CTRL_ENTER: Option<(&str, &str)> = None;
const INPUT: &str = "conversationText";
const EXPORT: &str = "history";
const SOURCES: &[&str] = &[EXPORT, INPUT, "embeddedPicture"];
const MANIFEST: &str = include_str!("../../../apps/chat/app.json");
const MODULE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/chat.ibc"));

fn plan() -> Result<Plan, String> {
    Plan::decode(include_bytes!(concat!(env!("OUT_DIR"), "/chat.plan")))
        .map_err(|e| format!("Cannot load Chat: {e:?}"))
}

#[cfg(windows)]
fn launch() -> Result<(), String> {
    let Some(path) = file::one_path(file::paths(), || {
        exact_windows::choose_file("Open a conversation", ("JSON conversations", "*.json"))
            .map_err(|e| e.to_string())
    })?
    else {
        return Ok(());
    };
    let bytes = exact_windows::snapshot(&path, 1 << 20, "Choose a conversation of at most 1 MiB.")?;
    let input = String::from_utf8(bytes).map_err(|_| "Save the conversation as UTF-8.")?;
    let plan = plan()?;
    let calls = History::new(&plan, input)?;
    exact_windows::run_with_calls(plan, calls)
}

#[cfg(windows)]
fn main() -> Result<(), String> {
    exact_windows::run_desktop("Chat history", launch)
}

#[cfg(not(windows))]
fn main() -> Result<(), String> {
    Err("Run Chat on Windows.".into())
}
