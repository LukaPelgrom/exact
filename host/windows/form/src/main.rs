#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]

#[cfg(all(feature = "note-search", any(windows, test)))]
mod collection;
#[cfg(any(windows, test))]
mod delivery;
#[cfg(windows)]
mod desktop;
#[cfg(all(windows, feature = "documents"))]
mod files;

#[cfg(all(windows, feature = "documents"))]
fn companion() -> Result<Option<exact_windows_form::FormPlan>, String> {
    let path = std::env::current_exe()
        .map_err(|e| e.to_string())?
        .with_extension("plan");
    match std::fs::read(&path) {
        Ok(bytes) => exact_windows_form::FormPlan::decode(&bytes).map(Some),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

#[cfg(windows)]
fn launch() -> Result<(), String> {
    use exact_windows_form::{AppPlan, FormPlan};

    #[cfg(feature = "documents")]
    if let Some(plan) = companion()? {
        return files::launch(plan);
    }

    const APPS: bool = cfg!(feature = "apps");
    let mut args = std::env::args_os().skip(1);
    let plan = match args.next() {
        None => FormPlan::profile()?,
        Some(path) => {
            if args.len() > usize::from(APPS) {
                return Err("unexpected argument after the Windows plan or URL".into());
            }
            let bytes = std::fs::read(&path).map_err(|e| format!("cannot read {path:?}: {e}"))?;
            if APPS {
                let url = args.next().unwrap_or_else(|| "/".into());
                let url = url.to_str().ok_or("expected a Unicode URL")?;
                match AppPlan::decode(&bytes, url).map_err(|e| format!("{path:?}: {e}"))? {
                    AppPlan::Display(program) => return exact_windows::run_program(program),
                    AppPlan::Form(form) => *form,
                }
            } else {
                FormPlan::decode(&bytes)?
            }
        }
    };
    unsafe {
        exact_windows::with_window(Some(desktop::root), |hwnd| {
            desktop::run(
                windows::Win32::Foundation::HWND(hwnd),
                plan,
                #[cfg(feature = "documents")]
                None,
            )
        })
    }
}

#[cfg(all(windows, feature = "note-search"))]
fn main() -> Result<(), String> {
    exact_windows::run_desktop("Notes", launch)
}

#[cfg(all(windows, not(feature = "note-search")))]
fn main() -> Result<(), String> {
    use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR};
    use windows_core::{w, HSTRING};

    launch().inspect_err(|error| unsafe {
        MessageBoxW(
            None,
            &HSTRING::from(error.as_str()),
            w!("Exact preview error"),
            MB_ICONERROR,
        );
    })
}

#[cfg(not(windows))]
fn main() {
    eprintln!("Run the form on Windows.");
}
