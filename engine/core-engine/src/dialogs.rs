//! Native dialog and popover commands on [`CoreEngine`].
//! Compiled only under `#[cfg(all(exact_native, not(exact_core_no_std)))]`.
use super::*;

#[cfg(exact_invokers)]
pub(super) struct Opener {
    source: (u32, u32),
    // An idle button may acquire a target on press. Back already has one.
    modal: Option<(u32, u32)>,
    after: usize,
}

#[derive(Default)]
pub(super) struct DialogState {
    pub(super) selected: bool,
    pending: Vec<DialogCommand>,
    #[cfg(exact_invokers)]
    pub(super) openers: Vec<Opener>,
    pub(super) in_flight: Option<(Acknowledgement, Vec<DialogCommand>)>,
    pub(super) presented: Vec<Node>,
    #[cfg(all(exact_canvas_pans, exact_dialogs))]
    pub(super) pan_interrupted: bool,
    #[cfg(all(exact_canvas_pans, exact_dialogs))]
    pub(super) invoker_shows: Vec<Node>,
    #[cfg(all(exact_canvas_pans, exact_dialogs))]
    pub(super) live_request: Option<u64>,
}

impl DialogState {
    #[cfg(exact_invokers)]
    pub(super) fn queue_back(&mut self, source: (u32, u32), target: (u32, u32)) {
        self.openers.push(Opener {
            source,
            modal: Some(target),
            after: self.pending.len(),
        });
    }

    pub(super) fn clear_open(&mut self) {
        self.pending.clear();
        #[cfg(exact_invokers)]
        self.openers.clear();
        self.in_flight = None;
        self.presented.clear();
        #[cfg(all(exact_canvas_pans, exact_dialogs))]
        {
            self.pan_interrupted = false;
            self.invoker_shows.clear();
            self.live_request = None;
        }
    }
}

impl<const DATA: bool, const EDITS: bool, const ROUTES: bool, const SELECT: u32>
    CoreEngine<DATA, EDITS, ROUTES, SELECT>
