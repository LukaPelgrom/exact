//! Out-of-flow native modal dialog containing blocks (`HostBlock { width: Is(W), height: Fit(H) }`).
use super::*;

/// The box a root is laid out in: its viewport, positioned so that it is the containing
/// block of a box with no positioned box above it.
pub(crate) fn viewport_style(space: Constraints) -> BoxStyle {
    let px = |units: i32| LengthValue::Px(units as f32 / 64.);
    BoxStyle {
        display: Display::Block,
        position: Position::Relative,
        size: [px(space.width), px(space.height)],
        ..Default::default()
    }
}

impl CoreLayoutDriver {
    pub(crate) fn document(&self, mut id: SlotId) -> Option<(SlotId, Constraints)> {
        loop {
            let meta = self.nodes.find(&slot_key(id))?;
            match meta.parent {
                Some(parent) => id = parent,
                None => return Some((id, meta.root_space().unwrap_or_default())),
            }
        }
    }

    /// Dialogs fit the block axis. Popovers fit both axes.
    pub(crate) fn fit_top_layer(out: &mut BoxStyle, kind: LayoutKind, space: Constraints) {
        let positioned = out.position == Position::Absolute;
        let dialog = kind == LayoutKind::Dialog;
        if !dialog {
            out.position = Position::Absolute;
        } else if out.position == Position::Static {
            out.position = Position::Relative;
        }
        // Pin both edges so an absolute Android sheet fills its viewport before
        // measuring its children. The solver still applies margins and max-width.
        #[cfg(exact_dialogs)]
        if dialog
            && out.position == Position::Absolute
            && out.size[0] == LengthValue::Auto
            && out.inset[1] == LengthValue::Auto
            && out.inset[3] == LengthValue::Auto
        {
            out.inset[1] = LengthValue::Px(0.);
            out.inset[3] = LengthValue::Px(0.);
        }
        let resolve = |value, basis, fallback| match value {
            LengthValue::Px(n) => n,
            LengthValue::AuthoredPercent(p) => p.fraction() as f32 * basis,
            LengthValue::Percent(p) => p * basis,
            _ => fallback,
        };
        let width = space.width as f32 / 64.;
        for (axis, basis) in [width, space.height as f32 / 64.].into_iter().enumerate() {
            if axis == 0 && dialog {
                continue;
            }
            let sides = if axis == 0 { [1, 3] } else { [0, 2] };
            // Explicit insets and auto margins place the box in its document viewport.
            if positioned
                && sides
                    .iter()
                    .any(|&side| out.inset[side] != LengthValue::Auto)
            {
                continue;
            }
            for side in sides {
                out.inset[side] = LengthValue::Auto;
                if matches!(out.margin[side], LengthValue::Auto) {
                    out.margin[side] = LengthValue::Px(0.);
                }
            }
            if matches!(out.size[axis], LengthValue::Auto) {
                let edges = if dialog && out.box_sizing == BoxSizing::ContentBox {
                    resolve(out.padding[0], width, 0.)
                        + resolve(out.padding[2], width, 0.)
                        + out.border.top.to_f64() as f32
                        + out.border.bottom.to_f64() as f32
                } else {
                    0.
                };
                let limit = (basis - edges).max(0.);
                let own = resolve(out.max_size[axis], basis, limit);
                out.max_size[axis] = LengthValue::Px(own.min(limit));
            }
        }
    }

    pub(crate) fn styled_for(
        &mut self,
        id: SlotId,
        kind: LayoutKind,
        style: &ComputedStyle,
    ) -> Result<(Rc<ComputedStyle>, Rc<BoxStyle>), CoreFault> {
        let space = kind
            .is_top_layer()
            .then(|| self.nodes.find(&slot_key(id)).and_then(|m| m.root_space()))
            .flatten()
            .unwrap_or_default();
        self.styled(id, kind, style, space)
    }

    pub(crate) fn apply_covered(&mut self, id: SlotId, covered: bool) -> Result<(), CoreFault> {
        if !set_member(&mut self.covered, id, covered) {
            return Ok(());
        }
        if self.txn_active {
            self.undo.push(DriverUndo::Covered(id, !covered));
        }
        self.restyle_slot(id)?;
        Ok(())
    }

