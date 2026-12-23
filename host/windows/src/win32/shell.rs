//! A packaged app's window: its name, size and first frame (LLP 1271.005 D1).
use super::{error, Port};
use crate::{Input, Targets};
use display::host::pointing::Cursor;
use std::{
    panic::UnwindSafe,
    sync::{atomic::Ordering, Arc, Mutex},
};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::{
        GetMonitorInfoW, MonitorFromRect, MonitorFromWindow, PtInRect, ScreenToClient, MONITORINFO,
        MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTONULL,
    },
    UI::{
        Controls::WM_MOUSELEAVE,
        HiDpi::*,
        Input::KeyboardAndMouse::{TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT},
        WindowsAndMessaging::*,
    },
};

pub struct Shell {
    /// Shown until the page's head names a title.
    pub title: String,
    /// The content's first size and smallest size in layout units.
    pub size: (f64, f64),
    pub minimum: (f64, f64),
    /// Where the window's last place is kept.
    pub place: Option<std::path::PathBuf>,
    /// Runs on the engine thread after the first frame is on the display.
    pub opened: Option<Box<dyn FnOnce(Window) + Send + UnwindSafe>>,
}

/// Names the window from another thread. A closed window ignores each request.
#[derive(Clone, Copy)]
pub struct Window(usize);

impl Window {
    pub(super) fn new(handle: usize) -> Self {
        Self(handle)
    }

    /// Ask as the close button does, so the page can decline.
    pub fn close(self) {
        unsafe { PostMessageW(self.0 as HWND, WM_CLOSE, 0, 0) };
    }
}

/// Tell the person why a program without a console could not open its window.
pub fn alert(title: &str, text: &str) {
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let (title, text) = (wide(title), wide(text));
    let owner = std::ptr::null_mut();
    unsafe { MessageBoxW(owner, text.as_ptr(), title.as_ptr(), MB_ICONERROR) };
}

/// Bring the visible window of another process forward. False when it has none.
pub fn raise(process: u32) -> bool {
    unsafe extern "system" fn find(hwnd: HWND, found: LPARAM) -> i32 {
        // SAFETY: `raise` lends this pair until the enumeration returns.
        let found = &mut *(found as *mut (u32, HWND));
        let mut owner = 0;
        GetWindowThreadProcessId(hwnd, &mut owner);
        if owner != found.0 || IsWindowVisible(hwnd) == 0 {
            return 1;
        }
        found.1 = hwnd;
        0
    }
    let mut found: (u32, HWND) = (process, std::ptr::null_mut());
    unsafe {
        EnumWindows(Some(find), &raw mut found as LPARAM);
        if found.1.is_null() {
            return false;
        }
        if IsIconic(found.1) != 0 {
            ShowWindow(found.1, SW_RESTORE);
        }
        SetForegroundWindow(found.1);
    }
    true
}

/// Open a checked web address with the person's own program for it. That
/// program can take a while to start, so the window does not wait.
#[cfg(feature = "outside")]
pub(super) fn browse(address: String) {
    use windows_sys::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW};
    let open = move || {
        let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
        let (verb, file) = (wide("open"), wide(&address));
        let mut request = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOASYNC,
            lpVerb: verb.as_ptr(),
            lpFile: file.as_ptr(),
            nShow: SW_SHOWNORMAL,
            ..Default::default()
        };
        // Some programs for a link are COM objects.
        let apartment = unsafe {
            windows::Win32::System::Com::CoInitializeEx(
                None,
                windows::Win32::System::Com::COINIT_APARTMENTTHREADED,
            )
        };
        if unsafe { ShellExecuteExW(&mut request) } == 0 {
            eprintln!("{}", error("ShellExecuteExW"));
        }
        if apartment.is_ok() {
            unsafe { windows::Win32::System::Com::CoUninitialize() };
        }
    };
    let _ = std::thread::Builder::new()
        .name("exact-browse".into())
        .spawn(open);
}

fn outer((w, h): (f64, f64), dpi: u32) -> Option<(i32, i32)> {
    let physical = |n: f64| (n * f64::from(dpi) / f64::from(USER_DEFAULT_SCREEN_DPI)).round();
    let mut rect = RECT {
        right: physical(w) as i32,
        bottom: physical(h) as i32,
        ..Default::default()
    };
    (unsafe { AdjustWindowRectExForDpi(&mut rect, WS_OVERLAPPEDWINDOW, 0, 0, dpi) } != 0)
        .then_some((rect.right - rect.left, rect.bottom - rect.top))
}

