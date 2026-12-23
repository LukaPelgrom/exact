//! Local safe-area lengths settle against the same frames the host receives (LLP 1245.000 S3).
use super::*;
use exact_core::layout_seam::{driver::PaddingPath, OwnerBlock};

#[derive(Clone, Copy, Default, PartialEq)]
pub(super) struct PaneQuery {
    pub size: [Option<i32>; 2],
    pub minimum_margins: Option<[i32; 3]>,
    pub bar: [i32; 2],
}

#[derive(Clone, Default)]
pub(super) struct Depths {
    pub insets: [i32; 5],
    pub regions: Option<Rc<[[i32; 4]; 5]>>,
}

#[derive(Clone, Default)]
pub(super) struct Observations {
    expansions: BTreeMap<SlotId, Expansion>,
    // The horizontal distance each list has already cleared, capped at the usable margin.
    card_ports: BTreeMap<SlotId, [i32; 2]>,
    padding: BTreeMap<SlotId, [Option<i32>; 4]>,
    pub(super) containers: BTreeMap<SlotId, (i32, Option<i32>)>,
    pub(super) queries: BTreeMap<SlotId, PaneQuery>,
    pub(super) owners: BTreeMap<SlotId, OwnerBlock>,
    pub(super) readers: BTreeMap<SlotId, Depths>,
    pub(super) views: BTreeMap<SlotId, ViewRegions>,
}

// An ancestor scroll port stops the walk. A path to the document keeps
// only its offset, since the reading slot determines which regions to use.
#[derive(Default)]
struct AllocationCache<'a> {
    ancestors: HashMap<SlotId, Option<(Option<&'a OwnerBlock>, i64, i64)>>,
    chain: Vec<(SlotId, LayoutPoint)>,
    cache_ancestors: bool,
}

impl Observations {
    pub(crate) fn affects(&self, id: SlotId) -> bool {
        self.expansions.contains_key(&id)
            || self.queries.contains_key(&id)
            || self.readers.contains_key(&id)
            || self.views.contains_key(&id)
    }
}

impl CoreLayoutDriver {
    pub(super) fn record_padding(&mut self, slot: SlotId, limits: [Option<i32>; 4]) {
        let previous = self
            .observations
            .as_ref()
            .and_then(|s| s.padding.get(&slot))
            .copied();
        if previous.unwrap_or_default() == limits {
            return;
        }
        let state = Rc::make_mut(self.observations.get_or_insert_with(Default::default));
        if limits == [None; 4] {
            state.padding.remove(&slot);
        } else {
            state.padding.insert(slot, limits);
        }
    }

    pub(super) fn settled_padding(&self, slot: SlotId) -> Option<([i32; 4], [Option<i32>; 4])> {
        let key = self.nodes.find(&slot_key(slot))?.key?;
        let fragment = self.job.accepted_fragment(key)?;
        let p = self.job.arena().with(fragment, |f| f.padding);
        let used = [p.top, p.right, p.bottom, p.left].map(|v| v.raw().max(0));
        let limits = self
            .observations
            .as_ref()
            .and_then(|s| s.padding.get(&slot))
            .copied()
            .unwrap_or_default();
        Some((used, limits))
    }

    pub(super) fn observe_query(&mut self, slot: SlotId) {
        let state = self.observations.get_or_insert_with(Default::default);
        if !state.queries.contains_key(&slot) {
            Rc::make_mut(state)
                .queries
                .insert(slot, PaneQuery::default());
        }
    }

    // A header projected into the native bar is absent from the content hierarchy.
    fn first_content_child(&self, node: &NodeMeta) -> bool {
        let tree = self.job.tree();
        match node.key.and_then(|key| tree.child_index(key)) {
            Some(0) => true,
            Some(1) if !self.covered.is_empty() => node
                .parent
                .and_then(|parent| self.key_of(parent))
                .and_then(|parent| tree.children(parent).first())
                .and_then(|first| self.key_to_slot.find(first))
                .is_some_and(|first| self.covered.contains(first)),
            _ => false,
        }
    }

