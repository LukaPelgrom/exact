//! Place scene boxes on physical pixels without changing layout or scroll offsets.
use super::compact_map::CompactMap;
use super::Snapshot;
use alloc::vec::Vec;

/// A display's snapped placements. A parent keeps its fractional layout origin so
/// rounding local coordinates cannot accumulate down a chain of nested boxes.
#[derive(Default)]
pub struct PixelGrid {
    scale: f64,
    origins: CompactMap<[f64; 2]>,
    stack: Vec<u32>,
    changed: Vec<u32>,
}

#[inline(always)]
fn trunc(value: f64) -> f64 {
    #[cfg(not(exact_core_no_std))]
    {
        value.trunc()
    }
    #[cfg(exact_core_no_std)]
    {
        value - (value % 1.)
    }
}

// Half a pixel belongs to the next pixel even to the left of the window.
#[inline(always)]
fn nearest(value: f64) -> f64 {
    let t = trunc(value);
    let fraction = value - t;
    if fraction >= 0.5 {
        t + 1.
    } else if fraction < -0.5 {
        t - 1.
    } else {
        t + 0.
    }
}

#[inline(always)]
fn snap_origin(scale: f64, integer: bool, parent: [f64; 2], x: f32, y: f32) -> [f64; 2] {
    // Discard only translations exact on both the 1/64-point layout grid
    // and the display grid. At 2x, even a half point carries the whole subtree.
    [parent[0] + f64::from(x), parent[1] + f64::from(y)].map(|p| {
        if scale == 2. {
            p - nearest(2. * p) * 0.5
        } else if integer {
            p - nearest(p)
        } else {
            p
        }
    })
}

impl PixelGrid {
    #[inline]
    fn origin(&self, s: &Snapshot, id: u32) -> Option<[f64; 2]> {
        let parent = match s.parent(id) {
            Some(p) => *self.origins.get(&p)?,
            None => [0., 0.],
        };
        let node = &s.item(id)?.node;
        Some(snap_origin(self.scale, self.scale == trunc(self.scale), parent, node.x, node.y))
    }

    /// Run after a successful apply. Supply the nodes whose local frame or
    /// parent changed. Return the placements invalidated by inherited changes.
    pub fn update(
        &mut self,
        s: &Snapshot,
        whole: bool,
        scale: f64,
        dirty: &[u32],
        removed: impl IntoIterator<Item = u32>,
    ) -> &[u32] {
        self.changed.clear();
        let scale = if scale.is_finite() && scale > 0. { scale } else { 1. };
        if whole || scale != self.scale {
            self.scale = scale;
            let integer = scale == trunc(scale);
            self.origins.reset_for_whole(s.items.len(), s.items.dense.iter().map(|i| i.node.node));
            self.stack.extend(s.roots());
            while let Some(id) = self.stack.pop() {
                let parent = match s.parent(id) {
                    Some(p) => *self.origins.get(&p).expect("validated scene preorder"),
                    None => [0., 0.],
                };
                let item = s.item(id).expect("validated scene preorder");
                let xy = snap_origin(scale, integer, parent, item.node.x, item.node.y);
                self.origins.insert(id, xy);
                if !whole {
                    self.changed.push(id);
                }
                self.stack.extend(&item.children);
            }
            if self.stack.capacity() > 64 {
                self.stack.shrink_to(64);
            }
            self.trim_changed();
            return &self.changed;
        }
        let mut removed_any = false;
        for id in removed {
            removed_any |= self.origins.remove(&id).is_some();
        }
        // Invalidate before resolving anything. A changed descendant can precede
        // its parent in a delta. Removing an origin also marks the node visited.
        for &id in dirty {
            if self.origins.get(&id).copied() != self.origin(s, id) {
                self.stack.push(id);
            }
        }
        while let Some(id) = self.stack.pop() {
            if self.origins.remove(&id).is_some() {
                if let Some(item) = s.item(id) {
                    self.changed.push(id);
                    self.stack.extend(&item.children);
                }
            }
        }
        for &id in dirty.iter().chain(&self.changed) {
            if self.origins.contains_key(&id) || s.item(id).is_none() {
                continue;
            }
            let mut at = Some(id);
            while let Some(i) = at {
                if self.origins.contains_key(&i) {
                    break;
                }
                self.stack.push(i);
                at = s.parent(i);
            }
            while let Some(i) = self.stack.pop() {
                let xy = self.origin(s, i).expect("validated scene ancestry");
                self.origins.insert(i, xy);
            }
        }
        if removed_any {
            self.origins.maybe_shrink();
        }
        let stack_limit = self.origins.len().saturating_add(32).min(256);
        // Keep the stack warm while successive frames move the same subtree.
        if self.stack.capacity() > stack_limit && self.changed.len() < stack_limit {
            self.stack.shrink_to(stack_limit);
        }
        self.trim_changed();
        &self.changed
    }

    fn trim_changed(&mut self) {
        if self.changed.capacity() > 64 && self.changed.len() * 2 < self.changed.capacity() {
            self.changed.shrink_to(self.changed.len().max(16));
        }
    }

    /// The rectangle is relative to the actual mount parent, which may skip
    /// viewless nodes. Snap both absolute edges before taking their difference.
    pub fn frame(&self, parent: Option<u32>, rect: [f64; 4]) -> [f64; 4] {
        let scale = self.scale;
        if scale == 0. {
            return rect;
        }
        let [px, py] = parent.and_then(|id| self.origins.get(&id)).copied().unwrap_or_default();
        let [x, y, w, h] = rect;
        let pixel = |p: f64| nearest(nearest(p * 64.) * scale / 64.);
        let (l, t) = (pixel(px + x), pixel(py + y));
        [
            (l - pixel(px)) / scale,
            (t - pixel(py)) / scale,
            (pixel(px + x + w) - l) / scale,
            (pixel(py + y + h) - t) / scale,
        ]
    }
}

#[cfg(test)]
#[path = "pixel_grid_tests.rs"]
mod tests;