where
    Self: DataPath,
{
    /// Select native dialog presentation when the plan uses it,
    /// and enable `navigationBack` guard dispatch whenever the plan declares back guards.
    pub fn select_dialog_commands(&mut self) -> Result<bool, String> {
        let required = self.view.sites.modal_back
            || exact_core_plan::direct_dialog_commands_required(&self.plan);
        self.view.dialogs.selected = required;
        // An attached window has already selected its guards in attach_app.
        if self.window.app.is_none() {
            self.select_declared_back_guards();
        }
        if let Some(session) = self.session.as_mut().filter(|_| required) {
            session.select_dialog_commands(&self.links);
        }
        Ok(required)
    }

    pub(super) fn select_declared_back_guards(&mut self) {
        self.view.sites.back_guards =
            self.view.sites.back_guards || exact_core_plan::back_guards_required(&self.plan);
    }

    pub(super) fn sync_dialog_open(&mut self) {
        self.view.dialogs.clear_open();
        if let Some(session) = self.session.as_mut().filter(|_| self.view.dialogs.selected) {
            session.select_dialog_commands(&self.links);
        }
    }

    // An interest target can already be mounted when the press mounts its command target.
    #[cfg(exact_invokers)]
    pub(super) fn idle_invoker(&self, id: exact_core::SlotId) -> Option<Opener> {
        if !self.view.sites.invokers {
            return None;
        }
        let node = self.view.numbers.held(id)?;
        self.view.last.as_ref()?.dialogs.invoker(node)?;
        let scene = self.view.scene.snapshot();
        if scene
            .row::<exact_scene::Invocation>(node)
            .is_some_and(|(inv, _)| !cfg!(exact_interest) || inv.command != 0)
        {
            return None;
        }
        Some(Opener {
            source: (node, scene.item(node)?.node.generation),
            modal: None,
            after: 0,
        })
    }

    pub(super) fn collect_dialog_commands(&mut self) {
        let Some(session) = self.session.as_mut().filter(|_| self.view.dialogs.selected) else {
            return;
        };
        let commands = session.drain_command_overloads(|name, argc| {
            matches!(name, "showModal" | "showPopover" | "hidePopover")
                || (name == "close" && argc != 0)
        });
        if commands.is_empty() {
            return;
        }
        // Pin both mounts before a later input can reuse an authored name.
        let session = self.session.as_ref().expect("mounted dialog target");
        let (reader, style) = (session.reader(), session.style_reader());
        let by_id = self.command_targets();
        let resolve = |arg: &exact_plan::Value| {
            let target = by_id.get(arg.as_str()?)?;
            let slot = target.slot;
            let row = || reader.get(slot).map(|row| row.mount_generation);
            Some((target.node, style.list_generation(slot).or_else(row)?))
        };
        use DialogAction::{Close, Hide, Show, ShowModal};
        let parsed = commands.into_iter().filter_map(|(name, args)| {
            let (target, generation) = resolve(args.first()?)?;
            let action = match name.as_str() {
                "showModal" => ShowModal,
                "showPopover" => Show,
                "hidePopover" => Hide,
                _ => Close,
            };
            let source = match (action, args.get(1)) {
                (Show, Some(arg)) if arg.as_str().is_some() => Some(resolve(arg)?),
                _ => None,
            };
            let popover =
                matches!(action, Show | Hide).then_some(PopoverTarget { generation, source });
            Some(DialogCommand {
                target,
                action,
                popover,
            })
        });
        self.view.dialogs.pending.extend(parsed);
    }

    pub(super) fn resolve_dialog_commands(&mut self) {
        use DialogAction::{Close, Hide, Show};
        self.collect_dialog_commands();
        #[cfg(exact_invokers)]
        if !self.view.dialogs.openers.is_empty() {
            use DialogAction::{ShowModal, Toggle};
            let scene = self.view.scene.snapshot();
            let dialogs = &mut self.view.dialogs;
            let mut inserted = 0;
            for opener in dialogs.openers.drain(..) {
                let Opener {
                    source,
                    modal,
                    after,
                } = opener;
                let Some((inv, _)) = scene.row::<exact_scene::Invocation>(source.0) else {
                    continue;
                };
                let is = |action| inv.command == exact_scene::dialog_command(action);
                if !(is(ShowModal) || is(Show) || is(Toggle))
                    || scene.item(source.0).map(|s| s.node.generation) != Some(source.1)
                {
                    continue;
                }
                let Some(target) = scene.item(inv.target) else {
                    continue;
                };
                if modal.is_some_and(|mount| {
                    !is(ShowModal)
                        || mount != (inv.target, target.node.generation)
                        || !scene.accepts_back_target(&Target::new(
                            scene.header.revision,
                            source.0,
                            source.1,
                        ))
                        || scene.inert(inv.target)
                }) {
                    continue;
                }
                // A Back command belongs between the actions that preceded and followed it.
                // An idle press still yields to any explicit command for the same target.
                let at = if modal.is_some() {
                    (after + inserted).min(dialogs.pending.len())
                } else {
                    dialogs.pending.len()
                };
                if dialogs.pending[..at]
                    .iter()
                    .rev()
                    .find(|c| c.target == inv.target)
                    .is_some_and(|c| modal.is_none() || !matches!(c.action, Close | Hide))
                {
                    continue;
                }
                inserted += usize::from(modal.is_some());
                dialogs.pending.insert(
                    at,
                    DialogCommand {
                        target: inv.target,
                        action: if is(ShowModal) { ShowModal } else { Show },
                        popover: (!is(ShowModal)).then_some(PopoverTarget {
                            generation: target.node.generation,
                            source: Some(source),
                        }),
                    },
                );
            }
        }
        if !self.has_pending_dialog_commands() {
            return;
        }
        let session = self.session.as_ref().expect("mounted dialog target");
        let live = |(node, g)| session.shown_target(&self.view.numbers, node, g).is_some();
        let scene = self.view.scene.snapshot();
        let is_sheet = |id| {
            cfg!(exact_host_appkit)
                && matches!(scene.row::<exact_scene::Dialog>(id), Some((r, _)) if r.kind == 1)
        };
        let dialogs = &mut self.view.dialogs;
        // Only the host can tell whether a named anchor is visible and attached.
        // Keep a distinct fallback until a window show or a confirmed presentation.
        let mut open: Vec<_> = dialogs.presented.iter().map(|&id| (id, None)).collect();
        dialogs.pending.retain(|command| {
            let id = command.target;
            let dead = |p: PopoverTarget| !live((id, p.generation)) || !p.source.is_none_or(live);
            if command.popover.is_some_and(dead) {
                return false;
            }
            let source = command.popover.and_then(|p| p.source);
            let pos = open.iter().position(|&(node, _)| node == id);
            match (command.action, pos) {
                (Close | Hide, None) => return false,
                (Show, Some(i)) if open[i].1.is_none() || open[i].1 == source => return false,
                (Show, Some(i)) => open[i].1 = source,
                (_, None) => open.push((id, source)),
                // AppKit dismisses every presentation above a closing sheet.
                (Close, Some(i)) if is_sheet(id) => open.truncate(i),
                (Close | Hide, Some(i)) => _ = open.remove(i),
                _ => {}
            }
            true
        });
    }

    /// Resolve and take any queued native dialog commands for a companion publisher.
    pub fn take_companion_dialog_commands(&mut self) -> Vec<DialogCommand> {
        self.resolve_dialog_commands();
        core::mem::take(&mut self.view.dialogs.pending)
    }

    pub(super) fn pending_dialog_command_count(&self) -> usize {
        self.view.dialogs.pending.len()
    }

    pub(super) fn has_pending_dialog_commands(&self) -> bool {
        let dialogs = &self.view.dialogs;
        #[cfg(exact_invokers)]
        if !dialogs.openers.is_empty() {
            return true;
        }
        dialogs.selected && !dialogs.pending.is_empty()
    }

    pub(super) fn bind_dialog_revision(&mut self, revision: Option<&Revision>) {
        if let Some(h) = revision
            .filter(|_| self.view.dialogs.selected)
            .map(|r| r.header)
        {
            let ack = Acknowledgement::new(h.session, h.revision, h.generation);
            let commands = core::mem::take(&mut self.view.dialogs.pending);
            self.view.dialogs.in_flight = Some((ack, commands));
        }
    }

    /// Does the host need to acknowledge this revision to receive a dialog command?
    pub fn has_in_flight_dialog_commands(&self) -> bool {
        matches!(&self.view.dialogs.in_flight, Some((_, commands)) if !commands.is_empty())
    }

    /// Does this revision carry commands even if a companion projects no table changes?
    pub fn has_in_flight_commands(&self) -> bool {
        self.window.in_flight_host_commands.is_some() || self.has_in_flight_dialog_commands()
    }

    /// A close followed by a reopen can leave both the final stack and mount unchanged.
    #[cfg(all(exact_canvas_pans, exact_dialogs))]
    pub fn interrupt_dialog_pan(&mut self) {
        self.view.dialogs.pan_interrupted = self.receiver.pan.is_some();
    }

    /// A pending invoker uses the policy that will be projected after due work.
    #[cfg(all(exact_canvas_pans, exact_dialogs))]
    pub fn check_live_request(&mut self, request: u64) {
        self.view.dialogs.live_request = Some(request);
    }

    /// If an earlier transition wins after due work, leave the request in the host
    /// queue. It must run in order when that transition is presented.
    #[cfg(all(exact_canvas_pans, exact_dialogs))]
    pub fn take_waiting_request(&mut self) -> bool {
        self.view.dialogs.live_request.take().is_some()
    }

    /// The Android host supplies unprojected shows before a request or pan sample.
    #[cfg(all(exact_canvas_pans, exact_dialogs))]
    pub fn set_pan_shows(&mut self, shows: &[Node]) {
        shows.clone_into(&mut self.view.dialogs.invoker_shows);
    }

    /// The host applies a projected show to the frozen snapshot, even when
    /// a later input has already changed the live target.
    #[cfg(all(exact_canvas_pans, exact_dialogs))]
    pub fn dialog_can_open(&self, target: Node, projected: bool) -> bool {
        let eligible = |scene: &exact_scene::Snapshot| {
            scene
                .row::<exact_scene::Dialog>(target)
                .is_some_and(|(row, _)| row.commanded != 0)
                && !scene.inert(target)
        };
        if projected {
            eligible(self.view.scene.snapshot())
        } else {
            self.with_input_scene(eligible).unwrap_or(false)
        }
    }

    #[cfg(all(exact_canvas_pans, exact_dialogs))]
    pub(super) fn dialog_interrupts_pan(&self, target: Target) -> bool {
        self.view.dialogs.pan_interrupted
            && self
                .finishing_pan(target, exact_scene::NativeEvent::PanRelease)
                .is_some()
            || self.dialog_transition_pending(false)
    }

    /// A redundant show before a deferred close must not replay after the close.
    /// Remove redundant shows from the checked batches before cancel or close
    /// handlers can append a new show.
    #[cfg(all(exact_canvas_pans, exact_dialogs))]
    pub fn begin_pan_request(&mut self, projected_only: bool) -> bool {
        if self.dialog_transition_pending(projected_only) {
            return false;
        }
        let d = &mut self.view.dialogs;
        let keep = |c: &DialogCommand| {
            !matches!(c.action, DialogAction::ShowModal | DialogAction::Show)
                || !d.presented.contains(&c.target)
        };
        if let Some((_, commands)) = &mut d.in_flight {
            commands.retain(keep);
        }
        if !projected_only {
            d.pending.retain(keep);
        }
        true
    }

    /// The first effective transition interrupts even if later commands restore the stack.
    /// A projected request follows only the commands in the same frozen revision.
    #[cfg(all(exact_canvas_pans, exact_dialogs))]
    fn dialog_transition_pending(&self, projected_only: bool) -> bool {
        let d = &self.view.dialogs;
        let changes = |c: DialogCommand, projected| {
            let open = d.presented.contains(&c.target);
            match c.action {
                DialogAction::ShowModal | DialogAction::Show => {
                    !open && self.dialog_can_open(c.target, projected)
                }
                DialogAction::Toggle => open || self.dialog_can_open(c.target, projected),
                _ => open,
            }
        };
        if d.in_flight
            .iter()
            .flat_map(|(_, batch)| batch)
            .any(|&c| changes(c, true))
        {
            return true;
        }
        if projected_only {
            return false;
        }
        #[cfg(exact_invokers)]
        if d.openers
            .iter()
            .filter_map(|o| o.modal)
            .any(|(id, _)| !d.presented.contains(&id) && self.dialog_can_open(id, false))
        {
            return true;
        }
        d.pending.iter().copied().any(|c| changes(c, false))
            || d.invoker_shows
                .iter()
                .any(|&id| self.dialog_can_open(id, false))
    }

    /// A queued Back invocation also fences dismissal before its revision is taken.
    pub fn has_pending_dialog_show(&self) -> bool {
        let (d, s) = (&self.view.dialogs, DialogAction::ShowModal);
        #[cfg(exact_invokers)]
        if d.openers.iter().any(|o| o.modal.is_some()) {
            return true;
        }
        let fl = d.in_flight.as_ref().map_or(&[][..], |(_, c)| c);
        d.pending.iter().chain(fl).any(|c| c.action == s)
    }

    /// True when `Event::Back` on the live stack top will intercept through an active back guard.
    pub fn back_top_is_guarded(&self) -> bool {
        self.view.sites.back_guards && self.find_active_back_guard().is_some()
    }
}

impl<const DATA: bool, const EDITS: bool, const ROUTES: bool, const SELECT: u32> DialogCommands
    for CoreEngine<DATA, EDITS, ROUTES, SELECT>
where
    Self: DataPath,
{
    fn acknowledge_dialogs(
        &mut self,
        shown: Acknowledgement,
    ) -> Result<Vec<DialogCommand>, Verdict> {
        match self.acknowledge(shown) {
            Verdict::Accepted => Ok(state::take_commands(
                &mut self.view.dialogs.in_flight,
                shown,
            )),
            verdict => Err(verdict),
        }
    }

    fn set_presented_dialogs(&mut self, open: &[Node]) {
        self.view.dialogs.presented = open.to_vec();
    }
}

#[cfg(all(test, exact_host_appkit))]
mod tests;