    pub(crate) fn set_viewport_space(&mut self, space: Constraints) {
        if self.viewport_space != space {
            if self.txn_active && self.viewport_space_before.is_none() {
                self.viewport_space_before = Some(self.viewport_space);
            }
            self.viewport_space = space;
        }
        if let Some(held) = self.env.as_deref_mut() {
            let vp = [space.width as f32 / 64., space.height as f32 / 64.];
            if held.viewport != vp {
                if self.txn_active && self.env_before.is_none() {
                    self.env_before = Some(Some(Box::new(*held)));
                }
                held.viewport = vp;
            }
        }
    }

    // The document size stays available for a fit-content height and for withdrawal.
    pub(super) fn dialog_viewport(&mut self, id: SlotId, space: Constraints) -> Rc<BoxStyle> {
        let inner = self
            .observations
            .as_ref()
            .and_then(|s| s.containers.get(&id));
        let size = inner.map_or(space, |&(width, height)| Constraints {
            width,
            height: height.unwrap_or(space.height),
        });
        self.viewport_box_style(size)
    }

    /// The document and its top-layer boxes each have a solver viewport.
    pub(crate) fn resize_root(&mut self, id: SlotId, space: Constraints) -> Result<(), CoreFault> {
        self.save_meta(id);
        let meta = self
            .nodes
            .find_mut(&slot_key(id))
            .ok_or(CoreFault::StaleSlot)?;
        meta.root_mut().space = Some(space);
        let is_top = meta.kind.is_top_layer();
        if let Some(viewport) = meta.viewport() {
            let vp = if is_top {
                self.dialog_viewport(id, space)
            } else {
                self.viewport_box_style(space)
            };
            self.job.txn_set_shared_style(viewport, vp);
        }
        if is_top {
            self.restyle_slot(id)?;
        }
        Ok(())
    }

    /// Reparent a mounted non-root box when its kind enters or leaves a top-layer kind.
    pub(crate) fn reparent_modal(
        &mut self,
        id: SlotId,
        key: NodeKey,
        old_kind: LayoutKind,
        new_kind: LayoutKind,
    ) -> Result<(), CoreFault> {
        let Some(meta) = self.nodes.find(&slot_key(id)) else {
            return Ok(());
        };
        let Some(parent) = meta.parent else {
            return Ok(());
        };
        if !old_kind.is_top_layer() && new_kind.is_top_layer() {
            let space = self.document(parent).ok_or(CoreFault::StaleSlot)?.1;
            let vp = self.viewport_box_style(space);
            let viewport = self.job.txn_insert_shared(None, vp);
            self.job.txn_reparent(key, viewport, 0);
            let meta = self.nodes.find_mut(&slot_key(id)).unwrap();
            meta.root = NodeMeta::root(Some(space), Some(viewport));
            if !self.roots.contains(&id) {
                self.roots.push(id);
                if self.txn_active {
                    self.undo.push(DriverUndo::RootAdded(id));
                }
            }
        } else if old_kind.is_top_layer() && !new_kind.is_top_layer() {
            let old_vp = meta.viewport();
            let parent_key = self.key_of(parent).ok_or(CoreFault::StaleSlot)?;
            let at = self.job.tree().children(parent_key).len();
            self.job.txn_reparent(key, parent_key, at);
            if let Some(vp) = old_vp {
                self.job.txn_remove_begin(vp);
                let removed = self.job.txn_remove_step();
                debug_assert!(removed, "a modal viewport holds one box");
            }
            self.nodes.find_mut(&slot_key(id)).unwrap().root = None;
            if let Some(at) = self.roots.iter().position(|&r| r == id) {
                self.roots.remove(at);
                if self.txn_active {
                    self.undo.push(DriverUndo::RootRemoved { slot: id, at });
                }
            }
        }
        Ok(())
    }

