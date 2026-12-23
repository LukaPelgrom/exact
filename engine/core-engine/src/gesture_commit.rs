use super::*;
use exact_scene::NativeEvent;

/// Recheck the mounted branch at action delivery. A queued release can outlive an id or style change.
pub(super) fn height_release_allowed<const DATA: bool, const SELECT: u32>(
    session: &exact_core_plan::Session<DATA, SELECT>,
    handle: exact_core::SlotId,
) -> bool {
    use exact_core::scene_delta::columns::Value;

    let reader = session.reader();
    let Some(row) = reader.get(handle) else {
        return false;
    };
    let columns = row.properties.carried();
    match columns
        .as_ref()
        .and_then(|c| c.get(exact_schema::PropId::HeightDragFor as u16))
    {
        None => true,
        Some(Value::Str(_)) => session.height_owner(handle).is_some(),
        _ => false,
    }
}

fn parse_n(s: &str, expected: usize) -> Option<Vec<f64>> {
    if s.len() > 256 {
        return None;
    }
    let mut out = Vec::with_capacity(expected);
    for part in s.split(',') {
        let v = part.parse::<f64>().ok()?;
        if !v.is_finite() {
            return None;
        }
        out.push(v);
    }
    (out.len() == expected).then_some(out)
}

pub(super) fn mouse(value: &str) -> Option<Value> {
    let [x, y, flags, detail] = parse_n(value, 4)?[..] else {
        return None;
    };
    if !(x as f32).is_finite()
        || !(y as f32).is_finite()
        || !(0.0..=15.0).contains(&flags)
        || flags.fract() != 0.0
        || detail < 1.0
        || detail != detail as u32 as f64
    {
        return None;
    }
    Some(exact_core_plan::mouse_record(flags as u8, x, y, detail))
}

pub(super) fn parse_core_gesture_commit(
    kind: exact_scene::NativeEvent,
    value: &str,
) -> Option<Vec<Value>> {
    use exact_scene::NativeEvent::*;
    let pixel = |v: f64| (v as f32).is_finite();
    let args = match kind {
        #[cfg(exact_host_appkit)]
        Wheel => vec![super::wheel::wheel_record(value)?],
        SwipeRight | SwipeLeft | DoubleTap | LongPress | PanCancel if value.is_empty() => {
            Vec::new()
        }
        #[cfg(exact_host_appkit)]
        PointerDown | PointerMove | PointerUp => {
            let nums = parse_n(value, 7)?;
            let [x, y, client_x, client_y, pressure, buttons, flags] = nums[..] else {
                return None;
            };
            if !nums[..4].iter().copied().all(pixel)
                || !(0.0..=1.0).contains(&pressure)
                || !(0.0..=15.0).contains(&flags)
                || flags.fract() != 0.0
                || (buttons != 0.0 && buttons != 1.0)
            {
                return None;
            }
            let button = match kind {
                PointerDown if buttons == 1.0 => 0.0,
                PointerMove => -1.0,
                PointerUp if buttons == 0.0 => 0.0,
                _ => return None,
            };
            let record = super::pointer_record(
                "mouse",
                [x, y],
                [client_x, client_y],
                button,
                buttons,
                pressure,
                flags as u8,
            );
            vec![record]
        }
        _ => {
            let count = match kind {
                Pan | PanRelease | DetentRelease | HeightRelease => 2,
                TransformGeometry => 4,
                TransformRelease => 6,
                _ => return None,
            };
            let nums = parse_n(value, count)?;
            let valid = match kind {
                Pan => nums.iter().copied().all(pixel),
                PanRelease => true,
                DetentRelease => pixel(nums[0]),
                HeightRelease => (0.0..=f32::MAX as f64).contains(&nums[0]),
                TransformGeometry => nums.iter().all(|&n| pixel(n) && n >= 0.0),
                TransformRelease => nums[..3].iter().copied().all(pixel) && nums[2] as f32 > 0.0,
                _ => unreachable!(),
            };
            if !valid {
                return None;
            }
            nums.into_iter().map(Value::Number).collect()
        }
    };
    Some(args)
}

#[cfg(test)]
#[path = "gesture_commit_tests.rs"]
mod tests;

impl<const DATA: bool, const EDITS: bool, const ROUTES: bool, const SELECT: u32>
    CoreEngine<DATA, EDITS, ROUTES, SELECT>
