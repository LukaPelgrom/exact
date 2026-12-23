use super::*;

// Bitmap labels can wrap beyond their layout box. Use the same width,
// whitespace rules and line breaker as the paint walk.
pub(super) fn bounds(view: &View<'_>, node: &exact_scene::Node) -> Option<std::ops::Range<i32>> {
    let id = node.node;
    let (_, text) = view.snapshot.row::<Text>(id)?;
    let insets = view.companion.insets.get(&id).copied().unwrap_or_default();
    let t = insets[0];
    if t.fract() != 0. || t.abs() > (1 << 21) as f32 {
        return None;
    }
    let scale = text_scale(view.snapshot, id);
    let width = content_width(node.width, insets) / scale;
    let (space, split) = font::ParagraphFacts::wrapping(view.companion.node(id));
    let mut lines = 0u32;
    font::each_line(text, Some(width), space, split, &mut |_, _| {
        lines += 1;
        true
    });
    let height = lines.checked_mul(font::LINE)?.checked_mul(scale)?;
    let top = t as i32;
    Some(top..top.checked_add(i32::try_from(height).ok()?)?)
}
