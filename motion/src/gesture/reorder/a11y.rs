use super::*;

impl ReorderSession {
    /// Begins an interactive keyboard reorder session on `handle_node` (`Space`).
    pub fn key_begin(
        &mut self,
        handle_node: u64,
        now_s: f64,
        engine: &mut Engine,
    ) -> Vec<GestureProgramEvent> {
        if self.phase() == ReorderPhase::Settling {
            self.finish_to_idle(engine);
        }
        if self.phase() != ReorderPhase::Idle {
            return Vec::new();
        }
        let Some(handle) = self
            .handles
            .get(&handle_node)
            .filter(|h| !h.disabled)
            .cloned()
        else {
            return Vec::new();
        };
        let Some(list) = self.lists.get(&handle.list_node) else {
            return Vec::new();
        };
        let Some(pos) = list
            .slots
            .iter()
            .position(|s| s.row_node == handle.row_node)
        else {
            return Vec::new();
        };
        let slot = &list.slots[pos];
        if !slot.height.is_finite() || slot.height <= 0.0 {
            return Vec::new();
        }
        let next_key = list.slots.get(pos + 1).map(|s| s.key.clone());
        let row_node = slot.row_node;
        self.active = Some(ActiveDrag {
            pointer_id: None,
            grab: [0.0, 0.0],
            pointer: [0.0, 0.0],
            origin_list_node: list.list_node,
            origin_list_id: list.list_id.clone(),
            origin_row_node: slot.row_node,
            origin_key: slot.key.clone(),
            origin_index: slot.logical_index,
            origin_height: slot.height,
            origin_rect: [
                list.document_x,
                list.document_y() + slot.y,
                list.viewport_size[0],
                slot.height,
            ],
            group: list.group.clone(),
            row_x: 0.,
            before_drop: list.neighbors(&slot.key),
            target_list_node: list.list_node,
            gap_resolved: false,
            target_before_key: next_key,
            dx: 0.0,
            dy: 0.0,
            samples: [(0.0, 0.0, 0.0); 7],
            samples_len: 0,
            hold_deadline_s: None,
            settling: false,
            key_mode: true,
            fading_out: false,
        });
        self.apply_preview_displacements(engine, now_s, None);
        vec![GestureProgramEvent::Haptic(HapticCue {
            node: row_node,
            kind: HapticKind::ImpactMedium,
        })]
    }

    /// Steps the active keyboard reorder session (`ArrowUp` / `ArrowDown` / `ArrowLeft` / `ArrowRight`).
    pub fn key_step(
        &mut self,
        dir: ReorderKeyDir,
        now_s: f64,
        engine: &mut Engine,
    ) -> Vec<GestureProgramEvent> {
        if self.phase() != ReorderPhase::KeyActive {
            return Vec::new();
        }
        let Some(drag) = self.active.as_ref() else {
            return Vec::new();
        };
        let mut next_list = drag.target_list_node;
        let next_before;
        match dir {
            ReorderKeyDir::Up | ReorderKeyDir::Down => {
                let Some(target) = self.lists.get(&drag.target_list_node) else {
                    return Vec::new();
                };
                // Build ordered non-origin keys in the target list.
                let others: Vec<&ReorderSlot> = target
                    .slots
                    .iter()
                    .filter(|s| {
                        !(target.list_node == drag.origin_list_node && s.key == drag.origin_key)
                    })
                    .collect();
                let at_end_allowed = target.end_mounted();
                let cur_idx = match &drag.target_before_key {
                    Some(k) => others
                        .iter()
                        .position(|s| s.key == *k)
                        .unwrap_or(others.len()),
                    None => others.len(),
                };
                let new_idx = match dir {
                    ReorderKeyDir::Up => cur_idx.saturating_sub(1),
                    ReorderKeyDir::Down => {
                        let max_idx = if at_end_allowed {
                            others.len()
                        } else {
                            others.len().saturating_sub(1)
                        };
                        (cur_idx + 1).min(max_idx)
                    }
                    _ => cur_idx,
                };
                next_before = others.get(new_idx).map(|s| s.key.clone());
            }
            ReorderKeyDir::PrevList | ReorderKeyDir::NextList => {
                let peer_lists: Vec<u64> = self
                    .list_order
                    .iter()
                    .copied()
                    .filter(|id| self.lists.get(id).is_some_and(|list| drag.accepts(list)))
                    .collect();
                let Some(cur) = peer_lists
                    .iter()
                    .position(|&id| id == drag.target_list_node)
                else {
                    return Vec::new();
                };
                let next_pos = match dir {
                    ReorderKeyDir::PrevList => cur.saturating_sub(1),
                    ReorderKeyDir::NextList => (cur + 1).min(peer_lists.len().saturating_sub(1)),
                    _ => cur,
                };
                if next_pos == cur {
                    return Vec::new();
                }
                next_list = peer_lists[next_pos];
                let dest = &self.lists[&next_list];
                next_before = dest
                    .slots
                    .iter()
                    .find(|s| !(next_list == drag.origin_list_node && s.key == drag.origin_key))
                    .map(|s| s.key.clone());
            }
        }
        if (drag.target_list_node == next_list && drag.target_before_key == next_before)
            || !self.lists[&next_list].has_gap(next_before.as_deref())
        {
            return Vec::new();
        }
        let drag = self.active.as_mut().unwrap();
        drag.target_list_node = next_list;
        drag.target_before_key = next_before;
        drag.gap_resolved = true;
        self.apply_preview_displacements(engine, now_s, None);
        vec![GestureProgramEvent::Haptic(HapticCue {
            node: next_list,
            kind: HapticKind::Selection,
        })]
    }

