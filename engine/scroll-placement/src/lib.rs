//! The owner of a windowed list's scroll placement (LLP 1172.002.001).
//!
//! Core keeps one [`Planner`] per mounted list. It decides whether the
//! viewport opens or stays at the list's end, or keeps the first visible
//! surviving key where it was, and holds the outstanding [`Request`]. The
//! scene publishes it with the list's node and that node's generation, which
//! a reused node advances. A host applies a request after layout, at most once
//! per sequence of a node generation, and acknowledges it with the offset it
//! observed. The request stays outstanding until then, so a host that skips,
//! retries or drops a snapshot converges on the same viewport.
//!
//! Offsets are logical points from the start of the host's scroll range, so
//! a host converts them to its content and adjusted insets alone. A directed
//! reveal keeps its own command path and supersedes this one for its turn.
#![no_std]

/// The literal `scroll-start` value of a windowed list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Start {
    Start,
    End,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Policy {
    pub start: Start,
    /// `scrollFollowEnd`: stay at the end across edits while the reader is there.
    pub follow_end: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Payload {
    /// Place the viewport at the measured end of the scroll range.
    End,
    /// Move the viewport by `total` less what the host already applied for
    /// `run`. `total` is the signed displacement since the run began.
    Delta { run: u32, total: f64 },
}

/// The outstanding placement of one list.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Request {
    /// Strictly increasing within a mount, from 1.
    pub sequence: u32,
    /// The host input epoch core had observed when it issued the row. A host
    /// cancels an `End` from an earlier epoch: a gesture began since.
    pub input_epoch: u32,
    pub payload: Payload,
}

/// What a core turn left: the facts end placement depends on, in points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Geometry {
    pub count: usize,
    /// The rows' total block extent with the list's block padding.
    pub extent: f64,
    pub viewport: f64,
    /// Block start and end padding.
    pub insets: [f64; 2],
    /// Whether every row of the end window has a measured extent. An empty
    /// list is measured.
    pub end_measured: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Turn {
    pub geometry: Geometry,
    /// How far the first visible surviving key moved in content coordinates,
    /// estimate corrections included. Zero when no key survived or none moved.
    pub displacement: f64,
    /// The turn revealed a row through the directed command path.
    pub reveal: bool,
}

/// Why a host reported its position.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    /// A drag, its deceleration, a wheel or a key moved the viewport.
    User,
    /// A directed reveal finished.
    Directed,
    /// The host applied a row. An echo never starts a placement.
    Placement,
    /// The host's range changed under a still viewport: an inset, its bounds
    /// or a clamp.
    Layout,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Report {
    /// Advanced by the host when a gesture begins.
    pub epoch: u32,
    pub offset: f64,
    pub maximum: f64,
    /// A gesture or its deceleration is moving the viewport.
    pub live: bool,
    pub origin: Origin,
}

/// A host's answer to one row.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ack {
    pub sequence: u32,
    pub epoch: u32,
    /// The run and the total the host has applied for it, after this row.
    pub run: u32,
    pub applied: f64,
    /// The offset the host observed after applying or cancelling the row.
    pub offset: f64,
    /// The host cancelled an end after a new gesture, a reveal or a move
    /// away, or a displacement whose anchor left the window.
    pub cancelled: bool,
}

impl Ack {
    /// A reveal or the reader's movement cancelled this gesture's outstanding end.
    pub fn supersedes_end(self, pending: Option<Request>) -> bool {
        self.cancelled
            && pending.is_some_and(|row| {
                row.payload == Payload::End
                    && row.sequence == self.sequence
                    && row.input_epoch == self.epoch
            })
    }

    /// The scene carries the run total as f32. Restore the planner's precision
    /// only for an exact echo of the outstanding row, never for an earlier total.
    pub fn restore_scene_total(mut self, pending: Option<Request>) -> Self {
        let current = pending.filter(|row| row.sequence == self.sequence && !self.cancelled);
        if let Some(Payload::Delta { run, total }) = current.map(|row| row.payload) {
            if self.run == run && self.applied == f64::from(total as f32) {
                self.applied = total;
            }
        }
        self
    }
}

