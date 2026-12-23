#![cfg_attr(windows, windows_subsystem = "windows")]

fn main() -> Result<(), String> {
    let bytes = include_bytes!(concat!(env!("OUT_DIR"), "/hello.plan"));
    let program = exact_windows::Program::decode(bytes, "/")?;
    if std::env::args_os().nth(1).as_deref() == Some("--verify".as_ref()) {
        return std::io::Write::write_all(&mut std::io::stdout(), bytes).map_err(|e| e.to_string());
    }
    #[cfg(windows)]
    return exact_windows::run_program(program);
    #[cfg(not(windows))]
    Err("Run Hello on Windows.".into())
}