    /// Root-space position of the focused row during keyboard reorder.
    pub fn key_position(&self) -> Option<[f64; 2]> {
        let drag = self.active.as_ref().filter(|d| d.key_mode)?;
        let [dx, dy] = if drag.gap_resolved {
            compute_destination_delta(&self.lists, drag)
        } else {
            [0., 0.]
        };
        Some([drag.origin_rect[0] + dx, drag.origin_rect[1] + dy])
    }

    /// Commits the active keyboard reorder session (`Space` / `Enter`).
    pub fn key_drop(&mut self, now_s: f64, engine: &mut Engine) -> Vec<GestureProgramEvent> {
        if self.phase() != ReorderPhase::KeyActive {
            return Vec::new();
        }
        let drag = self.active.as_mut().unwrap();
        if !drag.gap_resolved
            || !self
                .lists
                .get(&drag.target_list_node)
                .is_some_and(|target| target.has_gap(drag.target_before_key.as_deref()))
        {
            return self.cancel(now_s, engine);
        }
        drag.key_mode = false;
        let evs = self.commit_or_settle_drop(now_s, engine);
        if self.phase() == ReorderPhase::Settling {
            self.finish_to_idle(engine);
        }
        evs
    }

    /// Cancels the active keyboard reorder session (`Escape`) with zero commit.
    pub fn key_cancel(&mut self, now_s: f64, engine: &mut Engine) -> Vec<GestureProgramEvent> {
        if self.phase() != ReorderPhase::KeyActive {
            return Vec::new();
        }
        self.cancel(now_s, engine)
    }

    fn action_source(&self, handle_node: u64) -> Option<(&ReorderListDesc, usize)> {
        let handle = self.handles.get(&handle_node).filter(|h| !h.disabled)?;
        let list = self.lists.get(&handle.list_node)?;
        let pos = list
            .slots
            .iter()
            .position(|s| s.row_node == handle.row_node)?;
        Some((list, pos))
    }

