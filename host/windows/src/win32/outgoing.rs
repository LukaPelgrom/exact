//! The window owns capture and OLE. Only the engine can freeze a pressed offer.
use super::{
    lift::{Press, Ticket},
    *,
};
use std::{
    cell::RefCell,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};
use windows::Win32::System::Ole::{DoDragDrop, DROPEFFECT_COPY};
use windows_sys::Win32::UI::Input::{
    GetCurrentInputMessageSource, IMDT_MOUSE, IMO_HARDWARE, INPUT_MESSAGE_SOURCE,
};

const READY: u32 = WM_APP + 13;

#[derive(Default)]
pub(super) struct Window {
    held: RefCell<Option<Press>>,
    running: RefCell<Option<Arc<AtomicBool>>>,
}

unsafe fn mouse() -> bool {
    let mut source = INPUT_MESSAGE_SOURCE::default();
    GetCurrentInputMessageSource(&mut source) != 0
        && source.deviceType == IMDT_MOUSE
        && source.originId == IMO_HARDWARE
        && GetAsyncKeyState(VK_LBUTTON as i32) < 0
}

impl Window {
    pub(super) unsafe fn down(&self, hwnd: HWND, x: i32, y: i32) -> Option<Arc<Ticket>> {
        let press = (mouse() && GetForegroundWindow() == hwnd && self.running.borrow().is_none())
            .then(|| Press::new((x, y)));
        let ticket = press.as_ref().map(|p| p.ticket.clone());
        self.held.replace(press);
        ticket
    }

    pub(super) unsafe fn handle(
        &self,
        port: &Port,
        msg: u32,
        param: WPARAM,
        point: LPARAM,
    ) -> bool {
        let hwnd = port.hwnd;
        match msg {
            WM_CLOSE | WM_ENDSESSION | WM_KILLFOCUS | WM_CANCELMODE | WM_NCDESTROY | STOPPED => {
                self.held.take();
                if let Some(stop) = self.running.borrow().as_ref() {
                    stop.store(true, Ordering::Release);
                }
            }
            WM_LBUTTONUP | WM_CAPTURECHANGED => {
                self.held.take();
            }
            WM_KEYDOWN if param == VK_ESCAPE as usize => {
                self.held.take();
            }
            WM_MOUSEMOVE
                if param & 1 != 0 && GetCapture() == hwnd && self.held.borrow().is_some() =>
            {
                let at = (point as i16 as i32, (point >> 16) as i16 as i32);
                let dpi = GetDpiForWindow(hwnd);
                let size = (
                    GetSystemMetricsForDpi(SM_CXDRAG, dpi),
                    GetSystemMetricsForDpi(SM_CYDRAG, dpi),
                );
                let live = GetForegroundWindow() == hwnd && GetFocus() == hwnd && mouse();
                if let Some(p) = self.held.borrow_mut().as_mut() {
                    if p.request(at, size, live) {
                        let mut event = port.targets.capture(Input::Tick);
                        event.lift = Some(p.ticket.clone());
                        if let Err(TrySendError::Full(_)) = port.tx.try_send(event) {
                            PostQuitMessage(2);
                        }
                    }
                }
            }
            READY => {
                self.show(port);
                return true;
            }
            _ => (),
        }
        false
    }

    unsafe fn show(&self, port: &Port) {
        let hwnd = port.hwnd;
        let version = || port.targets.version.load(Ordering::Acquire);
        let original = version();
        let Some(text) = self.held.borrow().as_ref().and_then(|p| p.take(original)) else {
            return;
        };
        self.held.take();
        let active = || {
            GetForegroundWindow() == hwnd
                && GetFocus() == hwnd
                && IsWindowVisible(hwnd) != 0
                && GetAsyncKeyState(VK_LBUTTON as i32) < 0
                && GetAsyncKeyState(VK_ESCAPE as i32) >= 0
        };
        if GetCapture() != hwnd || !active() {
            return;
        }
        let Ok(data) = ole::data(text) else { return };
        let stop = Arc::new(AtomicBool::new(false));
        self.running.replace(Some(stop.clone()));
        // ReleaseCapture and DoDragDrop can dispatch messages into this window.
        if ReleaseCapture() != 0
            && active()
            && version() == original
            && !stop.load(Ordering::Acquire)
        {
            let mut effect = Default::default();
            let status = DoDragDrop(&data, &ole::source(stop), DROPEFFECT_COPY, &mut effect);
            if status.is_err() {
                eprintln!("Windows text drag failed with {status:?}");
            }
        }
        self.running.take();
    }
}

pub(super) fn receive<C: crate::Sources>(
    handle: usize,
    display: &mut Display<C>,
    message: &mut Message,
) -> Option<Arc<Ticket>> {
    let ticket = message.lift.take()?;
    let view = &display.view;
    match view.accept(message)? {
        Input::Down(..) => return Some(ticket),
        Input::Tick if ticket.live(view.targets.version.load(Ordering::Acquire)) => {
            let (x, y) = ticket.at;
            let at = crate::position(&display.host, Some(view), x, y);
            if let Some(source) = display.host.take_drag_source(at) {
                let text = source.text();
                if !text.is_empty() && text.len() <= 64 * 1024 {
                    ticket.offer(text.to_owned());
                    unsafe {
                        PostMessageW(handle as _, READY, 0, 0);
                    }
                }
            }
        }
        _ => (),
    }
    None
}