const F_LIVE: u16 = 1 << 0;
const F_TOUCHED: u16 = 1 << 1;
const F_OPENED: u16 = 1 << 2;
const F_PINNED: u16 = 1 << 3;
const F_END_WANTED: u16 = 1 << 4;
const F_RETIRED: u16 = 1 << 5;
const F_HAS_GEOM: u16 = 1 << 6;
const F_END_MEASURED: u16 = 1 << 7;
const F_HAS_POS: u16 = 1 << 8;
const F_HAS_RUN: u16 = 1 << 9;
const F_PENDING_END: u16 = 1 << 10;
const F_PENDING_DELTA: u16 = 1 << 11;

#[derive(Clone, Debug)]
pub struct Planner {
    /// Points per physical pixel: the tolerance of the measured end.
    pixel: f64,
    geom_count: usize,
    /// `[extent, viewport, insets[0], insets[1]]`.
    geom: [f64; 4],
    /// `[offset, maximum]`.
    pos: [f64; 2],
    /// `[total, applied, from]` (`from` is `NaN` when no offset was observed).
    run: [f64; 3],
    /// `(sequence, answered, run_id)`.
    seq: (u32, u32, u32),
    /// `(epoch, pending_epoch)`.
    epochs: (u32, u32),
    flags: u16,
    policy: Policy,
}

impl Planner {
    fn has(&self, bit: u16) -> bool {
        self.flags & bit != 0
    }

    fn set(&mut self, bit: u16, on: bool) {
        self.flags = (self.flags & !bit) | (bit & u16::from(on).wrapping_neg());
    }

    pub fn new(policy: Policy, pixel: f64) -> Self {
        Self {
            pixel,
            geom_count: 0,
            geom: [0.; 4],
            pos: [0.; 2],
            run: [0.; 3],
            seq: (0, 0, 0),
            epochs: (0, 0),
            flags: 0,
            policy,
        }
    }

    /// A changed policy samples the old window before an edit. Keep issued
    /// sequences and the host's applied totals until their answers arrive.
    pub fn set_follow_end(&mut self, enabled: bool, gap: Option<f64>) {
        self.policy.follow_end = enabled;
        let pinned = enabled && gap.is_some_and(|d| d <= self.pixel + 1e-6);
        self.set(F_PINNED, pinned);
        self.set(F_END_WANTED, self.has(F_END_WANTED) && pinned);
    }

    /// The host's points per physical pixel.
    pub fn set_pixel(&mut self, pixel: f64) {
        self.pixel = pixel;
    }

    /// The row to publish, until the host acknowledges it.
    pub fn pending(&self) -> Option<Request> {
        let payload = match self.flags & (F_PENDING_END | F_PENDING_DELTA) {
            F_PENDING_END => Payload::End,
            F_PENDING_DELTA => Payload::Delta {
                run: self.seq.2,
                total: self.run[0],
            },
            _ => return None,
        };
        Some(Request {
            sequence: self.seq.0,
            input_epoch: self.epochs.1,
            payload,
        })
    }

    pub fn pinned(&self) -> bool {
        self.has(F_PINNED)
    }

    /// The gesture moving the list or still waiting for its settled report.
    pub fn gesture_epoch(&self) -> Option<u32> {
        self.has(F_LIVE | F_TOUCHED).then_some(self.epochs.0)
    }

    /// An epoch notice can begin a newer gesture or settle the current one. Each issued
    /// sequence advances the applied total at most once.
    pub fn accepts(&self, ack: &Ack) -> bool {
        !self.has(F_RETIRED)
            && ((ack.sequence == 0 && ack.epoch >= self.epochs.0)
                || (self.seq.1 < ack.sequence && ack.sequence <= self.seq.0))
    }

