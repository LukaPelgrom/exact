//! The system menu that lists a select's options (LLP 1271.002 D5).
//!
//! The engine posts the options it shows. The window's thread returns one.
use super::*;
use crate::tree::{Action, Id};
use display::host::choosing::Choices;
use std::sync::atomic::Ordering;

pub(super) const SHOW: u32 = WM_APP + 44;

struct Request {
    id: Id,
    list: Choices,
    /// The select's box in client pixels.
    under: display::Rect,
    version: u64,
}

#[derive(Default)]
pub(crate) struct Pending {
    request: Option<Request>,
    open: bool,
}

pub(super) fn queue<C: crate::Sources>(handle: usize, display: &mut Display<C>) {
    let Some(node) = display.host.take_opened() else {
        return;
    };
    let host = &display.host;
    let targets = &display.view.targets;
    let shown = host.presented().into_iter().flat_map(|p| &p.controls);
    let place = shown.filter(|c| c.node == node).next_back();
    let (Some(place), Some(list), Some(id)) = (place, host.choices(node), Id::of(host, node))
    else {
        return;
    };
    let grid = display::frame::Grid::new(host.size(), display.view.shown);
    let request = Request {
        id,
        list,
        under: grid.rect(place.rect),
        version: targets.version.load(Ordering::Acquire),
    };
    let mut pending = targets.options.lock().unwrap();
    if !pending.open {
        pending.request = Some(request);
        // Without the message the list stays closed, and another press asks again.
        unsafe { PostMessageW(handle as HWND, SHOW, 0, 0) };
    }
}

pub(super) unsafe fn show(hwnd: HWND, targets: &Targets) -> Option<Message> {
    let request = targets.options.lock().unwrap().request.take()?;
    let live = || targets.version.load(Ordering::Acquire) == request.version;
    let under = request.under;
    let mut corner = POINT {
        x: under.x,
        y: under.y + under.h,
    };
    // A reader can open the list while a field still holds the focus.
    let focus = GetFocus();
    let focused = focus == hwnd || IsChild(hwnd, focus) != 0;
    if !focused || !live() || ClientToScreen(hwnd, &mut corner) == 0 {
        return None;
    }
    let titles = request.list.options.iter();
    let titles: Vec<_> = titles.map(|c| (c.title.clone(), c.enabled)).collect();
    let menu = menu::Popup::build(&titles)?;
    if let Some(at) = request.list.selected {
        let (last, at) = (titles.len() as u32, at as u32 + 1);
        CheckMenuRadioItem(menu.0, 1, last, at, MF_BYCOMMAND);
    }
    // Keep the menu off the select when it has to open upward.
    let keep = TPMPARAMS {
        cbSize: size_of::<TPMPARAMS>() as u32,
        rcExclude: RECT {
            left: corner.x,
            top: corner.y - under.h,
            right: corner.x + under.w,
            bottom: corner.y,
        },
    };
    // The menu runs its own message loop. Hold no lock during it.
    targets.options.lock().unwrap().open = true;
    let flags = TPM_RETURNCMD | TPM_NONOTIFY | TPM_VERTICAL;
    let command = TrackPopupMenuEx(menu.0, flags, corner.x, corner.y, hwnd, &keep);
    targets.options.lock().unwrap().open = false;
    let choice = request
        .list
        .options
        .get(usize::try_from(command).ok()?.checked_sub(1)?)?;
    // The engine compares the option with the page as it is now.
    Some(targets.act(request.id, Action::Choose(choice.clone())))
}
