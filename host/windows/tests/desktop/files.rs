//! Use the native filter and the drawn command list through one window.
use super::{find_window, isolated, process, until};
use windows::Win32::{
    Foundation::*,
    System::{Com::*, Threading::*},
    UI::{Accessibility::*, WindowsAndMessaging::*},
};
use windows_core::{Result, BSTR};

#[test]
#[ignore = "requires a signed-in Windows session for UI Automation"]
fn seeded_filter_expires_folder_commands() -> Result<()> {
    let desktop = isolated::enter()?;
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        let result = exercise(desktop.as_ref());
        CoUninitialize();
        result
    }
}

unsafe fn exercise(desktop: &windows_core::HSTRING) -> Result<()> {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("Albums")).unwrap();
    std::fs::write(dir.path().join("Trip.txt"), "").unwrap();
    let (process, pid) = process::start(
        desktop,
        env!("CARGO_BIN_EXE_exact-files"),
        &format!(r#""{}""#, dir.path().display()),
    )?;
    let window = HWND(until("Files", || find_window(pid)));
    let client: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)?;
    let root = client.ElementFromHandle(window)?;
    let child = |name: &str| -> Result<IUIAutomationElement> {
        let named = client.CreatePropertyCondition(UIA_NamePropertyId, &BSTR::from(name).into())?;
        let element = until(name, || root.FindFirst(TreeScope_Children, &named).ok());
        assert_eq!(element.CurrentProcessId()? as u32, pid);
        Ok(element)
    };
    assert_eq!(child("Refresh")?.CurrentAcceleratorKey()?, "F5");
    let folder = child("Albums, folder")?;
    assert!(folder.CurrentAcceleratorKey()?.is_empty());
    let prior: IUIAutomationInvokePattern = folder.GetCurrentPatternAs(UIA_InvokePatternId)?;
    let filter = child("Filter names")?;
    assert_eq!(filter.CurrentControlType()?, UIA_EditControlTypeId);
    let value: IUIAutomationValuePattern = filter.GetCurrentPatternAs(UIA_ValuePatternId)?;
    let text: IUIAutomationTextPattern = filter.GetCurrentPatternAs(UIA_TextPatternId)?;
    value.SetValue(&BSTR::from("Trip"))?;
    // A request accepted before presentation must still be harmless on delivery.
    let _ = prior.Invoke();
    until("filtered rows", || folder.CurrentName().err());
    assert_eq!(text.DocumentRange()?.GetText(-1)?, "Trip");
    child("Trip.txt, 0 bytes")?;
    assert!(prior.Invoke().is_err());
    value.SetValue(&BSTR::new())?;
    child("Albums, folder")?;
    assert!(prior.Invoke().is_err());
    let open: IUIAutomationInvokePattern =
        child("Trip.txt, 0 bytes")?.GetCurrentPatternAs(UIA_InvokePatternId)?;
    open.Invoke()?;
    child("Preview Trip.txt, 0 bytes")?;
    let other: IUIAutomationInvokePattern =
        child("Albums, folder")?.GetCurrentPatternAs(UIA_InvokePatternId)?;
    let thread = GetWindowThreadProcessId(window, None);
    let menu = || {
        let mut info = GUITHREADINFO {
            cbSize: size_of::<GUITHREADINFO>() as u32,
            ..Default::default()
        };
        GetGUIThreadInfo(thread, &mut info).unwrap();
        info.hwndMenuOwner == window
    };
    PostMessageW(
        Some(window),
        WM_CONTEXTMENU,
        WPARAM(window.0 as usize),
        LPARAM(-1),
    )?;
    until("file menu", || menu().then_some(()));
    assert!(other.Invoke().is_err());
    PostMessageW(Some(window), WM_KEYDOWN, WPARAM(27), LPARAM(1))?;
    PostMessageW(Some(window), WM_KEYUP, WPARAM(27), LPARAM(1))?;
    until("menu dismissal", || (!menu()).then_some(()));
    child("Preview Trip.txt, 0 bytes")?;
    assert_eq!(
        child("Copy name of Trip.txt")?.CurrentAcceleratorKey()?,
        "Control+C"
    );
    PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0))?;
    assert_eq!(WaitForSingleObject(*process.0, 8000), WAIT_OBJECT_0);
    assert!(open.Invoke().is_err());
    Ok(())
}

#[test]
#[ignore = "requires a signed-in Windows session for a private desktop"]
fn seeded_files_restores_the_window_after_full_screen() -> Result<()> {
    let dir = tempfile::tempdir().unwrap();
    super::check_full_screen(env!("CARGO_BIN_EXE_exact-files"), dir.path())
}