    // Pane constraints are fixed before layout. A fitted axis reads the
    // next fixed ancestor, even through an intervening scroll view.
    pub(super) async fn refresh_queries(
        &mut self,
        slices: &LayoutCheckpoints,
    ) -> Result<(), CoreFault> {
        let Some(state) = self
            .observations
            .as_ref()
            .filter(|s| !s.queries.is_empty() || !s.card_ports.is_empty())
        else {
            return Ok(());
        };
        let mut changed = Vec::new();
        let cache_ancestors = state.queries.len() > 1;
        let mut cache = HashMap::<SlotId, _>::default();
        let mut ports = BTreeMap::new();
        let mut chain = Vec::new();
        for (&slot, &old) in &state.queries {
            slices.charge().await;
            let mut query = PaneQuery::default();
            let mut port = None;
            let mut local = None;
            let mut first = false;
            let mut opening = None;
            if !state.containers.is_empty() {
                let mut inline = [(slot, None); 16];
                let mut len = 0usize;
                let mut at = Some(slot);
                while let Some(id) = at {
                    slices.charge().await;
                    if let Some(&known) = cache.get(&id) {
                        (query, port, local, first, opening) = known;
                        break;
                    }
                    let declared = state.containers.get(&id).copied();
                    if chain.is_empty() && len < inline.len() {
                        inline[len] = (id, declared);
                        len += 1;
                    } else {
                        chain.push((id, declared));
                    }
                    if matches!(declared, Some((_, Some(_)))) {
                        break;
                    }
                    at = self.nodes.find(&slot_key(id)).and_then(|m| m.parent);
                }
                // Cache only this pass. Reparenting and withdrawal need no invalidation.
                while let Some((id, declared)) = chain.pop().or_else(|| {
                    len = len.checked_sub(1)?;
                    Some(inline[len])
                }) {
                    slices.charge().await;
                    if let Some((w, h)) = declared {
                        query.size = [Some(w), h.or(query.size[1])];
                        // Only a fitted height can inherit through a nearer pane.
                        let owner = state.owners.get(&id);
                        query.minimum_margins = owner.and_then(|o| {
                            o.minimum_margins
                                .map(|[l, r]| [l, r, OwnerBlock::GROUPED_GAP])
                        });
                        opening = None;
                        local = owner.filter(|o| o.minimum_margins.is_some());
                        first = local
                            .is_some_and(|o| o.first_section_top == 0 && o.title_scroll.is_none());
                        port = None;
                        query.bar = owner.map_or([0; 2], |o| o.bar);
                    }
                    if let Some(owner) = local {
                        let node = self.nodes.find(&slot_key(id)).ok_or(CoreFault::StaleSlot)?;
                        if first && declared.is_none() {
                            first = self.first_content_child(node);
                        }
                        if node.kind == LayoutKind::Scroll {
                            // Repeated sections share a style. Only the first one in layout
                            // can take the opening gap, even after a keyed insertion.
                            opening = None;
                            let top = owner.section_top(id, first);
                            if top != OwnerBlock::GROUPED_GAP {
                                let tree = self.job.tree();
                                let key = node.key.ok_or(CoreFault::StaleSlot)?;
                                for &child in tree.children(key) {
                                    if tree.style(child).display != Display::None {
                                        opening = self.key_to_slot.find(&child).map(|&s| (s, top));
                                        break;
                                    }
                                    slices.charge().await;
                                }
                            }
                            first = false;
                            port = owner.grouped_card_floor.map(|_| id);
                        }
                    }
                    if cache_ancestors {
                        cache.insert(id, (query, port, local, first, opening));
                    }
                }
            }
            if let (Some((section, top)), Some(margins)) = (opening, &mut query.minimum_margins) {
                if section == slot {
                    margins[2] = top;
                }
            }
            if let (Some(list), Some([left, right, top])) = (port, query.minimum_margins) {
                if self
                    .nodes
                    .find(&slot_key(slot))
                    .is_some_and(|m| m.style.reads_controller_margins())
                {
                    let [l, r] = state.card_ports.get(&list).copied().unwrap_or_default();
                    ports.insert(list, [l, r]);
                    query.minimum_margins = Some([(left - l).max(0), (right - r).max(0), top]);
                }
            }
            if query != old {
                changed.push((slot, query));
            }
        }
        drop(cache);
        if state.card_ports != ports {
            Rc::make_mut(self.observations.as_mut().unwrap()).card_ports = ports;
        }
        for (id, query) in changed {
            slices.charge().await;
            Rc::make_mut(self.observations.as_mut().unwrap())
                .queries
                .insert(id, query);
            self.restyle_slot(id)?;
        }
        Ok(())
    }

