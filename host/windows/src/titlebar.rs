//! Opt-in caption for a Win32 window presenting CPU frames (LLP 1197 D1).
use std::{
    cell::Cell,
    mem::size_of,
    panic::{catch_unwind, AssertUnwindSafe},
    rc::Rc,
    sync::{
        atomic::{AtomicU32, AtomicU64, Ordering},
        Arc,
    },
};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::{Dwm::*, Gdi::*},
    UI::{
        Controls::{MARGINS, STATE_SYSTEM_INVISIBLE, STATE_SYSTEM_OFFSCREEN},
        HiDpi::*,
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::*,
    },
};

/// A right-hand system caption. Coordinates match the client bitmap.
pub struct TitleBar {
    band: Cell<Band>,
    cutout: Cutout,
    draggable: Box<dyn Fn(i32, i32) -> bool>,
}

/// The client area under the system buttons, shared with the thread that presents frames.
#[derive(Clone, Default)]
pub struct Cutout(Arc<(AtomicU64, AtomicU32)>);

impl Cutout {
    fn place(&self) -> (i32, i32) {
        let packed = self.0 .0.load(Ordering::Acquire);
        ((packed >> 32) as i32, packed as u32 as i32)
    }

    /// Clear the area and keep later drawing out of it. Zero pixels in the
    /// extended glass let Windows draw its own buttons.
    ///
    /// # Safety
    /// Pass a live device context for the window's client area.
    pub unsafe fn clear(&self, dc: HDC) {
        let (left, height) = self.place();
        if height == 0 {
            return;
        }
        let mut clip = RECT::default();
        GetClipBox(dc, &mut clip);
        PatBlt(dc, left, 0, clip.right - left, height, BLACKNESS);
        ExcludeClipRect(dc, left, 0, clip.right, height);
    }

    /// Continue the page's colour behind the system buttons. Before Windows 11 a window can
    /// only choose a dark or a light frame.
    ///
    /// # Safety
    /// Pass the window that shows `frame` at `width` pixels.
    pub unsafe fn tint(&self, hwnd: HWND, frame: &display::Frame, width: u32) {
        let (left, height) = self.place();
        if height == 0 {
            return;
        }
        let beside = (left - 1).max(0) as u32 * frame.width / width.max(1);
        let Some(&page) = frame.pixels.get(beside as usize) else {
            return;
        };
        if self.0 .1.swap(page, Ordering::Relaxed) == page {
            return;
        }
        let [_, r, g, b] = page.to_be_bytes();
        let light = 5 * u32::from(g) + 2 * u32::from(r) + u32::from(b) > 8 * 128;
        for (attribute, value) in [
            (DWMWA_USE_IMMERSIVE_DARK_MODE, u32::from(!light)),
            (DWMWA_CAPTION_COLOR, u32::from_le_bytes([r, g, b, 0])),
        ] {
            DwmSetWindowAttribute(hwnd, attribute as u32, (&value as *const u32).cast(), 4);
        }
    }
}

#[derive(Clone, Copy, Default)]
struct Band {
    width: i32,
    height: i32,
    left: i32,
    edge: i32,
    buttons: [Option<(RECT, u32)>; 3],
}

