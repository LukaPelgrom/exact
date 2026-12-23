//! Load a feed over HTTP and use the search field inside its second tab.
use super::{find_window, isolated, process, until};
use exact_windows::{Display, Input, Preview};
use std::io::{BufRead, BufReader, Write};
use std::sync::mpsc;
use windows::Win32::{
    Foundation::*,
    System::{Com::*, Threading::*},
    UI::{Accessibility::*, HiDpi::*, WindowsAndMessaging::*},
};
use windows_core::{Result, BSTR};

const POSTS: &str = r#"[{"id":"a","title":"Tea"},{"id":"b","title":"Fern"}]"#;

#[test]
#[ignore = "requires a signed-in Windows session for UI Automation"]
fn seeded_runner_loads_a_feed_and_keeps_a_tabs_search_field() -> Result<()> {
    let desktop = isolated::enter()?;
    unsafe {
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        let result = exercise(desktop.as_ref());
        CoUninitialize();
        result
    }
}

unsafe fn exercise(desktop: &windows_core::HSTRING) -> Result<()> {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let (asked, requests) = mpsc::channel();
    std::thread::spawn(move || {
        for peer in listener.incoming() {
            let mut peer = peer.unwrap();
            let line = BufReader::new(&peer).lines().next().unwrap().unwrap();
            let _ = write!(
                peer,
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{POSTS}",
                POSTS.len()
            );
            let _ = asked.send(line);
        }
    });
    let source = include_str!("../feed.contract").replace("http://127.0.0.1:1", &origin);
    let plan = contract::compile(&source).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("feed.plan");
    std::fs::write(&path, plan.encode()).unwrap();
    let (process, pid) = process::start(
        desktop,
        env!("CARGO_BIN_EXE_exact-windows"),
        &format!(r#""{}""#, path.display()),
    )?;
    let window = HWND(until("the feed window", || find_window(pid)));
    let line = requests
        .recv_timeout(std::time::Duration::from_secs(10))
        .expect("the runner did not request the feed");
    assert_eq!(line, "GET /posts/latest HTTP/1.1");

    let mut client = RECT::default();
    GetClientRect(window, &mut client)?;
    let size = (client.right as u32, client.bottom as u32);
    let mut display =
        Display::with_calls(plan, Preview, size, GetDpiForWindow(window), || {}).unwrap();
    display.dispatch(Input::Expose, |f, _| Ok(f)).unwrap();
    let click = |id: &str| {
        let node = display.host.find(id).unwrap();
        let shown = display.host.presented().unwrap();
        let area = shown.controls.iter().find(|c| c.node == node).unwrap().rect;
        let scale = |at: i32, to: i32, from: u32| at * to / from as i32;
        let x = scale(area.x + area.w / 2, client.right, shown.frame.width);
        let y = scale(area.y + area.h / 2, client.bottom, shown.frame.height);
        let point = LPARAM((y << 16 | x) as isize);
        PostMessageW(Some(window), WM_LBUTTONDOWN, WPARAM(1), point).unwrap();
        PostMessageW(Some(window), WM_LBUTTONUP, WPARAM(0), point).unwrap();
    };

    let client: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)?;
    let field = || {
        FindWindowExW(
            Some(window),
            None,
            windows_core::w!("ExactField"),
            windows_core::PCWSTR::null(),
        )
        .ok()
    };
    let focus = || {
        let mut info = GUITHREADINFO {
            cbSize: size_of::<GUITHREADINFO>() as u32,
            ..Default::default()
        };
        GetGUIThreadInfo(GetWindowThreadProcessId(window, None), &mut info).unwrap();
        info.hwndFocus
    };
    let value = |hwnd: HWND| -> Result<IUIAutomationValuePattern> {
        let element = client.ElementFromHandle(hwnd)?;
        assert_eq!(element.CurrentName()?, BSTR::from("Search posts"));
        element.GetCurrentPatternAs(UIA_ValuePatternId)
    };
    assert!(field().is_none(), "the first tab has no field");
    for (before, after) in [("", "Tea"), ("Tea", "Team"), ("Team", "")] {
        let hwnd = until("the search field", || {
            click("tab-search");
            field()
        });
        let edit = value(hwnd)?;
        assert_eq!(edit.CurrentValue()?, BSTR::from(before));
        edit.SetValue(&BSTR::from(after))?;
        assert_eq!(edit.CurrentValue()?, BSTR::from(after));
        // Leave while the field has the keyboard.
        let point = LPARAM((8 << 16 | 8) as isize);
        PostMessageW(Some(hwnd), WM_LBUTTONDOWN, WPARAM(1), point)?;
        PostMessageW(Some(hwnd), WM_LBUTTONUP, WPARAM(0), point)?;
        until("keyboard focus in the field", || {
            (focus() == hwnd).then_some(())
        });
        // The window drops a click aimed at a frame it has since replaced.
        until("the field to leave with its tab", || {
            click("tab-latest");
            (!IsWindow(Some(hwnd)).as_bool()).then_some(())
        });
        until("keyboard focus in the window", || {
            (focus() == window).then_some(())
        });
        assert!(field().is_none());
    }
    // Closing with the field on screen must end the process normally.
    until("the search field", || {
        click("tab-search");
        field()
    });
    PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0))?;
    assert_eq!(WaitForSingleObject(*process.0, 8000), WAIT_OBJECT_0);
    let mut code = 1;
    GetExitCodeProcess(*process.0, &mut code)?;
    assert_eq!(code, 0);
    Ok(())
}
