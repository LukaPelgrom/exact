//! The engine posts a snapshot. The STA returns one choice on the input queue.
use super::*;
use display::host::shortcut::Shortcut;
use std::sync::{atomic::Ordering, Arc};

pub(super) const SHOW: u32 = WM_APP + 3;

struct Request {
    menu: Arc<Shortcut>,
    point: POINT,
    version: u64,
}

#[derive(Default)]
pub(crate) struct Pending {
    request: Option<Request>,
    tracking: bool,
}

type Anchor = Option<(i32, i32)>;

pub(super) fn receive<C: crate::Sources>(
    display: &mut Display<C>,
    message: &mut Message,
) -> Result<Option<Anchor>, String> {
    let view = &display.view;
    let input = view.accept(message);
    if let Some((menu, index)) = message.choice.take() {
        if input.is_some() && message.version == view.targets.version.load(Ordering::Acquire) {
            display.host.invoke_shortcut(&menu, index)?;
        }
    }
    Ok(match input {
        Some(Input::Context(point)) => Some(point),
        _ => None,
    })
}

pub(super) fn queue<C: crate::Sources>(
    handle: usize,
    display: &Display<C>,
    at: Anchor,
) -> Result<(), String> {
    let Some(menu) = display.host.shortcut() else {
        return Ok(());
    };
    let view = &display.view;
    let host = &display.host;
    let (x, y) = if let Some(point) = at {
        point
    } else {
        let Some(c) = host
            .presented()
            .and_then(|p| p.controls.iter().find(|c| c.node == menu.opener()))
        else {
            return Ok(());
        };
        let r = c.rect.intersect(c.clip);
        if r.is_empty() {
            return Ok(());
        }
        let (w, h) = host.size();
        let scale = |x: i32, n: u32, d: u32| (x as f64 * n as f64 / d.max(1) as f64).round() as i32;
        (
            scale(r.x, view.shown.0, w),
            scale(r.y + r.h, view.shown.1, h),
        )
    };
    let mut pending = view.targets.popup.lock().unwrap();
    if !pending.tracking {
        let version = view.targets.version.load(Ordering::Acquire);
        pending.request = Some(Request {
            menu,
            point: POINT { x, y },
            version,
        });
        if unsafe { PostMessageW(handle as HWND, SHOW, 0, 0) } == 0 {
            pending.request = None;
            return Err(error("Posting a shortcut menu"));
        }
    }
    Ok(())
}

pub(super) unsafe fn show(hwnd: HWND, targets: &Targets) -> Option<Message> {
    let Request {
        menu,
        mut point,
        version,
    } = targets.popup.lock().unwrap().request.take()?;
    let live = || GetFocus() == hwnd && targets.version.load(Ordering::Acquire) == version;
    if !live() || ClientToScreen(hwnd, &mut point) == 0 {
        return None;
    }
    let popup = menu::Popup::build(&menu.actions)?;
    // The menu loop dispatches window messages. It must own no locks.
    targets.popup.lock().unwrap().tracking = true;
    let command = TrackPopupMenuEx(
        popup.0,
        TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON,
        point.x,
        point.y,
        hwnd,
        null(),
    );
    targets.popup.lock().unwrap().tracking = false;
    if command <= 0 || !live() {
        return None;
    }
    let mut message = targets.capture(Input::Tick);
    message.version = version;
    message.choice = Some((menu, command as usize - 1));
    Some(message)
}
