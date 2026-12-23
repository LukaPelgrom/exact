//! Operate packaged programs in real windows, on a desktop that nobody sees.
#![cfg(windows)]
use exact_windows_api::{admit, describe, encode, App, Art};
use std::{
    path::Path,
    time::{Duration, Instant},
};
use windows::Win32::{
    Foundation::*,
    System::{Com::*, Threading::*},
    UI::{Accessibility::*, WindowsAndMessaging::*},
};
use windows_core::{Interface, Result, BSTR, HSTRING};

#[path = "../../tests/desktop/isolated.rs"]
mod isolated;
#[path = "../../tests/desktop/process.rs"]
mod process;

const LIMIT: Duration = Duration::from_secs(10);

fn until<T>(what: &str, mut read: impl FnMut() -> Option<T>) -> T {
    let start = Instant::now();
    loop {
        if let Some(value) = read() {
            return value;
        }
        assert!(start.elapsed() < LIMIT, "waiting for {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

struct Window {
    process: process::Process,
    hwnd: HWND,
    client: IUIAutomation,
    root: IUIAutomationElement,
}

impl Window {
    unsafe fn open(desktop: &HSTRING, program: &Path) -> Result<Self> {
        let (process, pid) = process::start(desktop, program.to_str().unwrap(), "")?;
        let hwnd = until("the app's window", || {
            let mut hwnd = None;
            loop {
                let class = windows_core::w!("ExactWindow");
                hwnd = Some(FindWindowExW(None, hwnd, class, None).ok()?);
                let mut owner = 0;
                GetWindowThreadProcessId(hwnd.unwrap(), Some(&mut owner));
                if owner == pid && IsWindowVisible(hwnd.unwrap()).as_bool() {
                    return hwnd;
                }
            }
        });
        let client: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)?;
        let root = client.ElementFromHandle(hwnd)?;
        Ok(Self {
            process,
            hwnd,
            client,
            root,
        })
    }

    unsafe fn find(&self, name: &str) -> Option<IUIAutomationElement> {
        let name = BSTR::from(name).into();
        let named = self
            .client
            .CreatePropertyCondition(UIA_NamePropertyId, &name);
        self.root
            .FindFirst(TreeScope_Descendants, &named.ok()?)
            .ok()
    }

    unsafe fn pattern<T: Interface>(&self, name: &str, id: UIA_PATTERN_ID) -> T {
        let element = until(name, || self.find(name));
        element.GetCurrentPatternAs(id).unwrap()
    }

    unsafe fn shows(&self, name: &str) {
        until(name, || self.find(name));
    }

    /// Close the window as its close button does, and expect a normal exit.
    unsafe fn close(self) -> Result<()> {
        PostMessageW(Some(self.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0))?;
        assert_eq!(WaitForSingleObject(*self.process.0, 8000), WAIT_OBJECT_0);
        let mut code = 1;
        GetExitCodeProcess(*self.process.0, &mut code)?;
        assert_eq!(code, 0);
        Ok(())
    }
}

/// Copy `program` beside a package of `source`, and run `check` against it.
fn packaged(
    program: &str,
    source: &str,
    check: unsafe fn(&HSTRING, &Path) -> Result<()>,
) -> Result<()> {
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path().join("source");
    std::fs::create_dir(&root).unwrap();
    let plan = contract::compile(source).unwrap();
    let app = App {
        id: format!("test.exact.desktop{}", std::process::id()),
        ..describe(&root, false).unwrap()
    };
    let runner = admit(&plan, &app).unwrap();
    assert!(program.contains(&runner.program()), "{runner:?}");
    let art = Art::collect(&root, &plan).unwrap();
    let copy = folder.path().join("App.exe");
    std::fs::copy(program, &copy).unwrap();
    let bytes = encode(&app, &plan, &art).unwrap();
    std::fs::write(folder.path().join("app.exact"), bytes).unwrap();
    let data = std::env::var_os("LOCALAPPDATA").unwrap();
    let kept = Path::new(&data).join("Exact").join("apps").join(&app.id);

    let desktop = isolated::enter()?;
    let result = unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        let result = check(desktop.as_ref(), &copy);
        CoUninitialize();
        result
    };
    let _ = std::fs::remove_dir_all(kept);
    result
}

#[test]
#[ignore = "requires a signed-in Windows session for UI Automation"]
fn seeded_the_smallest_program_names_its_page_and_takes_a_press() -> Result<()> {
    const PAGE: &str = r#"component App:
  state n = 0
  action more:
    n = n + 1
  view:
    column align-items="start":
      h1 "Counter"
      text `Count ${n}`
      button press=more:
        text "Add"
"#;
    unsafe fn check(desktop: &HSTRING, program: &Path) -> Result<()> {
        let window = Window::open(desktop, program)?;
        window.shows("Counter");
        window.shows("Count 0");
        let add: IUIAutomationInvokePattern = window.pattern("Add", UIA_InvokePatternId);
        add.Invoke()?;
        window.shows("Count 1");
        window.close()
    }
    packaged(env!("CARGO_BIN_EXE_exact-windows-plain"), PAGE, check)
}

#[cfg(feature = "standard")]
#[test]
#[ignore = "requires a signed-in Windows session for UI Automation"]
fn seeded_a_client_operates_every_control_and_a_setting_outlives_the_window() -> Result<()> {
    const PAGE: &str = r#"component App:
  state name = "Ada" persist
  state on = false
  state level = 20
  state size = "s"
  action rename(v: string):
    name = v
  action turn(v: bool):
    on = v
  action slide(v: number):
    level = v
  action pick(v: string):
    size = v
  view:
    column gap=8 align-items="start":
      input value=name input=rename aria-label="Name"
      text `Hello ${name}`
      input type="checkbox" checked=on change=turn aria-label="Loud"
      text `Loud ${on}`
      input type="range" min=0 max=100 step=10 value=level input=slide aria-label="Level"
      text `At ${level}`
      select value=size change=pick aria-label="Size":
        option "Small" value="s"
        option "Large" value="l"
      text `Size ${size}`
"#;
    unsafe fn check(desktop: &HSTRING, program: &Path) -> Result<()> {
        let window = Window::open(desktop, program)?;
        window.shows("Hello Ada");
        let field: IUIAutomationValuePattern = window.pattern("Name", UIA_ValuePatternId);
        assert_eq!(field.CurrentValue()?, BSTR::from("Ada"));
        field.SetValue(&BSTR::from("Grace"))?;
        window.shows("Hello Grace");
        let loud: IUIAutomationTogglePattern = window.pattern("Loud", UIA_TogglePatternId);
        assert_eq!(loud.CurrentToggleState()?, ToggleState_Off);
        loud.Toggle()?;
        window.shows("Loud true");
        let level: IUIAutomationRangeValuePattern =
            window.pattern("Level", UIA_RangeValuePatternId);
        level.SetValue(70.)?;
        window.shows("At 70");
        let size: IUIAutomationValuePattern = window.pattern("Size", UIA_ValuePatternId);
        assert_eq!(size.CurrentValue()?, BSTR::from("Small"));
        size.SetValue(&BSTR::from("Large"))?;
        window.shows("Size l");
        window.close()?;

        let window = Window::open(desktop, program)?;
        window.shows("Hello Grace");
        window.shows("At 20");
        window.close()
    }
    packaged(env!("CARGO_BIN_EXE_exact-windows-standard"), PAGE, check)
}

#[cfg(feature = "standard")]
#[test]
#[ignore = "requires a signed-in Windows session for UI Automation"]
fn seeded_a_burst_of_typing_arrives_whole_and_f4_opens_a_select() -> Result<()> {
    const PAGE: &str = r#"component App:
  state name = ""
  state size = "s"
  action rename(v: string):
    name = v
  action pick(v: string):
    size = v
  view:
    column gap=8 align-items="start":
      input value=name input=rename aria-label="Name"
      text `Typed ${name.length}`
      select value=size change=pick aria-label="Size":
        option "Small" value="s"
        option "Large" value="l"
      text `Size ${size}`
"#;
    unsafe fn check(desktop: &HSTRING, program: &Path) -> Result<()> {
        let window = Window::open(desktop, program)?;
        until("the field", || window.find("Name")).SetFocus()?;
        let editor = until("the editor", || {
            let child = FindWindowExW(Some(window.hwnd), None, None, None).ok()?;
            IsWindowVisible(child).as_bool().then_some(child)
        });
        // More than the ordinary messages that can wait for the page.
        for _ in 0..2000 {
            PostMessageW(Some(editor), WM_CHAR, WPARAM('a' as usize), LPARAM(1))?;
        }
        window.shows("Typed 2000");

        until("the select", || window.find("Size")).SetFocus()?;
        until("the editor to close", || {
            FindWindowExW(Some(window.hwnd), None, None, None)
                .is_err()
                .then_some(())
        });
        const F4: usize = 0x73;
        PostMessageW(Some(window.hwnd), WM_KEYDOWN, WPARAM(F4), LPARAM(1))?;
        let menu = until("the list", || {
            let class = windows_core::w!("#32768");
            let menu = FindWindowExW(None, None, class, None).ok()?;
            IsWindowVisible(menu).as_bool().then_some(menu)
        });
        // The first Down reaches Small and the second Large.
        for key in [0x28, 0x28, 0x0d] {
            PostMessageW(Some(menu), WM_KEYDOWN, WPARAM(key), LPARAM(1))?;
        }
        window.shows("Size l");
        window.close()
    }
    packaged(env!("CARGO_BIN_EXE_exact-windows-standard"), PAGE, check)
}
