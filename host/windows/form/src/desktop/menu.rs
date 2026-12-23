//! The native menu bar of a fixed form. Windows owns its keyboard
//! navigation and its accessible items.
use super::*;
use exact_windows_editor::tsf::EditTarget;
use exact_windows_form::Menu;
use windows_core::{Owned, HSTRING, PCWSTR};

// Application commands stay between the field commands and the system menu.
const FIRST: usize = 0x1000;
const END: usize = 0xf000;

pub(super) struct Bar {
    items: Menu,
    pub(super) displayed: Cell<u64>,
    /// The focused field and its selection when a menu opened.
    target: Cell<Option<(HWND, EditTarget)>>,
}

/// The Delete command of a field's own menu has no key, so the bar leaves it out.
unsafe fn edit_items(field: Option<&Control>) -> impl Iterator<Item = (u32, PCWSTR, u8, bool)> {
    let store = field.map(Control::store);
    let private = field.is_some_and(Control::is_private);
    Control::edit_items(store.as_ref().map(|s| s.get()), private)
        .into_iter()
        .filter(|item| item.0 != WM_CLEAR)
}

impl Bar {
    pub(super) fn forget_target(&self) {
        self.target.take();
    }
}

impl Window {
    pub(super) unsafe fn attach_menu(&self, items: Menu, edits: bool, shown: u64) -> Result<()> {
        if items.len() > END - FIRST {
            return Err(E_INVALIDARG.into());
        }
        let bar = Owned::new(CreateMenu()?);
        for (title, placements) in [
            (w!("&File"), ["file", "app"]),
            (w!("&Edit"), ["edit", ""]),
            (w!("&View"), ["view", ""]),
            (w!("&Help"), ["help", "about"]),
        ] {
            let popup = Owned::new(CreatePopupMenu()?);
            if placements[0] == "edit" && edits {
                for (id, label, key, _) in edit_items(None) {
                    // A command that claims the key replaces the standard item.
                    if !items.iter().any(|item| item.key == Some(key)) {
                        AppendMenuW(*popup, MF_GRAYED, id as usize, label)?;
                    }
                }
            }
            for (i, item) in items.iter().enumerate() {
                if !placements.contains(&item.placement.as_str()) {
                    continue;
                }
                let mut label = format!("&{}", item.title.replace('&', "&&"));
                if let Some(key) = item.key {
                    label.push_str(&format!("\tCtrl+{}", char::from(key)));
                }
                AppendMenuW(*popup, MF_STRING, FIRST + i, &HSTRING::from(label))?;
            }
            if GetMenuItemCount(Some(*popup)) > 0 {
                AppendMenuW(*bar, MF_POPUP, popup.0 as usize, title)?;
                std::mem::forget(popup);
            }
        }
        SetMenu(self.hwnd, Some(*bar))?;
        // The window destroys its own bar and the popups in it.
        std::mem::forget(bar);
        let attached = Bar {
            items,
            displayed: Cell::new(shown),
            target: Cell::default(),
        };
        self.menu.set(attached).map_err(|_| E_FAIL.into())
    }

    /// Show which edit commands the focused field accepts now.
    pub(super) unsafe fn prepare_menu(&self, popup: HMENU, index: i32) -> Result<()> {
        // The context menu of a field arrives here too.
        if popup.is_invalid() || popup != GetSubMenu(GetMenu(self.hwnd), index) {
            return Ok(());
        }
        let Some(bar) = self.menu.get() else {
            return Ok(());
        };
        bar.forget_target();
        let field = self.field(GetFocus());
        let field = match field.as_deref() {
            Some(field) if !self.closing() && field.prepare_command(self)? => Some(field),
            _ => None,
        };
        bar.target
            .set(field.and_then(|f| Some((f.hwnd, f.store().edit_target()?))));
        for (id, _, _, enabled) in edit_items(field) {
            let state = if enabled { MF_ENABLED } else { MF_GRAYED };
            let _ = EnableMenuItem(popup, id, MF_BYCOMMAND | state);
        }
        Ok(())
    }

    pub(super) unsafe fn menu_command(&self, id: usize) -> Result<()> {
        let Some(bar) = self.menu.get().filter(|_| !self.closing()) else {
            return Ok(());
        };
        // An open menu can pump field input before its command arrives.
        let target = bar.target.take();
        let field = self.field(GetFocus());
        if let Some(item) = id.checked_sub(FIRST).and_then(|i| bar.items.get(i)) {
            if let Some(field) = &field {
                if !field.prepare_command(self)? || self.closing() {
                    return Ok(());
                }
            }
            return self.post(Event::Press {
                button: item.id,
                displayed: bar.displayed.get(),
            });
        }
        let (Some(field), Some((hwnd, target))) = (field, target) else {
            return Ok(());
        };
        let current = || field.store().edit_target().as_ref() == Some(&target);
        let state = GetMenuState(GetMenu(self.hwnd), id as u32, MF_BYCOMMAND);
        if field.hwnd == hwnd && current() && state & (MF_GRAYED | MF_DISABLED).0 == 0 {
            field.menu_with(
                self,
                LPARAM(-1),
                |_, _| if current() { id as u32 } else { 0 },
            )?;
        }
        Ok(())
    }

    pub(super) unsafe fn menu_key(&self, msg: &MSG) -> Result<bool> {
        let Some(bar) = self.menu.get() else {
            return Ok(false);
        };
        let down = |key: VIRTUAL_KEY| GetKeyState(key.0.into()) < 0;
        if msg.message != WM_KEYDOWN
            || msg.hwnd != GetFocus()
            || !down(VK_CONTROL)
            || down(VK_MENU)
            || down(VK_SHIFT)
            || down(VK_LWIN)
            || down(VK_RWIN)
        {
            return Ok(false);
        }
        let Ok(key) = u8::try_from(msg.wParam.0) else {
            return Ok(false);
        };
        let Some(index) = bar.items.iter().position(|item| item.key == Some(key)) else {
            return Ok(false);
        };
        // Holding the key repeats the message, not the command.
        if msg.lParam.0 & (1 << 30) == 0 {
            self.menu_command(FIRST + index)?;
        }
        Ok(true)
    }
}
