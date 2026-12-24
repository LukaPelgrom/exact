//! Exercise the real executable. Only address the window owned by this child.
use exact_windows::{Display, Frame, Input, Program};
use std::{
    path::PathBuf,
    process::{Child, Command},
    ptr::{null, null_mut},
    time::{Duration, Instant},
};
use windows_sys::{
    core::w,
    Win32::{
        Foundation::{HWND, POINT, RECT},
        Graphics::Gdi::*,
        UI::{HiDpi::*, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
};

#[cfg(all(feature = "reads", feature = "fields"))]
mod feed;
#[cfg(feature = "files")]
mod files;
#[cfg(feature = "global-shortcuts")]
mod hotkey;
#[cfg(any(
    feature = "player",
    feature = "files",
    feature = "global-shortcuts",
    all(feature = "reads", feature = "fields")
))]
mod isolated;
#[cfg(feature = "player")]
mod player;
#[cfg(any(
    feature = "player",
    feature = "files",
    all(feature = "reads", feature = "fields")
))]
mod process;

#[cfg(feature = "shortcut-menu")]
#[path = "../../src/win32/menu.rs"]
mod menu;

#[test]
fn seeded_rejected_window_releases_its_class_for_the_next_tally() {
    unsafe extern "system" fn refuse(_: HWND, _: u32, _: usize, _: isize) -> isize {
        0 // Reject WM_NCCREATE.
    }

    let plan = contract::compile(include_str!("../tally.contract")).unwrap();
    let name = w!("TallyWindow");
    let title = w!("Visitors");
    let size = (512, 384);
    unsafe {
        // Choose a different context from the preview's per-monitor v2.
        let dpi = DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE;
        let previous = SetThreadDpiAwarenessContext(dpi);
        assert!(!previous.is_null());
        let rejected = exact_windows::with_window_class(Some(refuse), name, title, 0, size, |_| {
            panic!("refused window entered the pump")
        });
        let error = rejected.unwrap_err();
        assert!(error.contains("CreateWindowExW"), "{error}");
        assert!(!error.contains("(os error 0)"), "{error}");
        let mut window = null_mut();
        let show = |hwnd| {
            window = hwnd;
            assert_ne!(
                AreDpiAwarenessContextsEqual(dpi, GetWindowDpiAwarenessContext(hwnd)),
                0
            );
            let mut text = [0; 32];
            let len = GetClassNameW(hwnd, text.as_mut_ptr(), text.len() as i32);
            assert_eq!(
                String::from_utf16_lossy(&text[..len as usize]),
                "TallyWindow"
            );
            let len = GetWindowTextW(hwnd, text.as_mut_ptr(), text.len() as i32);
            assert_eq!(String::from_utf16_lossy(&text[..len as usize]), "Visitors");
            let mut rect = RECT::default();
            assert_ne!(GetWindowRect(hwnd, &mut rect), 0);
            assert_eq!((rect.right - rect.left, rect.bottom - rect.top), size);
            assert_ne!(GetClientRect(hwnd, &mut rect), 0);
            let pixels = exact_windows::client_size(hwnd).unwrap();
            assert_eq!(pixels, (rect.right as u32, rect.bottom as u32));
            let display = reference(&plan.encode(), "/", pixels, GetDpiForWindow(hwnd));
            assert_eq!(display.host.text("total").as_deref(), Some("Total: 0"));
            Err("pump stopped".to_owned())
        };
        let result =
            exact_windows::with_window_class(Some(DefWindowProcW), name, title, 0, size, show);
        assert!(!SetThreadDpiAwarenessContext(previous).is_null());
        assert_eq!(result.unwrap_err(), "pump stopped");
        assert_eq!(IsWindow(window), 0);
        exact_windows::with_window_class(Some(DefWindowProcW), name, title, 0, size, |_| Ok(()))
            .expect("the class must be reusable after a pump error");
    }
}

#[cfg(feature = "file-picker")]
#[test]
fn seeded_picker_teardown_keeps_the_startup_apartment_until_window_exit() {
    use windows::Win32::System::Com::*;
    std::thread::spawn(|| unsafe {
        exact_windows::run_desktop("Open", || {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap();
            let picker = CoGetContextToken().unwrap();
            CoUninitialize();
            assert_eq!(CoGetContextToken().unwrap(), picker);
            Ok(())
        })
        .unwrap();
        CoInitializeEx(None, COINIT_MULTITHREADED).ok().unwrap();
        CoUninitialize();
    })
    .join()
    .unwrap();
}

