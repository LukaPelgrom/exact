use super::*;

// A region starts quietly. Speak only additions and changed labels in reading order.
#[derive(Default)]
pub(super) struct LiveRegions(HashMap<Target, HashMap<Target, String>>);

impl LiveRegions {
    pub(super) fn changes(&mut self, controls: &[Control]) -> Vec<(Target, bool, String)> {
        let before = std::mem::take(&mut self.0);
        let mut owners = HashMap::new();
        let mut messages = Vec::new();
        for c in controls {
            let owner = match (c.hidden, c.meta.live.as_deref()) {
                (true, _) | (_, Some("off")) => None,
                (_, Some(level @ ("polite" | "assertive"))) => {
                    self.0.insert(c.target, HashMap::new());
                    messages.push((c.target, level == "assertive", String::new()));
                    Some(messages.len() - 1)
                }
                _ => c.parent.and_then(|id| owners.get(&id).copied()),
            };
            let Some(index) = owner else { continue };
            if c.group {
                owners.insert(c.target, index);
            }
            if !matches!(c.kind, Kind::Text | Kind::Button | Kind::Pressable) || c.title.is_empty()
            {
                continue;
            }
            let (id, _, message) = &mut messages[index];
            if before
                .get(id)
                .is_some_and(|old| old.get(&c.target) != Some(&c.title))
            {
                if !message.is_empty() {
                    message.push(' ');
                }
                message.push_str(&c.title);
            }
            self.0
                .get_mut(id)
                .unwrap()
                .insert(c.target, c.title.clone());
        }
        messages.retain(|(_, _, message)| !message.is_empty());
        messages
    }
}

// Large sets cost more to composite than one painted viewport.
pub(super) const MAX_MOVING: usize = 512;

pub(super) type ShownGround = Option<Option<((u32, u32), std::sync::Arc<[paint::Quad]>)>>;

pub(super) fn next_ground(
    shown: &ShownGround,
    frame: &crate::Frame,
    surface: &Surface<'_>,
    fills: Vec<paint::Quad>,
) -> (Option<Background>, ShownGround) {
    if fills.is_empty() {
        let old = surface.presented.filter(|_| matches!(shown, Some(None)));
        return (
            background_bytes(frame, old.map(|p| &p.frame)).map(Background::Pixels),
            Some(None),
        );
    }
    let size = surface.view.size;
    if matches!(shown, Some(Some((s, q))) if *s == size && **q == fills) {
        return (None, None);
    }
    let shared: std::sync::Arc<[paint::Quad]> = fills.into();
    (
        Some(Background::Fills(shared.clone())),
        Some(Some((size, shared))),
    )
}

pub(super) fn background_bytes(
    frame: &crate::Frame,
    shown: Option<&crate::Frame>,
) -> Option<Vec<u8>> {
    if shown == Some(frame) {
        return None;
    }
    let pixels = &frame.pixels;
    if pixels.len() > 1 && pixels[1..] == pixels[..pixels.len() - 1] {
        return Some(pixels[0].to_ne_bytes().to_vec());
    }
    Some(bytemuck::cast_slice(pixels).to_vec())
}

pub(super) fn limit_fills(frame: &mut crate::Frame, fills: &mut Vec<paint::Quad>) {
    if paint::uncover(frame, fills) && fills.len() == 1 {
        frame.pixels = vec![crate::frame::opaque(fills.pop().unwrap().rgba)];
        return;
    }
    // Charge the full rounded image even when most of it is clipped.
    let pixels = fills
        .iter()
        .filter(|q| q.radius != 0)
        .map(|q| q.rect.w as u64 * q.rect.h as u64)
        .sum::<u64>();
    let viewport = u64::from(frame.width) * u64::from(frame.height);
    if fills.len() > 2 * MAX_MOVING || pixels > (2 * viewport).min(1 << 20) {
        *frame = crate::Frame::new(frame.width, frame.height, paint::GROUND);
        fills.drain(..).for_each(|fill| fill.rasterize(frame));
    }
}