where
    Self: DataPath,
{
    /// A release can follow a movement which covered or disabled its own target
    /// before the canvas received the resulting scene.
    #[cfg(all(exact_native, exact_canvas_pans))]
    pub(crate) fn finishing_pan(
        &self,
        target: Target,
        kind: exact_scene::NativeEvent,
    ) -> Option<exact_core::SlotId> {
        use exact_scene::NativeEvent as E;
        let (start, slot) = self.receiver.pan?;
        if !matches!(kind, E::PanCancel | E::PanRelease)
            || (start.node, start.generation) != (target.node, target.generation)
            || target.revision < start.revision
        {
            return None;
        }
        self.displayed(target, |scene, t| Self::mounted_item(scene, t).is_some())
            .filter(|id| *id == slot)
    }

    /// Before resolving deferred dialog commands, reject malformed or stale pan input.
    /// Only the original captured lift can become a cancellation when the stack changes.
    #[cfg(all(exact_native, exact_canvas_pans, exact_dialogs))]
    pub fn pan_before_dialog(
        &self,
        target: Target,
        kind: exact_scene::NativeEvent,
        value: &str,
    ) -> Option<bool> {
        use exact_scene::NativeEvent::{Pan, PanRelease};
        parse_core_gesture_commit(kind, value)?;
        if kind == PanRelease && self.finishing_pan(target, kind).is_some() {
            return Some(true);
        }
        let session = self.session.as_ref()?;
        let id = self.live_native_slot(target, true)?;
        if !matches!(kind, Pan | PanRelease)
            || self.navigable(target, kind) != Some(id)
            || session
                .reader()
                .extended(id)
                .and_then(|ext| ext.interactive)
                == Some(false)
            || (kind == PanRelease && session.handler(id, EventKind::Pan).is_some())
        {
            return None;
        }
        session.handler(id, native_kind(kind)?).map(|_| false)
    }

    pub(super) fn dispatch_gesture(
        &mut self,
        target: Target,
        kind: NativeEvent,
        event_kind: EventKind,
        value: &str,
        writes: &mut Vec<Write>,
    ) -> Verdict {
        let session = self.session.as_ref().expect("mounted target");
        let Some(args) = parse_core_gesture_commit(kind, value) else {
            return Verdict::AppRefused;
        };
        let slot = self.live_native_slot(target, true);
        #[cfg(exact_canvas_pans)]
        let slot = slot.filter(|&id| {
            use exact_scene::NativeEvent::{Pan, PanCancel, PanRelease};
            if !matches!(kind, Pan | PanCancel | PanRelease) {
                return true;
            }
            let reader = session.reader();
            // Host checks precede due work. A timer or the last move can open or
            // close a surface before the corresponding dialog tail is acknowledged.
            #[cfg(all(exact_dialogs, not(exact_core_no_std)))]
            if self.dialog_interrupts_pan(target) {
                return false;
            }
            reader.extended(id).and_then(|ext| ext.interactive) != Some(false)
                && self.navigable(target, kind) == Some(id)
        });
        #[cfg(exact_canvas_pans)]
        if let Some(id) = self.finishing_pan(target, kind) {
            use exact_plan::EventKind::{Pancancel, Panrelease};
            self.receiver.pan = None;
            let (event, values) = if slot.is_some() && event_kind != Pancancel {
                (event_kind, args)
            } else if session.handler(id, Pancancel).is_some() {
                (Pancancel, Vec::new())
            } else {
                (Panrelease, vec![Value::Number(0.); 2])
            };
            return if session.handler(id, event).is_some() {
                self.deliver_action_args(id, event, &values, writes)
            } else {
                Verdict::Accepted
            };
        }
        let Some(id) = slot else {
            return Verdict::Dropped;
        };
        // A gesture program can commit a release on its own. A layout
        // listener can only finish a contact whose movement was accepted.
        #[cfg(exact_canvas_pans)]
        if kind == NativeEvent::PanCancel
            || (kind == NativeEvent::PanRelease
                && session.handler(id, exact_plan::EventKind::Pan).is_some())
        {
            return Verdict::Dropped;
        }
        if session.handler(id, event_kind).is_none()
            || (kind == NativeEvent::HeightRelease && !height_release_allowed(session, id))
        {
            return Verdict::Dropped;
        }
        let result = self.deliver_action_args(id, event_kind, &args, writes);
        #[cfg(exact_canvas_pans)]
        if kind == NativeEvent::Pan && result == Verdict::Accepted {
            self.receiver.pan = Some((target, id));
            #[cfg(all(exact_dialogs, not(exact_core_no_std)))]
            {
                self.view.dialogs.pan_interrupted = false;
            }
        }
        result
    }
}
