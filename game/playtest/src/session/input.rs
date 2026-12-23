use super::{GestureLease, PlaytestSession};
use crate::types::{
    PlaytestAdapter, PlaytestError, ResetInputOutcome, MAX_GESTURE_ID_BYTES, MAX_RETIRED_GESTURES,
};
use exact_game_core::{
    data, Game, Inbound, InputEvent, InputKind, Owner, Player, Pointer, PointerPhase, Tick, ViewId,
};
use std::collections::BTreeSet;
use std::rc::Rc;

impl<G: Game, A: PlaytestAdapter<G>> PlaytestSession<G, A> {
    fn validate_gesture_id(gesture_id: Option<&str>) -> Result<Option<&str>, PlaytestError> {
        match gesture_id {
            None => Ok(None),
            Some("") => Err(PlaytestError::InvalidGestureId("must be non-empty".into())),
            Some(id) if id.len() > MAX_GESTURE_ID_BYTES => Err(PlaytestError::InvalidGestureId(
                format!("length {} exceeds {MAX_GESTURE_ID_BYTES} bytes", id.len()),
            )),
            Some(id) => Ok(Some(id)),
        }
    }

    pub(crate) fn authorize_gesture<'a>(
        &self,
        player: Player,
        gesture_id: Option<&'a str>,
    ) -> Result<Option<&'a str>, PlaytestError> {
        let gid = Self::validate_gesture_id(gesture_id)?;
        if let Some(id) = gid {
            if self.retired_gestures.iter().any(|r| r == id) {
                return Err(PlaytestError::GestureRetired(id.to_string()));
            }
        }
        if let Some(active) = self.active_gestures.get(&player.0) {
            if gid != Some(active.id.as_str()) {
                return Err(PlaytestError::GestureOwned {
                    player: player.0,
                    owner: active.id.clone(),
                });
            }
        }
        Ok(gid)
    }

    fn retire_gesture_id(&mut self, id: String) {
        if self.retired_gestures.iter().any(|r| r == &id) {
            return;
        }
        if self.retired_gestures.len() >= MAX_RETIRED_GESTURES {
            self.retired_gestures.remove(0);
        }
        self.retired_gestures.push(id);
    }

    pub(crate) fn finish_self_completing_gesture(&mut self, player: Player, gid: Option<&str>) {
        if let Some(id) = gid {
            if !self.active_gestures.contains_key(&player.0) {
                self.retire_gesture_id(id.to_string());
            }
        }
    }

    fn settle_gesture_if_empty(&mut self, player: Player) {
        let should_close = self
            .active_gestures
            .get(&player.0)
            .is_some_and(|g| g.held_actions.is_empty() && g.held_views.is_empty());
        if should_close {
            if let Some(lease) = self.active_gestures.remove(&player.0) {
                self.retire_gesture_id(lease.id);
            }
        }
    }

    fn record_action_hold(&mut self, player: Player, gid: Option<&str>, action: &str) {
        if let Some(id) = gid {
            if let Some(lease) = self.active_gestures.get_mut(&player.0) {
                lease.held_actions.insert(action.to_string());
            } else {
                let mut held_actions = BTreeSet::new();
                held_actions.insert(action.to_string());
                self.active_gestures.insert(
                    player.0,
                    GestureLease {
                        id: id.to_string(),
                        held_actions,
                        held_views: BTreeSet::new(),
                    },
                );
            }
        }
    }

    fn release_action_hold(&mut self, player: Player, action: &str) {
        if let Some(lease) = self.active_gestures.get_mut(&player.0) {
            lease.held_actions.remove(action);
        }
        self.settle_gesture_if_empty(player);
    }

    pub(crate) fn record_pointer_hold(&mut self, player: Player, gid: Option<&str>, view: ViewId) {
        if let Some(id) = gid {
            if let Some(lease) = self.active_gestures.get_mut(&player.0) {
                lease.held_views.insert(view.0);
            } else {
                let mut held_views = BTreeSet::new();
                held_views.insert(view.0);
                self.active_gestures.insert(
                    player.0,
                    GestureLease {
                        id: id.to_string(),
                        held_actions: BTreeSet::new(),
                        held_views,
                    },
                );
            }
        }
    }

    fn release_pointer_hold(&mut self, player: Player, view: ViewId) {
        if let Some(lease) = self.active_gestures.get_mut(&player.0) {
            lease.held_views.remove(&view.0);
        }
        self.settle_gesture_if_empty(player);
    }

    pub fn press(
        &mut self,
        player: Player,
        action: impl Into<String>,
    ) -> Result<(), PlaytestError> {
        self.press_leased(player, action, None)
    }

    pub fn press_leased(
        &mut self,
        player: Player,
        action: impl Into<String>,
        gesture_id: Option<&str>,
    ) -> Result<(), PlaytestError> {
        let gid = self
            .authorize_gesture(player, gesture_id)?
            .map(str::to_string);
        let name = action.into();
        let at = self.sim.tick();
        self.admit_event(InputEvent {
            at,
            player,
            kind: InputKind::Pressed(name.clone()),
        })?;
        self.record_action_hold(player, gid.as_deref(), &name);
        Ok(())
    }

    pub fn release(
        &mut self,
        player: Player,
        action: impl Into<String>,
    ) -> Result<(), PlaytestError> {
        self.release_leased(player, action, None)
    }

    pub fn release_leased(
        &mut self,
        player: Player,
        action: impl Into<String>,
        gesture_id: Option<&str>,
    ) -> Result<(), PlaytestError> {
        let gid = self
            .authorize_gesture(player, gesture_id)?
            .map(str::to_string);
        let name = action.into();
        let at = self.sim.tick();
        self.admit_event(InputEvent {
            at,
            player,
            kind: InputKind::Released(name.clone()),
        })?;
        self.release_action_hold(player, &name);
        self.finish_self_completing_gesture(player, gid.as_deref());
        Ok(())
    }

    /// Releases every action currently held by `player` (from authoritative `Sim::holding()`)
    /// in canonical sorted order.
    pub fn release_all(&mut self, player: Player) -> Result<usize, PlaytestError> {
        self.release_all_leased(player, None)
    }

    pub fn release_all_leased(
        &mut self,
        player: Player,
        gesture_id: Option<&str>,
    ) -> Result<usize, PlaytestError> {
        let gid = self
            .authorize_gesture(player, gesture_id)?
            .map(str::to_string);
        let events: Vec<_> = self.action_releases(player).collect();
        let count = events.len();
        self.admit_events(events)?;
        if let Some(lease) = self.active_gestures.get_mut(&player.0) {
            lease.held_actions.clear();
        }
        self.settle_gesture_if_empty(player);
        self.finish_self_completing_gesture(player, gid.as_deref());
        Ok(count)
    }

    pub(super) fn held_actions(&self) -> BTreeSet<(u8, String)> {
        // holding() lists the previous tick's holds followed by pending input
        // in order. A release can already be due when the clock is stopped.
        let mut held = BTreeSet::new();
        let now = self.sim.tick();
        for event in self.sim.holding() {
            if event.at > now {
                break;
            }
            match event.kind {
                InputKind::Pressed(name) => {
                    held.insert((event.player.0, name));
                }
                InputKind::Released(name) => {
                    held.remove(&(event.player.0, name));
                }
                _ => {}
            }
        }
        held
    }

    fn action_releases(&self, player: Player) -> impl Iterator<Item = InputEvent> {
        let at = self.sim.tick();
        self.held_actions()
            .into_iter()
            .filter_map(move |(owner, name)| {
                (owner == player.0).then_some(InputEvent {
                    at,
                    player,
                    kind: InputKind::Released(name),
                })
            })
    }

    /// Cancels every active pointer for `player`, releases every held action, drops the
    /// input queued for later ticks, and retires any active gesture lease (`LLP 1214.000` D1, D2).
    pub fn reset_input(&mut self, player: Player) -> Result<ResetInputOutcome, PlaytestError> {
        let at = self.sim.tick();
        let mut events = Vec::new();
        for ((owner, _), pointer) in &self.active_pointers {
            if *owner == player.0 {
                let kind = InputKind::Pointer(Pointer {
                    phase: PointerPhase::Cancel,
                    ..*pointer
                });
                events.push(InputEvent { at, player, kind });
            }
        }
        let canceled_pointers = events.len();
        events.extend(self.action_releases(player));
        let released_actions = events.len() - canceled_pointers;
        self.admit_events(events)?;
        let keep = |event: &InputEvent| event.at > at && event.player != player;
        if let Some(queue) = Rc::get_mut(&mut self.later_input) {
            queue.retain(keep);
        } else if self
            .later_input
            .iter()
            .any(|e| e.player == player && e.at > at)
        {
            // A checkpoint still owns the queue. Copy only the surviving inputs.
            self.later_input = Rc::new(
                self.later_input
                    .iter()
                    .filter(|e| keep(e))
                    .cloned()
                    .collect(),
            );
        }
        let retired_gesture = self.active_gestures.remove(&player.0).map(|lease| {
            let id = lease.id;
            self.retire_gesture_id(id.clone());
            id
        });
        Ok(ResetInputOutcome {
            canceled_pointers,
            released_actions,
            retired_gesture,
        })
    }

    /// Queues `Pressed` for the next tick and `Released` for `hold_ticks` after it.
    pub fn tap(
        &mut self,
        player: Player,
        action: impl Into<String>,
        hold_ticks: u64,
    ) -> Result<(), PlaytestError> {
        self.tap_leased(player, action, hold_ticks, None)
    }

    pub fn tap_leased(
        &mut self,
        player: Player,
        action: impl Into<String>,
        hold_ticks: u64,
        gesture_id: Option<&str>,
    ) -> Result<(), PlaytestError> {
        let gid = self
            .authorize_gesture(player, gesture_id)?
            .map(str::to_string);
        if hold_ticks == 0 || hold_ticks > self.max_step_budget {
            return Err(PlaytestError::BudgetExceeded {
                requested: hold_ticks,
                limit: self.max_step_budget,
            });
        }
        let name = action.into();
        let now = self.sim.tick();
        self.admit_events(vec![
            InputEvent {
                at: now,
                player,
                kind: InputKind::Pressed(name.clone()),
            },
            InputEvent {
                at: Tick(now.0.saturating_add(hold_ticks)),
                player,
                kind: InputKind::Released(name),
            },
        ])?;
        self.finish_self_completing_gesture(player, gid.as_deref());
        Ok(())
    }

    pub fn axis(
        &mut self,
        player: Player,
        name: impl Into<String>,
        value: [f32; 2],
    ) -> Result<(), PlaytestError> {
        self.axis_leased(player, name, value, None)
    }

    pub fn axis_leased(
        &mut self,
        player: Player,
        name: impl Into<String>,
        value: [f32; 2],
        gesture_id: Option<&str>,
    ) -> Result<(), PlaytestError> {
        let gid = self
            .authorize_gesture(player, gesture_id)?
            .map(str::to_string);
        if !value[0].is_finite() || !value[1].is_finite() {
            return Err(PlaytestError::NonFiniteInput("axis"));
        }
        let at = self.sim.tick();
        self.admit_event(InputEvent {
            at,
            player,
            kind: InputKind::Axis(name.into(), value),
        })?;
        self.finish_self_completing_gesture(player, gid.as_deref());
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub fn pointer(
        &mut self,
        player: Player,
        view: ViewId,
        phase: PointerPhase,
        x_px: f32,
        y_px: f32,
        view_size_px: [u32; 2],
        scale: f32,
    ) -> Result<(), PlaytestError> {
        self.pointer_leased(player, view, phase, x_px, y_px, view_size_px, scale, None)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn pointer_leased(
        &mut self,
        player: Player,
        view: ViewId,
        phase: PointerPhase,
        x_px: f32,
        y_px: f32,
        view_size_px: [u32; 2],
        scale: f32,
        gesture_id: Option<&str>,
    ) -> Result<(), PlaytestError> {
        let gid = self
            .authorize_gesture(player, gesture_id)?
            .map(str::to_string);
        let ptr = make_pointer(view, phase, x_px, y_px, view_size_px, scale)?;
        let at = self.sim.tick();
        self.admit_event(InputEvent {
            at,
            player,
            kind: InputKind::Pointer(ptr),
        })?;
        match phase {
            PointerPhase::Down => self.record_pointer_hold(player, gid.as_deref(), view),
            PointerPhase::Move => {}
            PointerPhase::Up | PointerPhase::Cancel => {
                self.release_pointer_hold(player, view);
                self.finish_self_completing_gesture(player, gid.as_deref());
            }
        }
        Ok(())
    }

    /// Clicks the visible screen pixel of `target` from the attached [`LookProvider`],
    /// refusing absent, offscreen, zero-extent, or `IdBuffer`-occluded owners.
    pub fn click_owner(
        &mut self,
        player: Player,
        target: &Owner,
        view: ViewId,
        hold_ticks: u64,
    ) -> Result<[f32; 2], PlaytestError> {
        self.click_owner_leased(player, target, view, hold_ticks, None)
    }

    pub fn click_owner_leased(
        &mut self,
        player: Player,
        target: &Owner,
        view: ViewId,
        hold_ticks: u64,
        gesture_id: Option<&str>,
    ) -> Result<[f32; 2], PlaytestError> {
        let gid = self
            .authorize_gesture(player, gesture_id)?
            .map(str::to_string);
        if hold_ticks == 0 || hold_ticks > self.max_step_budget {
            return Err(PlaytestError::BudgetExceeded {
                requested: hold_ticks,
                limit: self.max_step_budget,
            });
        }
        let snap = self.snapshot_looks(view)?;
        let Some(info) = crate::actionability::resolve_owner_actionability(&snap, target) else {
            return Err(PlaytestError::OwnerNotVisible(format!("{target:?}")));
        };
        if info.occluded {
            return Err(PlaytestError::OwnerOccluded {
                occluders: info.occluded_by,
            });
        }
        let pt = info
            .action_point_px
            .ok_or_else(|| PlaytestError::OwnerNotVisible(format!("{target:?} clipped empty")))?;
        self.enqueue_click(
            player,
            view,
            pt,
            snap.view_size_px,
            snap.view_scale,
            hold_ticks,
        )?;
        self.finish_self_completing_gesture(player, gid.as_deref());
        Ok(pt)
    }

    fn enqueue_click(
        &mut self,
        player: Player,
        view: ViewId,
        pt: [f32; 2],
        view_size_px: [u32; 2],
        scale: f32,
        hold_ticks: u64,
    ) -> Result<(), PlaytestError> {
        let down = make_pointer(view, PointerPhase::Down, pt[0], pt[1], view_size_px, scale)?;
        let up = make_pointer(view, PointerPhase::Up, pt[0], pt[1], view_size_px, scale)?;
        let now = self.sim.tick();
        self.admit_events(vec![
            InputEvent {
                at: now,
                player,
                kind: InputKind::Pointer(down),
            },
            InputEvent {
                at: Tick(now.0.saturating_add(hold_ticks)),
                player,
                kind: InputKind::Pointer(up),
            },
        ])
    }

    /// Enqueues a deterministic linear pointer drag across `steps` ticks (`Down`, `Move`s, `Up`).
    #[allow(clippy::too_many_arguments)]
    pub fn drag(
        &mut self,
        player: Player,
        view: ViewId,
        from_px: [f32; 2],
        to_px: [f32; 2],
        steps: u64,
        view_size_px: [u32; 2],
        scale: f32,
    ) -> Result<(), PlaytestError> {
        self.drag_leased(
            player,
            view,
            from_px,
            to_px,
            steps,
            view_size_px,
            scale,
            None,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn drag_leased(
        &mut self,
        player: Player,
        view: ViewId,
        from_px: [f32; 2],
        to_px: [f32; 2],
        steps: u64,
        view_size_px: [u32; 2],
        scale: f32,
        gesture_id: Option<&str>,
    ) -> Result<(), PlaytestError> {
        self.flick_leased(
            player,
            view,
            from_px,
            to_px,
            steps,
            true,
            view_size_px,
            scale,
            gesture_id,
        )
    }

    pub fn message(
        &mut self,
        player: Player,
        topic: impl Into<String>,
        payload: Vec<u8>,
    ) -> Result<(), PlaytestError> {
        self.message_leased(player, topic, payload, None)
    }

    pub fn message_leased(
        &mut self,
        player: Player,
        topic: impl Into<String>,
        payload: Vec<u8>,
        gesture_id: Option<&str>,
    ) -> Result<(), PlaytestError> {
        let gid = self
            .authorize_gesture(player, gesture_id)?
            .map(str::to_string);
        let at = self.sim.tick();
        self.admit_event(InputEvent {
            at,
            player,
            kind: InputKind::Message(Inbound {
                topic: topic.into(),
                payload,
            }),
        })?;
        self.finish_self_completing_gesture(player, gid.as_deref());
        Ok(())
    }

    /// Updates the game's `Args` deterministically (including its declared `pause` field).
    pub fn set_args(&mut self, args: &G::Args) -> Result<(), PlaytestError> {
        let at = self.sim.tick();
        self.admit_event(InputEvent {
            at,
            player: Player(0),
            kind: InputKind::Arguments(data::encode(args)),
        })
    }
}

pub(crate) fn make_pointer(
    view: ViewId,
    phase: PointerPhase,
    x_px: f32,
    y_px: f32,
    view_size_px: [u32; 2],
    scale: f32,
) -> Result<Pointer, PlaytestError> {
    if !x_px.is_finite() || !y_px.is_finite() {
        return Err(PlaytestError::NonFiniteInput("pointer"));
    }
    if !scale.is_finite() || scale <= 0.0 {
        return Err(PlaytestError::InvalidScale(format!(
            "scale {scale} must be finite and > 0"
        )));
    }
    let scale64 = f64::from(scale);
    let sx = (f64::from(x_px) / scale64 * 64.0).round();
    let sy = (f64::from(y_px) / scale64 * 64.0).round();
    if sx < f64::from(i32::MIN)
        || sx > f64::from(i32::MAX)
        || sy < f64::from(i32::MIN)
        || sy > f64::from(i32::MAX)
    {
        return Err(PlaytestError::InvalidCoordinate(format!(
            "pointer ({x_px}, {y_px}) exceeds i32 1/64-pt range"
        )));
    }
    let vw = (f64::from(view_size_px[0]) / scale64 * 64.0).round();
    let vh = (f64::from(view_size_px[1]) / scale64 * 64.0).round();
    if !(0.0..=f64::from(u32::MAX)).contains(&vw) || !(0.0..=f64::from(u32::MAX)).contains(&vh) {
        return Err(PlaytestError::InvalidCoordinate(format!(
            "view_size {:?} exceeds u32 1/64-pt range",
            view_size_px
        )));
    }
    Ok(Pointer {
        position: [sx as i32, sy as i32],
        view_size: [vw as u32, vh as u32],
        view: view.0,
        phase,
        ray: None,
    })
}
