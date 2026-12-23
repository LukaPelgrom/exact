//! A windowed list's scroll placement (LLP 1172.002.001): the planner's inputs
//! from each turn and host report, and the request the scene publishes.
use super::*;
use crate::lists::WindowTarget;
use exact_scroll_placement::{
    Ack, Geometry, Origin, Planner, Policy, Report, Request, Start, Turn,
};

/// UIKit and AppKit consume scene requests. Android links the consumer for windowed products.
pub const PLACES: bool = !cfg!(target_family = "wasm")
    && (!cfg!(exact_android_canvas) || cfg!(all(exact_native, exact_android_placement)));

/// Points per physical pixel when the host does not say: a 2x display.
pub const PIXEL: f64 = 0.5;

#[derive(Clone, Default)]
pub(super) struct Placement {
    pub(super) planner: Planner,
    /// Edits not yet in the scene. Keep the issued total unchanged until publication.
    displacement: f64,
    /// The request the last projection carried.
    published: Option<Request>,
    /// A reveal ran since the planner's last turn.
    pub(super) revealed: bool,
    /// A reveal ran since the last host report.
    directed: bool,
    /// An element reveal may leave a prepared window ahead of the clip.
    resume_at_clip: bool,
    /// AppKit can reuse mounted rows when it measures the next nearest reveal.
    pub(super) nearest: bool,
    #[cfg(exact_host_appkit)]
    top: Option<f32>,
    /// The offset an acknowledgement observed: its echo starts nothing.
    echo: Option<f64>,
    #[cfg(all(exact_android_canvas, exact_android_placement))]
    // The first value is a baseline. An absent value can later become a write.
    requested_top: Option<Option<u32>>,
}

impl Placement {
    pub(super) fn new(options: &Options) -> Self {
        let policy = Policy {
            start: if options.start_end {
                Start::End
            } else {
                Start::Start
            },
            follow_end: options.follow_end,
        };
        Self {
            planner: Planner::new(policy, PIXEL),
            ..Self::default()
        }
    }

    #[cfg(all(exact_android_canvas, exact_android_placement))]
    fn writes_top(&self, top: Option<u32>) -> bool {
        top.is_some() && self.requested_top.is_some_and(|last| last != top)
    }

    fn staged(&self) -> f64 {
        if self.planner.staged() {
            self.displacement
        } else {
            0.
        }
    }

    pub(super) fn displace(&mut self, by: f64) {
        self.displacement = self.staged() + by;
        self.planner.stage(self.displacement);
    }

    pub(super) fn unapplied(&self) -> f64 {
        self.planner.unapplied() + self.staged()
    }

    pub(super) fn reveal(&mut self, nearest: bool) {
        self.revealed = true;
        self.directed = true;
        self.nearest = cfg!(exact_host_appkit) && nearest;
    }
}

impl List {
    pub(super) fn prepare_current(&self, index: &SizeIndex) -> (f64, WindowTarget) {
        let offset = (self.offset + index.leading()).max(0.);
        (offset, WindowTarget::Prepare(None))
    }

    /// A gesture may begin after preparation but before the host applies
    /// the first request. Cover that position even on an idle edit.
    pub(super) fn deferred_offset(&self) -> Option<f64> {
        if !PLACES || self.placement.revealed {
            return None;
        }
        let planner = &self.placement.planner;
        let at = planner.host_offset()?;
        let end = planner.from_end()
            && (planner.gesture_epoch().is_some()
                || planner.pending().is_some()
                || at != (self.offset + self.index.borrow().leading()).max(0.));
        (end || self.placement.unapplied() != 0.).then_some(at)
    }

    /// Subscribe separately from the keys. A policy-only change must not walk
    /// the membership, and an append must capture its anchor under the new policy.
    pub(super) fn read_follow(&mut self, p: &Plan, scope: &mut dyn Scope) -> Result<(), Trap> {
        let Some(reader) = &self.options.follow_reader else {
            return Ok(());
        };
        let earlier = scope.reads().map(core::mem::take);
        let value = window_inputs(&self.site.context, scope, &|_| {}, |scope| {
            exact_core_eval::run(&reader.body, p, scope)
        })?;
        let follow = value.as_bool().ok_or(Trap::Malformed { pc: 0 })?;
        if let (Some(earlier), Some(cells)) = (earlier, scope.reads()) {
            let reads = core::mem::replace(cells, earlier);
            if reads != reader.reads {
                self.options.follow_reader = Some(Rc::new(crate::lists::FollowReader {
                    body: reader.body.clone(),
                    reads,
                }));
            }
        }
        if follow != self.options.follow_end {
            self.options.follow_end = follow;
            if const { PLACES } {
                let gap = self
                    .port
                    .map(|(h, ..)| self.index.borrow().max_offset(h) - self.offset);
                self.placement.planner.set_follow_end(follow, gap);
            }
        }
        Ok(())
    }
}

