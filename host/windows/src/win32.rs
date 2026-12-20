//! The window thread owns the STA and posts input, including during native
//! move and resize loops. It neither calls the engine nor borrows its state.
use crate::{Animation, Display, Frame, Held, Input, Message, Program, Quad, Targets, TextLayer};
use exact_plan::Plan;
use std::{
    ptr::{null, null_mut},
    sync::mpsc::{self, RecvTimeoutError, TrySendError},
    thread,
    time::{Duration, Instant},
};
use windows_sys::{
    core::w,
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::{LibraryLoader::GetModuleHandleW, Ole::*},
        UI::{HiDpi::*, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
};

#[cfg(feature = "shortcut-menu")]
mod menu;
#[cfg(feature = "shortcut-menu")]
pub(crate) mod shortcut;

#[cfg(feature = "fields")]
pub(crate) mod entry;
#[cfg(feature = "system-theme")]
mod theme;

const STOPPED: u32 = WM_APP + 1;
const CAPTION: u32 = WM_APP + 4;
#[cfg(feature = "copy-text")]
const WRITE: u32 = WM_APP + 2;
#[cfg(feature = "copy-text")]
pub(crate) mod copies;
#[cfg(feature = "folder-drop")]
mod incoming;
#[cfg(feature = "player")]
pub(super) mod playback;
#[cfg(feature = "text-export")]
pub(crate) mod save;
#[cfg(feature = "player")]
mod transport;
const INITIAL: (i32, i32) = (640, 480);

fn error(operation: &str) -> String {
    format!("{operation}: {}", std::io::Error::last_os_error())
}

#[cfg(feature = "warp")]
mod composition;
#[cfg(feature = "quads")]
mod quads;
#[cfg(feature = "warp")]
mod retained;

#[cfg(feature = "warp")]
mod alarm;
#[cfg(feature = "warp")]
use alarm::{channel, Receiver, Sender};
#[cfg(not(feature = "warp"))]
use mpsc::{sync_channel as channel, Receiver, SyncSender as Sender};

struct App<C: crate::Sources> {
    calls: C,
    program: Program,
    animation: Option<Animation<C>>,
}

pub fn run(plan: Plan) -> Result<(), String> {
    run_program(Program::admit(plan, "/")?)
}

pub fn run_program(program: Program) -> Result<(), String> {
    #[cfg(feature = "directwrite")]
    let program = program.with_directwrite();
    launch(App {
        program,
        calls: (),
        animation: None,
    })
}

/// Launch the plan built into a product with the provider for this window.
pub fn run_with_calls<C: crate::Sources>(plan: Plan, calls: C) -> Result<(), String> {
    let program = Program::checked(plan, "/", &calls)?;
    #[cfg(feature = "directwrite")]
    let program = program.with_directwrite();
    launch(App {
        program,
        calls,
        animation: None,
    })
}

#[cfg(feature = "quads")]
pub fn run_animated(plan: Plan, animation: Animation) -> Result<(), String> {
    launch(App {
        program: Program::admit(plan, "/")?,
        calls: (),
        animation: Some(animation),
    })
}

fn launch<C: crate::Sources>(app: App<C>) -> Result<(), String> {
    let style = if cfg!(feature = "warp") {
        WS_EX_NOREDIRECTIONBITMAP
    } else {
        0
    };
    unsafe { window(Some(procedure), style, |hwnd| pump(hwnd, app)) }
}

/// Run one window on an OLE STA.
///
/// # Safety
/// Supply a window procedure that handles callbacks from creation through
/// destruction, including messages before the pump starts. It must never
/// unwind across the Win32 boundary.
pub unsafe fn with_window(
    proc: WNDPROC,
    pump: impl FnOnce(HWND) -> Result<(), String>,
) -> Result<(), String> {
    window(proc, 0, pump)
}

unsafe fn window(
    proc: WNDPROC,
    style: WINDOW_EX_STYLE,
    pump: impl FnOnce(HWND) -> Result<(), String>,
) -> Result<(), String> {
    let result = OleInitialize(null());
    if result < 0 {
        return Err(format!("OleInitialize failed ({result:#x})"));
    }
    struct Apartment;
    impl Drop for Apartment {
        fn drop(&mut self) {
            unsafe { OleUninitialize() }
        }
    }
    let _apartment = Apartment;
    if SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2).is_null() {
        return Err(error("SetThreadDpiAwarenessContext"));
    }
    let class = WNDCLASSW {
        hInstance: GetModuleHandleW(null()),
        hCursor: LoadCursorW(null_mut(), IDC_ARROW),
        lpszClassName: w!("ExactWindow"),
        lpfnWndProc: proc,
        ..Default::default()
    };
    if RegisterClassW(&class) == 0 {
        return Err(error("RegisterClassW"));
    }
    let hwnd = CreateWindowExW(
        style,
        class.lpszClassName,
        w!("Exact"),
        WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
        CW_USEDEFAULT,
        CW_USEDEFAULT,
        INITIAL.0,
        INITIAL.1,
        null_mut(),
        null_mut(),
        class.hInstance,
        null(),
    );
    if hwnd.is_null() {
        return Err(error("CreateWindowExW"));
    }
    let result = initial_size(hwnd).and_then(|()| pump(hwnd));
    DestroyWindow(hwnd);
    UnregisterClassW(class.lpszClassName, class.hInstance);
    result
}

