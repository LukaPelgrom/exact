//! What the solvers' cold paths share of laying out an absolutely positioned child.
use crate::*;

type U = LayoutUnit;

/// A box laying out its absolute children, which it contains.
pub struct AbsoluteParent {
    pub node: NodeKey,
    pub solver: Solver,
    /// Its run, and whether that run already holds the children reused in their slots.
    pub run: (u64, bool),
    pub env: EnvRevision,
    pub containing_block: LayoutRect,
}

/// An absolute child, resolved against its containing block.
pub struct AbsoluteBox {
    /// The question that lays it out.
    pub space: ConstraintSpace,
    /// Its room inside the insets and margins.
    pub room: [U; 2],
    /// Whether its width is its content's, so its parent depends on more than its layout.
    pub shrinks: bool,
    insets: [Option<U>; 4],
    margin: [U; 4],
    padding: LayoutSides,
    /// Padding and border together, in each axis.
    edges: [U; 2],
    static_entry: Option<OutOfFlow>,
}

impl AbsoluteParent {
    pub fn new(
        (node, style): (NodeKey, &BoxStyle),
        (solver, run): (Solver, (u64, bool)),
        env: EnvRevision,
        size: LayoutSize,
    ) -> Self {
        let border = style.border;
        Self {
            node,
            solver,
            run,
            env,
            containing_block: LayoutRect {
                x: border.left,
                y: border.top,
                width: size.width - border.left - border.right,
                height: size.height - border.top - border.bottom,
            },
        }
    }

    /// Resolves a child whose sizing is simple
    /// ([`BoxStyle::has_simple_absolute_sizing`]). Returns `None` when both insets of an
    /// axis are automatic and there is no `static_entry` to place it by.
    #[inline(never)]
    pub fn resolve(
        &self,
        style: &BoxStyle,
        static_entry: Option<OutOfFlow>,
        calc: &CalcTable,
    ) -> Option<AbsoluteBox> {
        let cb = self.containing_block;
        let [width, height] = [cb.width, cb.height].map(Some);
        let (mut insets, mut margin) = ([Some(U::ZERO); 4], [U::ZERO; 4]);
        let mut room = [cb.width.max(U::ZERO), cb.height.max(U::ZERO)];
        if !all_zero_edges(&style.inset) || !all_zero_edges(&style.margin) {
            insets = resolve_lengths(style.inset, [height, width, height, width], calc).ok()?;
            margin = resolve_signed_edges(&style.margin, width, calc).ok()?;
            room = simple_positioned_room(cb, insets, margin);
        }
        let padding = resolve_nonneg_edges(&style.padding, width, calc).ok()?;
        let mut space = ConstraintSpace {
            percent_basis: [width, height],
            new_formatting_context: true,
            env: self.env,
            ..Default::default()
        };
        let edges = [
            padding[3] + padding[1] + style.border.left + style.border.right,
            padding[0] + padding[2] + style.border.top + style.border.bottom,
        ];
        let ends = [(3, 1, cb.x, cb.width), (0, 2, cb.y, cb.height)];
        for (axis, (low, high, origin, extent)) in ends.into_iter().enumerate() {
            match (insets[low], insets[high]) {
                (None, None) => {
                    // A box at its static position fits the space that position leaves.
                    let offer = static_entry?
                        .static_offer(axis, origin, extent)
                        .max(U::ZERO);
                    room[axis] = (offer - margin[low] - margin[high]).max(U::ZERO);
                }
                (Some(_), Some(_)) if style.size[axis] == LengthValue::Auto => {
                    let [min, max] = space.border_limits(style, axis, edges[axis], calc).ok()?;
                    let size = room[axis].min(max).max(min);
                    space.fixed[axis] = Some((size, Definite(true)));
                }
                _ => {}
            }
        }
        space.available = room.map(Available::Definite);
        Some(AbsoluteBox {
            shrinks: style.size[0] == LengthValue::Auto && space.fixed[0].is_none(),
            space,
            room,
            insets,
            margin,
            padding: physical_sides(padding),
            edges,
            static_entry,
        })
    }

