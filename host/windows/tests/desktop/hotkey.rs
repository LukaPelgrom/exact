use super::isolated;

use exact_windows::{run_with_calls, Answer, Calls, Sources};
use std::time::{Duration, Instant};
use windows::Win32::{
    System::{
        Com::*,
        StationsAndDesktops::*,
        Threading::{GetCurrentProcessId, GetCurrentThreadId},
        Variant::VARIANT,
    },
    UI::Accessibility::*,
};
use windows_sys::{
    core::w,
    Win32::{
        Foundation::HWND,
        UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
};

struct App<const MODIFIED: bool, const GRANTED: bool>;

impl<const M: bool, const G: bool> Calls for App<M, G> {
    fn call(&mut self, _: &str, _: &[exact_plan::Value], _: Answer) {
        unreachable!()
    }
}

impl<const M: bool, const G: bool> Sources for App<M, G> {
    const NAMES: &'static [&'static str] = &[];
    const COMMAND_BUTTONS: bool = true;
    const MANIFEST: Option<&'static str> = if G {
        Some(r#"{"grants":["device.global-shortcuts"]}"#)
    } else {
        None
    };
    const GLOBAL_SHORTCUT: Option<&'static str> = Some(if M {
        "Control+Shift+PrintScreen"
    } else {
        "PrintScreen"
    });
}

fn run<const M: bool, const G: bool>() -> Result<(), String> {
    // Each registration must pick its own name. The other one would add 100.
    let (key, other) = if M {
        ("Control+Shift+PrintScreen", "PrintScreen")
    } else {
        ("PrintScreen", "Control+Shift+PrintScreen")
    };
    let source = format!(
        r#"component App:
  state count = 0
  action add:
    count = count + 1
  action step:
    count = count + 10
  action wrong:
    count = count + 100
  view:
    column:
      head title=`Count ${{count}}`
      button "Add" press=add aria-keyshortcuts="{key} F7" disabled=(count == 11)
      button "Wrong" press=wrong aria-keyshortcuts="{other}"
      button "Step" press=step aria-keyshortcuts="F5"
      if count == 21:
        button "Other" press=add aria-keyshortcuts="{key}"
"#
    );
    run_with_calls(contract::compile(&source).unwrap(), App::<M, G>)
}

#[track_caller]
fn wait<T>(mut check: impl FnMut() -> Option<T>) -> T {
    let until = Instant::now() + Duration::from_secs(15);
    loop {
        if let Some(value) = check() {
            return value;
        }
        assert!(Instant::now() < until, "private window did not settle");
        std::thread::sleep(Duration::from_millis(50));
    }
}

const MODIFIERS: u32 = MOD_CONTROL | MOD_SHIFT;

/// This process's window with `title`, never another Exact window.
unsafe fn titled(title: *const u16) -> Option<HWND> {
    let mut hwnd = std::ptr::null_mut();
    loop {
        hwnd = FindWindowExW(std::ptr::null_mut(), hwnd, w!("ExactWindow"), title);
        if hwnd.is_null() {
            return None;
        }
        let mut owner = 0;
        GetWindowThreadProcessId(hwnd, &mut owner);
        if owner == GetCurrentProcessId() {
            return Some(hwnd);
        }
    }
}

