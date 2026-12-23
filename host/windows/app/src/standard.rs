//! Everything `plain` has, with HTTP, pictures and the host's facts.
#![cfg_attr(windows, windows_subsystem = "windows")]

fn main() {
    exact_windows_app::main(exact_windows_api::Runner::Standard);
}