    // Resolve against the current window both when building the menu and when
    // invoking an action. The window may have changed while the menu was open.
    fn action_gap<'a>(
        &'a self,
        list: &'a ReorderListDesc,
        pos: usize,
        action: ReorderStepAction,
    ) -> Option<(&'a ReorderListDesc, Option<&'a str>)> {
        let slot = &list.slots[pos];
        match action {
            ReorderStepAction::MoveUp | ReorderStepAction::MoveDown => {
                Some((list, action.adjacent(&list.slots, pos, list.total_count)?))
            }
            ReorderStepAction::MoveToList(node) => {
                let group = list.group.as_deref()?;
                let dest = self.lists.get(&node)?;
                if dest.list_node == list.list_node
                    || dest.group.as_deref() != Some(group)
                    || dest.slots.iter().any(|s| s.key == slot.key)
                {
                    return None;
                }
                let before = if dest.end_mounted() {
                    None
                } else {
                    Some(dest.slots.first()?.key.as_str())
                };
                Some((dest, before))
            }
        }
    }

    /// Computes available atomic screen-reader actions for `handle_node`.
    pub fn available_actions(&self, handle_node: u64) -> ReorderAvailableActions {
        let Some((list, pos)) = self.action_source(handle_node) else {
            return ReorderAvailableActions::default();
        };
        let gap = |action| self.action_gap(list, pos, action);
        let target_lists = if list.group.is_some() {
            self.list_order
                .iter()
                .filter_map(|&id| {
                    let (target, _) = gap(ReorderStepAction::MoveToList(id))?;
                    Some((id, target.list_id.clone()))
                })
                .collect()
        } else {
            Vec::new()
        };
        ReorderAvailableActions {
            can_move_up: gap(ReorderStepAction::MoveUp).is_some(),
            can_move_down: gap(ReorderStepAction::MoveDown).is_some(),
            target_lists,
        }
    }

    /// Executes one atomic screen-reader reorder action and returns the resulting commit event.
    pub fn step_action(
        &mut self,
        handle_node: u64,
        action: ReorderStepAction,
        _now_s: f64,
        _engine: &mut Engine,
    ) -> Option<GestureProgramEvent> {
        let (list, pos) = self.action_source(handle_node)?;
        let (target, before) = self.action_gap(list, pos, action)?;
        // The host can uncover a mounted list without installing a new snapshot.
        if list.viewport_size.contains(&0.) || target.viewport_size.contains(&0.) {
            return None;
        }
        let commit = GestureCommit {
            node: target.list_node,
            kind: drop_kind(&list.slots[pos], before, &list.list_id, &target.list_id)?,
        };
        Some(GestureProgramEvent::Commit(commit))
    }
}

fn drop_kind(
    row: &ReorderSlot,
    before: Option<&str>,
    from: &str,
    to: &str,
) -> Option<GestureCommitKind> {
    let kind = GestureCommitKind::ReorderDrop(Box::new(ReorderDropCommit {
        item_key: row.key.clone(),
        before_key: before.map(str::to_owned),
        from_list_id: from.to_owned(),
        to_list_id: to.to_owned(),
    }));
    kind.is_valid().then_some(kind)
}

impl ReorderStepAction {
    /// Resolve one move in a single list without starting an interactive gesture.
    /// The host supplies the enabled, visible handle's row and the mounted slots
    /// in logical order. A missing neighbor cannot stand in for the end of a list.
    pub fn in_list(
        self,
        list_id: &str,
        total_count: usize,
        slots: &[ReorderSlot],
        row_node: u64,
    ) -> Option<GestureCommitKind> {
        if has_duplicate_keys(slots) {
            return None;
        }
        let pos = slots.iter().position(|slot| slot.row_node == row_node)?;
        let before = self.adjacent(slots, pos, total_count)?;
        drop_kind(&slots[pos], before, list_id, list_id)
    }

    fn adjacent(self, slots: &[ReorderSlot], pos: usize, count: usize) -> Option<Option<&str>> {
        let index = slots[pos].logical_index;
        if index >= count {
            return None;
        }
        match self {
            Self::MoveUp => {
                let previous = slots.get(pos.checked_sub(1)?)?;
                (previous.logical_index == index.checked_sub(1)?).then_some(Some(&previous.key))
            }
            Self::MoveDown => {
                let next = slots.get(pos + 1)?;
                if next.logical_index != index + 1 || next.logical_index >= count {
                    return None;
                }
                if next.logical_index + 1 == count {
                    return Some(None);
                }
                let after = slots.get(pos + 2)?;
                (after.logical_index == next.logical_index + 1).then_some(Some(&after.key))
            }
            Self::MoveToList(_) => None,
        }
    }
}
