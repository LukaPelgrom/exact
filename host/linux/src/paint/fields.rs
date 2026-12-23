//! Fields for a window whose one native editor covers only the focused text
//! (LLP 1271.002 D1 and D2). The frame shows everything else about each field.
use super::*;

/// The text's box inside a field's border and padding. The editor covers it.
pub fn field_content(view: &View<'_>, id: u32, rect: Rect) -> Rect {
    match view.companion.insets.get(&id) {
        Some(&[t, r, b, l]) => Rect::snap(
            rect.x as f32 + l,
            rect.y as f32 + t,
            (rect.w as f32 - l - r).max(0.),
            (rect.h as f32 - t - b).max(0.),
        ),
        None => rect.inset([1, 8, 1, 8]),
    }
}

/// What a password shows for its text.
pub fn bullets(text: &str) -> String {
    let mut state = exact_text::grapheme::GraphemeState::default();
    text.chars()
        .filter(|&ch| state.advance(ch))
        .map(|_| '•')
        .collect()
}

/// Boxes painted after the focused field, where they overlap it.
#[derive(Clone, Debug)]
pub struct Covers {
    field: Rect,
    /// The colour behind the field's text, in 0xAARRGGBB order.
    pub paper: Option<u32>,
    pub above: Vec<Rect>,
}

impl Covers {
    fn of(field: Rect, paper: Option<u32>) -> Self {
        Self {
            field,
            paper,
            above: Vec::new(),
        }
    }

    pub(super) fn add(&mut self, rect: Rect) {
        let rect = rect.intersect(self.field);
        if !rect.is_empty() {
            self.above.push(rect);
        }
    }
}

/// Whether a box leaves pixels of its own.
pub(super) fn shows(paint: &Paint) -> bool {
    paint.background_light & 255 != 0
        || paint.background_dark & 255 != 0
        || [paint.top, paint.right, paint.bottom, paint.left] != [0.; 4]
}

/// Draw a field's face and its text or hint. The border and ground follow the
/// author's when the field has them.
#[allow(clippy::too_many_arguments)]
pub(super) fn field<const HARDWARE: bool>(
    view: &View<'_>,
    out: &mut Painted,
    id: u32,
    bounds: Rect,
    clip: Clip,
    alpha: u32,
    flags: u32,
    (palette, text): (Palette, u32),
    batch: &mut Option<&mut Vec<Quad>>,
    native: &mut impl Native,
) -> Radii {
    finish::<HARDWARE>(&mut out.frame, batch, native);
    let frame = &mut out.frame;
    let disabled = flags & flag::DISABLED != 0;
    let bare = flags & flag::FIELDBARE != 0;
    let radii = if bare { SQUARE } else { [(4, 4); 4] };
    if !bare {
        use exact_scene::ColourRole;
        let grid = native.grid();
        let (rect, corners) = (grid.rect(bounds), grid.radii(radii));
        let ground = match disabled {
            true => palette.tone(Tone::Ground, [0xf3f3f3ff, 0x2d2d2dff]),
            false => palette
                .role(ColourRole::Field)
                .unwrap_or_else(|| palette.canvas()),
        };
        let line = palette.tone(Tone::Edge, [0x868686ff, 0x9a9a9aff]);
        let widths = grid.widths(bounds, [1; 4]);
        frame.fill(rect, corners, grid.clip(clip), faded(ground, alpha));
        let ink = [faded(line, alpha); 4];
        frame.border(rect, corners, widths, ink, grid.clip(clip));
    }
    let meta = view.companion.node(id);
    let value = field_value(view.snapshot, view.companion, view.typed, id);
    let muted = palette.hint(None);
    let hint = meta.and_then(|m| m.preferences.as_ref()?.placeholder_colour);
    let mask;
    let (shown, ink) = if value.is_empty() {
        let hint = palette.hint(hint);
        let text = meta.and_then(|m| m.placeholder.as_deref());
        (text.unwrap_or_default(), hint)
    } else if meta.is_some_and(|m| m.secure) {
        mask = bullets(value);
        (mask.as_str(), text)
    } else {
        (value, text)
    };
    let rect = field_content(view, id, bounds);
    if view.focus == Some(id) {
        let grid = native.grid();
        let inside = grid.rect(rect).intersect(grid.clip(clip).rect);
        let paper = frame.pixel(inside.x + inside.w / 2, inside.y + inside.h / 2);
        out.covers = Some(Covers::of(bounds, paper));
    }
    let label = Label {
        id,
        text: shown,
        rect,
        width: rect.w.max(0) as u32,
        clip: clip.within(rect),
        ink: faded(if disabled { muted } else { ink }, alpha),
        button: false,
        white_space: Pre,
        break_words: false,
    };
    if !native.label(view, frame, label, batch) {
        let grid = native.grid();
        let inside = grid.rect(rect);
        let top = inside.y + (inside.h - font::LINE as i32) / 2;
        frame.text(shown, inside.x, top, 1, grid.clip(label.clip), label.ink);
    }
    radii
}
