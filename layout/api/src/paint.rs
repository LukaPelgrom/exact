//! On-demand painting order of accepted block, flex and grid fragments.
use crate::incremental::finished;
use crate::no_std_collections::HashMap;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use crate::*;

/// Paint-only computed values. An effect includes isolation, non-unit
/// opacity or a transform that establishes a stacking context.
#[derive(Clone, Copy, Default)]
pub struct PaintStyle {
    pub z_index: Option<i32>,
    pub isolates: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PaintFragment {
    pub node: NodeKey,
    pub index: u32,
    pub bounds: LayoutRect,
    /// The part of the border box inside all rectangular overflow clips, at rest.
    pub visible_bounds: LayoutRect,
}

#[derive(Clone, Copy)]
enum Entry {
    Box(u32),
    Group(u32),
}

impl<T: LayoutTree> LayoutJob<T> {
    /// Paint in returned order. Coordinates are relative to the accepted root.
    /// Mark a document element as isolated. A subtree root can itself
    /// participate in its enclosing stacking context. Public for tests.
    pub fn paint_order(
        &self,
        paint: impl FnMut(NodeKey) -> PaintStyle,
    ) -> Result<Vec<PaintFragment>, LayoutRefusal> {
        self.project_paint(|id| self.arena().borrow(id), paint)
    }