    /// The offset of a child `size` large.
    fn offset(&self, child: &AbsoluteBox, size: LayoutSize) -> LayoutPoint {
        let cb = self.containing_block;
        let AbsoluteBox { insets, margin, .. } = child;
        let containing = PositioningContainer {
            padding_box: cb,
            writing: Writing::default(),
            // `resolve` declines a box whose alignment could reach past an edge.
            scrolls: None,
        };
        let at = |axis, low: usize, high: usize, origin: U, extent: U, size: U| match (
            insets[low],
            insets[high],
            child.static_entry,
        ) {
            (Some(inset), ..) => origin + inset + margin[low],
            (None, Some(inset), _) => origin + extent - inset - size - margin[high],
            (None, None, Some(entry)) => {
                entry.static_offset(axis, size, physical_sides(*margin), containing)
            }
            (None, None, None) => unreachable!("`resolve` asks for a static position"),
        };
        LayoutPoint {
            x: at(0, 3, 1, cb.x, cb.width, size.width),
            y: at(1, 0, 2, cb.y, cb.height, size.height),
        }
    }
}

impl ColdContext<'_> {
    /// Lays out an absolute child without children: an empty box, or a leaf whose natural
    /// block size is final. Returns its run.
    #[inline(never)]
    pub fn solve_childless_absolute(
        &mut self,
        ctx: &StepContext<'_>,
        (node, info): (NodeKey, &NodeInfo<'_>),
        child: &mut AbsoluteBox,
    ) -> Option<(FragmentId, u64, ChildSummary)> {
        let (tree, style) = (ctx.tree, info.style);
        let calc = tree.calc_table();
        let AbsoluteBox {
            space,
            padding,
            edges,
            ..
        } = child;
        // The border-box size of `content`, and whether its style or its insets give it.
        let used = |axis: usize, content: U| {
            let edges = edges[axis];
            // `resolve` has clamped it.
            if let Some((size, _)) = space.fixed[axis] {
                return Some((size, true));
            }
            let given = space
                .border_size(style, axis, style.size[axis], edges, calc)
                .ok()?;
            let [min, max] = space.border_limits(style, axis, edges, calc).ok()?;
            let size = given.unwrap_or(content + edges).min(max).max(min);
            Some((size, given.is_some()))
        };
        let mut out = ChildSummary::default();
        if info.has_leaf {
            let source = tree.leaf_source(node).flatten()?;
            let source = source.as_ref();
            let memos = &mut *self.leaf_memos;
            if child.shrinks {
                let (height, given) = used(1, U::ZERO)?;
                let known = [None, given.then(|| height - edges[1])];
                let (min, max, ..) =
                    measure_leaf_cached(tree, node, source, space.env, known, memos)?;
                let fit = used(0, max)?.0.min(child.room[0]).max(used(0, min)?.0);
                space.available[0] = Available::Definite(fit);
            }
            let ([width, height], baseline, proof) =
                measure_simple_leaf(tree, node, source, space, *edges, memos)?;
            let baseline = baseline.map(|b| b + padding.top + style.border.top);
            out.size = LayoutSize { width, height };
            out.baselines = Baselines {
                first: baseline,
                last: baseline,
            };
            out.proof = proof;
        } else {
            let (width, _) = used(0, U::ZERO)?;
            let (height, given) = used(1, U::ZERO)?;
            out.size = LayoutSize { width, height };
            out.proof = if given {
                HeightProof::Definite
            } else {
                HeightProof::Measured
            };
            out.bfc_block_offset = (style.display == Display::Block).then_some(U::ZERO);
            if child.shrinks {
                space.available[0] = Available::Definite(width);
            }
        }
        out.overflow = border_box(out.size);
        let id = ctx.arena.insert_childless(
            (node, info),
            space,
            out.size,
            *padding,
            out.baselines,
            out.bfc_block_offset,
            out.proof,
        );
        Some((id, self.alloc_serial(), out))
    }

    /// Places a child of border-box `size`, and records what its parent read of it. The
    /// answer is its fragment, its run, 0 when it was reused, and whether it was reused in
    /// its slot.
    #[inline(never)]
    pub fn place_absolute(
        &mut self,
        parent: &AbsoluteParent,
        (node, solver): (NodeKey, Solver),
        child: &AbsoluteBox,
        (fragment, run, in_slot): (FragmentId, u64, bool),
        size: LayoutSize,
    ) -> PlacedChild {
        if self.recording_obs() && !(parent.run.1 && in_slot) {
            let parent = (parent.node, parent.solver, parent.run.0);
            self.record_obs(ColdObs {
                ineligible: child.shrinks,
                ..ColdObs::layout(parent, (node, solver, run), fragment)
            });
        }
        PlacedChild {
            offset: parent.offset(child, size),
            fragment,
        }
    }
}
