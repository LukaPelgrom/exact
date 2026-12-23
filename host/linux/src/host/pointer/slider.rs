//! Keep a pointer preview local to the displayed range. Only release edits the form.
use super::*;
use crate::{frame::Rect, keys::Held, paint::slider_track};
use crate::{host::SliderValue, paint::Control};
use exact_core_engine::forms::{ControlEdit, FormState};
use exact_scene::Kind;

#[derive(Clone, Copy)]
pub(in crate::host) struct Slider {
    node: u32,
    revision: u64,
    bounds: Rect,
    fraction: f32,
}

impl Slider {
    fn at(self, x: f32) -> f32 {
        let track = slider_track(self.bounds);
        ((x - track.x as f32) / track.w.max(1) as f32).clamp(0., 1.)
    }
}

impl<C: Calls, H: Http, const D: bool, const E: bool, const R: bool, const S: u32>
    Host<C, H, D, E, R, S>
where
    CoreEngine<D, E, R, S>: DataPath,
{
    /// Read the applied form, including disabled controls. A drag preview stays local.
    pub fn slider_value(&self, node: u32) -> Option<SliderValue> {
        let item = self.snapshot.item(node)?;
        if self.live_generation(node)? != item.node.generation
            || Kind::of(item.node.kind) != Some(Kind::Range)
        {
            return None;
        }
        let FormState::Range {
            value,
            min,
            max,
            step,
        } = self.engine.form_state(node)?
        else {
            return None;
        };
        let small_change = step.unwrap_or((max - min) / 100.);
        Some(SliderValue {
            value,
            min,
            max,
            small_change,
            large_change: small_change.max((max - min) / 10.),
        })
    }

    /// Offer one absolute adjustment to a visible slider without moving focus.
    /// Return whether the engine delivered an input or change handler.
    pub fn set_slider_value(&mut self, node: u32, value: f64) -> Result<bool, String> {
        if !self.slider_ready(node) || !self.slider_value(node).is_some_and(|v| v.accepts(value)) {
            return Ok(false);
        }
        self.adjust(node, value)
    }

    /// Use keyboard focus and its visible indicator for an accessible slider.
    pub fn focus_slider(&mut self, node: u32) {
        if self.slider_ready(node) {
            self.focus_by_key(node);
        }
    }

    fn slider_ready(&self, node: u32) -> bool {
        !self.stale()
            && !self.awaiting_display
            && self.unshown.is_none()
            && !self.pointer_pressed()
            && self
                .range_control(node)
                .is_some_and(|c| !c.rect.intersect(c.clip).is_empty())
    }

    fn range_control(&self, node: u32) -> Option<&Control> {
        let item = self.snapshot.item(node)?;
        if Kind::of(item.node.kind) != Some(Kind::Range) || !self.enabled(node) || self.inert(node)
        {
            return None;
        }
        self.presented()?.controls.iter().find(|c| c.node == node)
    }

    pub(super) fn begin_slider(&mut self, x: f32) {
        let Some(node) = self.pressed else { return };
        let Some(bounds) = self.range_control(node).map(|c| c.rect) else {
            return;
        };
        self.slider = Some(Slider {
            node,
            revision: self.snapshot.header.revision,
            bounds,
            fraction: 0.,
        });
        self.drag_slider(x);
    }

    pub(in crate::host) fn slider_position(&self) -> Option<(u32, f32)> {
        let drag = self.slider?;
        (Some(drag.node) == self.pressed
            && self.snapshot.header.revision == drag.revision
            && self
                .range_control(drag.node)
                .is_some_and(|c| c.rect == drag.bounds))
        .then_some((drag.node, drag.fraction))
    }

    /// Preview the pointer in layout coordinates, including outside the captured track.
    pub fn drag_slider(&mut self, x: f32) {
        if let Some(drag) = &mut self.slider {
            drag.fraction = drag.at(x);
            self.stale = true;
        }
    }

    pub(super) fn release_slider(&mut self, x: f32) -> Result<(), String> {
        self.drag_slider(x);
        let position = self.slider_position();
        self.pointer_leave();
        if let Some((node, fraction)) = position {
            if let Some(FormState::Range { min, max, .. }) = self.engine.form_state(node) {
                self.adjust(node, min + f64::from(fraction) * (max - min))?;
            }
        }
        Ok(())
    }

    /// A focused range owns unmodified adjustments before window shortcuts.
    pub(in crate::host) fn slider_key(
        &mut self,
        key: &str,
        held: Held,
        repeat: bool,
    ) -> Result<bool, String> {
        if held != Held::default() {
            return Ok(false);
        }
        if key == "Escape" && self.slider.is_some() {
            self.pointer_leave();
            return Ok(true);
        }
        let Some(node) = self
            .live_focus()
            .filter(|&n| self.range_control(n).is_some())
        else {
            return Ok(false);
        };
        let Some(SliderValue {
            value,
            min,
            max,
            small_change: small,
            large_change: large,
        }) = self.slider_value(node)
        else {
            return Ok(false);
        };
        let target = match key {
            "ArrowLeft" | "ArrowDown" => value - small,
            "ArrowRight" | "ArrowUp" => value + small,
            "Home" => min,
            "End" => max,
            "PageDown" => value - large,
            "PageUp" => value + large,
            _ => return Ok(false),
        };
        if !repeat && self.slider.is_none() {
            self.ring = true;
            self.stale = true;
            self.adjust(node, target)?;
        }
        Ok(true)
    }

    fn adjust(&mut self, node: u32, value: f64) -> Result<bool, String> {
        let delivered = self.engine.edit_control(
            node,
            ControlEdit::Adjust {
                value,
                commit: true,
            },
        )?;
        self.settle()?;
        Ok(delivered)
    }
}
