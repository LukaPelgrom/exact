//! One primary press connects the window and engine until release or capture loss.
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Arc, Mutex,
};

pub(crate) struct Press {
    pub ticket: Arc<Ticket>,
    requested: bool,
}

pub(crate) struct Ticket {
    pub at: (i32, i32),
    version: AtomicU64,
    text: Mutex<Option<String>>,
}

impl Press {
    pub fn new(at: (i32, i32)) -> Self {
        Self {
            ticket: Arc::new(Ticket {
                at,
                version: AtomicU64::new(0),
                text: Mutex::default(),
            }),
            requested: false,
        }
    }

    pub fn request(&mut self, point: (i32, i32), slop: (i32, i32), hardware: bool) -> bool {
        let (x, y) = self.ticket.at;
        if self.requested
            || !hardware
            || (point.0.abs_diff(x) < slop.0.max(1) as u32
                && point.1.abs_diff(y) < slop.1.max(1) as u32)
        {
            return false;
        }
        self.requested = true;
        true
    }

    pub fn take(&self, version: u64) -> Option<String> {
        let text = self.ticket.text.lock().unwrap().take()?;
        (self.requested && self.ticket.live(version)).then_some(text)
    }
}

impl Ticket {
    pub fn arm(&self, version: u64) {
        self.version.store(version, Ordering::Release);
    }

    pub fn live(&self, version: u64) -> bool {
        version != 0 && self.version.load(Ordering::Acquire) == version
    }

    pub fn offer(&self, text: String) {
        *self.text.lock().unwrap() = Some(text);
    }
}