unsafe fn client_size(hwnd: HWND) -> Result<(u32, u32), String> {
    let mut rect = RECT::default();
    if GetClientRect(hwnd, &mut rect) == 0 {
        return Err(error("GetClientRect"));
    }
    Ok((rect.right as u32, rect.bottom as u32))
}

struct Port {
    #[cfg(feature = "folder-drop")]
    folders: Option<incoming::Folders>,
    #[cfg(feature = "player")]
    media_keys: bool,
    #[cfg(feature = "fields")]
    child: std::cell::OnceCell<crate::field::Control>,
    hwnd: HWND,
    targets: Targets,
    tx: Sender<Message>,
}

impl Drop for Port {
    fn drop(&mut self) {
        unsafe { SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, 0) };
        #[cfg(feature = "fields")]
        if let Some(control) = self.child.get() {
            unsafe {
                SetWindowLongPtrW(control.hwnd.0, GWLP_USERDATA, 0);
                DestroyWindow(control.hwnd.0);
                UnregisterClassW(w!("ExactField"), GetModuleHandleW(null()));
            }
        }
    }
}

unsafe fn initial_size(hwnd: HWND) -> Result<(), String> {
    let dpi = GetDpiForWindow(hwnd);
    if dpi == 0 {
        return Err("GetDpiForWindow returned no DPI".into());
    }
    let physical = |n| (n * dpi as i32 + 48) / USER_DEFAULT_SCREEN_DPI as i32;
    let mut rect = RECT {
        right: physical(INITIAL.0),
        bottom: physical(INITIAL.1),
        ..Default::default()
    };
    if AdjustWindowRectExForDpi(&mut rect, WS_OVERLAPPEDWINDOW, 0, 0, dpi) == 0 {
        return Err(error("AdjustWindowRectExForDpi"));
    }
    if SetWindowPos(
        hwnd,
        null_mut(),
        0,
        0,
        rect.right - rect.left,
        rect.bottom - rect.top,
        SWP_NOZORDER | SWP_NOMOVE | SWP_NOACTIVATE,
    ) == 0
    {
        return Err(error("SetWindowPos"));
    }
    Ok(())
}

