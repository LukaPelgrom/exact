//! Find the parts of a page that differ from the one already on the display.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Part {
    Whole,
    Bar,
}

/// One thing a page paints, in paint order and device pixels.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Shown {
    pub target: Target,
    pub part: Part,
    /// The control and what the presenter adds to it, such as focus.
    pub look: (u64, u64),
    pub rect: Rect,
    /// What the clipping ancestors leave of `rect`.
    pub seen: Rect,
    pub round: Vec<art::Shape>,
    pub opacity: f32,
}

/// The inputs that every pixel of a page depends on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Key {
    pub pixels: (u32, u32),
    pub scale: u32,
    pub ground: u64,
}

pub(super) struct Page {
    pub key: Key,
    pub shown: Vec<Shown>,
}

/// More separate areas than this cost more to clip than to repaint.
const LIMIT: usize = 16;

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Region(pub Vec<Rect>);

pub(super) fn span(a: Rect, b: Rect) -> Rect {
    let (x, y) = (a.x.min(b.x), a.y.min(b.y));
    Rect::new(
        x,
        y,
        (a.x + a.w).max(b.x + b.w) - x,
        (a.y + a.h).max(b.y + b.h) - y,
    )
}

fn holds(a: Rect, b: Rect) -> bool {
    a.intersect(b) == b
}

impl Region {
    pub fn add(&mut self, rect: Rect) {
        if rect.is_empty() || self.0.iter().any(|&r| holds(r, rect)) {
            return;
        }
        self.0.retain(|&r| !holds(rect, r));
        self.0.push(rect);
        if self.0.len() > LIMIT {
            let all = self.0.drain(..).reduce(span);
            self.0.extend(all);
        }
    }

    pub fn touches(&self, rect: Rect) -> bool {
        self.0.iter().any(|r| !r.intersect(rect).is_empty())
    }
}

/// Everything that must be painted again to turn `old` into `new`. `None`
/// when the two pages share no pixels.
pub(super) fn changes(old: &Page, new: &Page) -> Option<Region> {
    if old.key != new.key {
        return None;
    }
    let mut before: HashMap<_, _> = old
        .shown
        .iter()
        .enumerate()
        .map(|(i, s)| ((s.target, s.part), (i, s)))
        .collect();
    let mut region = Region::default();
    let mut last = 0;
    for shown in &new.shown {
        let Some((order, prior)) = before.remove(&(shown.target, shown.part)) else {
            region.add(shown.seen);
            continue;
        };
        // An item that now paints before one it used to follow can uncover it.
        if order < last || prior != shown {
            region.add(prior.seen);
            region.add(shown.seen);
        }
        last = last.max(order);
    }
    for (_, gone) in before.into_values() {
        region.add(gone.seen);
    }
    Some(region)
}

#[cfg(test)]
#[path = "damage_tests.rs"]
mod tests;
