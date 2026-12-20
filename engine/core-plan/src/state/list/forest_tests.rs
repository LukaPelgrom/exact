use super::*;
use exact_core::table_work::TableWork;

pub(super) fn registry(previous: &Registry, work: &TableWork) -> Registry {
    let mut next = Registry::default();
    for (key, window) in previous.mounted.iter() {
        next.mounted.put(key, window.clone());
        work.count(|count| count.port_registry_entries += 1);
    }
    for (path, id) in previous.paths.iter() {
        next.paths.insert(Rc::from(&**path), *id);
        work.count(|count| count.port_registry_entries += 1);
    }
    next
}

pub(super) fn subscribers(previous: &Directory<()>, work: &TableWork) -> Directory<()> {
    let mut next = Directory::default();
    for (key, ()) in previous.iter() {
        next.put(key, ());
        work.count(|count| count.port_subscriber_entries += 1);
    }
    next
}

impl<const DATA: bool, const SELECT: u32> crate::state::Session<DATA, SELECT> {
    /// Seed: whole renders preview every row of a window under tabs.
    pub(crate) fn preview_window_panels(&mut self) {
        let region = self.state.as_mut().unwrap().region.as_mut().unwrap();
        let payload = region.program.downcast_mut::<Payload>().unwrap();
        payload.windows.preview_panels = true;
    }

    /// Seed: the windows' selection runs again on no cell it read.
    pub(crate) fn forget_selection_cells(&mut self) {
        let region = self.state.as_mut().unwrap().region.as_mut().unwrap();
        let payload = region.program.downcast_mut::<Payload>().unwrap();
        payload.windows.forget_cells = true;
    }

    /// The window rows whole renders have previewed for the selection.
    pub(crate) fn window_previews(&self) -> usize {
        let region = self.state.as_ref().unwrap().region.as_ref().unwrap();
        let payload = region.program.downcast_ref::<Payload>().unwrap();
        payload.windows.previewed.get()
    }
}

impl Windows {
    pub(in crate::state) fn charges(&self) -> (usize, usize) {
        (self.budget.outer, self.budget.windows)
    }

    pub(in crate::state::list) fn index_entries(
        &self,
        id: SlotId,
        cell: usize,
    ) -> ([*const (); 2], Directory<()>) {
        let window = self.registry.mounted.get(slot_key(id)).unwrap();
        let path = self.registry.paths.get_key_value(&*window.list.site.node);
        let entries = [
            core::ptr::from_ref(window).cast(),
            Rc::as_ptr(path.unwrap().0).cast(),
        ];
        (entries, self.readers[cell].clone())
    }
}
