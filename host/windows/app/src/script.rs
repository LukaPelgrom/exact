//! Everything `standard` has, with the interpreter that runs app.ts.
#![cfg_attr(windows, windows_subsystem = "windows")]

fn main() {
    exact_windows_app::main(exact_windows_api::Runner::Script);
}