    fn project_paint<F: core::ops::Deref<Target = Fragment>>(
        &self,
        mut read: impl FnMut(FragmentId) -> F,
        mut paint: impl FnMut(NodeKey) -> PaintStyle,
    ) -> Result<Vec<PaintFragment>, LayoutRefusal> {
        finished!(self, "paint_order", "batch of writes", "layout");
        let root = self
            .accepted_root()
            .ok_or(LayoutRefusal::UnsupportedSpace)?;
        let tree = self.tree();
        let mut boxes = HashMap::<NodeKey, u32>::new();
        let mut painted = Vec::<(PaintFragment, u32)>::new();
        let mut fragments = vec![(root, LayoutPoint::default(), [None; 2])];
        let intersect = |a: LayoutUnit, b: LayoutUnit, limit: Option<(LayoutUnit, LayoutUnit)>| {
            limit.map_or((a, b), |(lo, hi)| (a.max(lo), b.min(hi)))
        };
        while let Some((id, origin, mut clip)) = fragments.pop() {
            let f = read(id);
            if !tree.contains(f.node) || f.key.1 != tree.epoch(f.node) {
                return Err(LayoutRefusal::UnsupportedSpace);
            }
            let bounds = LayoutRect {
                x: origin.x,
                y: origin.y,
                width: f.size.width,
                height: f.size.height,
            };
            let (x, right) = intersect(bounds.x, bounds.x + bounds.width, clip[0]);
            let (y, bottom) = intersect(bounds.y, bounds.y + bounds.height, clip[1]);
            let pf = PaintFragment {
                node: f.node,
                index: f.index,
                bounds,
                visible_bounds: LayoutRect {
                    x,
                    y,
                    width: (right - x).max(LayoutUnit::ZERO),
                    height: (bottom - y).max(LayoutUnit::ZERO),
                },
            };
            let prev = boxes
                .insert(f.node, painted.len() as u32)
                .unwrap_or(u32::MAX);
            painted.push((pf, prev));
            let style = tree.style(f.node);
            let port = style.scrollport(f.size);
            let vertical = usize::from(style.writing.mode != WritingMode::HorizontalTb);
            for (axis, start, len) in [
                (0, origin.x + port.x, port.width),
                (1, origin.y + port.y, port.height),
            ] {
                if style.overflow[axis ^ vertical] != Overflow::Visible {
                    clip[axis] = Some(intersect(start, start + len, clip[axis]));
                }
            }
            for c in f.children.iter() {
                fragments.push((
                    c.fragment,
                    LayoutPoint {
                        x: origin.x + c.offset.x,
                        y: origin.y + c.offset.y,
                    },
                    clip,
                ));
            }
        }

        // Each group starts with its owner's background. The stable ordering
        // within each phase follows order-modified document order, including
        // a positioned descendant placed elsewhere in the fragment tree.
        let mut counts = vec![0u32];
        let mut entries = Vec::<(u32, (i8, i32), Entry)>::with_capacity(painted.len() * 2);
        let mut nodes = vec![(read(root).node, 0u32, 0u32, false)];
        let mut sorted = Vec::new();
        while let Some((node, context, flow, item)) = nodes.pop() {
            let s = tree.style(node);
            if s.display == Display::None {
                continue;
            }
            if s.float != FloatSide::None
                || !matches!(s.display, Display::Block | Display::Flex | Display::Grid)
                || !tree.text(node).is_empty()
            {
                return Err(LayoutRefusal::UnlinkedSolver("paint-inline-or-float"));
            }
            let p = paint(node);
            let positioned = s.position != Position::Static;
            let level = p.z_index.filter(|_| positioned || item);
            let isolates = level.is_some()
                || p.isolates
                || matches!(s.position, Position::Fixed | Position::Sticky);
            let (context, flow, phase) = if positioned || isolates || item {
                let id = counts.len() as u32;
                let (owner, key) = if positioned || isolates {
                    let z = level.unwrap_or(0);
                    let phase = match z.cmp(&0) {
                        core::cmp::Ordering::Less => -1,
                        core::cmp::Ordering::Equal => 2,
                        core::cmp::Ordering::Greater => 3,
                    };
                    (context, (phase, z))
                } else {
                    (flow, (1, 0))
                };
                counts[owner as usize] += 1;
                entries.push((owner, key, Entry::Group(id)));
                counts.push(0);
                (if isolates { id } else { context }, id, (-2, 0))
            } else {
                (context, flow, (0, 0))
            };
            if let Some(mut head) = boxes.remove(&node) {
                let start = entries.len();
                while head != u32::MAX {
                    entries.push((flow, phase, Entry::Box(head)));
                    head = painted[head as usize].1;
                }
                counts[flow as usize] += (entries.len() - start) as u32;
                // The chain is newest first. Break index ties in traversal order.
                entries[start..].sort_unstable_by_key(|&(_, _, e)| match e {
                    Entry::Box(i) => (painted[i as usize].0.index, i),
                    Entry::Group(_) => unreachable!(),
                });
            }
            let items = matches!(s.display, Display::Flex | Display::Grid);
            let order_key = |c| {
                let st = tree.style(c);
                matches!(st.position, Position::Absolute | Position::Fixed)
                    .then_some(0)
                    .unwrap_or(st.order)
            };
            let raw = tree.children(node);
            let children = if items && raw.len() > 1 && raw.iter().any(|&c| order_key(c) != 0) {
                sorted.clear();
                sorted.extend_from_slice(raw);
                sorted.sort_by_key(|&c| order_key(c));
                sorted.as_slice()
            } else {
                raw
            };
            nodes.extend(children.iter().rev().map(|&c| (c, context, flow, items)));
        }
        if !boxes.is_empty() {
            return Err(LayoutRefusal::UnlinkedSolver("paint-anonymous-fragment"));
        }
        // Each end offset becomes the start of its group as we fill it backwards.
        let mut sum = 0;
        for count in &mut counts {
            sum += *count;
            *count = sum;
        }
        counts.push(sum);
        let mut flat = vec![((0i8, 0i32), Entry::Group(0)); entries.len()];
        for (group, key, entry) in entries.into_iter().rev() {
            let slot = &mut counts[group as usize];
            *slot -= 1;
            flat[*slot as usize] = (key, entry);
        }
        let mut output = Vec::with_capacity(painted.len());
        let mut stack = vec![Entry::Group(0)];
        while let Some(entry) = stack.pop() {
            match entry {
                Entry::Box(i) => output.push(painted[i as usize].0),
                Entry::Group(id) => {
                    let i = id as usize;
                    let slice = &mut flat[counts[i] as usize..counts[i + 1] as usize];
                    slice.sort_by_key(|(key, _)| *key);
                    stack.extend(slice.iter().rev().map(|&(_, e)| e));
                }
            }
        }
        Ok(output)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sticky::tests::scene;

    #[test]
    fn paint_snapshots_read_each_box_once() {
        for n in [16, 128] {
            for display in [Display::Block, Display::Flex, Display::Grid] {
                let (job, _) = scene(n, display);
                for seed in [false, true] {
                    let mut reads = 0;
                    let mut styles = 0;
                    let mut read = |id| {
                        reads += 1;
                        job.arena().borrow(id)
                    };
                    let start = std::time::Instant::now();
                    let order = job
                        .project_paint(
                            |id| {
                                if seed {
                                    core::hint::black_box(read(id));
                                }
                                read(id)
                            },
                            |_| {
                                styles += 1;
                                PaintStyle::default()
                            },
                        )
                        .unwrap();
                    assert_eq!(order.len(), n + 1);
                    assert_eq!(styles, n + 1);
                    assert_eq!(reads == n + 2, !seed);
                    println!("{display:?} {n} children, seed {seed}, {reads} fragment reads, {styles} style reads, {:?}",start.elapsed());
                }
            }
        }
    }

    #[test]
    fn a_cancelled_or_refused_layout_preserves_the_paint_snapshot() {
        let (mut job, root) = scene(1, Display::Block);
        let before = job.paint_order(|_| Default::default()).unwrap();
        let accepted = job.accepted_root();
        job.start(root, ConstraintSpace::default(), Solver::Block)
            .unwrap();
        job.cancel();
        assert_eq!(job.accepted_root(), accepted);
        assert_eq!(job.paint_order(|_| Default::default()).unwrap(), before);
        assert_eq!(
            job.write(move |tree| {
                tree.set_style(
                    root,
                    BoxStyle {
                        display: Display::Table,
                        ..Default::default()
                    },
                );
            }),
            WriteDisposition::Applied
        );
        assert_eq!(
            job.paint_order(|_| Default::default()),
            Err(LayoutRefusal::UnsupportedSpace)
        );
        let (unpainted, _) = scene(2, Display::Inline);
        assert_eq!(
            unpainted.paint_order(|_| Default::default()),
            Err(LayoutRefusal::UnlinkedSolver("paint-inline-or-float"))
        );
        assert_eq!(before.len(), 2);
    }
}
