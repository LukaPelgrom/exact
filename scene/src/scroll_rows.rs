//! Vertical bounds of a static scrollport's children (LLP 1172.023.000 R16).
use crate::{flag, ClipRect, Kind, Node, PaintOrder, Snapshot};
use core::ops::Range;
use std::sync::Arc;

/// One entry per direct child, shared between presentations of this revision.
/// Prefix maxima and suffix minima also cover overlapping and out-of-order ink.
#[derive(Clone, Debug)]
pub struct ScrollRows {
    bands: Arc<[Range<i32>]>,
}

/// Leave enough precision for the composed origin, translation and far edge.
fn integral(n: f32) -> Option<i32> {
    (n.abs() <= (1 << 22) as f32 && n.fract() == 0.).then_some(n as i32)
}

impl ScrollRows {
    /// The presenter supplies the label's vertical ink bounds relative to its top.
    /// All input targets must move together under the same stationary clip.
    pub fn read(
        scene: &Snapshot,
        port: u32,
        mut text: impl FnMut(&Node, f32) -> Option<Range<i32>>,
    ) -> Option<Self> {
        let root = scene.item(port)?;
        if root.node.flags & flag::SCROLLS == 0
            || scene.roots() != [port]
            || root.children.is_empty()
            || !scene.rows::<PaintOrder>().is_empty()
            || root.node.flags & (flag::EDITABLE | flag::FOCUSABLE | flag::PRESSABLE) != 0
        {
            return None;
        }
        let top = integral(root.node.y)?;
        let mut bands = Vec::with_capacity(root.children.len());
        let mut bottom = i32::MIN;
        for &id in &root.children {
            let band = bounds(scene, id, root.node.x, top, &mut text)?;
            bottom = bottom.max(band.end);
            bands.push(band.start..bottom);
        }
        let mut top = i32::MAX;
        for band in bands.iter_mut().rev() {
            top = top.min(band.start);
            band.start = top;
        }
        Some(Self { bands: bands.into() })
    }

    /// The smallest contiguous range that includes every child touching the strip.
    pub fn visible(&self, offset: i32, strip: Range<i32>) -> Range<usize> {
        let start = self.bands.partition_point(|band| band.end <= strip.start + offset);
        let end = self.bands.partition_point(|band| band.start < strip.end + offset);
        start..end.max(start)
    }

    pub fn offset(y: f32) -> Option<i32> {
        integral(y.round())
    }
}

fn bounds(
    scene: &Snapshot,
    id: u32,
    x: f32,
    y: i32,
    text: &mut impl FnMut(&Node, f32) -> Option<Range<i32>>,
) -> Option<Range<i32>> {
    let item = scene.item(id)?;
    let node = &item.node;
    if node.flags & (flag::EDITABLE | flag::SCROLLS) != 0 || scene.row::<ClipRect>(id).is_some() {
        return None;
    }
    let x = x + node.x;
    let y = integral((y + integral(node.y)?) as f32)?;
    let mut extent = y..y + integral(node.height)?;
    match Kind::of(node.kind)? {
        Kind::Text if item.children.is_empty() => {
            let ink = text(node, x)?;
            extent.start = extent.start.min(y.checked_add(ink.start)?);
            extent.end = extent.end.max(y.checked_add(ink.end)?);
        }
        // The built-in face clips its caption to the button.
        Kind::Button => (),
        Kind::Box | Kind::Pressable => {
            for &child in &item.children {
                let ink = bounds(scene, child, x, y, text)?;
                extent.start = extent.start.min(ink.start);
                extent.end = extent.end.max(ink.end);
            }
        }
        _ => return None,
    }
    Some(extent)
}