/// Keep the whole window on its monitor, clear of the taskbar.
fn fit(at: (i32, i32), size: (i32, i32), work: &RECT) -> (i32, i32, i32, i32) {
    let w = size.0.min(work.right - work.left);
    let h = size.1.min(work.bottom - work.top);
    let x = at.0.clamp(work.left, work.right - w);
    let y = at.1.clamp(work.top, work.bottom - h);
    (x, y, w, h)
}

/// Restored bounds and whether the window was maximized, as one line of text.
fn placement(text: &str) -> Option<(RECT, bool)> {
    let all: Vec<i32> = text.split(' ').map_while(|n| n.parse().ok()).collect();
    let &[left, top, right, bottom, maximized] = &all[..] else {
        return None;
    };
    let bounds = RECT {
        left,
        top,
        right,
        bottom,
    };
    let sizes = [right.checked_sub(left)?, bottom.checked_sub(top)?];
    let usable = sizes.iter().all(|n| (1..=32767).contains(n));
    usable.then_some((bounds, maximized == 1))
}

/// Remember the place of a window that is about to close.
pub(super) unsafe fn leave(hwnd: HWND, file: &std::path::Path) {
    let mut now = WINDOWPLACEMENT {
        length: size_of::<WINDOWPLACEMENT>() as u32,
        ..Default::default()
    };
    if GetWindowPlacement(hwnd, &mut now) == 0 {
        return;
    }
    let r = now.rcNormalPosition;
    let full = now.showCmd == SW_SHOWMAXIMIZED as u32 || now.flags & WPF_RESTORETOMAXIMIZED != 0;
    let line = format!(
        "{} {} {} {} {}",
        r.left, r.top, r.right, r.bottom, full as u8
    );
    // Losing this costs the person one move of the window.
    if let Some(dir) = file.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(file, line);
}

impl Shell {
    /// Put the window where the person left it, if a monitor still shows that.
    unsafe fn restore(&self, hwnd: HWND) -> Option<()> {
        let text = std::fs::read_to_string(self.place.as_ref()?).ok()?;
        let (bounds, maximized) = placement(&text)?;
        if MonitorFromRect(&bounds, MONITOR_DEFAULTTONULL).is_null() {
            return None;
        }
        let place = WINDOWPLACEMENT {
            length: size_of::<WINDOWPLACEMENT>() as u32,
            // The caller shows the window when it is ready.
            showCmd: SW_HIDE as u32,
            flags: if maximized { WPF_RESTORETOMAXIMIZED } else { 0 },
            rcNormalPosition: bounds,
            ..Default::default()
        };
        (SetWindowPlacement(hwnd, &place) != 0).then_some(())?;
        if maximized {
            ShowWindow(hwnd, SW_SHOWMAXIMIZED);
        }
        Some(())
    }

    /// Apply the name and size while the window is still hidden.
    pub(super) unsafe fn open(&self, hwnd: HWND) -> Result<(), String> {
        let title: Vec<u16> = self.title.encode_utf16().chain([0]).collect();
        if SetWindowTextW(hwnd, title.as_ptr()) == 0 {
            return Err(error("SetWindowTextW"));
        }
        if self.restore(hwnd).is_some() {
            return Ok(());
        }
        let size =
            outer(self.size, GetDpiForWindow(hwnd)).ok_or_else(|| error("window frame size"))?;
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let mut now = RECT::default();
        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        if GetMonitorInfoW(monitor, &mut info) == 0 || GetWindowRect(hwnd, &mut now) == 0 {
            return Err(error("window monitor"));
        }
        let (x, y, w, h) = fit((now.left, now.top), size, &info.rcWork);
        if SetWindowPos(
            hwnd,
            std::ptr::null_mut(),
            x,
            y,
            w,
            h,
            SWP_NOZORDER | SWP_NOACTIVATE,
        ) == 0
        {
            return Err(error("SetWindowPos"));
        }
        Ok(())
    }
}