    pub(super) fn record_owner(
        &mut self,
        id: SlotId,
        owner: Option<OwnerBlock>,
        container: Option<(i32, Option<i32>)>,
    ) {
        if self
            .observations
            .as_ref()
            .map_or(owner.is_none() && container.is_none(), |s| {
                s.containers.get(&id).copied() == container && s.owners.get(&id).copied() == owner
            })
        {
            return;
        }
        let state = Rc::make_mut(self.observations.get_or_insert_with(Default::default));
        if let Some(size) = container {
            state.containers.insert(id, size);
        } else {
            state.containers.remove(&id);
        }
        let changed_space = match owner {
            Some(r) => state.owners.insert(id, r).is_none(),
            None => state.owners.remove(&id).is_some(),
        };
        if let Some(meta) = self
            .nodes
            .find(&slot_key(id))
            .filter(|m| m.kind.is_top_layer())
        {
            if let Some(viewport) = meta.viewport() {
                let style = self.dialog_viewport(id, meta.root_space().unwrap_or_default());
                self.job.txn_set_shared_style(viewport, style);
            }
            self.releafed.push(id);
        } else if changed_space {
            self.releafed.push(id);
        }
    }

    pub(super) fn restyle_reader(
        &mut self,
        id: SlotId,
        kind: LayoutKind,
        style: &ComputedStyle,
    ) -> Result<(Rc<ComputedStyle>, Rc<BoxStyle>), CoreFault> {
        let Some(state) = self
            .observations
            .as_mut()
            .filter(|s| s.views.contains_key(&id))
        else {
            return self.styled_for(id, kind, style);
        };
        let views = &mut Rc::make_mut(state).views;
        views.get_mut(&id).unwrap().edges = 0;
        let result = self.styled_for(id, kind, style)?;
        let views = &mut Rc::make_mut(self.observations.as_mut().unwrap()).views;
        let reader = views.get_mut(&id).unwrap();
        reader.measured_edges &= reader.edges;
        if reader.edges == 0 {
            views.remove(&id);
        } else if reader.measured_edges == 0 {
            reader.measured = None;
        }
        Ok(result)
    }

    pub(super) fn record_view_regions(&mut self, id: SlotId, report: ViewReport) {
        let Some(state) = self.observations.as_mut() else {
            return;
        };
        if let Some(reader) = Rc::make_mut(state).views.get_mut(&id) {
            reader.generation = report.generation;
            reader.measured_edges = reader.edges & report.edges;
            let bands = report.bands.filter(|_| reader.measured_edges != 0);
            if reader.measured.as_deref() != bands.as_ref() {
                reader.measured = bands.map(Rc::new);
            }
        }
    }

    pub(super) fn observe_reader(&mut self, slot: SlotId, regional: bool, view_edges: u16) {
        let state = self.observations.get_or_insert_with(Default::default);
        let observed = state.views.get(&slot).map_or(0, |v| v.edges);
        if view_edges & !observed != 0 {
            Rc::make_mut(state).views.entry(slot).or_default().edges |= view_edges;
        }
        if state
            .readers
            .get(&slot)
            .is_some_and(|r| !regional || r.regions.is_some())
        {
            return;
        }
        let reader = Rc::make_mut(state).readers.entry(slot).or_default();
        if regional {
            reader.regions = Some(Default::default());
        }
    }

    pub(super) fn forget_observations(&mut self, slot: SlotId) {
        let Some(state) = self.observations.as_mut() else {
            return;
        };
        if !(state.affects(slot)
            || state.containers.contains_key(&slot)
            || state.owners.contains_key(&slot)
            || state.padding.contains_key(&slot))
        {
            return;
        }
        let state = Rc::make_mut(state);
        state.containers.remove(&slot);
        state.queries.remove(&slot);
        state.card_ports.remove(&slot);
        state.owners.remove(&slot);
        state.expansions.remove(&slot);
        state.padding.remove(&slot);
        state.readers.remove(&slot);
        state.views.remove(&slot);
    }