    pub(super) fn dom_offset(&self, slot: SlotId, meta: &NodeMeta) -> LayoutPoint {
        let Some(parent) = meta.parent else {
            return meta.placed_offset;
        };
        if meta.viewport().is_some() {
            if let Some(owner) = self.observations.as_ref().and_then(|s| s.owners.get(&slot)) {
                let [top, _, _, left] = owner.clearance();
                return LayoutPoint {
                    x: meta.placed_offset.x + LayoutUnit::from_raw(left),
                    y: meta.placed_offset.y + LayoutUnit::from_raw(top),
                };
            }
            let mut origin = LayoutPoint::default();
            let mut cur = Some(parent);
            while let Some(p) = cur {
                let Some(pm) = self.nodes.find(&slot_key(p)) else {
                    break;
                };
                let step = self.dom_offset(p, pm);
                origin = LayoutPoint {
                    x: origin.x + step.x,
                    y: origin.y + step.y,
                };
                if pm.viewport().is_some() {
                    break;
                }
                cur = pm.parent;
            }
            return LayoutPoint {
                x: meta.placed_offset.x - origin.x,
                y: meta.placed_offset.y - origin.y,
            };
        }
        let dom_parent_key = self.key_of(parent);
        // A mounted controller already places the pane. Subtracting intervening
        // static boxes again moves its content outside the controller.
        if meta.placed_parent == dom_parent_key
            || self
                .observations
                .as_ref()
                .is_some_and(|s| s.owners.contains_key(&slot))
        {
            return meta.placed_offset;
        }
        if let Some(anon) = self.table_anon_offset(meta.placed_parent, parent) {
            return LayoutPoint {
                x: meta.placed_offset.x + anon.x,
                y: meta.placed_offset.y + anon.y,
            };
        }
        let mut sum_x: i64 = 0;
        let mut sum_y: i64 = 0;
        let mut cur = meta.parent;
        while let Some(p_slot) = cur {
            let Some(p_meta) = self.nodes.find(&slot_key(p_slot)) else {
                break;
            };
            if p_meta.key == meta.placed_parent {
                break;
            }
            let at = if p_meta.parent.is_none() || p_meta.viewport().is_some() {
                self.dom_offset(p_slot, p_meta)
            } else {
                p_meta.placed_offset
            };
            sum_x += i64::from(at.x.raw());
            sum_y += i64::from(at.y.raw());
            if p_meta.placed_parent == meta.placed_parent {
                break;
            }
            cur = p_meta.parent;
        }
        LayoutPoint {
            x: LayoutUnit::from_raw((i64::from(meta.placed_offset.x.raw()) - sum_x) as i32),
            y: LayoutUnit::from_raw((i64::from(meta.placed_offset.y.raw()) - sum_y) as i32),
        }
    }

    pub(crate) fn scene_slot(&self, key: SceneKey) -> Option<SlotId> {
        if key.1 != 0 || key.0.is_anonymous_text() {
            return None;
        }
        self.key_to_slot.find(&key.0).copied()
    }

    pub(crate) fn apply_geometry_op(
        &mut self,
        op: &ReceiptOp,
        root: NodeKey,
        layout_root: bool,
    ) -> (Option<SlotId>, bool) {
        // A boundary receipt changes its contents. Its placement belongs to the parent.
        let place = |key: SceneKey| layout_root || key.0 != root;
        let (key, geometry, placement) = match op {
            ReceiptOp::Insert { key, record } => (
                *key,
                Some(&record.geometry),
                place(*key).then_some((record.placement.parent, record.placement.offset)),
            ),
            ReceiptOp::Update { key, geometry } => (*key, Some(geometry), None),
            ReceiptOp::Replace {
                key,
                parent,
                offset,
            } if place(*key) => (*key, None, Some((*parent, *offset))),
            _ => return (None, false),
        };
        let Some(slot) = self.scene_slot(key) else {
            let moved = self.table_record_anon_placement(key.0, placement.map(|(_, o)| o));
            return (None, moved && placement.is_some());
        };
        self.save_meta(slot);
        if let Some(meta) = self.nodes.find_mut(&slot_key(slot)) {
            if let Some(geometry) = geometry {
                meta.participates = true;
                meta.size = geometry.size;
                meta.baseline = geometry.baselines.first.unwrap_or(geometry.size.height);
                let next_interior = box_interior(geometry, meta.kind);
                if meta.interior.as_deref().copied() != next_interior {
                    meta.interior = next_interior.map(Rc::new);
                }
                meta.first_baseline = if Self::is_measured_leaf(meta.kind) {
                    meta.key
                        .and_then(|key| self.job.tree().measured_leaf(key))
                        .map_or(0, |leaf| leaf.first_line())
                } else {
                    0
                };
            }
            if let Some((parent, offset)) = placement {
                let placed = parent.map(|(key, _)| key);
                meta.placed_parent = placed;
                meta.placed_offset = offset;
                let dom = meta.parent;
                self.set_abs(slot, dom.is_some_and(|p| self.key_of(p) != placed));
            }
        }
        if let Some(geometry) = geometry {
            self.record_inline_lines(slot, geometry.lines);
        }
        (Some(slot), placement.is_some())
    }
}

