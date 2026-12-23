//! Reserve one Print Screen chord across the desktop for the life of its window.
use super::*;
use windows_sys::Win32::System::Registry::*;

const ID: i32 = 1;

pub(super) struct Hotkey {
    hwnd: HWND,
    key: &'static str,
    chord: LPARAM,
    // Buttons are published only while a watch is alive.
    _watch: crate::buttons::Watch,
}

/// A successful registration cannot rule out that Windows captures the screen on
/// bare Print Screen. Trust only a setting that turns the capture off.
unsafe fn captures_screen() -> bool {
    let mut enabled = 1u32;
    let result = RegGetValueW(
        HKEY_CURRENT_USER,
        w!("Control Panel\\Keyboard"),
        w!("PrintScreenKeyForSnippingEnabled"),
        RRF_RT_REG_DWORD,
        null_mut(),
        (&raw mut enabled).cast(),
        &mut 4,
    );
    result != ERROR_SUCCESS || enabled != 0
}

impl Hotkey {
    pub(super) unsafe fn register(
        hwnd: HWND,
        key: &'static str,
        targets: &Targets,
    ) -> Result<Self, String> {
        let modifiers = match key {
            "PrintScreen" if captures_screen() => {
                return Err("Windows may reserve PrintScreen for screen capture. Use Control+Shift+PrintScreen.".into());
            }
            "PrintScreen" => 0,
            _ => MOD_CONTROL | MOD_SHIFT,
        };
        if RegisterHotKey(hwnd, ID, MOD_NOREPEAT | modifiers, VK_SNAPSHOT.into()) == 0 {
            let refused = format!("Cannot register {key}. Release it or choose another shortcut");
            return Err(error(&refused));
        }
        Ok(Self {
            hwnd,
            key,
            chord: (VK_SNAPSHOT as isize) << 16 | modifiers as isize,
            _watch: targets.watch_buttons(),
        })
    }

    pub(super) fn pressed(&self, id: WPARAM, chord: LPARAM) -> Option<&'static str> {
        (id == ID as usize && chord == self.chord).then_some(self.key)
    }
}

impl Drop for Hotkey {
    fn drop(&mut self) {
        unsafe { UnregisterHotKey(self.hwnd, ID) };
    }
}
