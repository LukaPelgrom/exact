#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]

#[path = "../script_file.rs"]
mod file;
use exact_plan::Plan;
type History = file::Document;

#[cfg(test)]
#[path = "../tests/chat/app.rs"]
mod tests;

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
    let mut paths: Vec<_> = std::env::args_os()
        .skip(1)
        .map(std::path::PathBuf::from)
        .collect();
    if paths.is_empty() {
        paths = exact_windows::choose(
            "Open a conversation",
            Some(("JSON conversations", "*.json")),
        )
        .map_err(|e| e.to_string())?;
        if paths.is_empty() {
            return Ok(());
        }
    }
    let [path] = paths.as_slice() else {
        return Err("Open one conversation at a time.".into());
    };
    let bytes = exact_windows::snapshot(path, 1 << 20, "Choose a conversation of at most 1 MiB.")?;
    let input = String::from_utf8(bytes).map_err(|_| "Save the conversation as UTF-8.")?;
    let plan = plan()?;
    let calls = History::new(&plan, input)?;
    exact_windows::run_with_calls(plan, calls)
}

#[cfg(windows)]
fn main() -> Result<(), String> {
    use windows::core::{w, HSTRING};
    use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR};
    launch().inspect_err(|error| unsafe {
        MessageBoxW(
            None,
            &HSTRING::from(error.as_str()),
            w!("Chat history"),
            MB_ICONERROR,
        );
    })
}

#[cfg(not(windows))]
fn main() -> Result<(), String> {
    Err("Run Chat on Windows.".into())
}