    /// Whether core should choose the list's window from its end.
    pub fn from_end(&self) -> bool {
        !self.has(F_RETIRED)
            && (self.has(F_PINNED | F_END_WANTED)
                || (self.policy.start == Start::End
                    && (!self.has(F_OPENED) || self.has(F_PENDING_END))))
    }

    /// The displacement published to the host and not yet applied there.
    pub fn unapplied(&self) -> f64 {
        self.has(F_HAS_RUN)
            .then(|| self.run[0] - self.run[1])
            .unwrap_or(0.)
    }

    /// A host offset in core's frame, which already holds every published
    /// displacement.
    pub fn observed(&self, host_offset: f64) -> f64 {
        host_offset + self.unapplied()
    }

    #[inline]
    pub fn turn(&mut self, turn: Turn) -> Option<Request> {
        if self.has(F_RETIRED) {
            return None;
        }
        let g = turn.geometry;
        let next = [g.extent, g.viewport, g.insets[0], g.insets[1]];
        let moved = !self.has(F_HAS_GEOM) || self.geom_count != g.count || self.geom != next;
        (self.geom_count, self.geom) = (g.count, next);
        self.flags |= F_HAS_GEOM;
        self.set(F_END_MEASURED, g.end_measured);
        if turn.reveal {
            self.flags = (self.flags | F_OPENED)
                & !(F_PINNED | F_PENDING_END | F_PENDING_DELTA | F_HAS_RUN | F_END_WANTED);
            return None;
        }
        // A measured page that fits, even an empty one, needs no report to pin the end.
        if self.policy.follow_end && g.end_measured && g.extent <= g.viewport + self.pixel {
            self.flags |= F_PINNED;
        }
        if !self.has(F_OPENED) {
            let end = self.policy.start == Start::End;
            if g.count == 0 || (end && !g.end_measured) {
                return None;
            }
            self.flags |= F_OPENED | ((self.policy.follow_end && end) as u16 * F_PINNED);
            self.set(F_END_WANTED, end || self.has(F_PINNED));
            return self.publish_end(false);
        }
        if self.from_end() {
            self.flags |= (moved as u16) * F_END_WANTED;
            return self.publish_end(false);
        }
        if turn.displacement == 0. {
            return None;
        }
        if !self.has(F_HAS_RUN) {
            self.seq.2 = self.seq.2.wrapping_add(1).max(1);
            let from = self
                .has(F_HAS_POS)
                .then_some(self.pos[0])
                .unwrap_or(f64::NAN);
            self.run = [0., 0., from];
            self.flags |= F_HAS_RUN;
        }
        self.run[0] += turn.displacement;
        Some(self.issue(Payload::Delta {
            run: self.seq.2,
            total: self.run[0],
        }))
    }

    #[inline]
    pub fn report(&mut self, report: Report) -> Option<Request> {
        if self.has(F_RETIRED) {
            return None;
        }
        // Within a physical pixel of the end, allowing for its rounding in points.
        let near = report.maximum - report.offset <= self.pixel + 1e-6;
        let had_pos = self.has(F_HAS_POS);
        let prev = self.pos;
        self.pos = [report.offset, report.maximum];
        self.flags |= F_HAS_POS;
        self.epochs.0 = self.epochs.0.max(report.epoch);
        self.set(F_LIVE, report.live);
        self.set(F_TOUCHED, self.has(F_TOUCHED) && report.live);
        match report.origin {
            Origin::User => {
                // A reader who moved away from the end leaves it; one whose rows
                // grew under a still finger keeps it.
                if near || !had_pos || (report.offset - prev[0]).abs() > 1e-6 {
                    self.set(F_PINNED, self.policy.follow_end && near);
                }
                let viewport = self.has(F_HAS_GEOM).then_some(self.geom[1]).unwrap_or(0.);
                if !report.live
                    && self.has(F_HAS_RUN)
                    && (report.offset - self.run[2]).abs() > viewport
                {
                    // The deferred anchor left the window with the reader.
                    self.flags &= !(F_HAS_RUN | F_PENDING_DELTA);
                }
            }
            Origin::Directed => self.set(F_PINNED, self.policy.follow_end && near),
            Origin::Placement => {}
            Origin::Layout if had_pos && prev[1] != report.maximum && self.has(F_PINNED) => {
                self.flags |= F_END_WANTED;
            }
            Origin::Layout => {}
        }
        if !self.has(F_PINNED) && matches!(report.origin, Origin::User | Origin::Directed) {
            // The reader left the end: an initial or deferred end request lapses.
            self.flags &= !(F_END_WANTED | F_PENDING_END);
        }
        self.publish_end(false)
    }

