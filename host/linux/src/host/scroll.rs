//! Scroll offsets, and the moves that input and focus ask for.
use super::*;

impl<C: Calls, H: Http, const D: bool, const E: bool, const R: bool, const S: u32>
    Host<C, H, D, E, R, S>
where
    CoreEngine<D, E, R, S>: DataPath,
{
    /// Scroll each scroller above `node` the least that brings `node` into its port.
    pub(super) fn reveal(&mut self, node: u32) {
        let Some((_left, mut top, _width, height)) = self.snapshot.window_frame(node) else {
            return;
        };
        #[cfg(feature = "pointing")]
        let mut left = _left;
        let mut at = self.snapshot.parent(node);
        while let Some(scroller) = at {
            at = self.snapshot.parent(scroller);
            let Some((clip, most)) = self.port(scroller) else {
                continue;
            };
            let Some((_x, y, _, _)) = self.snapshot.window_frame(scroller) else {
                continue;
            };
            let nearest = |within: f32, length: f32, offset: f32, port: f32| {
                if within < offset {
                    within
                } else if within + length > offset + port {
                    within + length - port
                } else {
                    offset
                }
            };
            let wanted = nearest(
                top - (y + clip.y),
                height,
                self.offset(scroller),
                clip.height,
            );
            #[cfg(feature = "pointing")]
            {
                let across = self.offset_across(scroller);
                let wanted = nearest(left - (_x + clip.x), _width, across, clip.width);
                self.pan_to(scroller, wanted);
                left -= self.offset_across(scroller);
            }
            self.scroll_to(scroller, wanted, most);
            top -= self.offset(scroller);
        }
    }

    /// Move the single root scroller to an absolute display position.
    pub fn scroll_root(&mut self, offset: u32) -> Result<(), String> {
        if let &[root] = self.snapshot.roots() {
            if let Some((_, most)) = self.port(root) {
                self.scroll_to(root, offset as f32, most);
                return self.settle();
            }
        }
        Ok(())
    }

    /// The scroller's inner clip and maximum offset.
    pub(super) fn port(&self, node: u32) -> Option<(&ClipRect, f32)> {
        let item = self.snapshot.item(node)?;
        if item.node.flags & flag::SCROLLS == 0 {
            return None;
        }
        let (clip, _) = self.snapshot.row::<ClipRect>(node)?;
        Some((clip, scroll_limit(&self.snapshot, &item.node)))
    }

    pub(super) fn offset(&self, scroller: u32) -> f32 {
        self.scroll.get(&scroller).copied().unwrap_or(0.0)
    }

    #[cfg(feature = "pointing")]
    pub(super) fn offset_across(&self, scroller: u32) -> f32 {
        self.across.get(&scroller).copied().unwrap_or(0.0)
    }

    /// The engine lays out no window over this axis, so it takes no report.
    #[cfg(feature = "pointing")]
    pub(super) fn pan_to(&mut self, scroller: u32, wanted: f32) {
        let Some(item) = self.snapshot.item(scroller) else {
            return;
        };
        let most = crate::paint::scroll_width(&self.snapshot, &item.node);
        let next = wanted.clamp(0., most);
        if next != self.offset_across(scroller) {
            self.across.insert(scroller, next);
            self.stale = true;
        }
    }

    /// Returns whether a scroll report will run on the next turn.
    pub(super) fn scroll_to(&mut self, scroller: u32, wanted: f32, most: f32) -> bool {
        #[cfg(feature = "list-seek")]
        self.aimed
            .retain(|aim| !matches!(aim, Aim::Row(_, Some(check)) if check.list.0 == scroller));
        let next = wanted.clamp(0.0, most);
        let before = self.offset(scroller);
        if next == before {
            return false;
        }
        self.scroll.insert(scroller, next);
        // Static rows and their input targets share one rounded translation.
        let same = !self.stale && !self.awaiting_display && before.round() == next.round();
        match &mut self.presented {
            Some(p) if same && p.has_only_readonly_rows() => p.scrollers[0].offset = next,
            _ => self.stale = true,
        }
        if !self.posted
            && self.unshown.is_none()
            && self.engine.move_quiet_window(scroller, f64::from(next))
        {
            return false;
        }
        self.posted = true;
        self.engine.post(Event::Scroll {
            node: scroller,
            motion: ScrollMotion::Offset(f64::from(next)),
            position: Some(ScrollPosition {
                offset: f64::from(next),
                maximum: f64::from(most),
            }),
        }) == Verdict::Queued
    }

    pub(super) fn scroll_step(&self, node: u32, by: impl FnOnce(f32) -> f32) -> Option<(f32, f32)> {
        let (clip, most) = self.port(node)?;
        let before = self.offset(node);
        let next = (before + by(clip.height)).clamp(0.0, most);
        (before != next).then_some((next, most))
    }

    pub(super) fn room(&self, scroller: u32, by: f32) -> bool {
        self.scroll_step(scroller, |_| by).is_some()
    }

    /// Move `scroller` by `by` pixels, as far as its content goes.
    pub(super) fn scroll_node(&mut self, scroller: u32, by: f32) {
        if let Some((_, most)) = self.port(scroller) {
            self.user_scroll(scroller, self.offset(scroller) + by, most);
        }
    }

    /// Bubble a key from the focused pane toward the page. Without focus, use the first visible port.
    pub(super) fn scroll_by(&mut self, by: impl Fn(f32) -> f32) {
        let focus = self.live_focus();
        let mut ports = self.presented.iter().flat_map(|p| &p.scrollers);
        while let Some(s) = match focus {
            Some(_) => ports.next_back(),
            None => ports.next(),
        } {
            let id = s.node;
            let owns = focus.is_none_or(|f| f == id || self.inside(f, id));
            if !owns || s.port.is_empty() || self.snapshot.inert(id) {
                continue;
            }
            if let Some((next, most)) = self.scroll_step(id, &by) {
                return self.user_scroll(id, next, most);
            }
        }
    }
}
