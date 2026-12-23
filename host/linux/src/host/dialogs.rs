//! What a dialog does with the focus and with a press outside it (LLP 1271.005 D2).
use super::*;

#[derive(Default)]
pub(super) struct Dialogs {
    /// Each open dialog, with the focus it took over.
    open: Vec<(String, Option<u32>)>,
    /// The dialog that the current press began outside.
    outside: Option<String>,
    /// A dialog that an action closed, until its `close` handler runs.
    closed: Vec<u32>,
    /// The box that holds the topmost alert's buttons.
    pub(super) actions: Option<u32>,
}

impl<
        C: Calls,
        H: Http,
        const DATA: bool,
        const EDITS: bool,
        const ROUTES: bool,
        const SELECT: u32,
    > Host<C, H, DATA, EDITS, ROUTES, SELECT>
where
    CoreEngine<DATA, EDITS, ROUTES, SELECT>: DataPath,
{
    /// An opened dialog takes the focus. A closed one returns it.
    pub(super) fn follow_dialogs(&mut self) {
        let top = self.companion.open_modals.last();
        let row = top.and_then(|id| self.snapshot.item(self.find(id)?));
        self.dialogs.actions = row.and_then(|item| {
            let last = self.snapshot.item(*item.children.last()?)?.node;
            let [_, part] = self.engine.dialog_facts(last.node, last.generation);
            (part.as_deref() == Some("actions")).then_some(last.node)
        });
        let now = &self.companion.open_modals;
        let old = &mut self.dialogs.open;
        let same = old.iter().zip(now).take_while(|(a, b)| a.0 == **b).count();
        let opened = now[same..].to_vec();
        let mut focus = self.focus;
        if let Some((_, before)) = old.drain(same..).next() {
            focus = before;
        }
        for id in opened {
            self.dialogs.open.push((id.clone(), focus));
            focus = self.find(&id).and_then(|dialog| self.first_stop(dialog));
        }
        if focus != self.focus {
            self.set_focus(focus.filter(|&id| self.snapshot.item(id).is_some()));
        }
    }

    pub(super) fn note_closed(&mut self, id: &str) {
        if self.companion.open_modals.iter().any(|open| open == id) {
            self.dialogs.closed.extend(self.find(id));
        }
    }

    /// Returns whether a `close` handler has something to run.
    pub(super) fn report_closed(&mut self) -> Result<bool, String> {
        let closed = std::mem::take(&mut self.dialogs.closed);
        for &node in &closed {
            self.engine.terminal_dialog_event(node, false)?;
        }
        Ok(!closed.is_empty())
    }

    /// The field marked `autofocus`, or the first control, in reading order.
    fn first_stop(&self, dialog: u32) -> Option<u32> {
        let takes = |&node: &u32| {
            let flags = self.snapshot.item(node).map_or(0, |item| item.node.flags);
            let meta = self.companion.node(node);
            flags & flag::DISABLED == 0
                && flags & (flag::FOCUSABLE | flag::EDITABLE) != 0
                && self.inside(node, dialog)
                && !meta.is_some_and(|m| m.negative_tab_index)
        };
        let order = self.snapshot.all_reading_order();
        let stops: Vec<u32> = order.iter().copied().filter(takes).collect();
        let wanted = |&&node: &&u32| {
            let field = self.companion.node(node);
            field.is_some_and(|m| m.preferences.as_ref().is_some_and(|p| p.autofocus))
        };
        stops.iter().find(wanted).or(stops.first()).copied()
    }

    /// Whether `closedby` lets a person close the dialog by `way`, which is
    /// `any` for a press outside it and `closerequest` for Escape.
    pub(super) fn dismissible(&self, id: &str, way: &str) -> bool {
        let row = self.find(id).and_then(|node| self.snapshot.item(node));
        let rule = row.and_then(|item| {
            let node = item.node;
            let [rule, _] = self.engine.dialog_facts(node.node, node.generation);
            rule
        });
        match rule.as_deref() {
            Some("none") => false,
            Some("any") => true,
            _ => way == "closerequest",
        }
    }

    pub(super) fn press_outside(&mut self, x: f32, y: f32) {
        self.dialogs.outside = self.outside(x, y);
    }

    /// Close the dialog that the whole press was outside of.
    pub(super) fn release_outside(&mut self, x: f32, y: f32) -> Result<(), String> {
        match self.dialogs.outside.take() {
            Some(id) if self.outside(x, y).as_ref() == Some(&id) => self.close_dialog(&id, true),
            _ => Ok(()),
        }
    }

    fn outside(&self, x: f32, y: f32) -> Option<String> {
        let card = self.presented.as_ref()?.card?;
        let top = self.companion.open_modals.last()?;
        (!card.contains(x as i32, y as i32) && self.dismissible(top, "any")).then(|| top.clone())
    }
}