    /// Record a host's answer. Only the outstanding sequence retires; a late
    /// answer still records what the host applied for its run, and one older
    /// than an answer already recorded changes nothing. Sequence 0 reports the
    /// input epoch: a newer one begins a gesture, the same one ends it.
    #[inline]
    pub fn acknowledge(&mut self, ack: Ack) -> Option<Request> {
        if !self.accepts(&ack) {
            return None;
        }
        if ack.sequence == 0 {
            let live = ack.epoch > self.epochs.0;
            self.set(F_LIVE, live);
            self.flags |= (live as u16) * F_TOUCHED;
            self.epochs.0 = ack.epoch;
            return self.publish_end(false);
        }
        self.epochs.0 = self.epochs.0.max(ack.epoch);
        self.seq.1 = ack.sequence;
        let pending = self.pending();
        let revealed = ack.supersedes_end(pending);
        if !ack.cancelled || revealed {
            // The answer observed where the reader now is.
            let max = self
                .has(F_HAS_POS)
                .then_some(self.pos[1])
                .unwrap_or(ack.offset);
            self.pos = [ack.offset, max];
            self.flags |= F_HAS_POS;
        }
        if self.has(F_HAS_RUN) && self.seq.2 == ack.run {
            self.run[1] = ack.applied;
        }
        let row = pending.filter(|row| row.sequence == ack.sequence)?;
        self.flags &= !(F_PENDING_END | F_PENDING_DELTA);
        if let Payload::Delta { run, total } = row.payload {
            if (ack.cancelled || (ack.run == run && ack.applied == total)) && self.seq.2 == run {
                self.flags &= !F_HAS_RUN;
            }
        } else if revealed {
            self.flags &= !(F_PINNED | F_END_WANTED);
        } else if ack.cancelled && self.has(F_PINNED) {
            self.flags |= F_END_WANTED;
            return self.publish_end(false);
        }
        None
    }

    /// The list unmounted: retire its identity and every outstanding request.
    pub fn retire(&mut self) {
        self.flags = (self.flags | F_RETIRED)
            & !(F_PENDING_END | F_PENDING_DELTA | F_HAS_RUN | F_END_WANTED);
    }

    pub fn measured_end_wanted(&self) -> bool {
        let need = F_END_WANTED | F_HAS_GEOM | F_END_MEASURED;
        self.flags & need == need
    }

    /// A host resolving a reveal can take the measured end early and defer it locally.
    pub fn publish_end(&mut self, allow_live: bool) -> Option<Request> {
        if (self.has(F_LIVE) && !allow_live) || !self.measured_end_wanted() {
            return None;
        }
        self.flags &= !(F_END_WANTED | F_HAS_RUN);
        Some(self.issue(Payload::End))
    }

    fn issue(&mut self, payload: Payload) -> Request {
        self.seq.0 += 1;
        self.epochs.1 = self.epochs.0;
        let kind = [F_PENDING_DELTA, F_PENDING_END][matches!(payload, Payload::End) as usize];
        self.flags = (self.flags & !(F_PENDING_END | F_PENDING_DELTA)) | kind;
        Request {
            sequence: self.seq.0,
            input_epoch: self.epochs.0,
            payload,
        }
    }
}