    fn changed_depth(
        &self,
        state: &Observations,
        slot: SlotId,
        alloc: Option<(OwnerBlock, i64, i64)>,
        local_box: Option<(OwnerBlock, i64, i64)>,
    ) -> Option<Depths> {
        let old = state.readers.get(&slot)?;
        let node = self.nodes.find(&slot_key(slot))?;
        if !node.participates {
            return None;
        }
        let w = i64::from(node.size.width.raw());
        let h = i64::from(node.size.height.raw());
        let mut local = [0; 5];
        let mut regions = [[0; 4]; 5];
        if let Some((owner, x, y)) = alloc {
            if old.regions.is_some() {
                regions = owner
                    .regions
                    .unwrap_or([owner.band; 5])
                    .map(|band| owner.overlap_with(band, x, y, w, h));
            }

            let gap = (i64::from(owner.size.height) - y - h).max(0);
            let keyboard = self
                .env
                .as_ref()
                .map_or(0., |env| (env.keyboard_height - env.keyboard_gap).max(0.));
            let units = owner
                .keyboard
                .unwrap_or_else(|| (f64::from(keyboard) * 64. + 0.5) as i32);
            local[4] = (i64::from(units) - gap).max(0) as i32;
        }
        if let Some((owner, x, y)) = local_box {
            local[..4].copy_from_slice(&owner.overlap(x, y, w, h));
        }
        // A scroll view consumes its owner's overlap. Its children still have
        // their own UIKit margins, already in each child's coordinate space.
        if let Some(view) = state.views.get(&slot).filter(|v| v.edges != 0) {
            if let Some(measured) = view.measured.as_deref() {
                let mut edges = view.measured_edges;
                while edges != 0 {
                    let i = edges.trailing_zeros() as usize;
                    regions[1..].as_flattened_mut()[i] = measured.as_flattened()[i];
                    edges &= edges - 1;
                }
            }
        }
        let changed = old
            .regions
            .as_deref()
            .is_some_and(|previous| *previous != regions);
        (changed || old.insets != local).then(|| Depths {
            insets: local,
            regions: if changed {
                Some(Rc::new(regions))
            } else {
                old.regions.clone()
            },
        })
    }

    pub(super) fn placed_box_offset(&self, slot: SlotId, meta: &NodeMeta) -> LayoutPoint {
        let mut pos = self.dom_offset(slot, meta);
        if let Some(e) = self
            .observations
            .as_ref()
            .and_then(|s| s.expansions.get(&slot))
        {
            pos.y = pos.y + LayoutUnit::from_raw(e.shift());
        }
        pos
    }