impl TitleBar {
    /// Install once before showing a left-to-right overlapped window.
    /// The window holds a reference until destruction. `draggable` answers
    /// from the layout this window last displayed and must decline hits on
    /// controls, including during reentrant window messages.
    ///
    /// # Safety
    /// Call on the window's owning thread with a live HWND.
    pub unsafe fn install(
        hwnd: HWND,
        cutout: Cutout,
        draggable: impl Fn(i32, i32) -> bool + 'static,
    ) -> Result<Rc<Self>, String> {
        if GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_LAYOUTRTL != 0 {
            return Err("expected a right-hand caption".into());
        }
        if !extend(hwnd) {
            return Err("could not extend the title bar".into());
        }
        let bar = Rc::new(Self {
            band: Cell::default(),
            cutout,
            draggable: Box::new(draggable),
        });
        let data = Rc::into_raw(bar.clone());
        if SetWindowSubclass(hwnd, Some(message), 0, data as usize) == 0 {
            drop(Rc::from_raw(data));
            DwmExtendFrameIntoClientArea(hwnd, &MARGINS::default());
            return Err("could not install the title bar".into());
        }
        if SetWindowPos(
            hwnd,
            std::ptr::null_mut(),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        ) == 0
        {
            if RemoveWindowSubclass(hwnd, Some(message), 0) != 0 {
                drop(Rc::from_raw(data));
            }
            DwmExtendFrameIntoClientArea(hwnd, &MARGINS::default());
            return Err("could not resize the title bar".into());
        }
        bar.measure(hwnd);
        Ok(bar)
    }

    /// Width reserved on the right and height of the title bar, in client pixels.
    pub fn inset(&self) -> (i32, i32) {
        let band = self.band.get();
        (band.width - band.left, band.height)
    }

    unsafe fn measure(&self, hwnd: HWND) {
        let mut client = RECT::default();
        let mut origin = POINT::default();
        if IsIconic(hwnd) != 0
            || GetClientRect(hwnd, &mut client) == 0
            || ClientToScreen(hwnd, &mut origin) == 0
        {
            return;
        }
        if !captioned(hwnd) {
            self.band.set(Band::default());
            self.cutout.0 .0.store(0, Ordering::Release);
            return;
        }
        let dpi = GetDpiForWindow(hwnd);
        let resizes = GetWindowLongW(hwnd, GWL_STYLE) as u32 & WS_THICKFRAME != 0;
        let edge = if resizes && IsZoomed(hwnd) == 0 {
            border(dpi)
        } else {
            0
        };
        // WM_GETTITLEBARINFOEX and ClientToScreen use the same DPI context.
        // DWM's group bounds can mix physical and logical pixels.
        let buttons = caption_buttons(hwnd, origin);
        let (left, bottom) = buttons
            .iter()
            .flatten()
            .map(|(r, _)| (r.left, r.bottom))
            .reduce(|(x, y), (left, bottom)| (x.min(left), y.max(bottom)))
            .unwrap_or_else(|| {
                (
                    client.right - 3 * GetSystemMetricsForDpi(SM_CXSIZE, dpi),
                    edge + GetSystemMetricsForDpi(SM_CYCAPTION, dpi),
                )
            });
        let band = Band {
            buttons,
            width: client.right,
            left: left.clamp(0, client.right),
            height: bottom.clamp(0, client.bottom),
            edge,
        };
        self.band.set(band);
        let packed = (band.left as u64) << 32 | band.height as u64;
        self.cutout.0 .0.store(packed, Ordering::Release);
    }

    unsafe fn hit(&self, hwnd: HWND, point: LPARAM) -> LRESULT {
        let mut p = POINT {
            x: point as i16 as i32,
            y: (point >> 16) as i16 as i32,
        };
        let b = self.band.get();
        if ScreenToClient(hwnd, &mut p) == 0 {
            return HTCLIENT as LRESULT;
        }
        if p.y < b.edge && b.edge > 0 {
            return if p.x < 0 {
                HTTOPLEFT
            } else if p.x >= b.width {
                HTTOPRIGHT
            } else {
                HTTOP
            } as LRESULT;
        }
        for (rect, code) in b.buttons.iter().flatten() {
            if PtInRect(rect, p) != 0 {
                return *code as LRESULT;
            }
        }
        let native = DefSubclassProc(hwnd, WM_NCHITTEST, 0, point);
        if native == HTCLIENT as LRESULT
            && (0..b.left).contains(&p.x)
            && (0..b.height).contains(&p.y)
            // A build that unwinds must not unwind into Windows. Leave the point to the page.
            && catch_unwind(AssertUnwindSafe(|| (self.draggable)(p.x, p.y))).unwrap_or(false)
        {
            return HTCAPTION as LRESULT;
        }
        native
    }
}