fn box_interior(geometry: &Geometry, kind: LayoutKind) -> Option<LayoutInterior> {
    let p = geometry.padding;
    if matches!(kind, LayoutKind::Text | LayoutKind::AbsentText)
        || cfg!(exact_native) && matches!(kind, LayoutKind::Field | LayoutKind::TextArea)
        || cfg!(all(exact_native, exact_select_control)) && kind == LayoutKind::Select
    {
        let b = geometry.border;
        let edges = [
            p.top + b.top,
            p.right + b.right,
            p.bottom + b.bottom,
            p.left + b.left,
        ]
        .map(LayoutUnit::raw);
        return (edges != [0; 4]).then_some(LayoutInterior::FieldInsets(edges));
    }
    let padding = [p.top.raw(), p.right.raw(), p.bottom.raw(), p.left.raw()];
    scroll_bounds(geometry.scroll.as_deref().copied(), padding).map(LayoutInterior::Scroll)
}

fn scroll_bounds(scroll: Option<ScrollGeometry>, padding: [i32; 4]) -> Option<ScrollBounds> {
    scroll.map(|s| ScrollBounds {
        left: s.port.x.raw(),
        top: s.port.y.raw(),
        width: s.port.width.raw(),
        height: s.port.height.raw(),
        overflow_width: s.overflow.width.raw(),
        overflow_height: s.overflow.height.raw(),
        overflow_bottom: s.overflow.y.raw().saturating_add(s.overflow.height.raw()),
        padding,
    })
}

/// A solver's refusal under the name the author reads.
pub(crate) fn refused(refusal: LayoutRefusal) -> CoreFault {
    use LayoutRefusalKey as Key;
    CoreFault::LayoutRefused(match refusal {
        LayoutRefusal::GridTrackLimit { .. } => Key::GridTrackLimit,
        LayoutRefusal::UnsupportedWritingMode => Key::WritingMode,
        // The core hands a block one alignment only: a positioned box's own.
        LayoutRefusal::UnlinkedSolver("block alignment" | "positioned block alignment") => {
            Key::PositionedBlockAlignment
        }
        LayoutRefusal::UnlinkedSolver("flex") => Key::UnlinkedFlex,
        LayoutRefusal::UnlinkedSolver("grid") => Key::UnlinkedGrid,
        LayoutRefusal::UnlinkedSolver("inline" | "shaping") => Key::UnlinkedInline,
        LayoutRefusal::UnlinkedSolver("columns") => Key::UnlinkedColumns,
        LayoutRefusal::UnlinkedSolver(_) => Key::UnlinkedSolver,
        LayoutRefusal::UnsupportedSpace | LayoutRefusal::Busy => Key::Space,
        LayoutRefusal::UnsupportedFragmentation(_) => Key::Fragmentation,
        // A sizing keyword only a flex container reads, on a box none reads it for, is a
        // size the box cannot take. The core's styles carry no such keyword.
        LayoutRefusal::InvalidLength(_) | LayoutRefusal::MisplacedFlexItemKeywords => Key::Length,
        LayoutRefusal::Leaf(_) => Key::Leaf,
        LayoutRefusal::UnknownNode => Key::Node,
    })
}

#[test]
fn reversed_vertical_travel_is_independent_of_horizontal_overflow() {
    let px = |n| LayoutUnit::from_raw(n * 64);
    let port = LayoutRect {
        width: px(200),
        height: px(100),
        ..Default::default()
    };
    let overflow = LayoutRect {
        y: px(-80),
        width: px(300),
        height: px(180),
        ..Default::default()
    };
    let bounds = scroll_bounds(Some(ScrollGeometry { port, overflow }), [0; 4]).unwrap();
    assert_eq!(bounds.overflow_bottom, px(100).raw());
    assert_eq!(bounds.travel(), (100., 80.));
}