/// Whether every row a port of `viewport` shows at the end has a measured extent.
fn end_measured(index: &SizeIndex, viewport: f64) -> bool {
    let first = index.row_at(index.max_offset(viewport).max(0.));
    first.is_ok_and(|first| first.is_none_or(|first| index.range_measured(first..index.len())))
}

impl<const DATA: bool, const SELECT: u32> Session<DATA, SELECT> {
    /// A top that AppKit will write after placement supersedes a competing end.
    #[cfg(exact_host_appkit)]
    pub fn note_list_top(&mut self, id: SlotId) {
        let top = self.list_top(id);
        if let Some((list, _)) = self.window_mut(id) {
            let p = &mut list.placement;
            if core::mem::replace(&mut p.top, top) != top && top.is_some() && !p.revealed {
                p.reveal(false);
            }
        }
    }

    pub(super) fn list_top(&self, id: SlotId) -> Option<f32> {
        let row = self.reader().get(id)?;
        crate::lists::scroll_offset(&row.properties, exact_schema::PropId::ScrollTop)
    }

    fn placement_height(&self, id: SlotId) -> Option<f64> {
        let port = self.core.scroll_port(id)?;
        (port.width > 0. && port.height > 0.).then_some(f64::from(port.height))
    }

    /// Which offset to measure before publication and how to follow its movement.
    /// Settling the destination measures the deferred host band in the same pass.
    pub fn list_preparation(&self, id: SlotId) -> Option<(f64, WindowTarget)> {
        if !PLACES && !self.hostless_lists() {
            return None;
        }
        let list = self.list(id)?;
        if list.placement.revealed || list.len() == 0 {
            return None;
        }
        #[cfg(all(exact_android_canvas, exact_android_placement))]
        if list
            .placement
            .writes_top(self.list_top(id).map(f32::to_bits))
        {
            return None;
        }
        let height = self.placement_height(id)?;
        let index = list.index.borrow();
        if list.placement.planner.from_end() {
            let end = index.max_offset(height);
            let settled = list.port.is_some() && list.offset == end && end_measured(&index, height);
            if !settled {
                return Some(((end + index.leading()).max(0.), WindowTarget::PrepareEnd));
            }
        }
        // New rows can be shorter than estimated in either visible window.
        let host = index.host_band(list.deferred_offset()?, height).ok()?;
        let landing = index.window_band(list.offset, height, [0.; 2]).ok()?;
        (!index.bands_measured([host, landing])).then(|| list.prepare_current(&index))
    }

    fn placing_mut(&mut self, id: SlotId) -> Option<&mut List> {
        if const { !PLACES } {
            return None;
        }
        Some(self.window_mut(id)?.0)
    }

    /// A visible target can leave the clip still. Mark its lists for the
    /// next projection so it can withdraw any published requests.
    pub fn reveal_list_ancestors(&mut self, mut target: SlotId) {
        while let Some(id) = self.core.layout_output(target).and_then(|row| row.parent) {
            if let Some(list) = self.placing_mut(id) {
                let placement = &mut list.placement;
                placement.resume_at_clip |= placement.planner.gesture_epoch().is_some();
                placement.reveal(false);
            }
            target = id;
        }
    }

