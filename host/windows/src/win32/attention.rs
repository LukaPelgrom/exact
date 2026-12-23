#[derive(Default)]
pub(crate) struct Attention {
    epoch: u64,
    minimized: bool,
    pending: bool,
    flashing: bool,
}

impl Attention {
    pub(crate) fn epoch(&self) -> u64 {
        self.epoch
    }

    pub(crate) fn resize(&mut self, minimized: bool) -> bool {
        if self.minimized == minimized {
            return false;
        }
        self.epoch += 1;
        self.minimized = minimized;
        self.pending = false;
        std::mem::take(&mut self.flashing)
    }

    pub(crate) fn request(&mut self, epoch: u64) -> bool {
        if !self.minimized || self.epoch != epoch || self.pending {
            return false;
        }
        self.pending = true;
        true
    }

    pub(crate) fn take(&mut self, foreground: bool) -> bool {
        if !std::mem::take(&mut self.pending) || foreground {
            return false;
        }
        self.flashing = true;
        true
    }
}
