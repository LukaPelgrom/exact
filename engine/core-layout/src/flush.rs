//! Root revalidation and delta emission (`flush_at`) for `CoreLayoutDriver` (split from `lib.rs`
//! to stay under the 1,500-line source cap).
use super::*;

// The box already adds authored padding. A UIKit title needs the fallback
// allowance only along axes whose insets the button still owns.
#[derive(Clone, Copy)]
pub(super) struct ButtonChrome {
    pub(super) standard: bool,
    horizontal: bool,
    vertical: bool,
    pub(super) column: bool,
    pub(super) gap: i32,
    pub(super) symbol_extent: i32,
}

impl ButtonChrome {
    fn for_title(style: &ComputedStyle, symbol_extent: i32) -> Self {
        use exact_core::style_ir::{FlexDirection, StylePropId as P, StyleValue};
        let owns = |a, b| {
            !cfg!(target_os = "ios")
                || !(style.written(P::PADDING) || (style.written(a) && style.written(b)))
        };
        let column = matches!(
            style.flex_direction,
            FlexDirection::Column | FlexDirection::ColumnReverse
        );
        let gap_val = if column { style.gap[0] } else { style.gap[1] };
        let gap = match gap_val {
            StyleValue::Length(units) => units.max(0),
            StyleValue::Points(bits) => {
                let px = f32::from_bits(bits);
                if px.is_finite() && px > 0.0 {
                    (px * 64.0 + 0.5) as i32
                } else {
                    0
                }
            }
            _ => 0,
        };
        Self {
            standard: style.appearance != 2,
            horizontal: owns(P::PAD_LEFT, P::PAD_RIGHT),
            vertical: owns(P::PAD_TOP, P::PAD_BOTTOM),
            column,
            gap,
            symbol_extent,
        }
    }

    pub(super) fn dimensions(self, height: i32) -> [i32; 3] {
        // AppKit's push cell adds 24 points to the rounded title width.
        [
            if self.standard && self.horizontal {
                24 * 64
            } else {
                0
            },
            if self.standard && self.vertical {
                12 * 64
            } else {
                0
            },
            if self.vertical { height } else { 0 },
        ]
    }
}

impl CoreLayoutDriver {
    /// Rebuild dirty native buttons and pop-ups once per flush after installing
    /// the session's `TextSource` (`LLP 1258.003` D1).
    fn flush_dirty_buttons(&mut self) {
        if !self.native_button_sizing || self.dirty_buttons.is_empty() {
            return;
        }
        for id in core::mem::take(&mut self.dirty_buttons) {
            if self.txn_active {
                self.undo.push(DriverUndo::DirtyButton(id, true));
            }
            let Some(button) = self.nodes.find(&slot_key(id)) else {
                continue;
            };
            let Some(key) = button.key.filter(|_| button.owns_caption()) else {
                continue;
            };
            #[cfg(exact_select_control)]
            if button.kind == LayoutKind::Select {
                self.refresh_select(id, key);
                continue;
            }
            let style = &button.style;
            let mut joined = String::new();
            let mut caption_font = None;
            let mut symbol = None;
            let mut custom_caption = false;
            self.collect_button_caption(
                button,
                &mut joined,
                &mut caption_font,
                &mut symbol,
                &mut custom_caption,
            );
            let face = symbol.and_then(|child| self.intrinsic.get(&child).copied());
            let effective_font =
                caption_font.unwrap_or_else(|| font_size(LayoutKind::Button, style));
            #[cfg(exact_button_metrics)]
            let measured = (!custom_caption)
                .then(|| leaf::button::configured(style, &self.measurer.borrow()))
                .flatten();
            #[cfg(not(exact_button_metrics))]
            let _ = custom_caption;
            #[cfg(exact_button_metrics)]
            if let Some((configuration, metrics)) = measured {
                let face = symbol
                    .and_then(|id| metrics.symbol_size(&self.nodes.find(&slot_key(id))?.text))
                    .or(face);
                match leaf::button::ButtonLeaf::try_new(configuration, metrics, joined, face) {
                    Ok(leaf) => {
                        self.install_button_leaf(id, key, Rc::new(leaf));
                        // A new face can change only the cross size of a column child.
                        if let Some(parent) = self.job.tree().parent(key) {
                            self.job.mark_dirty(parent);
                        }
                        continue;
                    }
                    Err(title) => joined = title,
                }
            }
            // Keep the last cell measurement across source edits. The worker can
            // coalesce them and AppKit need not report an unchanged face again.
            #[cfg(all(exact_host_appkit, any(not(exact_core_product), exact_canvas_images)))]
            let symbol = symbol.filter(|_| face.is_none());
            let symbol_extent = symbol
                .and_then(|child| self.nodes.find(&slot_key(child)))
                .filter(|meta| meta.text.starts_with("symbol:"))
                .map_or(0, |meta| font_size(meta.kind, &meta.style).units.max(0));
            let leaf = leaf::CoreLeaf::with_natural(
                LayoutKind::Button,
                DriverText::from_owned(joined),
                None,
                effective_font,
                face,
                Some(ButtonChrome::for_title(style, symbol_extent)),
                self.measurer.clone(),
                self.asked.clone(),
            );
            let leaf: Rc<dyn MeasureLeaf> = match self.typography {
                Some(attach) => attach(leaf, style),
                None => Rc::new(leaf),
            };
            self.install_button_leaf(id, key, leaf);
        }
    }

