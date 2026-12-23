//! The surface of a dialog that its author gave none (LLP 1271.005 D2).
use super::*;
use exact_scene::text::WhiteSpace;

/// The space around the content, and between the parts of an alert.
const MARGIN: i32 = 24;
const GAP: i32 = 12;
/// The space between two buttons.
const BETWEEN: i32 = 8;
/// A short question still reads as a dialog.
const NARROWEST: i32 = 272;

/// The parts of an alert, one below the other, with its buttons on the right.
/// Each part has its place inside the card. The second value is their height.
fn alert(scene: &Snapshot, dialog: u32, actions: u32, width: i32) -> (Vec<(u32, Rect)>, i32) {
    let children = |id| scene.item(id).map_or(&[][..], |item| &item.children[..]);
    let size = |id| {
        let node = scene.item(id).map(|item| item.node);
        node.map_or((0, 0), |n| (pixel(n.width), pixel(n.height)))
    };
    let (mut parts, mut y) = (Vec::new(), 0);
    for &id in children(dialog).iter().filter(|&&id| id != actions) {
        let (w, h) = size(id);
        parts.push((id, Rect::new(0, y, w, h)));
        y += h + GAP;
    }
    let mut rows: Vec<Vec<(u32, (i32, i32))>> = Vec::new();
    let mut room = 0;
    for &id in children(actions) {
        let (w, h) = size(id);
        if rows.is_empty() || w > room {
            rows.push(Vec::new());
            room = width;
        }
        room -= w + BETWEEN;
        rows.last_mut().unwrap().push((id, (w, h)));
    }
    for row in rows {
        let (mut x, mut tall) = (width, 0);
        for (id, (w, h)) in row.into_iter().rev() {
            x -= w;
            parts.push((id, Rect::new(x.max(0), y, w, h)));
            x -= BETWEEN;
            tall = tall.max(h);
        }
        y += tall + BETWEEN;
    }
    (parts, (y - BETWEEN).max(0))
}

fn show(_view: &View<'_>, out: &mut Painted, _dialog: u32, rect: Rect) {
    out.card = Some(rect);
    #[cfg(feature = "places")]
    if _view.places {
        out.places.push(Control {
            node: _dialog,
            rect,
            clip: rect,
            pointer_ignored: false,
        });
    }
}

/// Draw the card in the middle of the window. An alert's name is its title.
/// The result is each box to paint on the card, with its place in the window.
pub(super) fn draw<const HARDWARE: bool>(
    view: &View<'_>,
    out: &mut Painted,
    dialog: &exact_scene::Node,
    palette: Palette,
    batch: &mut Option<&mut Vec<Quad>>,
    native: &mut impl Native,
) -> Vec<(u32, (f32, f32))> {
    let (id, scene) = (dialog.node, view.snapshot);
    let (w, h) = (pixel(dialog.width), pixel(dialog.height));
    let (across, down) = (view.size.0 as i32, view.size.1 as i32);
    let middle = |room: i32, length: i32| ((room - length) / 2).max(0);
    let painted = |p: &Paint| (p.background_light | p.background_dark) & 255 != 0;
    if scene.row::<Paint>(id).is_some_and(|(p, _)| painted(p)) {
        let rect = Rect::new(middle(across, w), middle(down, h), w, h);
        show(view, out, id, rect);
        return vec![(id, (rect.x as f32, rect.y as f32))];
    }
    let inner = w.max(NARROWEST).min(across - 2 * MARGIN).max(w);
    let (parts, h) = match view.actions {
        Some(actions) if scene.parent(actions) == Some(id) => alert(scene, id, actions, inner),
        _ => (vec![(id, Rect::new(0, 0, w, h))], h),
    };
    let named = scene.role(id) == Some(exact_scene::Role::Alertdialog);
    let title = scene.name(id).filter(|_| named);
    let title = title.as_deref().filter(|name| !name.trim().is_empty());
    let head = title.map_or(0, |text| {
        pixel(native.title_height(view, id, text, inner as f32)).max(1) + GAP
    });
    let (wide, tall) = (inner + 2 * MARGIN, head + h + 2 * MARGIN);
    let rect = Rect::new(middle(across, wide), middle(down, tall), wide, tall);
    let (grid, clip) = (native.grid(), Clip::to(out.frame.bounds()));
    let (face, radii) = (grid.rect(rect), grid.radii([(8, 8); 4]));
    let surface = palette.tone(Tone::Ground, [0xffffffff, 0x2b2b2bff]);
    out.frame.fill(face, radii, clip, surface);
    let edge = palette.tone(Tone::Edge, [0xc7c7c7ff, 0x454545ff]);
    let line = grid.widths(rect, [1; 4]);
    out.frame.border(face, radii, line, [edge; 4], clip);
    let (x, y) = (rect.x + MARGIN, rect.y + MARGIN);
    if let Some(text) = title {
        let label = Label {
            id,
            text,
            rect: Rect::new(x, y, inner, head - GAP),
            width: inner.max(0) as u32,
            clip: Clip::to(rect),
            ink: palette.canvas_text(),
            button: false,
            white_space: WhiteSpace::Normal,
            break_words: false,
        };
        if !native.title(view, &mut out.frame, label, batch) {
            lines::<HARDWARE>(scene, &mut out.frame, label, batch);
        }
    }
    show(view, out, id, rect);
    let place = |(id, at): (u32, Rect)| (id, ((x + at.x) as f32, (y + head + at.y) as f32));
    parts.into_iter().map(place).collect()
}