    /// Run the planner and record the request this projection carries.
    /// Return whether it changed since the previous projection.
    pub fn publish_list(&mut self, id: SlotId, pixel: f64, offer_end: bool) -> bool {
        if const { !PLACES || SELECT & crate::WINDOWS == 0 } {
            return false;
        }
        let height = self.placement_height(id);
        #[cfg(all(exact_android_canvas, exact_android_placement))]
        // Compare at wire precision so an unchanged top does not override the reader.
        let top = self.list_top(id).map(f32::to_bits);
        let Some(list) = self.placing_mut(id) else {
            return false;
        };
        if let Some(height) = height {
            #[cfg(all(exact_android_canvas, exact_android_placement))]
            {
                let placement = &mut list.placement;
                if placement.writes_top(top) {
                    placement.echo = None;
                    placement.reveal(false);
                }
                placement.requested_top = Some(top);
            }
            let index = list.index.borrow();
            let geometry = Geometry {
                count: list.len(),
                extent: index.scroll_extent() + index.leading(),
                viewport: height,
                insets: [index.leading(), index.trailing()],
                // The first fill can precede a report of the empty viewport.
                end_measured: list.len() == 0
                    || (list.port.is_some() && end_measured(&index, height)),
            };
            list.placement.planner.set_pixel(pixel);
            list.placement.planner.turn(Turn {
                geometry,
                displacement: list.placement.staged(),
                reveal: core::mem::take(&mut list.placement.revealed),
            });
            if offer_end {
                list.placement.planner.publish_end(true);
            }
        }
        // An acknowledgement can clear the request even without a measured port.
        let pending = list.placement.planner.pending();
        core::mem::replace(&mut list.placement.published, pending) != pending
    }

    /// Whether a request changed or AppKit needs one to resolve an element reveal.
    pub fn placements_moved(&self, offer_end: bool) -> bool {
        if const { !PLACES || SELECT & crate::WINDOWS == 0 } {
            return false;
        }
        self.mounted_lists().any(|(id, list)| {
            let p = &list.placement;
            p.planner.pending() != p.published
                || ((p.revealed
                    || (p.planner.staged() && !p.planner.from_end())
                    || (offer_end && p.planner.measured_end_wanted()))
                    && self.placement_height(id).is_some())
        })
    }

    pub fn list_request(&self, id: SlotId) -> Option<Request> {
        self.window_reader()?.request(id)
    }

    /// Record a host's report of a list's position and return that offset in
    /// core's frame, including edits before the next publication.
    pub fn report_list(
        &mut self,
        id: SlotId,
        offset: f64,
        maximum: f64,
        live: bool,
        pixel: f64,
    ) -> f64 {
        let Some(list) = self.placing_mut(id) else {
            return offset;
        };
        let placement = &mut list.placement;
        placement.planner.set_pixel(pixel);
        // A gesture's epoch notice marks its reports as the reader's, though the
        // host suppressed the live ones.
        let origin = if live || placement.planner.gesture_epoch().is_some() {
            Origin::User
        } else if placement.echo == Some(offset) {
            placement.echo = None;
            Origin::Placement
        } else if placement.directed {
            Origin::Directed
        } else {
            Origin::Layout
        };
        placement.nearest &= origin == Origin::Directed;
        placement.directed = false;
        placement.resume_at_clip = false;
        let before = placement.unapplied();
        let previous = placement.planner.host_offset();
        placement.planner.report(Report {
            epoch: 0,
            offset,
            maximum,
            live,
            origin,
        });
        // When the reader leaves an anchor, compare host positions in the same frame.
        if let Some(at) = previous.filter(|_| before != 0. && placement.unapplied() == 0.) {
            list.offset = at - list.index.borrow().leading();
        }
        offset + placement.unapplied()
    }

    /// Record a host's answer to a request, or with sequence 0 the input epoch
    /// a gesture began or ended in. Return whether the request changed and
    /// the window offset to prepare when the reveal left the clip still.
    pub fn acknowledge_list(&mut self, id: SlotId, ack: Ack) -> (bool, Option<f64>) {
        let Some(list) = self.placing_mut(id) else {
            return (false, None);
        };
        let placement = &mut list.placement;
        let before = placement.planner.pending();
        if !placement.planner.accepts(&ack) {
            return (false, None);
        }
        let resume = (ack.supersedes_end(before)
            || (ack.sequence == 0
                && placement.planner.gesture_epoch() == Some(ack.epoch)
                && core::mem::take(&mut placement.resume_at_clip)))
        .then(|| ack.offset + placement.unapplied());
        if ack.sequence != 0 {
            placement.echo = Some(ack.offset);
        }
        placement.planner.acknowledge(ack);
        (placement.planner.pending() != before, resume)
    }
}
