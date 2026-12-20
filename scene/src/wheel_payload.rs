//! Native wheel samples shared by worker admission and Contract delivery.
use alloc::{string::String, vec::Vec};
use core::fmt::Write as _;

fn number(field: &str) -> Option<f64> {
    let n = field.parse::<f64>().ok()?;
    (n as f32).is_finite().then_some(n)
}

fn phase(field: &str) -> Option<&str> {
    matches!(field, "began" | "changed" | "ended" | "cancelled").then_some(field)
}

pub struct HistorySwipePayload<'a> {
    pub x: f64,
    pub y: f64,
    pub amount: f64,
    pub phase: &'a str,
    pub direction: &'a str,
}

impl<'a> HistorySwipePayload<'a> {
    pub fn parse(value: &'a str) -> Option<Self> {
        if value.len() > 256 {
            return None;
        }
        let mut fields = value.split(',');
        let sample = Self {
            x: number(fields.next()?)?,
            y: number(fields.next()?)?,
            amount: number(fields.next()?)?,
            phase: phase(fields.next()?)?,
            direction: fields.next()?,
        };
        (fields.next().is_none()
            && (0.0..=1.0).contains(&sample.amount)
            && matches!(sample.direction, "back" | "forward"))
        .then_some(sample)
    }
}

pub struct WheelPayload<'a> {
    pub x: f64,
    pub y: f64,
    pub dx: f64,
    pub dy: f64,
    pub mode: u8,
    pub flags: u8,
    pub phase: &'a str,
    pub momentum: bool,
}

impl<'a> WheelPayload<'a> {
    pub fn parse(value: &'a str) -> Option<Self> {
        if value.len() > 256 {
            return None;
        }
        let mut fields = value.split(',');
        let sample = Self {
            x: number(fields.next()?)?,
            y: number(fields.next()?)?,
            dx: number(fields.next()?)?,
            dy: number(fields.next()?)?,
            mode: match fields.next()? {
                "0" => 0,
                "1" => 1,
                _ => return None,
            },
            flags: fields.next()?.parse::<u8>().ok().filter(|n| *n < 16)?,
            phase: match fields.next()? {
                "none" => "none",
                field => phase(field)?,
            },
            momentum: match fields.next()? {
                "0" => false,
                "1" => true,
                _ => return None,
            },
        };
        fields.next().is_none().then_some(sample)
    }

    fn repeatable(&self) -> Option<WheelKind> {
        let discrete = self.phase == "none" && self.mode == 1 && !self.momentum;
        (self.phase == "changed" || discrete).then_some(WheelKind {
            discrete,
            mode: self.mode,
            flags: self.flags,
            momentum: self.momentum,
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct WheelKind {
    discrete: bool,
    mode: u8,
    flags: u8,
    momentum: bool,
}

/// All listeners for a physical tick share the same run and wheel settings.
#[derive(Default)]
pub struct WheelRun {
    key: Option<(u64, WheelKind)>,
    inline: [(u32, u32); 4],
    inline_len: u8,
    overflow: Vec<(u32, u32)>,
    limit: Option<usize>,
}

impl WheelRun {
    /// Bound remembered identities even if a pending frame sees a succession
    /// of different hit targets. A longer run waits for ordinary publication.
    pub fn bounded(capacity: usize) -> Self {
        Self { limit: Some(capacity), ..Self::default() }
    }

    pub fn include(&mut self, request: u64, value: &str) -> Option<()> {
        let key = (request, WheelPayload::parse(value)?.repeatable()?);
        (*self.key.get_or_insert(key) == key).then_some(())
    }

    #[inline]
    fn len(&self) -> usize {
        usize::from(self.inline_len) + self.overflow.len()
    }

    /// A listener can differ from the scroll owner, but it cannot be replaced
    /// between an executed tick and the queued tail that releases the refill.
    pub fn follows(
        &mut self,
        scroll: &crate::Observation,
        target: crate::Target,
        kind: crate::NativeEvent,
    ) -> bool {
        if target.revision < scroll.revision
            || (kind == crate::NativeEvent::Wheel && scroll.phase != crate::Phase::Changed as u32)
        {
            return false;
        }
        if target.node == scroll.node {
            return target.generation == scroll.node_generation;
        }
        let inline = &self.inline[..usize::from(self.inline_len)];
        if let Some((_, generation)) =
            inline.iter().chain(self.overflow.iter()).find(|(node, _)| *node == target.node)
        {
            return *generation == target.generation;
        }
        if self.limit == Some(self.len()) {
            return false;
        }
        let ilen = usize::from(self.inline_len);
        if ilen < self.inline.len() {
            self.inline[ilen] = (target.node, target.generation);
            self.inline_len += 1;
        } else {
            self.overflow.push((target.node, target.generation));
        }
        true
    }

    /// A look ahead must not turn a queued sample into an executed one.
    pub fn preview(&mut self, check: impl FnOnce(&mut Self) -> bool) -> bool {
        let saved = (self.key, self.inline_len, self.overflow.len());
        let result = check(self);
        self.key = saved.0;
        self.inline_len = saved.1;
        self.overflow.truncate(saved.2);
        result
    }
}

/// Only rewrite the incoming sample. A failed clock read must leave the tail intact.
pub fn accumulate_wheel(previous: &str, incoming: &mut String) -> bool {
    let (Some(a), Some(b)) = (WheelPayload::parse(previous), WheelPayload::parse(incoming)) else {
        return false;
    };
    let Some(kind) = b.repeatable() else { return false };
    if a.repeatable() != Some(kind) {
        return false;
    }
    let (dx, dy) = (a.dx + b.dx, a.dy + b.dy);
    if !(dx as f32).is_finite() || !(dy as f32).is_finite() {
        return false;
    }
    let (x, y, mode, flags, momentum) = (b.x, b.y, b.mode, b.flags, u8::from(b.momentum));
    let phase = if kind.discrete { "none" } else { "changed" };
    // Debug formatting round-trips binary64 and bounds the length of tiny fractions.
    incoming.clear();
    let _ = write!(incoming, "{x:?},{y:?},{dx:?},{dy:?},{mode},{flags},{phase},{momentum}");
    true
}
