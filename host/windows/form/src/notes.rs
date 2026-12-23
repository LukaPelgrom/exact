#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
mod collection;
#[cfg(windows)]
mod delivery;
#[cfg(windows)]
mod desktop;
#[cfg(windows)]
mod files;

#[cfg(windows)]
fn main() -> Result<(), String> {
    exact_windows::run_desktop("Notes", || {
        let bytes = include_bytes!(concat!(env!("OUT_DIR"), "/notes.plan"));
        files::launch(exact_windows_form::FormPlan::decode(bytes)?)
    })
}

#[cfg(not(windows))]
fn main() {
    eprintln!("Run Notes on Windows.");
}