/// The newest place of the pointer that the engine has not read.
pub type Moved = Arc<Mutex<Option<(i32, i32)>>>;

const CURSOR: u32 = WM_APP + 41;

/// Read the pointer's place now, not when its message was sent.
pub(super) fn latest(message: &mut crate::Message) {
    if let Some(moved) = message.moved.take() {
        if let Some((x, y)) = moved.lock().unwrap().take() {
            message.input = Input::Move(x, y);
        }
    }
}

/// Publish the cursor of the frame just shown.
pub(super) fn point(window: usize, targets: &Targets, cursor: Cursor) {
    if targets.cursor.swap(cursor as u8, Ordering::AcqRel) != cursor as u8 {
        unsafe { PostMessageW(window as HWND, CURSOR, 0, 0) };
    }
}

fn set_cursor(targets: &Targets) {
    let shape = match targets.cursor.load(Ordering::Acquire) {
        n if n == Cursor::Link as u8 => IDC_HAND,
        n if n == Cursor::Text as u8 => IDC_IBEAM,
        _ => IDC_ARROW,
    };
    unsafe { SetCursor(LoadCursorW(std::ptr::null_mut(), shape)) };
}

/// Whether the pointer is over this window's client area.
unsafe fn within(hwnd: HWND) -> bool {
    let (mut point, mut client) = (POINT::default(), RECT::default());
    GetCursorPos(&mut point) != 0
        && WindowFromPoint(point) == hwnd
        && ScreenToClient(hwnd, &mut point) != 0
        && GetClientRect(hwnd, &mut client) != 0
        && PtInRect(&client, point) != 0
}

pub(super) unsafe fn handle(port: &Port, message: u32, w: usize, l: isize) -> Option<isize> {
    let minimum = port.minimum?;
    let hwnd = port.hwnd;
    let post = |input| {
        // A full queue drops a move or a turn. The next one carries on from there.
        port.tx.try_send(port.targets.capture(input)).is_ok()
    };
    let (x, y) = (l as i16 as i32, (l >> 16) as i16 as i32);
    match message {
        WM_GETMINMAXINFO => {
            let (w, h) = outer(minimum, GetDpiForWindow(hwnd))?;
            // SAFETY: Windows lends this structure for the duration of the message.
            let info = &mut *(l as *mut MINMAXINFO);
            info.ptMinTrackSize = POINT { x: w, y: h };
        }
        WM_MOUSEMOVE => {
            if port.moved.lock().unwrap().replace((x, y)).is_none() {
                let mut event = port.targets.capture(Input::Tick);
                event.moved = Some(port.moved.clone());
                if port.tx.try_send(event).is_err() {
                    port.moved.lock().unwrap().take();
                }
            }
            let mut track = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: hwnd,
                dwHoverTime: 0,
            };
            TrackMouseEvent(&mut track);
        }
        WM_MOUSELEAVE => {
            post(Input::Leave);
        }
        WM_MOUSEHWHEEL | WM_MOUSEWHEEL => {
            const MK_SHIFT: usize = 0x0004;
            if message == WM_MOUSEWHEEL && w & MK_SHIFT == 0 {
                return None;
            }
            let mut point = POINT { x, y };
            if ScreenToClient(hwnd, &mut point) != 0 {
                let turn = (w >> 16) as i16 as f32 * 48. / WHEEL_DELTA as f32;
                let by = if message == WM_MOUSEWHEEL {
                    -turn
                } else {
                    turn
                };
                post(Input::Pan(point.x, point.y, by));
            }
        }
        WM_SETCURSOR if w == hwnd as usize && l as u16 as u32 == HTCLIENT => {
            set_cursor(&port.targets);
            return Some(1);
        }
        CURSOR => {
            if within(hwnd) {
                set_cursor(&port.targets);
            }
        }
        _ => return None,
    }
    Some(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seeded_a_window_never_opens_off_its_monitor() {
        let work = RECT {
            left: -1920,
            top: 40,
            right: 0,
            bottom: 1080,
        };
        assert_eq!(fit((-10, 1000), (800, 600), &work), (-800, 480, 800, 600));
        assert_eq!(
            fit((-3000, 0), (4000, 3000), &work),
            (-1920, 40, 1920, 1040)
        );
    }
}