#[cfg(feature = "shortcut-menu")]
#[test]
fn seeded_native_menu_preserves_literal_names_and_disabled_commands() {
    let rows = [("A & B".to_owned(), false), ("お茶".to_owned(), true)];
    let menu = menu::Popup::build(&rows).unwrap();
    unsafe {
        let raw = menu.0;
        assert_eq!(GetMenuItemCount(raw), 2);
        assert_eq!(GetMenuItemID(raw, 0), 1);
        assert_ne!(GetMenuState(raw, 0, MF_BYPOSITION) & MF_GRAYED, 0);
        assert_eq!(GetMenuState(raw, 1, MF_BYPOSITION) & MF_GRAYED, 0);
        for (index, expected) in ["A && B", "お茶"].iter().enumerate() {
            let mut buf = [0u16; 32];
            let len = GetMenuStringW(raw, index as u32, buf.as_mut_ptr(), 32, MF_BYPOSITION);
            assert_eq!(&String::from_utf16(&buf[..len as usize]).unwrap(), expected);
        }
        drop(menu);
        assert_eq!(IsMenu(raw), 0);
    }
}

struct App {
    process: Child,
    plan: PathBuf,
}

impl Drop for App {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
        let _ = std::fs::remove_file(&self.plan);
    }
}

fn until<T>(what: &str, mut read: impl FnMut() -> Option<T>) -> T {
    let start = Instant::now();
    loop {
        if let Some(value) = read() {
            return value;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "waiting for {what}"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

unsafe fn find_window(pid: u32) -> Option<HWND> {
    let mut hwnd = null_mut();
    loop {
        hwnd = FindWindowExW(null_mut(), hwnd, w!("ExactWindow"), null());
        if hwnd.is_null() {
            return None;
        }
        let mut owner = 0;
        GetWindowThreadProcessId(hwnd, &mut owner);
        if owner == pid && IsWindowVisible(hwnd) != 0 {
            return Some(hwnd);
        }
    }
}

#[cfg(any(feature = "player", feature = "files"))]
fn check_full_screen(exe: &str, argument: &std::path::Path) -> windows_core::Result<()> {
    use windows::Win32::{Foundation::WAIT_OBJECT_0, System::Threading::WaitForSingleObject};
    let desktop = isolated::enter()?;
    unsafe {
        let (process, pid) = process::start(
            desktop.as_ref(),
            exe,
            &format!(r#""{}""#, argument.display()),
        )?;
        let window = until("visible app window", || find_window(pid));
        let bounds = |r: RECT| [r.left, r.top, r.right, r.bottom];
        let frame = || {
            let mut rect = RECT::default();
            assert_ne!(GetWindowRect(window, &mut rect), 0);
            let style = GetWindowLongW(window, GWL_STYLE) as u32;
            (bounds(rect), style & WS_OVERLAPPEDWINDOW, IsZoomed(window))
        };
        let mut monitor = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let screen = MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST);
        assert_ne!(GetMonitorInfoW(screen, &mut monitor), 0);
        let send = |msg, key, data| {
            let mut answer = 0;
            assert_ne!(
                SendMessageTimeoutW(window, msg, key, data, SMTO_ABORTIFHUNG, 5000, &mut answer),
                0
            );
        };
        let normal = frame();
        for exit in [VK_ESCAPE, VK_F11] {
            let before = frame();
            assert_eq!(before.1, WS_OVERLAPPEDWINDOW);
            send(WM_KEYDOWN, VK_F11 as usize, 1);
            let full = frame();
            assert_eq!(full.1, 0);
            assert_eq!(full.0, bounds(monitor.rcMonitor));
            send(WM_KEYDOWN, VK_F11 as usize, 1 | (1 << 30));
            assert_eq!(frame(), full);
            send(WM_KEYDOWN, exit as usize, 1);
            assert_eq!(frame(), before);
            if exit == VK_ESCAPE {
                send(WM_SYSCOMMAND, SC_MAXIMIZE as usize, 0);
                assert_ne!(IsZoomed(window), 0);
            }
        }
        send(WM_SYSCOMMAND, SC_RESTORE as usize, 0);
        assert_eq!(frame(), normal);
        assert_ne!(PostMessageW(window, WM_CLOSE, 0, 0), 0);
        assert_eq!(WaitForSingleObject(*process.0, 8000), WAIT_OBJECT_0);
    }
    Ok(())
}

// Sample near the centre of the source pixel in the stretched bitmap.
fn physical(v: i32, pixels: i32, units: i32) -> i32 {
    (2 * v + 1) * pixels / (2 * units)
}

// A native glyph may differ by a few levels between the hardware and
// software rasterizers. Samples from two states must distinguish them.
fn tolerance() -> u8 {
    if cfg!(all(feature = "directwrite", feature = "quads")) {
        12
    } else {
        0
    }
}

fn difference(a: u32, b: u32) -> u8 {
    a.to_le_bytes()
        .into_iter()
        .zip(b.to_le_bytes())
        .map(|(a, b)| a.abs_diff(b))
        .max()
        .unwrap()
}

fn expect(hwnd: HWND, client: RECT, frame: &Frame, samples: &[usize], what: &str) {
    assert!(!samples.is_empty());
    until(what, || unsafe {
        // A DirectComposition target has no redirected GDI bitmap.
        // Sample the visible client as a single frame, including its edges.
        let mut at = POINT::default();
        assert_ne!(ClientToScreen(hwnd, &mut at), 0);
        if WindowFromPoint(at) != hwnd
            || WindowFromPoint(POINT {
                x: at.x + client.right / 2,
                y: at.y + client.bottom - 1,
            }) != hwnd
        {
            return None;
        }
        let screen = GetDC(null_mut());
        assert!(!screen.is_null());
        let dc = CreateCompatibleDC(screen);
        let bitmap = CreateCompatibleBitmap(screen, client.right, client.bottom);
        let old = SelectObject(dc, bitmap);
        let copied = BitBlt(
            dc,
            0,
            0,
            client.right,
            client.bottom,
            screen,
            at.x,
            at.y,
            SRCCOPY,
        );
        ReleaseDC(null_mut(), screen);
        let matched = copied != 0
            && samples.iter().all(|&i| {
                let width = frame.width as i32;
                let x = physical(i as i32 % width, client.right, width);
                let y = physical(i as i32 / width, client.bottom, frame.height as i32);
                let actual = GetPixel(dc, x, y);
                let expected = frame.pixels[i].swap_bytes() >> 8;
                difference(actual, expected) <= tolerance()
            });
        SelectObject(dc, old);
        DeleteObject(bitmap);
        DeleteDC(dc);
        matched.then_some(())
    });
}

enum Drive {
    Hello,
    Routes,
    Fills,
    Posted,
    System,
}

fn send(hwnd: HWND, events: &[INPUT]) {
    unsafe {
        if events[0].r#type == INPUT_KEYBOARD {
            assert_eq!(GetForegroundWindow(), hwnd, "the test window lost focus");
        } else {
            let mut info = GUITHREADINFO {
                cbSize: size_of::<GUITHREADINFO>() as u32,
                ..Default::default()
            };
            assert_ne!(GetGUIThreadInfo(0, &mut info), 0);
            assert!(info.hwndCapture.is_null(), "another window owns capture");
        }
        for key in [VK_MENU, VK_SHIFT, VK_CONTROL, VK_LWIN, VK_RWIN, VK_LBUTTON] {
            assert!(GetAsyncKeyState(key as i32) >= 0, "key already held");
        }
        let count = events.len() as u32;
        assert_eq!(
            SendInput(count, events.as_ptr(), size_of::<INPUT>() as i32),
            count
        );
    }
}

fn click(hwnd: HWND, mut at: POINT) {
    let mouse = |flags| INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dwFlags: flags,
                ..Default::default()
            },
        },
    };
    unsafe {
        // Let the system click activate the child. A process launched
        // in the background cannot reliably claim keyboard focus.
        assert_ne!(
            SetWindowPos(
                hwnd,
                HWND_TOPMOST,
                16,
                16,
                0,
                0,
                SWP_NOSIZE | SWP_NOACTIVATE
            ),
            0
        );
        assert_ne!(ClientToScreen(hwnd, &mut at), 0);
        until("the test window at the click location", || {
            (WindowFromPoint(at) == hwnd).then_some(())
        });
        let mut before = POINT::default();
        assert_ne!(GetCursorPos(&mut before), 0);
        assert_ne!(SetCursorPos(at.x, at.y), 0);
        let mut actual = POINT::default();
        assert_ne!(GetCursorPos(&mut actual), 0);
        assert_eq!((actual.x, actual.y), (at.x, at.y));
        assert_eq!(WindowFromPoint(actual), hwnd);
        send(
            hwnd,
            &[mouse(MOUSEEVENTF_LEFTDOWN), mouse(MOUSEEVENTF_LEFTUP)],
        );
        until("click activated the test window", || {
            (GetForegroundWindow() == hwnd).then_some(())
        });
        if GetCursorPos(&mut actual) != 0 && (actual.x, actual.y) == (at.x, at.y) {
            SetCursorPos(before.x, before.y);
        }
    }
}

