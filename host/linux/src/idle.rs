use std::{sync::mpsc, time::Duration};

// Wake once after a burst to release the VM shell. A quiet window
// then waits indefinitely with the module template still cached.
pub(crate) fn after_turn<T>(
    recv: &mpsc::Receiver<T>,
    idle: Duration,
    release: impl FnOnce(),
) -> Option<T> {
    match recv.recv_timeout(idle) {
        Ok(request) => Some(request),
        Err(mpsc::RecvTimeoutError::Disconnected) => None,
        Err(mpsc::RecvTimeoutError::Timeout) => {
            release();
            recv.recv().ok()
        }
    }
}

#[cfg(test)]
#[path = "../tests/desktop/worker.rs"]
mod tests;
