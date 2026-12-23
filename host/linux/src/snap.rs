//! Scroll snap positions, from the areas inside one scroller (CSS Scroll Snap 1).

#[derive(Clone, Default)]
pub struct Stops {
    mandatory: bool,
    padding: [f64; 2],
    areas: Vec<(f64, f64, u8)>,
}

impl Stops {
    pub fn is_empty(&self) -> bool {
        self.areas.is_empty()
    }

    // Same range projection and tie break as the native SnapAreas reader.
    pub fn destination(&self, value: f64, page: f64, upper: f64) -> f64 {
        let [before, after] = self.padding;
        let mut best = value;
        let mut distance = f64::INFINITY;
        for &(start, size, align) in &self.areas {
            let start = start - before;
            let excess = size - (page - before - after).max(0.);
            let candidate = if excess > 0. {
                value.clamp(start, start + excess)
            } else {
                match align {
                    1 => start,
                    2 => start + excess,
                    3 => start + excess / 2.,
                    _ => continue,
                }
            }
            .clamp(0., (upper - page).max(0.));
            let d = (candidate - value).abs();
            if d < distance || (d == distance && candidate < best) {
                best = candidate;
                distance = d;
            }
        }
        if self.mandatory || distance <= page / 3. {
            best
        } else {
            value
        }
    }
}

pub fn stops(
    scene: &exact_scene::Snapshot,
    companion: &exact_core_engine::TerminalCompanion,
    node: u32,
) -> [Stops; 2] {
    let mut axes = [Stops::default(), Stops::default()];
    let Some(port) = companion.nodes.get(&node).and_then(|m| m.snap) else {
        return axes;
    };
    let (x, y, mandatory) = port.axes;
    if !x && !y {
        return axes;
    }
    let [top, right, bottom, left] = port.padding.map(|n| n as f64 / 64.);
    axes[0].padding = [left, right];
    axes[1].padding = [top, bottom];
    let mut queue = vec![(node, 0., 0.)];
    while let Some((id, dx, dy)) = queue.pop() {
        let Some(owner) = scene.item(id) else {
            continue;
        };
        for &child in &owner.children {
            let Some(item) = scene.item(child) else {
                continue;
            };
            let n = item.node;
            let (left, top) = (dx + n.x, dy + n.y);
            if let Some(snap) = companion.nodes.get(&child).and_then(|m| m.snap) {
                let [mt, mr, mb, ml] = snap.margin.map(|n| n as f32 / 64.);
                for (index, (on, start, len)) in [
                    (x, left - ml, (n.width + ml + mr).max(0.)),
                    (y, top - mt, (n.height + mt + mb).max(0.)),
                ]
                .into_iter()
                .enumerate()
                {
                    if on && snap.align[index] != 0 {
                        axes[index].mandatory = mandatory;
                        axes[index]
                            .areas
                            .push((start.into(), len.into(), snap.align[index]));
                    }
                }
            }
            if n.flags & exact_scene::flag::SCROLLS == 0 {
                queue.push((child, left, top));
            }
        }
    }
    axes
}