fn key(hwnd: HWND, code: u16) {
    let press = |flags| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: code,
                dwFlags: flags,
                ..Default::default()
            },
        },
    };
    send(hwnd, &[press(0), press(KEYEVENTF_KEYUP)]);
}

fn reference(bytes: &[u8], route: &str, pixels: (u32, u32), dpi: u32) -> Display {
    let program = Program::decode(bytes, route).unwrap();
    #[cfg(feature = "directwrite")]
    let program = program.with_directwrite();
    let mut display = Display::open(&program, pixels, dpi, || {}).unwrap();
    display
        .dispatch(Input::Expose, |frame, _| Ok(frame))
        .unwrap();
    display
}

fn activate(display: &mut Display, at: POINT) {
    for input in [Input::Down(at.x, at.y), Input::Up(at.x, at.y)] {
        display.dispatch(input, |frame, _| Ok(frame)).unwrap();
    }
}

#[test]
fn seeded_desktop_reference_uses_the_executables_text_and_scale() {
    let plan = contract::compile(include_str!("../labels.contract")).unwrap();
    let mut display = reference(&plan.encode(), "/", (960, 720), 144);
    let first = display.host.presented().unwrap();
    let frame = &first.frame;
    let native = cfg!(feature = "directwrite");
    assert_eq!(
        (frame.width, frame.height),
        if native { (960, 720) } else { (640, 480) }
    );
    assert_eq!(
        frame.pixels.iter().any(|&p| {
            let [_, r, g, b] = p.to_be_bytes();
            r != g || g != b
        }),
        native
    );
    let button = first.controls[0].rect;
    activate(
        &mut display,
        POINT {
            x: physical(button.x + 8, 960, 640),
            y: physical(button.y + 8, 720, 480),
        },
    );
    assert_eq!(display.host.text("status").as_deref(), Some("أهلاً وسهلاً"));
}