    async fn allocation<'a>(
        &self,
        observations: &'a Observations,
        slot: SlotId,
        cache: &mut AllocationCache<'a>,
        slices: &LayoutCheckpoints,
    ) -> (Option<(OwnerBlock, i64, i64)>, PaddingPath) {
        let mut id = slot;
        let mut path = PaddingPath::default();
        let (mut x, mut y) = (0, 0);
        let mut acc = loop {
            if id != slot {
                if let Some(&known) = cache.ancestors.get(&id) {
                    break known;
                }
                slices.charge().await;
            }
            let Some(meta) = self.nodes.find(&slot_key(id)) else {
                break None;
            };
            if id != slot && matches!(meta.interior.as_deref(), Some(LayoutInterior::Scroll(_))) {
                if cache.cache_ancestors {
                    cache.ancestors.insert(id, None);
                }
                break None;
            }
            if id != slot {
                if let Some(edges) = meta.style.safe_area_reservation() {
                    path.push([x, y], meta.size.width.raw(), meta.size.height.raw(), edges);
                }
            }
            let off = self.placed_box_offset(id, meta);
            x += i64::from(off.x.raw());
            y += i64::from(off.y.raw());
            cache.chain.push((id, off));
            if let Some(owner) = observations.owners.get(&id) {
                break Some((Some(owner), 0i64, 0i64));
            }
            let Some(parent) = meta.parent.filter(|_| !meta.kind.is_top_layer()) else {
                break Some((None, 0, 0));
            };
            id = parent;
        };
        while let Some((node, off)) = cache.chain.pop() {
            acc = acc.map(|(owner, x, y)| {
                (
                    owner,
                    x + i64::from(off.x.raw()),
                    y + i64::from(off.y.raw()),
                )
            });
            if node != slot {
                slices.charge().await;
                if cache.cache_ancestors && path.is_empty() {
                    cache.ancestors.insert(node, acc);
                }
            }
        }
        let Some((owner, x, y)) = acc else {
            return (None, path);
        };
        let owner = owner.copied().unwrap_or_else(|| OwnerBlock {
            size: self.viewport_space,
            band: self.safe_area,
            cover: true,
            regions: observations
                .readers
                .get(&slot)
                .filter(|r| r.regions.is_some())
                .and_then(|_| self.env.as_ref()?.regions.units()),
            ..OwnerBlock::default()
        });
        (Some((owner, x, y)), path)
    }

    pub(super) async fn refresh_observations(
        &mut self,
        slices: &LayoutCheckpoints,
        dirty_emit: &mut Vec<SlotId>,
        released: &mut BTreeMap<SlotId, u8>,
        _last_pass: bool,
    ) -> Result<bool, CoreFault> {
        let Some(state) = self.observations.as_ref().filter(|s| {
            !s.expansions.is_empty() || !s.readers.is_empty() || !s.card_ports.is_empty()
        }) else {
            return Ok(false);
        };
        let mut changed = Vec::new();
        let mut cache = AllocationCache::default();
        cache.cache_ancestors =
            state.expansions.len() + state.readers.len() + state.card_ports.len() > 1;
        for (&id, &old) in &state.expansions {
            slices.charge().await;
            let (alloc, path) = self.allocation(state, id, &mut cache, slices).await;
            let local = path.resolve(alloc);
            let mut new = self.expansion_at(state, id, old, local)?;
            // If crediting padding moves the edge clear and releasing it
            // restores contact, keep that padding in flow. The retry belongs
            // to this flush only. Preserve the decision while contact lasts.
            if old.by != new.by || old.whole != 0 {
                for i in 0..4 {
                    let bit = 1 << i;
                    if new.by[i] > 0 {
                        new.whole |=
                            bit & (old.whole | released.get(&id).copied().unwrap_or_default());
                    } else if old.by[i] > 0 {
                        *released.entry(id).or_default() |= bit;
                    }
                }
            }
            let depth = self.changed_depth(state, id, alloc, local);
            if old != new || depth.is_some() {
                changed.push((id, Some(new), depth));
            }
        }
        for &id in state.readers.keys() {
            slices.charge().await;
            if !state.expansions.contains_key(&id) {
                let (alloc, path) = self.allocation(state, id, &mut cache, slices).await;
                if let Some(depth) = self.changed_depth(state, id, alloc, path.resolve(alloc)) {
                    changed.push((id, None, Some(depth)));
                }
            }
        }
        let mut margins = Vec::new();
        for (&port, &old) in &state.card_ports {
            slices.charge().await;
            let mut next = [0; 2];
            if let (Some((owner, x, _)), _) = self.allocation(state, port, &mut cache, slices).await
            {
                if let (Some([left, right]), Some(floor)) =
                    (owner.minimum_margins, owner.grouped_card_floor)
                {
                    let width = self.nodes.find(&slot_key(port)).unwrap().size.width.raw();
                    let end = i64::from(owner.size.width) - x - i64::from(width);
                    let credit =
                        |gap: i64, side: i32| gap.clamp(0, i64::from((side - floor).max(0))) as i32;
                    next = [credit(x, left), credit(end, right)];
                }
            }
            if old != next {
                margins.push((port, next));
            }
        }
        drop(cache);
        let mut dirty = !margins.is_empty();
        if dirty {
            Rc::make_mut(self.observations.as_mut().unwrap())
                .card_ports
                .extend(margins);
            self.refresh_queries(slices).await?;
        }
        for (id, expansion, depth) in changed {
            slices.charge().await;
            let state = Rc::make_mut(self.observations.as_mut().unwrap());
            if let Some(new) = expansion {
                let old = state.expansions.insert(id, new).unwrap();
                // An aligned box moves after flex sizing. Recheck observations
                // in its subtree without invalidating the solver's sizes.
                if old.shift() != new.shift() {
                    dirty_emit.push(id);
                    dirty = true;
                    if depth.is_none() {
                        continue;
                    }
                }
            }
            // Only report an edge the reader actually consumed. Wrapping can
            // change its right overlap even when only the top drove its width.
            let _depths = depth.and_then(|new| {
                let after = new.insets;
                let old = state.readers.insert(id, new)?;
                _last_pass.then_some((old.insets, after))
            });
            exact_core::layout_diagnostics! { self.inset_changes.reads = 0; }
            if self.restyle_slot(id)? {
                dirty = true;
                exact_core::layout_diagnostics! {
                    if let Some((before, after)) = _depths {
                        for edge in 0..before.len() {
                            let read = self.inset_changes.reads & (1 << edge) != 0;
                            if read && before[edge] != after[edge] {
                                self.inset_changes.changes.push(
                                    (id, edge, before[edge], after[edge])
                                );
                            }
                        }
                    }
                }
            }
        }
        Ok(dirty)
    }
}

