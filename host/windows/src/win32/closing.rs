//! Only the window thread knows if the draft is still the one the app saw.
use super::{error, Display, Input, Port, PostMessageW, HWND, WM_APP, WM_CLOSE};
use std::{cell::Cell, sync::mpsc};

const DECIDED: u32 = WM_APP + 9;

#[cfg(feature = "fields")]
const COUNT: usize = crate::field::LIMIT;
#[cfg(not(feature = "fields"))]
const COUNT: usize = 0;

type Decision = ([u64; COUNT], mpsc::Sender<bool>);
pub(super) type Decisions = mpsc::Sender<Decision>;

pub(super) struct Guard {
    waiting: Cell<bool>,
    pub(super) revisions: [Cell<u64>; COUNT],
    decisions: mpsc::Receiver<Decision>,
}

pub(super) fn pair(enabled: bool) -> (Option<Guard>, Option<Decisions>) {
    if !enabled {
        return (None, None);
    }
    let (tx, decisions) = mpsc::channel();
    (
        Some(Guard {
            waiting: Cell::new(false),
            revisions: Default::default(),
            decisions,
        }),
        Some(tx),
    )
}

unsafe fn ready(port: &Port) -> bool {
    #[cfg(feature = "text-export")]
    if port.targets.copies.lock().unwrap().saving() {
        return false;
    }
    #[cfg(feature = "fields")]
    for field in port.controls() {
        if field.finish_input(port).is_err() || field.store().edit_target().is_none() {
            return false;
        }
    }
    true
}

pub(super) unsafe fn handle(port: &Port, message: u32) -> bool {
    let Some(guard) = &port.guard else {
        return false;
    };
    match message {
        WM_CLOSE => {
            if !guard.waiting.replace(true)
                && (!ready(port)
                    || port
                        .tx
                        .try_send(port.targets.capture(Input::Close))
                        .is_err())
            {
                guard.waiting.set(false);
            }
        }
        DECIDED => {
            if let Ok((revision, reply)) = guard.decisions.try_recv() {
                let exit = ready(port) && revision == guard.revisions.each_ref().map(Cell::get);
                let _ = reply.send(exit);
                if exit {
                    super::PostQuitMessage(0);
                    return true;
                }
            }
            guard.waiting.set(false);
        }
        _ => return false,
    }
    true
}

pub(super) fn notify(handle: usize) -> Result<(), String> {
    if unsafe { PostMessageW(handle as HWND, DECIDED, 0, 0) } == 0 {
        return Err(error("posting the close decision"));
    }
    Ok(())
}

pub(super) fn commit<C: crate::Sources>(
    handle: usize,
    decisions: &Decisions,
    _display: &Display<C>,
) -> Result<bool, String> {
    #[cfg(feature = "fields")]
    let revision = _display
        .view
        .entries
        .each_ref()
        .map(|field| field.as_ref().map_or(0, |entry| entry.accepted));
    #[cfg(not(feature = "fields"))]
    let revision = [];
    let (tx, answer) = mpsc::channel();
    if decisions.send((revision, tx)).is_err() {
        return Ok(true);
    }
    notify(handle)?;
    // Dropping the port releases the worker even during forced shutdown.
    Ok(answer.recv().unwrap_or(true))
}
