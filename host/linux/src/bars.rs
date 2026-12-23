//! Scroll bars drawn over the edge of a port, where they take no layout space.
use crate::{paint::Scroller, Rect};
use exact_scene::{flag, Snapshot};

/// The index of each axis in [`crate::snap::stops`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub enum Axis {
    Across = 0,
    Down = 1,
}

/// A thumb and the track it moves in, in layout pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bar {
    pub track: Rect,
    pub thumb: Rect,
    /// The furthest offset.
    pub most: f32,
}

const THICK: i32 = 12;
const SHORTEST: i32 = 28;

impl Bar {
    /// The offset that puts the thumb's start `at` pixels into a track.
    pub fn offset(&self, at: f32, track: i32, thumb: i32) -> f32 {
        let room = (track - thumb).max(1) as f32;
        (at / room).clamp(0., 1.) * self.most
    }

    /// The painted part of the thumb, inside the wider part that takes a press.
    pub fn ink(&self) -> Rect {
        self.thumb.inset([3; 4])
    }
}

/// The start and length of a thumb in a track.
fn thumb(track: i32, port: f32, content: f32, offset: f32) -> (i32, i32) {
    let length = (track as f32 * port / content).round() as i32;
    let length = length.max(SHORTEST).min(track);
    let most = (content - port).max(1.);
    let start = (track - length) as f32 * (offset / most).clamp(0., 1.);
    (start.round() as i32, length)
}

/// The bars one scroller shows. A port that is too small to hold one shows none.
pub fn bars(scene: &Snapshot, s: &Scroller) -> [Option<(Axis, Bar)>; 2] {
    let Some(item) = scene.item(s.node) else {
        return [None; 2];
    };
    if item.node.flags & flag::SCROLLBARHIDDEN != 0 {
        return [None; 2];
    }
    let (p, node) = (s.port, item.node);
    let down = s.content - node.height >= 1. && p.w > THICK * 2 && p.h > SHORTEST * 2;
    let across = s.width - node.width >= 1. && p.h > THICK * 2 && p.w > SHORTEST * 2;
    // Leave the corner free when both are shown.
    let corner = if down && across { THICK } else { 0 };
    [
        across.then(|| {
            let track = Rect::new(p.x, p.y + p.h - THICK, p.w - corner, THICK);
            let (x, w) = thumb(track.w, node.width, s.width, s.across);
            let thumb = Rect::new(track.x + x, track.y, w, THICK);
            let most = s.width - node.width;
            (Axis::Across, Bar { track, thumb, most })
        }),
        down.then(|| {
            let track = Rect::new(p.x + p.w - THICK, p.y, THICK, p.h - corner);
            let (y, h) = thumb(track.h, node.height, s.content, s.offset);
            let thumb = Rect::new(track.x, track.y + y, THICK, h);
            let most = s.content - node.height;
            (Axis::Down, Bar { track, thumb, most })
        }),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_thumb_fills_its_share_and_reaches_both_ends() {
        assert_eq!(thumb(200, 200., 400., 0.), (0, 100));
        assert_eq!(thumb(200, 200., 400., 200.), (100, 100));
        assert_eq!(thumb(200, 200., 100_000., 99_800.), (172, SHORTEST));
    }

    #[test]
    fn seeded_dragging_a_thumb_undoes_its_placement() {
        for offset in [0., 37., 120., 200.] {
            let (start, length) = thumb(500, 200., 400., offset);
            let bar = Bar {
                track: Rect::new(0, 0, THICK, 500),
                thumb: Rect::new(0, start, THICK, length),
                most: 200.,
            };
            assert!((bar.offset(start as f32, 500, length) - offset).abs() < 1.);
        }
    }
}
