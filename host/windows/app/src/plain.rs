//! Text, buttons, links, lists and scrolling, without a network or an editor.
#![cfg_attr(windows, windows_subsystem = "windows")]

fn main() {
    exact_windows_app::main(exact_windows_api::Runner::Plain);
}