unsafe fn caption_buttons(hwnd: HWND, origin: POINT) -> [Option<(RECT, u32)>; 3] {
    let mut info = TITLEBARINFOEX {
        cbSize: size_of::<TITLEBARINFOEX>() as u32,
        ..Default::default()
    };
    SendMessageW(
        hwnd,
        WM_GETTITLEBARINFOEX,
        0,
        (&mut info as *mut TITLEBARINFOEX) as LPARAM,
    );
    [(2, HTMINBUTTON), (3, HTMAXBUTTON), (5, HTCLOSE)].map(|(i, code)| {
        let mut rect = info.rgrect[i];
        // Windows still draws a disabled button, so it keeps its place.
        let hidden = STATE_SYSTEM_INVISIBLE | STATE_SYSTEM_OFFSCREEN;
        if info.rgstate[i] & hidden != 0 || IsRectEmpty(&rect) != 0 {
            return None;
        }
        OffsetRect(&mut rect, -origin.x, -origin.y);
        Some((rect, code))
    })
}

/// A full screen window has no caption, so the page keeps its whole client area.
unsafe fn captioned(hwnd: HWND) -> bool {
    GetWindowLongW(hwnd, GWL_STYLE) as u32 & WS_CAPTION == WS_CAPTION
}

unsafe fn border(dpi: u32) -> i32 {
    GetSystemMetricsForDpi(SM_CYSIZEFRAME, dpi) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi)
}

unsafe fn extend(hwnd: HWND) -> bool {
    let mut margins = MARGINS::default();
    if captioned(hwnd) {
        let dpi = GetDpiForWindow(hwnd);
        margins.cyTopHeight = border(dpi) + GetSystemMetricsForDpi(SM_CYCAPTION, dpi);
    }
    DwmExtendFrameIntoClientArea(hwnd, &margins) >= 0
}

unsafe extern "system" fn message(
    hwnd: HWND,
    msg: u32,
    w: WPARAM,
    l: LPARAM,
    id: usize,
    data: usize,
) -> LRESULT {
    let ptr = data as *const TitleBar;
    if msg == WM_NCDESTROY {
        RemoveWindowSubclass(hwnd, Some(message), id);
        drop(Rc::from_raw(ptr));
        return DefSubclassProc(hwnd, msg, w, l);
    }
    // A nested close may release the window's reference during dispatch.
    Rc::increment_strong_count(ptr);
    let bar = Rc::from_raw(ptr);
    if msg == WM_NCCALCSIZE && w != 0 && captioned(hwnd) {
        let params = l as *mut NCCALCSIZE_PARAMS;
        let outer = (*params).rgrc[0];
        DefSubclassProc(hwnd, msg, w, l);
        // Keep the other three frame edges. A maximized window extends
        // above the work area by the thickness of its resize frame.
        let top = if IsZoomed(hwnd) != 0 {
            border(GetDpiForWindow(hwnd))
        } else {
            0
        };
        (*params).rgrc[0].top = outer.top + top;
        return 0;
    }
    match msg {
        WM_SIZE
        | WM_SHOWWINDOW
        | WM_STYLECHANGED
        | WM_ACTIVATE
        | WM_THEMECHANGED
        | WM_DPICHANGED
        | WM_DWMCOMPOSITIONCHANGED
        | WM_SETTINGCHANGE => {
            if msg != WM_SIZE {
                extend(hwnd);
            }
            bar.measure(hwnd);
            InvalidateRect(hwnd, std::ptr::null(), 0);
        }
        _ => {}
    }
    let mut result = 0;
    if DwmDefWindowProc(hwnd, msg, w, l, &mut result) != 0
        && (msg != WM_NCHITTEST || (result != 0 && result != HTCLIENT as LRESULT))
    {
        return result;
    }
    if msg == WM_NCHITTEST {
        return bar.hit(hwnd, l);
    }
    DefSubclassProc(hwnd, msg, w, l)
}