/// Wait until the window's title shows `expected`.
#[track_caller]
unsafe fn shown(hwnd: HWND, expected: &str) {
    let until = Instant::now() + Duration::from_secs(15);
    loop {
        let mut text = [0; 32];
        let n = GetWindowTextW(hwnd, text.as_mut_ptr(), text.len() as i32) as usize;
        let title = String::from_utf16_lossy(&text[..n]);
        if title == expected {
            return;
        }
        assert!(Instant::now() < until, "expected {expected}, found {title}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

unsafe fn reserve(modifiers: u32) -> bool {
    RegisterHotKey(std::ptr::null_mut(), 2, modifiers, VK_SNAPSHOT.into()) != 0
}

unsafe fn release() {
    assert_ne!(UnregisterHotKey(std::ptr::null_mut(), 2), 0);
}

fn launch<const M: bool, const G: bool>() -> std::thread::JoinHandle<Result<(), String>> {
    unsafe {
        let owner = GetCurrentThreadId();
        std::thread::spawn(move || {
            SetThreadDesktop(GetThreadDesktop(owner).unwrap()).unwrap();
            run::<M, G>()
        })
    }
}

fn refusal<const M: bool, const G: bool>() -> String {
    let worker = launch::<M, G>();
    wait(|| worker.is_finished().then_some(()));
    worker.join().unwrap().unwrap_err()
}

fn background<const MODIFIED: bool>() {
    let modifiers = if MODIFIED { MODIFIERS } else { 0 };
    let worker = launch::<MODIFIED, true>();
    unsafe {
        let hwnd = wait(|| titled(w!("Count 0")));
        assert!(!reserve(modifiers), "the window holds its chord");
        ShowWindowAsync(hwnd, SW_HIDE);
        wait(|| (IsWindowVisible(hwnd) == 0 && GetForegroundWindow() != hwnd).then_some(()));
        let chord = (VK_SNAPSHOT as isize) << 16 | modifiers as isize;
        let post = |msg, id, key| assert_ne!(PostMessageW(hwnd, msg, id, key), 0);
        post(WM_HOTKEY, 2, chord);
        post(WM_HOTKEY, 1, chord | MOD_ALT as isize);
        // The next ordinary shortcut is a barrier for both rejected messages.
        post(WM_KEYDOWN, VK_F5.into(), 0);
        shown(hwnd, "Count 10");
        post(WM_HOTKEY, 1, chord);
        shown(hwnd, "Count 11");
        post(WM_HOTKEY, 1, chord);
        post(WM_KEYDOWN, VK_F5.into(), 0);
        shown(hwnd, "Count 21");
        post(WM_HOTKEY, 1, chord);
        post(WM_KEYDOWN, VK_F5.into(), 0);
        shown(hwnd, "Count 31");
        // A modal dialog disables its owner. The key must not reach past it.
        // F5 still counts, because a posted key message skips that check.
        EnableWindow(hwnd, 0);
        post(WM_HOTKEY, 1, chord);
        post(WM_KEYDOWN, VK_F5.into(), 0);
        shown(hwnd, "Count 41");
        EnableWindow(hwnd, 1);
        assert_eq!(IsWindowVisible(hwnd), 0);
        post(WM_CLOSE, 0, 0);
        wait(|| worker.is_finished().then_some(()));
        worker.join().unwrap().unwrap();
        assert!(reserve(modifiers), "a closed window frees its chord");
        release();
    }
}

#[test]
#[ignore = "requires a Windows session for private desktop hotkey registration"]
fn seeded_global_print_screen_belongs_to_one_background_window() {
    let _desktop = isolated::enter().unwrap();
    let missing = refusal::<false, false>();
    assert!(missing.contains("device.global-shortcuts"), "{missing}");
    use windows_sys::Win32::System::Registry::*;
    let mut enabled = 1u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Control Panel\\Keyboard"),
            w!("PrintScreenKeyForSnippingEnabled"),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            (&raw mut enabled).cast(),
            &mut 4,
        )
    };
    if status == 0 && enabled == 0 {
        background::<false>();
    } else {
        let reserved = refusal::<false, true>();
        assert!(reserved.contains("screen capture"), "{reserved}");
    }
    background::<true>();
    unsafe {
        assert!(reserve(MODIFIERS));
        let conflict = refusal::<true, true>();
        release();
        assert!(conflict.contains("Control+Shift+PrintScreen"), "{conflict}");
    }
}

#[windows_core::implement(IUIAutomationPropertyChangedEventHandler)]
struct Enabled(std::sync::mpsc::Sender<bool>);

impl IUIAutomationPropertyChangedEventHandler_Impl for Enabled_Impl {
    fn HandlePropertyChangedEvent(
        &self,
        _: windows_core::Ref<IUIAutomationElement>,
        _: UIA_PROPERTY_ID,
        value: &VARIANT,
    ) -> windows_core::Result<()> {
        let _ = self.0.send(bool::try_from(value)?);
        Ok(())
    }
}

/// The shortcut already watches the buttons when a reader arrives.
#[test]
#[ignore = "requires a signed-in Windows session for UI Automation"]
fn seeded_a_reader_hears_the_first_change_in_a_window_with_a_shortcut() {
    let _desktop = isolated::enter().unwrap();
    let worker = launch::<true, true>();
    unsafe {
        let hwnd = wait(|| titled(w!("Count 0")));
        assert_ne!(PostMessageW(hwnd, WM_KEYDOWN, VK_F5.into(), 0), 0);
        shown(hwnd, "Count 10");
        CoInitializeEx(None, COINIT_MULTITHREADED).ok().unwrap();
        let client: IUIAutomation =
            CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).unwrap();
        let window = windows::Win32::Foundation::HWND(hwnd);
        let root = client.ElementFromHandle(window).unwrap();
        let name = windows_core::BSTR::from("Add").into();
        let named = client.CreatePropertyCondition(UIA_NamePropertyId, &name);
        let named = named.unwrap();
        let add = wait(|| root.FindFirst(TreeScope_Children, &named).ok());
        let (tx, changes) = std::sync::mpsc::channel();
        let handler: IUIAutomationPropertyChangedEventHandler = Enabled(tx).into();
        client
            .AddPropertyChangedEventHandlerNativeArray(
                &add,
                TreeScope_Element,
                None,
                &handler,
                &[UIA_IsEnabledPropertyId],
            )
            .unwrap();
        let chord = (VK_SNAPSHOT as isize) << 16 | MODIFIERS as isize;
        assert_ne!(PostMessageW(hwnd, WM_HOTKEY, 1, chord), 0);
        shown(hwnd, "Count 11");
        let change = changes.recv_timeout(Duration::from_secs(8));
        client
            .RemovePropertyChangedEventHandler(&add, &handler)
            .unwrap();
        PostMessageW(hwnd, WM_CLOSE, 0, 0);
        worker.join().unwrap().unwrap();
        assert_eq!(change, Ok(false));
        drop((add, root, client));
        CoUninitialize();
    }
}