#[derive(Clone, Copy, Default, PartialEq)]
pub(super) struct Expansion {
    policy: u16,
    by: [i32; 4],
    whole: u8,
    basis: Option<LayoutUnit>,
    main: Option<usize>,
    stretch: bool,
}

impl Expansion {
    fn shift(self) -> i32 {
        if self.policy & 32 != 0 {
            self.by[2]
        } else {
            0
        }
    }
}
impl CoreLayoutDriver {
    pub(super) fn observe_expansion(&mut self, id: SlotId, policy: u16) -> Option<Expansion> {
        let old = self
            .observations
            .as_ref()
            .and_then(|s| s.expansions.get(&id));
        if old.map_or(0, |e| e.policy) == policy {
            return old.copied();
        }
        let state = Rc::make_mut(self.observations.get_or_insert_with(Default::default));
        if policy == 0 {
            state.expansions.remove(&id);
            return None;
        }
        let entry = Expansion {
            policy,
            ..Default::default()
        };
        state.expansions.insert(id, entry);
        Some(entry)
    }

    // Measure from the margin edge, which stays in flow even as the border
    // reaches into the band. Use the nearest reservation, including a box inside a scroll view.
    fn expansion_at(
        &self,
        state: &Observations,
        id: SlotId,
        old: Expansion,
        alloc: Option<(OwnerBlock, i64, i64)>,
    ) -> Result<Expansion, CoreFault> {
        let mut result = Expansion {
            policy: old.policy,
            ..Default::default()
        };
        let Some(meta) = self.nodes.find(&slot_key(id)) else {
            return Ok(result);
        };
        if !meta.participates || state.owners.contains_key(&id) {
            return Ok(result);
        }
        let Some((owner, x, y)) = alloc.filter(|(o, _, _)| o.reserved != 0) else {
            return Ok(result);
        };
        let Some(key) = meta.key else {
            return Ok(result);
        };
        let tree = self.job.tree();
        let y = y - i64::from(old.shift());
        let basis = self.job.accepted_fragment(key).and_then(|fragment| {
            let arena = self.job.arena();
            let space = arena.with(fragment, |f| f.key.0);
            arena.space(space).percent_basis[0]
        });
        let margins = resolve_lengths(tree.style(key).margin, [basis; 4], tree.calc_table())
            .map_err(|_| CoreFault::OutOfBounds)?;
        let gaps = owner.gaps(
            x,
            y,
            i64::from(meta.size.width.raw()),
            i64::from(meta.size.height.raw()),
        );
        let across = [i64::from(owner.size.width), i64::from(owner.size.height)];
        result.by = core::array::from_fn(|i| {
            let span = across[i % 2];
            if gaps[(i + 1) % 4] >= span || gaps[(i + 3) % 4] >= span {
                return 0;
            }
            let by = tree
                .style(key)
                .flex_outset
                .as_ref()
                .map_or(0, |e| e.by[i].raw());
            let gap = gaps[i] + i64::from(by) - i64::from(margins[i].unwrap_or_default().raw());
            if gap <= 0
                || gap > i64::from(owner.reserved_depth(i, 0))
                || (old.policy & 32 != 0 && i != 2)
            {
                return 0;
            }
            (gap as i32 - owner.reserved_depth(i, old.policy)).max(0)
        });
        if result.by != [0; 4] && old.policy & 32 == 0 {
            result.basis = basis;
            if let Some(parent) = meta
                .parent
                .and_then(|p| self.key_of(p))
                .map(|p| tree.style(p))
            {
                if parent.display == Display::Flex {
                    let main = usize::from(matches!(
                        parent.flex_direction,
                        FlexDirection::Column | FlexDirection::ColumnReverse
                    ));
                    result.main = Some(main);
                    result.stretch = tree.style(key).cross_alignment(parent, 1 - main).1;
                }
            }
        }
        Ok(result)
    }

