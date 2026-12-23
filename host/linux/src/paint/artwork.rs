//! Symbols and vector drawings in the software frame (LLP 1271.003 D2).
use super::*;
use crate::host::artwork::{Art, Artwork, Part, Subject};

/// Draw the symbol or `svg` at `id` over `rect`, in the colours it has now.
pub(super) fn draw(
    view: &View<'_>,
    frame: &mut Frame,
    id: u32,
    rect: Rect,
    (grid, clip): (crate::frame::Grid, Clip),
    alpha: u32,
    (palette, text): (Palette, u32),
) {
    let Some(artwork) = view.artwork else {
        return;
    };
    let dest = grid.rect(rect);
    let size = (dest.w.max(0) as u32, dest.h.max(0) as u32);
    if size.0 == 0 || size.1 == 0 || clip.within(rect).rect.is_empty() {
        return;
    }
    let mut art = |subject, ink| {
        let art = Art {
            subject,
            ink,
            dark: palette.dark,
            size,
        };
        if let Some(picture) = artwork.artist.borrow_mut().draw(&art) {
            let nearest = crate::frame::Sampling::Nearest;
            frame.blit(&picture, dest, &[], grid.clip(clip), alpha, nearest);
        }
    };
    if let Some(symbol) = artwork.symbols.get(&id) {
        let source = view
            .companion
            .node(id)
            .and_then(|m| m.image_source.as_ref());
        let Some(name) = source.and_then(|s| s.strip_prefix("symbol:")) else {
            return;
        };
        // `currentColor` where nothing sets a colour arrives as zeros.
        let tint = symbol
            .tint
            .filter(|t| *t != [0; 2] && palette.contrast().is_none())
            .map(|pair| palette.pick(pair))
            .or_else(|| symbol.role.and_then(|role| platform(palette, role.into())));
        art(Subject::Symbol(name), tint.unwrap_or(text));
    } else if let Some(rows) = artwork.vectors.get(&id) {
        let ink = |(kind, light, dark): (u32, u32, u32)| match kind {
            0 => text,
            2 => platform(palette, light).unwrap_or(text),
            _ => palette.pick([light, dark]),
        };
        let parts: Vec<_> = rows
            .iter()
            .map(|row| Part {
                site: row.site,
                current: ink(row.current),
                fill: ink(row.fill),
                stroke: ink(row.stroke),
            })
            .collect();
        let subject = Subject::Vector {
            site: rows[0].site,
            parts: &parts,
        };
        art(subject, parts[0].current);
    }
}

fn platform(palette: Palette, role: u32) -> Option<u32> {
    palette.role(exact_scene::ColourRole::of(role)?)
}

/// The space between a button's symbol and its caption.
const GAP: i32 = 6;

/// Draw the symbol of a native button, whose layout has no box for it. The
/// result is the part of the button that its caption is centred in.
#[allow(clippy::too_many_arguments)]
pub(super) fn icon<const HARDWARE: bool>(
    view: &View<'_>,
    frame: &mut Frame,
    button: u32,
    caption: &str,
    (bounds, clip): (Rect, Clip),
    alpha: u32,
    colours: (Palette, u32),
    batch: &mut Option<&mut Vec<Quad>>,
    native: &mut impl Native,
) -> Option<Rect> {
    let artwork: &Artwork = view.artwork?;
    let mut stack = vec![button];
    let (id, side) = loop {
        let id = stack.pop()?;
        if let Some(symbol) = artwork.symbols.get(&id) {
            break (id, pixel(symbol.side));
        }
        stack.extend(view.snapshot.item(id)?.children.iter().rev());
    };
    finish::<HARDWARE>(frame, batch, native);
    let (before, text) = match caption.is_empty() {
        true => (0, 0),
        false => (
            side + GAP,
            pixel(native.caption_width(view, button, caption)),
        ),
    };
    let left = bounds.x + (bounds.w - before.max(side) - text) / 2;
    let rect = Rect::new(left, bounds.y + (bounds.h - side) / 2, side, side);
    let at = (native.grid(), clip.within(bounds));
    draw(view, frame, id, rect, at, alpha, colours);
    Some(Rect::new(
        bounds.x + before,
        bounds.y,
        bounds.w - before,
        bounds.h,
    ))
}
