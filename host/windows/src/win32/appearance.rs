//! Text scale, high contrast and the window's own state (LLP 1271.005 D4).
//!
//! The window's thread writes them. The engine reads them at each turn.
use super::*;
use display::paint::Contrast;
use std::sync::{
    atomic::{AtomicBool, AtomicU32, Ordering},
    Arc, Mutex,
};
use windows::{Foundation::TypedEventHandler, UI::ViewManagement::UISettings};
use windows_sys::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};

/// The person changed the text size.
pub(super) const RESCALE: u32 = WM_APP + 45;

#[derive(Default)]
pub(crate) struct Look {
    /// The system's text scale in percent. Zero reads as 100.
    text: AtomicU32,
    contrast: Mutex<Option<Contrast>>,
    active: AtomicBool,
    /// The date, zone or locale may have changed.
    #[cfg(feature = "place")]
    moved: AtomicBool,
}

pub(super) struct Watch(UISettings, i64);

impl Drop for Watch {
    fn drop(&mut self) {
        let _ = self.0.RemoveTextScaleFactorChanged(self.1);
    }
}

/// `COLORREF` holds blue, green and red from its third byte down.
fn system(index: SYS_COLOR_INDEX) -> u32 {
    let [red, green, blue, _] = unsafe { GetSysColor(index) }.to_le_bytes();
    u32::from_be_bytes([red, green, blue, 255])
}

fn contrast() -> Option<Contrast> {
    let mut state = HIGHCONTRASTW {
        cbSize: size_of::<HIGHCONTRASTW>() as u32,
        ..Default::default()
    };
    let target = (&raw mut state).cast();
    let read = unsafe { SystemParametersInfoW(SPI_GETHIGHCONTRAST, state.cbSize, target, 0) };
    (read != 0 && state.dwFlags & HCF_HIGHCONTRASTON != 0).then(|| Contrast {
        window: system(COLOR_WINDOW),
        text: system(COLOR_WINDOWTEXT),
        link: system(COLOR_HOTLIGHT),
        disabled: system(COLOR_GRAYTEXT),
        button: system(COLOR_BTNFACE),
        button_text: system(COLOR_BTNTEXT),
        highlight: system(COLOR_HIGHLIGHT),
        highlight_text: system(COLOR_HIGHLIGHTTEXT),
    })
}

impl Look {
    /// The window's DPI multiplied by the text scale, so that the page is laid
    /// out for larger text and everything on it stays in proportion.
    pub(super) fn dpi(&self, hwnd: HWND) -> u32 {
        let scale = match self.text.load(Ordering::Acquire) {
            0 => 100,
            percent => percent,
        };
        unsafe { GetDpiForWindow(hwnd) * scale / 100 }
    }

    fn read_text(&self, settings: &UISettings) {
        // Windows offers 100% to 225%.
        let scale = settings.TextScaleFactor().unwrap_or(1.).clamp(1., 2.25);
        let percent = (scale * 100.).round() as u32;
        self.text.store(percent, Ordering::Release);
    }

    pub(super) fn watch(self: &Arc<Self>, hwnd: HWND) -> Option<Watch> {
        *self.contrast.lock().unwrap() = contrast();
        self.active
            .store(unsafe { GetForegroundWindow() } == hwnd, Ordering::Release);
        let settings = theme::settings().ok()?;
        self.read_text(&settings);
        let (look, window) = (Arc::downgrade(self), hwnd as usize);
        let changed = TypedEventHandler::<UISettings, _>::new(move |source, _| {
            if let (Some(settings), Some(look)) = (source.as_ref(), look.upgrade()) {
                look.read_text(settings);
                unsafe { PostMessageW(window as HWND, RESCALE, 0, 0) };
            }
            Ok(())
        });
        let cookie = settings.TextScaleFactorChanged(&changed).ok()?;
        Some(Watch(settings, cookie))
    }

    /// True when the engine has something new to read.
    pub(super) fn message(&self, message: u32, wparam: WPARAM) -> bool {
        match message {
            WM_ACTIVATE => {
                let active = wparam as u32 & 0xffff != WA_INACTIVE;
                self.active.swap(active, Ordering::AcqRel) != active
            }
            #[cfg(feature = "place")]
            WM_TIMECHANGE => !self.moved.swap(true, Ordering::AcqRel),
            WM_SYSCOLORCHANGE | WM_SETTINGCHANGE | WM_THEMECHANGED => {
                let now = contrast();
                let changed = std::mem::replace(&mut *self.contrast.lock().unwrap(), now) != now;
                // A new zone or locale arrives as a setting.
                #[cfg(feature = "place")]
                let changed = changed
                    | (message == WM_SETTINGCHANGE && !self.moved.swap(true, Ordering::AcqRel));
                changed
            }
            _ => false,
        }
    }

    pub(super) fn apply<C: crate::Sources>(
        &self,
        display: &mut Display<C>,
        minimized: bool,
    ) -> Result<(), String> {
        display.host.set_contrast(*self.contrast.lock().unwrap());
        #[cfg(feature = "place")]
        {
            let told = self.moved.swap(false, Ordering::AcqRel);
            display.host.follow_place(told)?;
            let active = self.active.load(Ordering::Acquire);
            display.host.follow_window(active, minimized)?;
        }
        #[cfg(not(feature = "place"))]
        let _ = minimized;
        Ok(())
    }
}