    pub(super) fn expand_box(
        &mut self,
        style: &mut BoxStyle,
        authored: &ComputedStyle,
        expansion: Expansion,
    ) -> Result<(), CoreFault> {
        let by = expansion.by;
        if by == [0; 4] || expansion.policy & 32 != 0 {
            return Ok(());
        }
        if expansion.main.is_some() && style.position != Position::Absolute {
            style.flex_outset = Some(Box::new(FlexOutset {
                by: by.map(LayoutUnit::from_raw),
                fixed: LayoutUnit::ZERO,
            }));
        } else {
            for (i, amount) in by.into_iter().enumerate() {
                let delta = LayoutUnit::from_raw(-amount);
                let margin = style.margin[i];
                style.margin[i] = self.job.add_length(margin, delta, LayoutUnit::MIN);
            }
        }
        for (axis, indices) in [[3, 1], [0, 2]].into_iter().enumerate() {
            let size = style.size[axis];
            let full = by[indices[0]] + by[indices[1]];
            if full == 0 {
                continue;
            }
            let border = style.box_sizing == BoxSizing::BorderBox;
            let main = expansion.main == Some(axis) && style.position != Position::Absolute;
            let based = main && !style.flex_basis.is_auto_or_intrinsic();
            let mut fixed = full;
            let mut uncovered = 0;
            for i in indices {
                let raw_px = |len, table: &CalcTable| -> Result<i32, CoreFault> {
                    Ok(resolve_length(len, expansion.basis, table)
                        .map_err(|_| CoreFault::OutOfBounds)?
                        .unwrap_or_default()
                        .raw()
                        .max(0))
                };
                let credit = raw_px(style.padding[i], self.job.tree().calc_table())?;
                // Only padding gained from this extension has already
                // reduced the original border-box shrink weight.
                if main && border && credit > 0 && by[i] > 0 {
                    if let exact_core::style_ir::StyleValue::Math(id) = authored.padding[i] {
                        let original = self
                            .resolve_before_extension(
                                (id, 0.),
                                false,
                                LengthValue::Px(0.),
                                None,
                                by,
                            )?
                            .0;
                        let previous = raw_px(original, self.job.tree().calc_table())?;
                        fixed -= (credit - previous).clamp(0, by[i]);
                    }
                }
                uncovered += if expansion.whole & (1 << i) != 0 {
                    by[i]
                } else {
                    (by[i] - credit).max(0)
                };
            }
            // Definite border-box constraints include padding even when the
            // preferred size is automatic. Only content lengths get credit.
            let extra = LayoutUnit::from_raw(if border { full } else { uncovered });
            for length in [
                &mut style.size[axis],
                &mut style.min_size[axis],
                &mut style.max_size[axis],
            ] {
                if !length.is_auto_or_intrinsic() {
                    *length = self.job.add_length(*length, extra, LayoutUnit::ZERO);
                }
            }
            if main && (based || !size.is_auto_or_intrinsic()) {
                if let Some(outset) = &mut style.flex_outset {
                    outset.fixed = LayoutUnit::from_raw(if border { fixed } else { uncovered });
                }
                if based && border {
                    let basis = style.flex_basis;
                    style.flex_basis = self.job.add_length(basis, extra, LayoutUnit::ZERO);
                }
            } else if size.is_auto_or_intrinsic() && uncovered > 0 {
                let extra = LayoutUnit::from_raw(uncovered);
                // Stretch already fills the released space. In an intrinsic
                // direction reserve the unused part after the content.
                let end = indices[1];
                let intrinsic = if style.position == Position::Absolute {
                    indices.iter().any(|&i| style.inset[i] == LengthValue::Auto)
                } else {
                    expansion
                        .main
                        .map_or(axis == 1, |_| main || !expansion.stretch)
                };
                if intrinsic {
                    let padding = style.padding[end];
                    style.padding[end] = self.job.add_length(padding, extra, LayoutUnit::ZERO);
                }
            }
        }
        Ok(())
    }
}