unsafe fn pump<C: crate::Sources>(hwnd: HWND, app: App<C>) -> Result<(), String> {
    let dpi = GetDpiForWindow(hwnd);
    let size = client_size(hwnd)?;
    let handle = hwnd as usize;
    let targets = Targets {
        #[cfg(feature = "player")]
        playback: (C::SYSTEM_PLAYBACK && C::MEDIA_KEYS && app.calls.audio().is_some())
            .then(Default::default),
        caption: app.program.caption.then(Default::default),
        ..Default::default()
    };
    let (tx, rx) = channel(256);
    let port = Box::new(Port {
        #[cfg(feature = "folder-drop")]
        folders: C::OPEN_FOLDER.map(incoming::Folders::new),
        #[cfg(feature = "player")]
        media_keys: C::MEDIA_KEYS && app.calls.audio().is_some(),
        #[cfg(feature = "fields")]
        child: Default::default(),
        hwnd,
        targets: targets.clone(),
        tx,
    });
    SetLastError(0);
    SetWindowLongPtrW(hwnd, GWLP_USERDATA, &*port as *const Port as isize);
    if GetLastError() != 0 {
        return Err(error("SetWindowLongPtrW"));
    }
    #[cfg(feature = "folder-drop")]
    if port.folders.is_some() {
        windows::Win32::UI::Shell::DragAcceptFiles(windows::Win32::Foundation::HWND(hwnd), true);
    }
    // A late answer must not keep the input channel connected after close.
    let notify = cfg!(feature = "system-theme")
        || !C::NAMES.is_empty()
        || !app.program.app.plan().fetches.is_empty();
    #[cfg(feature = "player")]
    let notify = notify || app.calls.audio().is_some();
    let notifier = notify.then(|| std::sync::Arc::new(port.tx.clone()));
    let sender = notifier.as_ref().map(std::sync::Arc::downgrade);
    #[cfg(feature = "system-theme")]
    let _theme = theme::watch(hwnd, targets.clone(), sender.clone().unwrap());
    ShowWindow(hwnd, SW_SHOWNORMAL);
    let worker = thread::Builder::new()
        .stack_size(8 << 20)
        .spawn(move || {
            let result = std::panic::catch_unwind(move || {
                engine(handle, app, size, dpi, targets, rx, sender)
            });
            PostMessageW(handle as HWND, STOPPED, 0, 0);
            result.map_err(|_| "engine panicked".to_string())?
        })
        .map_err(|e| format!("engine thread: {e}"))?;
    #[cfg(feature = "player")]
    let mut panel = None;
    let mut msg = MSG::default();
    let status = loop {
        match GetMessageW(&mut msg, null_mut(), 0, 0) {
            -1 => break Err(error("GetMessageW")),
            0 if msg.wParam == 0 => break Ok(()),
            0 if msg.wParam == 2 => break Err("Windows input queue exceeded 256 messages".into()),
            0 => break Err("window procedure failed".into()),
            #[cfg(feature = "player")]
            _ if msg.hwnd == hwnd && msg.message == transport::UPDATE => {
                transport::update(&mut panel, &port);
            }
            _ => {
                #[cfg(feature = "fields")]
                if C::SINGLE_INPUT {
                    match port.field_key(&msg) {
                        Ok(true) => continue,
                        Ok(false) => (),
                        Err(e) => break Err(e.to_string()),
                    }
                }
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    };
    #[cfg(feature = "player")]
    drop(panel);
    drop(notifier);
    drop(port);
    worker.join().map_err(|_| "worker failed")??;
    status
}

unsafe extern "system" fn procedure(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    std::panic::catch_unwind(|| handle(hwnd, message, wparam, lparam)).unwrap_or_else(|_| {
        PostQuitMessage(1);
        0
    })
}

unsafe fn handle(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let sender = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Port;
    if sender.is_null() {
        return DefWindowProcW(hwnd, message, wparam, lparam);
    }
    #[cfg(feature = "folder-drop")]
    if message == WM_DROPFILES {
        incoming::receive(hwnd, wparam, (*sender).folders.as_ref());
        return 0;
    }
    if message == CAPTION {
        if let Some(slot) = &(*sender).targets.caption {
            let title = slot.lock().unwrap().take();
            if let Some(title) = title {
                if SetWindowTextW(hwnd, title.as_ptr()) == 0 {
                    PostQuitMessage(1);
                }
            }
        }
        return 0;
    }
    #[cfg(feature = "fields")]
    if let Some(result) = (*sender).field_message(hwnd, message, wparam, lparam) {
        return result.unwrap_or_else(|e| {
            eprintln!("Windows input failed: {e}");
            PostQuitMessage(1);
            0
        });
    }
    let tx = (*sender).tx.clone();
    let targets = (*sender).targets.clone();
    #[cfg(feature = "copy-text")]
    let foreground =
        || GetForegroundWindow() == hwnd && GetFocus() == hwnd && IsWindowVisible(hwnd) != 0;
    #[cfg(feature = "shortcut-menu")]
    if message == shortcut::SHOW {
        if let Some(mut event) = shortcut::show(hwnd, &targets) {
            #[cfg(feature = "copy-text")]
            if foreground() {
                event.press = Some(targets.copies.lock().unwrap().interval());
            }
            if let Err(TrySendError::Full(_)) = tx.try_send(event) {
                PostQuitMessage(2);
            }
        }
        return 0;
    }
    #[cfg(feature = "copy-text")]
    match message {
        WM_KILLFOCUS | WM_CANCELMODE | WM_CLOSE | WM_ENDSESSION => {
            let mut pending = targets.copies.lock().unwrap();
            pending.cancel();
            #[cfg(feature = "text-export")]
            if message == WM_CLOSE || message == WM_ENDSESSION && wparam != 0 {
                pending.closed = true;
            }
        }
        #[cfg(feature = "text-export")]
        save::PICK | save::FAILED => {
            save::handle(&*sender, message, foreground());
            return 0;
        }
        WRITE => {
            let text = targets.copies.lock().unwrap().take();
            if let Some(text) = text.filter(|_| foreground()) {
                let owner = windows::Win32::Foundation::HWND(hwnd);
                if let Err(error) = crate::clipboard::write(owner, std::iter::once(text.as_str())) {
                    eprintln!("Windows could not copy text: {error}");
                }
            }
            return 0;
        }
        _ => {}
    }
    let post = |input| {
        let event = targets.capture(input);
        #[cfg(feature = "copy-text")]
        let event = {
            let mut event = event;
            if matches!(input, Input::Up(..) | Input::Stroke(_, _, false)) && foreground() {
                event.press = Some(targets.copies.lock().unwrap().interval());
            }
            event
        };
        // Losing an up or cancel can leave a different control armed.
        if let Err(TrySendError::Full(_)) = tx.try_send(event) {
            PostQuitMessage(2);
        }
    };
    let x = lparam as i16 as i32;
    let y = (lparam >> 16) as i16 as i32;
    match message {
        WM_CLOSE => post(Input::Close),
        WM_QUERYENDSESSION => return 1,
        WM_ENDSESSION if wparam != 0 => post(Input::Close),
        STOPPED => PostQuitMessage(0),
        WM_NCDESTROY => {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            return DefWindowProcW(hwnd, message, wparam, lparam);
        }
        WM_PAINT => {
            let mut paint = PAINTSTRUCT::default();
            BeginPaint(hwnd, &mut paint);
            EndPaint(hwnd, &paint);
            // DirectComposition retains the visual across exposure.
            #[cfg(not(feature = "warp"))]
            post(Input::Expose);
        }
        WM_SIZE if wparam == SIZE_MINIMIZED as usize => post(Input::Size(0, 0)),
        WM_SIZE | WM_DPICHANGED => {
            if message == WM_DPICHANGED {
                let r = *(lparam as *const RECT);
                if SetWindowPos(
                    hwnd,
                    null_mut(),
                    r.left,
                    r.top,
                    r.right - r.left,
                    r.bottom - r.top,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                ) == 0
                {
                    PostQuitMessage(1);
                    return 0;
                }
            }
            // A DPI change need not resize the client. A nested WM_SIZE
            // may report the same extent and DPI, which dispatch ignores.
            match client_size(hwnd) {
                Ok(size) => post(Input::Resize(size, GetDpiForWindow(hwnd))),
                Err(_) => PostQuitMessage(1),
            }
        }
        WM_LBUTTONDOWN => {
            post(Input::Down(x, y));
            SetCapture(hwnd);
        }
        WM_LBUTTONUP => {
            post(Input::Up(x, y));
            if GetCapture() == hwnd {
                ReleaseCapture();
            }
        }
        WM_CAPTURECHANGED | WM_KILLFOCUS | WM_CANCELMODE => {
            post(Input::Cancel);
            return DefWindowProcW(hwnd, message, wparam, lparam);
        }
        WM_CONTEXTMENU if wparam == hwnd as usize => {
            if (x, y) == (-1, -1) {
                post(Input::Context(None));
            } else {
                let mut point = POINT { x, y };
                let mut client = RECT::default();
                if ScreenToClient(hwnd, &mut point) == 0
                    || GetClientRect(hwnd, &mut client) == 0
                    || PtInRect(&client, point) == 0
                {
                    return DefWindowProcW(hwnd, message, wparam, lparam);
                }
                post(Input::Context(Some((point.x, point.y))));
            }
        }
        WM_MOUSEWHEEL => {
            let mut point = POINT { x, y };
            if ScreenToClient(hwnd, &mut point) != 0 {
                let delta = (wparam >> 16) as i16 as f32;
                post(Input::Wheel(
                    point.x,
                    point.y,
                    -delta * 48.0 / WHEEL_DELTA as f32,
                ));
            }
        }
        #[cfg(feature = "player")]
        WM_APPCOMMAND if (*sender).media_keys => {
            let Some(key) = playback::media_key(lparam) else {
                return DefWindowProcW(hwnd, message, wparam, lparam);
            };
            let event = targets.capture(Input::Stroke(key, Held::default(), false));
            if let Err(TrySendError::Full(_)) = tx.try_send(event) {
                PostQuitMessage(2);
            }
            return 1;
        }
        WM_KEYDOWN | WM_SYSKEYDOWN => {
            let held = Held {
                shift: GetKeyState(VK_SHIFT as i32) < 0,
                control: GetKeyState(VK_CONTROL as i32) < 0,
                alt: GetKeyState(VK_MENU as i32) < 0,
                meta: GetKeyState(VK_LWIN as i32) < 0 || GetKeyState(VK_RWIN as i32) < 0,
            };
            let name = match wparam as u16 {
                VK_LEFT if held.alt => "BrowserBack",
                VK_UP if held.alt => "ArrowUp",
                _ if message == WM_SYSKEYDOWN => {
                    return DefWindowProcW(hwnd, message, wparam, lparam)
                }
                VK_F5 => "F5",
                VK_A if held.control => "a",
                VK_F if held.control => "f",
                VK_Z if held.control => "z",
                VK_Y if held.control => "y",
                #[cfg(feature = "text-export")]
                VK_S if held.control => "s",
                #[cfg(feature = "copy-text")]
                VK_C if held.control => "c",
                VK_LEFT => "ArrowLeft",
                VK_RIGHT => "ArrowRight",
                VK_UP => "ArrowUp",
                VK_DOWN => "ArrowDown",
                VK_TAB => "Tab",
                VK_RETURN => "Enter",
                VK_ESCAPE => "Escape",
                VK_SPACE => " ",
                VK_HOME => "Home",
                VK_END => "End",
                VK_NEXT => "PageDown",
                VK_PRIOR => "PageUp",
                VK_BROWSER_BACK => "BrowserBack",
                _ => return DefWindowProcW(hwnd, message, wparam, lparam),
            };
            post(Input::Stroke(name, held, lparam & (1 << 30) != 0));
        }
        _ => return DefWindowProcW(hwnd, message, wparam, lparam),
    }
    0
}

fn engine<C: crate::Sources>(
    handle: usize,
    mut app: App<C>,
    size: (u32, u32),
    dpi: u32,
    targets: Targets,
    rx: Receiver<Message>,
    sender: Option<std::sync::Weak<Sender<Message>>>,
) -> Result<(), String> {
    #[cfg(feature = "player")]
    let audio = app.calls.audio().cloned();
    let window = targets.clone();
    let wake = move || {
        if let Some(tx) = sender.as_ref().and_then(std::sync::Weak::upgrade) {
            // A full channel already has a turn waiting to drain the mailbox.
            let _ = tx.try_send(window.capture(Input::Tick));
        }
    };
    let mut display = Display::start(
        &app.program,
        app.calls,
        size,
        dpi,
        targets.clone(),
        wake.clone(),
    )?;
    #[cfg(feature = "quads")]
    if app.animation.is_none() {
        app.animation = Animation::from_contract(&mut display.host);
    }
    #[cfg(feature = "copy-text")]
    let press = {
        let current = std::rc::Rc::new(std::cell::Cell::new(None));
        #[cfg(feature = "text-export")]
        if C::TEXT_EXPORT {
            let turn = current.clone();
            let copies = targets.copies.clone();
            display.host.on_text_export(move |name, text| {
                copies
                    .lock()
                    .unwrap()
                    .offer(turn.get(), name, text, || unsafe {
                        PostMessageW(handle as HWND, save::PICK, 0, 0) != 0
                    });
            });
        }
        let turn = current.clone();
        let copies = targets.copies.clone();
        display.host.on_copy(move |text| {
            let queued = copies.lock().unwrap().queue(turn.get(), text, || unsafe {
                PostMessageW(handle as HWND, WRITE, 0, 0) != 0
            });
            if !queued {
                eprintln!("Windows declined a stale, invalid or excess clipboard write");
            }
        });
        current
    };
    let start = Instant::now();
    let now = move || start.elapsed().as_secs_f64() * 1000.0;
    display.host.lend_clock(Box::new(now))?;

    #[cfg(feature = "warp")]
    let premultiplied = cfg!(feature = "quads")
        && retained::input_driven(&mut display.host, app.animation.as_ref());

    // One frame in flight. Only the engine thread waits for the result.
    let (frames, incoming) = mpsc::sync_channel::<(Frame, Vec<Quad>, (u32, u32), TextLayer)>(0);
    let (results, done) = mpsc::sync_channel(0);
    thread::scope(|scope| {
        #[cfg(feature = "player")]
        let playback = audio.map(|files| {
            let slot = targets.playback.clone();
            let publish = move |paused| transport::publish(handle, slot.as_deref(), paused);
            let playback = playback::Playback::start(
                scope,
                files,
                C::MEDIA_TIME,
                C::MEDIA_SEEK,
                wake,
                publish,
            );
            if C::MEDIA_SEEK {
                display.host.on_media_seek(playback.seeker());
            }
            if C::VIDEO {
                display.host.pictures_with(playback.pictures());
            }
            playback
        });
        scope.spawn(move || {
            let aware =
                unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
            if aware.is_null() {
                let failure = error("SetThreadDpiAwarenessContext");
                if incoming.recv().is_ok() {
                    let _ = results.send(Err(failure));
                }
                return;
            }
            #[cfg(feature = "warp")]
            let mut present = composition::presenter(handle, premultiplied);
            #[cfg(not(feature = "warp"))]
            let present = |frame: &Frame, _: &[Quad], pixels, _: &TextLayer| {
                blit(handle as HWND, frame, pixels)
            };
            for (frame, batch, pixels, text) in incoming {
                if results
                    .send(present(&frame, &batch, pixels, &text).map(|_| (frame, batch)))
                    .is_err()
                {
                    break;
                }
            }
        });
        let show = move |frame: Frame, batch: Vec<Quad>, pixels, text| {
            frames
                .send((frame, batch, pixels, text))
                .map_err(|_| "presenter stopped")?;
            done.recv().map_err(|_| "presenter stopped")?
        };
        let mut input = targets.capture(Input::Tick);
        let mut pending = None;
        let mut minimized = false;
        let mut caption = String::new();
        loop {
            #[cfg(feature = "text-export")]
            if let Some(job) = input.save.take() {
                job.write(handle, &targets)?;
            }
            #[cfg(feature = "system-theme")]
            display
                .host
                .set_dark(targets.dark.load(std::sync::atomic::Ordering::Acquire));
            match input.input {
                Input::Size(w, h) | Input::Resize((w, h), _) => minimized = w == 0 || h == 0,
                _ => (),
            }
            if app.animation.is_none() {
                input = display.sample(input, &mut pending, || rx.try_recv().ok())?;
            }
            #[cfg(feature = "copy-text")]
            press.set(input.press);
            #[cfg(feature = "shortcut-menu")]
            let request = shortcut::receive(&mut display, &mut input)?;
            let running = if cfg!(feature = "quads") {
                let animation = app.animation.as_mut().map(|a| (a, start.elapsed()));
                display.composed_text(input, animation, &show)?
            } else {
                display.deliver(input, |frame, pixels| {
                    show(frame, Vec::new(), pixels, TextLayer::default()).map(|(f, _)| f)
                })?
            };
            #[cfg(feature = "copy-text")]
            press.set(None);
            if !running {
                break;
            }
            if let Some(slot) = &targets.caption {
                let title = display
                    .host
                    .title()
                    .filter(|s| !s.is_empty() && s.len() <= 4096 && !s.contains('\0'))
                    .unwrap_or("Exact");
                if title != caption {
                    title.clone_into(&mut caption);
                    let wide = title.encode_utf16().chain([0]).collect();
                    let notify = slot.lock().unwrap().replace(wide).is_none();
                    if notify && unsafe { PostMessageW(handle as HWND, CAPTION, 0, 0) } == 0 {
                        return Err(error("posting the window title"));
                    }
                }
            }
            #[cfg(feature = "fields")]
            if C::SINGLE_INPUT && !minimized {
                entry::publish(handle, &display)?;
            }
            #[cfg(feature = "shortcut-menu")]
            if let Some(at) = request {
                shortcut::queue(handle, &display, at)?;
            }
            #[cfg(feature = "player")]
            if let Some(player) = &playback {
                let companion = display.host.companion();
                let mut tracks = companion.audio.values();
                let track = tracks.next();
                if tracks.next().is_some() {
                    return Err("Windows supports one active media element.".into());
                }
                let video = C::VIDEO
                    && track.is_some_and(|t| {
                        companion
                            .nodes
                            .get(&t.node)
                            .is_some_and(|meta| meta.semantic_tag.as_deref() != Some("audio"))
                    });
                // A clock repaint changes the revision stamped on queued controls.
                if C::MEDIA_TIME && pending.is_none() {
                    pending = rx.try_recv().ok();
                }
                let idle = C::MEDIA_TIME && pending.is_none() && !display.host.pointer_pressed();
                if let (Some(track), Some(event)) =
                    (track, player.update(track, video, minimized, idle))
                {
                    display.host.audio_event(&track.clone(), event)?;
                    pending.get_or_insert_with(|| targets.capture(Input::Tick));
                }
            }
            let clock = start.elapsed();
            let deadline = display
                .host
                .deadline()
                .map(|at| Duration::from_secs_f64(at / 1000.0));
            let sample = app
                .animation
                .as_ref()
                .filter(|_| !minimized)
                .and_then(Animation::deadline);
            input = if let Some(event) = pending.take() {
                event
            } else {
                match deadline.into_iter().chain(sample).min() {
                    Some(at) => {
                        let wait = at.saturating_sub(clock);
                        match rx.recv_timeout(wait) {
                            Ok(event) => event,
                            Err(RecvTimeoutError::Timeout) => targets.capture(Input::Tick),
                            Err(RecvTimeoutError::Disconnected) => break,
                        }
                    }
                    None => match rx.recv() {
                        Ok(event) => event,
                        Err(_) => break,
                    },
                }
            };
            // Neither a continuous input stream nor a timer faster than
            // the display should starve the other.
            display.host.wake(now())?;
        }
        Ok(())
    })
}

// The shared painter stores opaque 0xFFRRGGBB pixels. A negative height
// selects top-down rows, so the DIB needs no conversion or row reversal.
#[cfg(not(feature = "warp"))]
fn blit(hwnd: HWND, frame: &Frame, (w, h): (u32, u32)) -> Result<(), String> {
    let mut info = BITMAPINFO::default();
    info.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
    info.bmiHeader.biWidth = frame.width as i32;
    info.bmiHeader.biHeight = -(frame.height as i32);
    info.bmiHeader.biPlanes = 1;
    info.bmiHeader.biBitCount = 32;
    unsafe {
        let dc = GetDC(hwnd);
        if dc.is_null() {
            return Err(error("GetDC"));
        }
        let mode = SetStretchBltMode(dc, COLORONCOLOR);
        let rows = StretchDIBits(
            dc,
            0,
            0,
            w as i32,
            h as i32,
            0,
            0,
            frame.width as i32,
            frame.height as i32,
            frame.pixels.as_ptr().cast(),
            &info,
            DIB_RGB_COLORS,
            SRCCOPY,
        );
        ReleaseDC(hwnd, dc);
        if mode == 0 || (rows <= 0 && IsIconic(hwnd) == 0) {
            return Err("could not display the window frame".into());
        }
    }
    Ok(())
}
