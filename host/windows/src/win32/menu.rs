use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub(super) struct Popup(pub(super) HMENU);

impl Popup {
    pub(super) fn build(actions: &[(String, bool)]) -> Option<Self> {
        let raw = unsafe { CreatePopupMenu() };
        if raw.is_null() {
            return None;
        }
        let menu = Self(raw);
        for (index, (name, enabled)) in actions.iter().enumerate() {
            let flags = if *enabled {
                MF_STRING
            } else {
                MF_STRING | MF_GRAYED
            };
            let text: Vec<_> = name.replace('&', "&&").encode_utf16().chain([0]).collect();
            if unsafe { AppendMenuW(raw, flags, index + 1, text.as_ptr()) } == 0 {
                return None;
            }
        }
        Some(menu)
    }
}

impl Drop for Popup {
    fn drop(&mut self) {
        unsafe {
            DestroyMenu(self.0);
        }
    }
}
