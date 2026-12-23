//! Deterministic tick-timed multi-step gesture verbs for `PlaytestSession` (`LLP 1215.002` D4).
//!
//! Keeps `session.rs` under the 1,500-line file cap while reusing LLP 1214.000
//! per-player gesture leases, CoW-atomic `admit_events` rollback, and failure honesty.

use crate::session::{make_pointer, PlaytestSession};
use crate::types::{PlaytestAdapter, PlaytestError};
use exact_game_core::{Game, InputEvent, InputKind, Owner, Player, PointerPhase, Tick, ViewId};

/// Resolved tick count and destination for a `flick` input.
pub(crate) fn resolve_flick_params(
    from_px: [f32; 2],
    to_px: Option<[f32; 2]>,
    velocity_px_s: Option<[f32; 2]>,
    steps: Option<u64>,
    duration_ms: Option<f64>,
    tick_hz: f64,
) -> Result<([f32; 2], u64), PlaytestError> {
    if !tick_hz.is_finite() || tick_hz <= 0.0 {
        return Err(PlaytestError::InvalidScale(
            "tick_hz must be finite and > 0".into(),
        ));
    }
    let resolved_steps = match (steps, duration_ms) {
        (Some(s), None) => s,
        (None, Some(ms)) => {
            if !ms.is_finite() || ms <= 0.0 {
                return Err(PlaytestError::InvalidScale(
                    "duration_ms must be finite and > 0".into(),
                ));
            }
            ((ms / 1000.0) * tick_hz).round().max(1.0) as u64
        }
        (Some(_), Some(_)) => {
            return Err(PlaytestError::InvalidJson(
                "specify either steps or duration_ms, not both".into(),
            ));
        }
        (None, None) => 4,
    };
    let resolved_to = match (to_px, velocity_px_s) {
        (Some(t), None) => {
            if !t[0].is_finite() || !t[1].is_finite() {
                return Err(PlaytestError::NonFiniteInput("flick.to"));
            }
            t
        }
        (None, Some(v)) => {
            if !v[0].is_finite() || !v[1].is_finite() {
                return Err(PlaytestError::NonFiniteInput("flick.velocity_px_s"));
            }
            let dt = (resolved_steps as f64) / tick_hz;
            let tx = f64::from(from_px[0]) + f64::from(v[0]) * dt;
            let ty = f64::from(from_px[1]) + f64::from(v[1]) * dt;
            if !tx.is_finite() || !ty.is_finite() {
                return Err(PlaytestError::NonFiniteInput("flick.to"));
            }
            [tx as f32, ty as f32]
        }
        (Some(_), Some(_)) => {
            return Err(PlaytestError::InvalidJson(
                "specify either to or velocity_px_s, not both".into(),
            ));
        }
        (None, None) => {
            return Err(PlaytestError::InvalidJson(
                "flick requires either to ([x, y]) or velocity_px_s ([vx, vy])".into(),
            ));
        }
    };
    Ok((resolved_to, resolved_steps))
}

impl<G: Game, A: PlaytestAdapter<G>> PlaytestSession<G, A> {
    /// Queues a timed flick from `from_px` to `to_px` over `steps` ticks, guaranteeing
    /// non-zero final-step displacement on the release tick for accurate velocity tracking.
    #[allow(clippy::too_many_arguments)]
    pub fn flick_leased(
        &mut self,
        player: Player,
        view: ViewId,
        from_px: [f32; 2],
        to_px: [f32; 2],
        steps: u64,
        release: bool,
        view_size_px: [u32; 2],
        scale: f32,
        gesture_id: Option<&str>,
    ) -> Result<(), PlaytestError> {
        let gid = self
            .authorize_gesture(player, gesture_id)?
            .map(str::to_string);
        if steps == 0 || steps > self.max_step_budget {
            return Err(PlaytestError::BudgetExceeded {
                requested: steps,
                limit: self.max_step_budget,
            });
        }
        let down = make_pointer(
            view,
            PointerPhase::Down,
            from_px[0],
            from_px[1],
            view_size_px,
            scale,
        )?;
        let final_phase = if release {
            PointerPhase::Up
        } else {
            PointerPhase::Move
        };
        let end_pt = make_pointer(view, final_phase, to_px[0], to_px[1], view_size_px, scale)?;
        let now = self.sim.tick();
        let mut events = Vec::with_capacity((steps as usize).saturating_add(1));
        events.push(InputEvent {
            at: now,
            player,
            kind: InputKind::Pointer(down),
        });
        for i in 1..steps {
            let t = (i as f64) / (steps as f64);
            let x =
                (f64::from(from_px[0]) + (f64::from(to_px[0]) - f64::from(from_px[0])) * t) as f32;
            let y =
                (f64::from(from_px[1]) + (f64::from(to_px[1]) - f64::from(from_px[1])) * t) as f32;
            let mv = make_pointer(view, PointerPhase::Move, x, y, view_size_px, scale)?;
            events.push(InputEvent {
                at: Tick(now.0.saturating_add(i)),
                player,
                kind: InputKind::Pointer(mv),
            });
        }
        events.push(InputEvent {
            at: Tick(now.0.saturating_add(steps)),
            player,
            kind: InputKind::Pointer(end_pt),
        });
        self.admit_events(events)?;
        if release {
            self.finish_self_completing_gesture(player, gid.as_deref());
        } else {
            self.record_pointer_hold(player, gid.as_deref(), view);
        }
        Ok(())
    }