    #[inline(always)]
    fn install_button_leaf(&mut self, id: SlotId, key: NodeKey, leaf: Rc<dyn MeasureLeaf>) {
        self.save_meta(id);
        self.job.txn_set_leaf(key, Some(leaf));
        if let Some(meta) = self.nodes.find_mut(&slot_key(id)) {
            meta.leaf_stale = false;
        }
        self.releafed.push(id);
    }

    pub async fn flush_at(
        &mut self,
        text: &TextSource,
        emit: &mut dyn FnMut(LayoutDelta) -> Result<(), CoreFault>,
        slices: &LayoutCheckpoints,
    ) -> Result<DriverStats, CoreFault> {
        unmounted!(self, "flush");
        self.poll_releases();
        self.refresh_queries(slices).await?;
        self.refresh_tables()?;
        *self.measurer.borrow_mut() = text.clone();
        self.flush_dirty_buttons();
        self.summarize_measured_text(slices).await?;
        self.asked.set(0);
        let mut root_specs = core::mem::take(&mut self.root_specs);
        for &slot in &self.roots {
            slices.charge().await;
            let Some(meta) = self.nodes.find(&slot_key(slot)) else {
                continue;
            };
            let Some(viewport) = meta.viewport() else {
                continue;
            };
            let space = meta.root_space().unwrap_or_default();
            let w = LayoutUnit::from_raw(space.width);
            let h = LayoutUnit::from_raw(space.height);
            let cs = ConstraintSpace {
                available: [Available::Definite(w), Available::Definite(h)],
                percent_basis: [Some(w), Some(h)],
                writing: self.job.tree().style(viewport).writing,
                env: self.inline_env_revision(),
                ..Default::default()
            };
            root_specs.push((viewport, cs, Solver::Block));
        }
        let mut dirty_emit: Vec<SlotId> = core::mem::take(&mut self.releafed);
        let mut saved = dirty_emit.len()..dirty_emit.len();
        let mut dirty_seen = FlushMarks(
            core::mem::take(&mut self.dirty_seen),
            self.job.arena().clone(),
        );
        let mut stats = DriverStats::default();
        const MAX_PASSES: usize = 8;
        let mut released = BTreeMap::new();
        for pass in 1..=MAX_PASSES {
            let mut res = self
                .job
                .txn_revalidate_roots(&root_specs, slices)
                .await
                .map_err(refused)?;
            let receipts = Receipts(core::mem::take(&mut res.receipts), self.job.arena().clone());

            for index in 0..dirty_emit.len() {
                if index % 32 == 0 {
                    slices.charge().await;
                }
                let slot = dirty_emit[index];
                let key = slot_key(slot);
                if dirty_emit.len() > FlushMarks::LIMIT {
                    dirty_seen.0.insert(key);
                }
                let first = self.nodes.find(&key).and_then(|meta| {
                    let leaf = self.job.tree().measured_leaf(meta.key?)?;
                    let first = leaf.first_line();
                    (meta.first_baseline != first).then_some(first)
                });
                if let Some(first) = first {
                    self.save_meta(slot);
                    self.nodes.find_mut(&key).unwrap().first_baseline = first;
                }
            }
            let mut any_moved = false;
            let removals = receipts.0.iter().flat_map(|(_, _, receipt)| &receipt.ops);
            let removals = removals.map(|op| match *op {
                ReceiptOp::Remove { key } => Some(key),
                _ => None,
            });
            let retired = res.retired.iter().copied().map(Some);
            for (i, key) in retired.chain(removals).enumerate() {
                if i % 32 == 0 {
                    slices.charge().await;
                }
                let Some(slot) = key.and_then(|key| self.scene_slot(key)) else {
                    continue;
                };
                self.save_meta(slot);
                if let Some(meta) = self.nodes.find_mut(&slot_key(slot)) {
                    any_moved |= meta.participates;
                    meta.participates = false;
                    meta.size = LayoutSize::default();
                    meta.placed_offset = LayoutPoint::default();
                    meta.placed_parent = None;
                    meta.baseline = LayoutUnit::ZERO;
                    meta.interior = None;
                }
                self.clear_inline_lines(slot);
                self.set_abs(slot, false);
                dirty_seen.push(&mut dirty_emit, slot);
            }
            for (receipt_root, is_layout_root, receipt) in &receipts.0 {
                let (receipt_root, is_layout_root) = (*receipt_root, *is_layout_root);
                // Removals are applied first. Where one took the boundary away, a box above it was
                // hidden in the turn, and what changed inside is hidden too.
                let slot = (!is_layout_root).then(|| self.scene_slot((receipt_root, 0)));
                let boundary = slot
                    .flatten()
                    .and_then(|slot| self.nodes.find(&slot_key(slot)));
                if boundary.is_some_and(|meta| !meta.participates) {
                    continue;
                }
                for (i, op) in receipt.ops.iter().enumerate() {
                    if i % 32 == 0 {
                        slices.charge().await;
                    }
                    let (slot, moved) = self.apply_geometry_op(op, receipt_root, is_layout_root);
                    any_moved |= moved;
                    if let Some(slot) = slot {
                        dirty_seen.push(&mut dirty_emit, slot);
                    }
                }
            }
            // The first pass's removals and geometry edits already saved each box.
            // Absolute boxes and observations can queue other slots after this point.
            if pass == 1 {
                saved.end = dirty_emit.len();
            }
            if any_moved {
                for (i, &slot) in self.abs_nodes.iter().enumerate() {
                    if i % 32 == 0 {
                        slices.charge().await;
                    }
                    dirty_seen.push(&mut dirty_emit, slot);
                }
            }

            stats.solver_work += u64::from(res.spent);
            stats.nodes_revalidated += u64::from(res.nodes_revalidated);
            stats.full_roots += u64::from(res.full_roots);
            stats.short_circuits += u64::from(res.short_circuits);
            stats.child_questions += u64::from(res.child_questions);
            #[cfg(debug_assertions)]
            {
                stats.measured_leaf_questions += u64::from(res.measured_leaf_questions);
            }
            if !self
                .refresh_observations(slices, &mut dirty_emit, &mut released, pass == MAX_PASSES)
                .await?
            {
                break;
            }
            // A self-moving inset can oscillate. Refuse the entire turn before emitting any frames.
            if pass == MAX_PASSES {
                return Err(LayoutRefusalKey::UNSTABLE_INSETS);
            }
        }
        for (i, &slot) in dirty_emit.iter().enumerate() {
            if i % 32 == 0 {
                slices.charge().await;
            }
            let key = slot_key(slot);
            let Some(meta) = self.nodes.find(&key) else {
                continue;
            };
            let delta = if meta.participates {
                let offset = self.placed_box_offset(slot, meta);
                PublishedDelta {
                    rect: Rect {
                        x: offset.x.raw(),
                        y: offset.y.raw(),
                        width: meta.size.width.raw(),
                        height: meta.size.height.raw(),
                    },
                    baseline: meta.baseline.raw().clamp(0, meta.size.height.raw()),
                    first_line: meta.first_baseline,
                    participates: true,
                    interior: meta.interior.clone(),
                }
            } else {
                PublishedDelta::default()
            };
            if meta.last_delta.as_ref() != Some(&delta) {
                let output = delta.to_delta(slot);
                if !saved.contains(&i) {
                    self.save_meta(slot);
                }
                self.nodes.find_mut(&key).unwrap().last_delta = Some(delta);
                emit(output)?;
            }
        }
        self.dirty_seen = core::mem::take(&mut dirty_seen.0);
        self.dirty_seen.reclaim(self.job.arena());
        dirty_emit.clear();
        if dirty_emit.capacity() > 256 {
            dirty_emit.shrink_to(64);
        }
        self.releafed = dirty_emit;
        root_specs.clear();
        self.root_specs = root_specs;
        stats.host_measurements = self.asked.get();
        Ok(stats)
    }
}
