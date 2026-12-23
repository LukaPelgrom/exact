//! Launch only the named test executable on the caller's private desktop.
use windows::Win32::{Foundation::*, System::Threading::*};
use windows_core::{Owned, Result, HSTRING, PCWSTR, PWSTR};

pub struct Process(pub Owned<HANDLE>);

impl Drop for Process {
    fn drop(&mut self) {
        unsafe {
            if WaitForSingleObject(*self.0, 0) == WAIT_TIMEOUT {
                let _ = TerminateProcess(*self.0, 1);
            }
        }
    }
}

pub unsafe fn start(desktop: &HSTRING, exe: &str, arguments: &str) -> Result<(Process, u32)> {
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<_>>();
    let mut command = wide(&format!(r#""{exe}" {arguments}"#));
    let mut name: Vec<_> = desktop.iter().copied().chain([0]).collect();
    let startup = STARTUPINFOW {
        cb: size_of::<STARTUPINFOW>() as u32,
        lpDesktop: PWSTR(name.as_mut_ptr()),
        ..Default::default()
    };
    let mut info = PROCESS_INFORMATION::default();
    CreateProcessW(
        &HSTRING::from(exe),
        Some(PWSTR(command.as_mut_ptr())),
        None,
        None,
        false,
        Default::default(),
        None,
        PCWSTR::null(),
        &startup,
        &mut info,
    )?;
    let process = Process(Owned::new(info.hProcess));
    CloseHandle(info.hThread)?;
    Ok((process, info.dwProcessId))
}