    /// Queues a detent drag from `from_px` to `to_px` over `steps` ticks, optionally dwelling
    /// for `hold_ticks` at `to_px` before releasing (or staying held when `release == false`).
    #[allow(clippy::too_many_arguments)]
    pub fn detent_drag_leased(
        &mut self,
        player: Player,
        view: ViewId,
        from_px: [f32; 2],
        to_px: [f32; 2],
        steps: u64,
        hold_ticks: u64,
        release: bool,
        view_size_px: [u32; 2],
        scale: f32,
        gesture_id: Option<&str>,
    ) -> Result<(), PlaytestError> {
        let gid = self
            .authorize_gesture(player, gesture_id)?
            .map(str::to_string);
        let total = steps.saturating_add(hold_ticks);
        if steps == 0 || total > self.max_step_budget {
            return Err(PlaytestError::BudgetExceeded {
                requested: if steps == 0 { 0 } else { total },
                limit: self.max_step_budget,
            });
        }
        let down = make_pointer(
            view,
            PointerPhase::Down,
            from_px[0],
            from_px[1],
            view_size_px,
            scale,
        )?;
        let now = self.sim.tick();
        let mut events = Vec::with_capacity((steps as usize).saturating_add(2));
        events.push(InputEvent {
            at: now,
            player,
            kind: InputKind::Pointer(down),
        });
        for i in 1..=steps {
            let t = (i as f64) / (steps as f64);
            let x =
                (f64::from(from_px[0]) + (f64::from(to_px[0]) - f64::from(from_px[0])) * t) as f32;
            let y =
                (f64::from(from_px[1]) + (f64::from(to_px[1]) - f64::from(from_px[1])) * t) as f32;
            let is_final_move = i == steps && hold_ticks == 0 && release;
            let phase = if is_final_move {
                PointerPhase::Up
            } else {
                PointerPhase::Move
            };
            let pt = make_pointer(view, phase, x, y, view_size_px, scale)?;
            events.push(InputEvent {
                at: Tick(now.0.saturating_add(i)),
                player,
                kind: InputKind::Pointer(pt),
            });
        }
        if hold_ticks > 0 {
            let dwell_phase = if release {
                PointerPhase::Up
            } else {
                PointerPhase::Move
            };
            let end_pt = make_pointer(view, dwell_phase, to_px[0], to_px[1], view_size_px, scale)?;
            events.push(InputEvent {
                at: Tick(now.0.saturating_add(total)),
                player,
                kind: InputKind::Pointer(end_pt),
            });
        }
        self.admit_events(events)?;
        if release {
            self.finish_self_completing_gesture(player, gid.as_deref());
        } else {
            self.record_pointer_hold(player, gid.as_deref(), view);
        }
        Ok(())
    }

    /// Queues a deterministic `longpress` dwell at `at_px` for `hold_ticks` (optionally remaining
    /// held when `release == false` to support `LongPress -> Pan` sequences under one `gesture_id`).
    #[allow(clippy::too_many_arguments)]
    pub fn longpress_leased(
        &mut self,
        player: Player,
        view: ViewId,
        at_px: [f32; 2],
        hold_ticks: u64,
        release: bool,
        view_size_px: [u32; 2],
        scale: f32,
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
        let down = make_pointer(
            view,
            PointerPhase::Down,
            at_px[0],
            at_px[1],
            view_size_px,
            scale,
        )?;
        let now = self.sim.tick();
        let mut events = vec![InputEvent {
            at: now,
            player,
            kind: InputKind::Pointer(down),
        }];
        if release {
            let up = make_pointer(
                view,
                PointerPhase::Up,
                at_px[0],
                at_px[1],
                view_size_px,
                scale,
            )?;
            events.push(InputEvent {
                at: Tick(now.0.saturating_add(hold_ticks)),
                player,
                kind: InputKind::Pointer(up),
            });
        }
        self.admit_events(events)?;
        if release {
            self.finish_self_completing_gesture(player, gid.as_deref());
        } else {
            self.record_pointer_hold(player, gid.as_deref(), view);
        }
        Ok(())
    }

    /// Resolves `owner` via shared actionability and queues a deterministic `longpress`.
    pub fn longpress_owner_leased(
        &mut self,
        player: Player,
        owner: &Owner,
        view: ViewId,
        hold_ticks: u64,
        release: bool,
        gesture_id: Option<&str>,
    ) -> Result<[f32; 2], PlaytestError> {
        let _ = self.authorize_gesture(player, gesture_id)?;
        let snap = self.snapshot_looks(view)?;
        let Some(info) = crate::actionability::resolve_owner_actionability(&snap, owner) else {
            return Err(PlaytestError::OwnerNotVisible(format!("{owner:?}")));
        };
        if info.occluded {
            return Err(PlaytestError::OwnerOccluded {
                occluders: info.occluded_by,
            });
        }
        let pt = info
            .action_point_px
            .ok_or_else(|| PlaytestError::OwnerNotVisible(format!("{owner:?} clipped empty")))?;
        self.longpress_leased(
            player,
            view,
            pt,
            hold_ticks,
            release,
            snap.view_size_px,
            snap.view_scale,
            gesture_id,
        )?;
        Ok(pt)
    }
}
