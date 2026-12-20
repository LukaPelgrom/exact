//! A persisted root state saved by one window reaches the app's other windows
//! (`LLP 1172.009` E7). Each window keeps its own store handle. The shared
//! `ExactApp` orders the saves and tells the other windows which slots to read again.

use crate::app::ExactApp;
use exact_core_plan::RootSettings;
use exact_engine_api::{Cause, Verdict};
use exact_plan::{Plan, SlotsId, Value};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

/// The saves of one app's windows, in the order the store took them.
#[derive(Default)]
pub(crate) struct Saves {
    epoch: AtomicU64,
    /// For each persisted root slot, the epoch and session of its last save.
    last: Mutex<BTreeMap<u32, (u64, u64)>>,
}

/// One window's handle on the store its app shares.
pub(crate) struct Shared {
    store: Arc<dyn RootSettings>,
    app: Arc<ExactApp>,
    session: u64,
    /// The epoch this window has read the other windows' saves up to.
    seen: AtomicU64,
    /// Slots this window is taking from the store. Their turn saves nothing.
    adopting: Mutex<Vec<SlotsId>>,
}

impl RootSettings for Shared {
    fn load(&self, plan: &Plan, id: SlotsId) -> Option<Value> {
        self.store.load(plan, id)
    }

    // Saves run one at a time, so the last one recorded is the value the store holds.
    fn save(&self, plan: &Plan, id: SlotsId, value: &Value) {
        if self.adopting.lock().unwrap().contains(&id) {
            return;
        }
        let saves = &self.app.saves;
        {
            let mut last = saves.last.lock().unwrap();
            self.store.save(plan, id, value);
            let epoch = saves.epoch.load(Ordering::Relaxed) + 1;
            last.insert(id.0, (epoch, self.session));
            saves.epoch.store(epoch, Ordering::Release);
        }
        self.app.wake_siblings(self.session);
    }
}

impl<const DATA: bool, const EDITS: bool, const ROUTES: bool, const SELECT: u32>
    crate::CoreEngine<DATA, EDITS, ROUTES, SELECT>
where
    Self: crate::DataPath,
{
    /// Route this window's saves through the app it attached to. The store is
    /// installed first, and the session opens afterwards.
    pub(crate) fn share_root_settings(&mut self) {
        let store = match self.shared_settings.take() {
            Some(previous) => previous.store.clone(),
            None => match self.admitted.root_settings() {
                Some(store) => store.clone(),
                None => return,
            },
        };
        let Some(app) = self.window.app.clone() else {
            return;
        };
        let shared = Arc::new(Shared {
            store,
            seen: AtomicU64::new(app.saves.epoch.load(Ordering::Acquire)),
            app,
            session: self.view.scene.session(),
            adopting: Mutex::default(),
        });
        self.admitted.set_root_settings(shared.clone());
        self.shared_settings = Some(shared);
    }

    /// Read again each slot another window saved, and settle the values that
    /// differ in one turn. An absent or invalid stored value and a refused
    /// turn leave this window's value alone. No window removes a setting, so
    /// an absent value is a save the store did not keep.
    pub(crate) fn adopt_saved_settings(&mut self) {
        let Some(shared) = &self.shared_settings else {
            return;
        };
        let (saves, seen) = (&shared.app.saves, shared.seen.load(Ordering::Relaxed));
        if saves.epoch.load(Ordering::Acquire) == seen {
            return;
        }
        let slots: Vec<SlotsId> = {
            let last = saves.last.lock().unwrap();
            // A refused turn is not tried again: the same values would be
            // refused before every input. The slot's next save offers it again.
            let epoch = saves.epoch.load(Ordering::Relaxed);
            shared.seen.store(epoch, Ordering::Relaxed);
            last.iter()
                .filter(|(_, &(epoch, by))| epoch > seen && by != shared.session)
                .map(|(&slot, _)| SlotsId(slot))
                .collect()
        };
        // A session that has not opened reads the store when it boots.
        let Some(session) = self.session.as_mut() else {
            return;
        };
        let plan = &self.plan;
        let writes: Vec<(SlotsId, Value)> = slots
            .into_iter()
            .filter_map(|id| {
                let value = shared.store.load(plan, id)?;
                (value.conforms(plan, plan.slot(id).ty) && session.slot(id) != Some(&value))
                    .then_some((id, value))
            })
            .collect();
        if writes.is_empty() {
            return;
        }
        let shared = shared.clone();
        *shared.adopting.lock().unwrap() = writes.iter().map(|(id, _)| *id).collect();
        let settled = session.write_slots(writes, Vec::new());
        shared.adopting.lock().unwrap().clear();
        let cause = Cause::Open(self.url.clone());
        match settled {
            Ok(changed) => {
                let windows = self.project_changes(&changed, false);
                let session = self.session.as_ref().expect("committed session");
                let recorded = changed
                    .into_iter()
                    .filter_map(|id| Some(crate::journal::write(&self.plan, id, session.slot(id)?)))
                    .collect();
                self.record(cause, Verdict::Accepted, recorded);
                self.apply_changes(windows);
            }
            Err(error) => {
                let index = self.log.next_index();
                let (reason, verdict) = crate::refusal::Reason::delivery(None, error);
                self.log.refused.push((index, reason));
                self.record(cause, verdict, Vec::new());
            }
        }
    }
}
