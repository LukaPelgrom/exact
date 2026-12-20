use crate::{Refusal, Session};
use exact_game_core::publish::{Names, PublicationChange};
use exact_game_core::{Lifetime, Publish, Sim};

mod work;

/// A host cursor: withdrawals discard cached bytes; reset reconciles every name.
#[derive(Default)]
pub struct PublicationReader {
    history: Option<Lifetime>,
    serial: u64,
    reset: u64,
    epoch: u64,
    snapshot: bool,
    values: Vec<Publish>,
    names: Names,
    work: work::Work,
}
impl PublicationReader {
    fn accept(
        &mut self,
        change: &PublicationChange,
        reset: bool,
        each: &mut dyn FnMut(&PublicationChange),
    ) {
        self.work.accept();
        if let Some(value) = change.value() {
            if let Some(at) = self.names.get(value.name()) {
                let held = &mut self.values[at];
                if !reset && held.born() == value.born() && held.bytes() == value.bytes() {
                    return;
                }
                *held = value.clone();
            } else {
                self.names.insert(value.name(), self.values.len());
                self.values.push(value.clone());
            }
        } else if let Some(at) = self.names.remove(change.name()) {
            self.values.swap_remove(at);
            if let Some(moved) = self.values.get(at) {
                self.names.insert(moved.name(), at);
            }
        } else {
            return;
        }
        self.work.callback();
        each(change);
    }
    fn history(&mut self, sim: &Sim) -> u64 {
        let lifetime_changed = self.history.as_ref() != Some(sim.lifetime());
        if lifetime_changed || self.reset != sim.looks().reset_serial() {
            if lifetime_changed {
                self.work.new_lifetime();
            }
            self.history = Some(sim.lifetime().clone());
            self.reset = sim.looks().reset_serial();
            self.epoch = self.epoch.wrapping_add(1);
            self.snapshot = true;
        }
        self.epoch
    }
    fn take(&mut self, sim: &Sim, each: &mut dyn FnMut(&PublicationChange)) {
        let looks = sim.looks();
        self.history(sim);
        let reset = self.snapshot;
        if reset || looks.starts_over(self.serial) {
            let mut at = 0;
            while at < self.values.len() {
                let name = self.values[at].name();
                self.work.accept();
                if looks.has_publication(name) {
                    at += 1;
                } else {
                    self.accept(&PublicationChange::withdrawn(name), false, each);
                }
            }
            for value in looks.publications() {
                self.accept(&PublicationChange::stated(value.clone()), reset, each);
            }
        } else {
            for changed in looks.publication_changes(self.serial) {
                self.work.lookup();
                if let Some(value) = looks.publication(changed.name()) {
                    self.accept(&PublicationChange::stated(value.clone()), false, each);
                } else {
                    self.accept(&PublicationChange::withdrawn(changed.name()), false, each);
                }
            }
        }
        self.snapshot = false;
        self.serial = looks.serial();
        self.work.observe(looks);
    }
    /// Retained record and payload counts for the development cost check.
    #[cfg(debug_assertions)]
    pub fn retained(&self) -> (usize, usize) {
        (
            self.values.len(),
            self.values.iter().map(|p| p.bytes().len()).sum(),
        )
    }
}
impl<V: crate::ViewStorage> Session<V> {
    /// Attaches an independent reader whose first take includes every current value.
    pub fn publications(&self) -> PublicationReader {
        PublicationReader::default()
    }

    /// Identifies a snapshot independently of publication credit, including an empty history.
    pub fn publication_history(&mut self, reader: &mut PublicationReader) -> Result<u64, Refusal> {
        self.read(|sim| reader.history(sim))
    }

    /// Takes changes or a reset's whole record; refuses unmade or poisoned sessions.
    pub fn take_publications(
        &mut self,
        reader: &mut PublicationReader,
        each: &mut dyn FnMut(&PublicationChange),
    ) -> Result<(), Refusal> {
        self.read(|sim| reader.take(sim, each))
    }
}

#[cfg(all(test, debug_assertions))]
mod tests;