unsafe fn send(vk: u16, flags: u32) {
    let input = INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                dwFlags: flags,
                ..Default::default()
            },
        },
    };
    assert_eq!(SendInput(1, &input, std::mem::size_of::<INPUT>() as i32), 1);
}

/// Releases the keys even when the test fails.
struct Keys;

impl Drop for Keys {
    fn drop(&mut self) {
        for vk in [VK_SNAPSHOT, VK_SHIFT, VK_CONTROL] {
            unsafe { send(vk, KEYEVENTF_KEYUP) };
        }
    }
}

#[test]
#[ignore = "requires a signed-in, unlocked desktop and sends Control+Shift+PrintScreen"]
fn seeded_a_held_global_chord_runs_its_command_once_behind_other_windows() {
    let worker = launch::<true, true>();
    unsafe {
        let hwnd = wait(|| titled(w!("Count 0")));
        ShowWindowAsync(hwnd, SW_HIDE);
        wait(|| (IsWindowVisible(hwnd) == 0 && GetForegroundWindow() != hwnd).then_some(()));
        assert_ne!(
            RegisterHotKey(std::ptr::null_mut(), 3, MODIFIERS, VK_F24.into()),
            0
        );
        let keys = Keys;
        for vk in [VK_CONTROL, VK_SHIFT, VK_SNAPSHOT] {
            send(vk, 0);
        }
        shown(hwnd, "Count 1");
        // A second down without an up is a held key. Windows handles input in
        // order, so F24 arriving here proves any repeat is already posted.
        send(VK_SNAPSHOT, 0);
        send(VK_F24, 0);
        send(VK_F24, KEYEVENTF_KEYUP);
        let mut barrier = MSG::default();
        wait(|| {
            let found = PeekMessageW(&mut barrier, std::ptr::null_mut(), WM_HOTKEY, WM_HOTKEY, 1);
            (found != 0).then_some(())
        });
        UnregisterHotKey(std::ptr::null_mut(), 3);
        drop(keys);
        assert_ne!(PostMessageW(hwnd, WM_KEYDOWN, VK_F5.into(), 0), 0);
        shown(hwnd, "Count 11");
        PostMessageW(hwnd, WM_CLOSE, 0, 0);
        worker.join().unwrap().unwrap();
    }
}
