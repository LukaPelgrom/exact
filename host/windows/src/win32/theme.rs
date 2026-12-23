use super::{Input, Message, Sender, Targets, HWND};
use std::sync::{atomic::Ordering, Weak};
use windows::{
    Foundation::TypedEventHandler,
    UI::ViewManagement::{UIColorType, UISettings},
};
use windows_sys::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE};

pub(super) struct Watch(UISettings, i64);

impl Drop for Watch {
    fn drop(&mut self) {
        let _ = self.0.RemoveColorValuesChanged(self.1);
    }
}

pub fn app_dark_mode(settings: &UISettings) -> Option<bool> {
    let c = settings.GetColorValue(UIColorType::Foreground).ok()?;
    // Windows uses a light foreground for dark apps.
    Some(5 * u16::from(c.G) + 2 * u16::from(c.R) + u16::from(c.B) > 8 * 128)
}

fn update(settings: &UISettings, targets: &Targets) -> bool {
    app_dark_mode(settings).is_some_and(|dark| targets.dark.swap(dark, Ordering::AcqRel) != dark)
}

pub(super) unsafe fn watch(targets: Targets, tx: Weak<Sender<Message>>) -> Option<Watch> {
    let settings = UISettings::new().ok()?;
    let window = targets.clone();
    let changed = TypedEventHandler::<UISettings, _>::new(move |source, _| {
        if let (Some(settings), Some(tx)) = (source.as_ref(), tx.upgrade()) {
            if update(settings, &window) {
                // When the queue is full the next turn will read the new colour.
                let _ = tx.try_send(window.capture(Input::Tick));
            }
        }
        Ok(())
    });
    let cookie = settings.ColorValuesChanged(&changed).ok();
    update(&settings, &targets);
    Some(Watch(settings, cookie?))
}

pub(super) unsafe fn title_bar(hwnd: HWND) {
    DwmSetWindowAttribute(
        hwnd,
        DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
        (&1i32 as *const i32).cast(),
        4,
    );
}
