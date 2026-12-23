//! A slider's rail and thumb, for a window that paints itself.
use super::*;

pub(crate) fn slider_track(bounds: Rect) -> Rect {
    let inset = (bounds.w / 2).min(12);
    Rect::new(
        bounds.x + inset,
        bounds.y + bounds.h / 2 - 2,
        bounds.w - inset * 2,
        4,
    )
}

#[allow(clippy::too_many_arguments)]
pub(super) fn draw<const HARDWARE: bool>(
    view: &View<'_>,
    frame: &mut Frame,
    id: u32,
    rect: Rect,
    clip: Clip,
    (palette, alpha, flags): (Palette, u32, u32),
    batch: &mut Option<&mut Vec<Quad>>,
    native: &mut impl Native,
) {
    let held = view.slider.filter(|&(node, _)| node == id);
    let position = held.map_or_else(
        || {
            let shown = view.snapshot.row::<Authored>(id);
            shown.map_or(0., |(row, _)| row.value.min(1_000_000) as f32 / 1_000_000.)
        },
        |(_, position)| position,
    );
    let rail = palette.tone(Tone::Edge, [0x909999ff, 0x899594ff]);
    let accent = if flags & flag::DISABLED != 0 {
        rail
    } else {
        palette.tone(Tone::Accent, [0x0067c0ff, 0x60cdffff])
    };
    let track = slider_track(rect);
    let done = pixel(position * track.w as f32);
    let x = track.x + done;
    let y = track.y + 2;
    let grid = native.grid();
    let clip = grid.clip(clip.within(rect));
    for (part, color) in [
        (track, rail),
        (Rect { w: done, ..track }, accent),
        (Rect::new(x - 9, y - 9, 18, 18), rail),
        (Rect::new(x - 8, y - 8, 16, 16), palette.canvas()),
        (Rect::new(x - 5, y - 5, 10, 10), accent),
    ] {
        let part = grid.rect(part);
        let round = [(part.h / 2, part.h / 2); 4];
        let ink = faded(color, alpha);
        let queued = batch
            .as_mut()
            .is_some_and(|q| solid(q, part, round, clip, ink));
        if !queued {
            finish::<HARDWARE>(frame, batch, native);
            frame.fill(part, round, clip, ink);
        }
    }
}
