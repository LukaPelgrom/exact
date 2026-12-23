use super::*;
use std::cell::RefCell;

#[derive(Default)]
pub(super) struct Screen(RefCell<Option<WINDOWPLACEMENT>>);

const FRAME: SET_WINDOW_POS_FLAGS = SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED;

impl Screen {
    pub(super) unsafe fn key(&self, hwnd: HWND, key: u16, repeat: bool) -> bool {
        if !matches!(key, VK_F11 | VK_ESCAPE) || GetCapture() == hwnd || IsIconic(hwnd) != 0 {
            return false;
        }
        // Changing the frame can dispatch messages on this thread.
        let Ok(mut saved) = self.0.try_borrow_mut() else {
            return true;
        };
        if repeat {
            return true;
        }
        if key == VK_ESCAPE && saved.is_none() {
            return false;
        }
        if let Some(placement) = saved.as_ref() {
            if restore(hwnd, placement) {
                *saved = None;
            }
        } else if let Some(placement) = enter(hwnd) {
            *saved = Some(placement);
        }
        true
    }
}

unsafe fn enter(hwnd: HWND) -> Option<WINDOWPLACEMENT> {
    let mut placement = WINDOWPLACEMENT {
        length: size_of::<WINDOWPLACEMENT>() as u32,
        ..Default::default()
    };
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
    if GetWindowPlacement(hwnd, &mut placement) == 0 || GetMonitorInfoW(monitor, &mut info) == 0 {
        return None;
    }
    let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
    if SetWindowLongW(hwnd, GWL_STYLE, (style & !WS_OVERLAPPEDWINDOW) as i32) == 0 {
        return None;
    }
    let r = info.rcMonitor;
    if SetWindowPos(
        hwnd,
        null_mut(),
        r.left,
        r.top,
        r.right - r.left,
        r.bottom - r.top,
        FRAME,
    ) == 0
        && restore(hwnd, &placement)
    {
        return None;
    }
    Some(placement)
}

unsafe fn restore(hwnd: HWND, placement: &WINDOWPLACEMENT) -> bool {
    // Placement uses workspace coordinates. Only the monitor bounds above
    // are in screen coordinates.
    let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
    SetWindowLongW(hwnd, GWL_STYLE, (style | WS_OVERLAPPEDWINDOW) as i32) != 0
        && SetWindowPlacement(hwnd, placement) != 0
        && SetWindowPos(
            hwnd,
            null_mut(),
            0,
            0,
            0,
            0,
            FRAME | SWP_NOMOVE | SWP_NOSIZE,
        ) != 0
}