fn run(source: &str, drive: Drive) {
    let plan = contract::compile(source).unwrap();
    let path = std::env::temp_dir().join(format!(
        "exact-{}-{:?}-試験.plan",
        std::process::id(),
        std::thread::current().id()
    ));
    let bytes = plan.encode();
    std::fs::write(&path, &bytes).unwrap();
    let route = matches!(drive, Drive::Routes).then_some("/items/a");
    let mut app = App {
        process: Command::new(env!("CARGO_BIN_EXE_exact-windows"))
            .arg(&path)
            .args(route)
            .spawn()
            .unwrap(),
        plan: path,
    };
    let hwnd = until("visible Exact window", || unsafe {
        assert!(
            app.process.try_wait().unwrap().is_none(),
            "host exited early"
        );
        find_window(app.process.id())
    });
    let caption = |expected: &str| {
        until(expected, || {
            let mut text = [0; 64];
            let len = unsafe { GetWindowTextW(hwnd, text.as_mut_ptr(), text.len() as i32) };
            (String::from_utf16_lossy(&text[..len as usize]) == expected).then_some(())
        })
    };
    if matches!(drive, Drive::Posted) {
        caption("来場者 0");
    }
    unsafe {
        assert_ne!(
            SetWindowPos(
                hwnd,
                HWND_TOPMOST,
                16,
                16,
                0,
                0,
                SWP_NOSIZE | SWP_NOACTIVATE
            ),
            0
        );
    }
    let dpi = unsafe { GetDpiForWindow(hwnd) } as i32;
    assert!(dpi > 0);
    let mut rect = RECT::default();
    assert_ne!(unsafe { GetClientRect(hwnd, &mut rect) }, 0);
    let pixels = |units: f64| (units * dpi as f64 / 96.).round() as i32;
    assert_eq!((rect.right, rect.bottom), (pixels(640.), pixels(480.)));
    let mut display = reference(
        &bytes,
        route.unwrap_or("/"),
        (rect.right as u32, rect.bottom as u32),
        dpi as u32,
    );
    let host = &display.host;
    if matches!(drive, Drive::Fills) {
        let mut commands = Vec::new();
        let staged = host.stage_layers::<true>(Vec::new(), &mut commands, |_| Default::default());
        assert!(!commands.is_empty() && staged.frame.pixels.is_empty());
    }
    let shown = host.presented().unwrap();
    let initial = &shown.frame;
    let ink = initial
        .pixels
        .iter()
        .position(|&p| difference(p, 0xffffffff) > 2 * tolerance())
        .unwrap();
    expect(
        hwnd,
        rect,
        initial,
        // The desktop can clip the bottom corners of the window.
        &[
            ink,
            initial.pixels.len() - initial.width as usize / 2,
            initial.pixels.len() / 2 - 1,
        ],
        "first frame",
    );
    let post = |message, key, point| {
        assert_ne!(unsafe { PostMessageW(hwnd, message, key, point) }, 0);
    };
    if matches!(drive, Drive::Posted) {
        // A cancelled shutdown must leave the same window interactive.
        unsafe {
            let mut answer = 0;
            let replied = SendMessageTimeoutW(
                hwnd,
                WM_QUERYENDSESSION,
                0,
                ENDSESSION_CLOSEAPP as isize,
                SMTO_ABORTIFHUNG,
                2000,
                &mut answer,
            );
            assert_ne!(replied, 0);
            assert_ne!(answer, 0);
        }
        post(WM_ENDSESSION, 0, ENDSESSION_CLOSEAPP as isize);
    }
    if !matches!(drive, Drive::Hello) {
        let button = if route.is_some() {
            let id = host.find("about-link").unwrap();
            shown.controls.iter().find(|c| c.node == id).unwrap().rect
        } else {
            shown.controls[0].rect
        };
        let (x, y) = (button.x + button.w / 2, button.y + button.h / 2);
        let initial = initial.clone();
        let at = POINT {
            x: physical(x, rect.right, 640),
            y: physical(y, rect.bottom, 480),
        };
        activate(&mut display, at);
        let host = &display.host;
        if route.is_some() {
            assert_eq!(host.url(), "/about");
        } else if !matches!(drive, Drive::Fills) {
            assert_eq!(host.text("total").as_deref(), Some("Total: 1"));
        }
        let added = &host.presented().unwrap().frame;
        let changed: Vec<_> = (0..added.pixels.len())
            .filter(|&i| difference(added.pixels[i], initial.pixels[i]) > 2 * tolerance())
            .collect();
        expect(hwnd, rect, &initial, &changed, "before activation");
        if matches!(drive, Drive::System) {
            click(hwnd, at);
        } else {
            let point = (at.y << 16 | at.x) as isize;
            post(WM_LBUTTONDOWN, 1, point);
            post(WM_LBUTTONUP, 0, point);
        }
        expect(hwnd, rect, added, &changed, "after activation");
        if matches!(drive, Drive::Posted) {
            caption("来場者 1");
        }
        unsafe {
            let mut info = GUITHREADINFO {
                cbSize: size_of::<GUITHREADINFO>() as u32,
                ..Default::default()
            };
            assert_ne!(
                GetGUIThreadInfo(GetWindowThreadProcessId(hwnd, null_mut()), &mut info),
                0
            );
            assert!(info.hwndCapture.is_null(), "lost capture release");
        }
        let keys: &[u16] = if matches!(drive, Drive::Fills) {
            let point = (at.y << 16 | at.x) as isize;
            post(WM_LBUTTONDOWN, 1, point);
            post(WM_LBUTTONUP, 0, point);
            &[]
        } else if route.is_some() {
            &[VK_BROWSER_BACK]
        } else {
            &[VK_TAB, VK_RETURN]
        };
        for &code in keys {
            if matches!(drive, Drive::System) {
                key(hwnd, code);
            } else {
                post(WM_KEYDOWN, code as usize, 1);
            }
        }
        expect(hwnd, rect, &initial, &changed, "return to initial state");
        if matches!(drive, Drive::Posted) {
            caption("来場者 0");
        }
    }
    post(WM_CLOSE, 0, 0);
    let status = until("clean shutdown", || app.process.try_wait().unwrap());
    assert!(status.success(), "{status}");
}

#[test]
#[ignore = "requires an interactive Windows desktop"]
fn presented_hello_and_tally() {
    unsafe {
        assert!(
            !SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2).is_null()
        );
    }
    run(
        include_str!("../../../../apps/hello/app.contract"),
        Drive::Hello,
    );
    run(&super::tally_with(super::TITLE), Drive::Posted);
    run(
        r##"component App:
  state on = false
  action toggle():
    on = !on
  view:
    button(aria-label="Toggle", width=80, height=64, press=toggle):
      box(width=80, height=64, background-color=(on ? "#553377" : "#225544"))
"##,
        Drive::Fills,
    );
    run(
        include_str!("../../../../apps/web-fixture/routes/links/app.contract"),
        Drive::Routes,
    );
}

#[test]
#[ignore = "requires exclusive use of an unlocked Windows desktop for SendInput"]
fn system_input_and_capture() {
    unsafe {
        assert!(
            !SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2).is_null()
        );
    }
    run(include_str!("../tally.contract"), Drive::System);
}
