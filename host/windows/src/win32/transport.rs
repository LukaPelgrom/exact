//! The window owns the system session across changes of decoder.
use super::playback::{button, Status};
use super::{Held, Input, Message, Port, Sender};
use std::sync::{Arc, Mutex};
use windows::{
    core::{factory, h, Result},
    Foundation::TypedEventHandler,
    Media::{
        MediaPlaybackStatus as Playback, MediaPlaybackType,
        SystemMediaTransportControls as Controls,
        SystemMediaTransportControlsButtonPressedEventArgs as Pressed,
    },
    Win32::{Foundation::HWND, System::WinRT::ISystemMediaTransportControlsInterop},
};
use windows_sys::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

pub(super) const UPDATE: u32 = WM_APP + 8;

pub(super) fn publish(hwnd: usize, slot: Option<&Mutex<Status>>, paused: Option<bool>) {
    let Some(slot) = slot else { return };
    let post = slot.lock().unwrap().publish(paused);
    if post && unsafe { PostMessageW(hwnd as _, UPDATE, 0, 0) } == 0 {
        *slot.lock().unwrap() = Status::default();
    }
}

pub(super) struct Panel {
    controls: Controls,
    token: Option<i64>,
    route: Option<Arc<Sender<Message>>>,
}

impl Panel {
    fn open(port: &Port) -> Result<Self> {
        let interop = factory::<Controls, ISystemMediaTransportControlsInterop>()?;
        let mut panel = Self {
            controls: unsafe { interop.GetForWindow(HWND(port.hwnd))? },
            token: None,
            route: None,
        };
        let controls = &panel.controls;
        controls.SetIsEnabled(false)?;
        controls.SetIsPlayEnabled(true)?;
        controls.SetIsPauseEnabled(true)?;
        let display = controls.DisplayUpdater()?;
        display.ClearAll()?;
        display.SetType(MediaPlaybackType::Music)?;
        display.MusicProperties()?.SetTitle(h!("Player"))?;
        display.Update()?;

        let targets = port.targets.clone();
        let tx = Arc::downgrade(panel.route.insert(Arc::new(port.tx.clone())));
        let handler = TypedEventHandler::<Controls, Pressed>::new(move |_, args| {
            if let (Some(args), Some(tx)) = (args.as_ref(), tx.upgrade()) {
                if let Some(key) = button(args.Button()?) {
                    let stroke = Input::Stroke(key, Held::default(), false);
                    let _ = tx.try_send(targets.capture(stroke));
                }
            }
            Ok(())
        });
        panel.token = Some(controls.ButtonPressed(&handler)?);
        Ok(panel)
    }
}

impl Drop for Panel {
    fn drop(&mut self) {
        self.route = None;
        if let Some(token) = self.token {
            let _ = self.controls.RemoveButtonPressed(token);
        }
        let _ = self.controls.SetPlaybackStatus(Playback::Closed);
        let _ = self.controls.SetIsEnabled(false);
        if let Ok(display) = self.controls.DisplayUpdater() {
            let _ = display.ClearAll();
            let _ = display.Update();
        }
    }
}

pub(super) fn update(panel: &mut Option<Panel>, port: &Port) {
    let slot = port.targets.playback.as_ref();
    let pending = slot.and_then(|s| s.lock().unwrap().take());
    let Some(paused) = pending else { return };
    *panel = paused.and_then(|paused| {
        let active = panel.take().or_else(|| Panel::open(port).ok())?;
        let status = if paused {
            Playback::Paused
        } else {
            Playback::Playing
        };
        active.controls.SetPlaybackStatus(status).ok()?;
        active.controls.SetIsEnabled(true).ok()?;
        Some(active)
    });
}
