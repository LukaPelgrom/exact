//! CoreEngine-backed companion image/vector scene publisher for Apple image archives.
use exact_apple_session::CoreEngine;
use exact_apple_session::{let_or_return, return_if};
use exact_engine_api::*;
use exact_image_api::ImageSize;
use exact_scene as scene;
use std::collections::BTreeMap;

/// Thin wrapper around `exact_scene_images::Producer` exposing `snapshot()`.
pub struct ImageProducer {
    inner: scene::Producer,
    generation: u32,
    pub(super) taken: bool,
}

impl ImageProducer {
    pub fn new(session: u64) -> Result<Self, String> {
        Ok(Self {
            inner: scene::Producer::new(session, 1)?,
            generation: 1,
            taken: false,
        })
    }

    pub fn snapshot(&self) -> &scene::Snapshot {
        self.inner.snapshot()
    }
}

/// Companion image/vector publisher synchronized with [`CoreEngine`].
pub struct CoreImageScene {
    pub producer: ImageProducer,
    inner_flight: Option<Acknowledgement>,
    inner_shown: Option<(u64, u64)>,
    accessible: bool,
    applied_sizes: BTreeMap<u32, (f32, f32)>,
}

impl CoreImageScene {
    pub fn new(session: u64) -> Result<Self, String> {
        Ok(Self {
            producer: ImageProducer::new(session)?,
            inner_flight: None,
            inner_shown: None,
            accessible: false,
            applied_sizes: BTreeMap::new(),
        })
    }

    #[cfg(test)]
    pub fn applied_size(&self, node: u32) -> Option<(f32, f32)> {
        self.applied_sizes.get(&node).copied()
    }

    fn session(&self) -> u64 {
        self.producer.inner.session()
    }

    // Unlike input observations, commands belong only to an accepted image frame.
    pub(super) fn command_receipt(&self, mut ack: Acknowledgement) -> Option<Acknowledgement> {
        let h = self.producer.snapshot().header;
        if self.producer.taken
            || !self.producer.inner.based()
            || ack != Acknowledgement::new(h.session, h.revision, h.generation)
        {
            return None;
        }
        ack.revision = self.inner_revision(ack.revision)?;
        Some(ack)
    }

    pub(super) fn inner_revision(&self, outer: u64) -> Option<u64> {
        self.inner_shown
            .filter(|&(shown_outer, _)| shown_outer == outer)
            .map(|(_, inner)| inner)
            .or_else(|| {
                self.inner_flight
                    .filter(|_| self.producer.snapshot().header.revision == outer)
                    .map(|ack| ack.revision)
            })
    }

    pub fn take(&mut self, engine: &mut CoreEngine) -> Result<Option<scene::Revision>, String> {
        self.take_with_access(engine, false)
    }

    pub fn project_live(&self, engine: &CoreEngine) -> Result<Option<scene::Tables>, String> {
        let_or_return!(Some(core_tables) = engine.project_tables()? => Ok(None));
        let (images, vectors) = engine.image_and_vector_rows()?;
        let tables = exact_core_scene::project_image_tables!(core_tables, scene);
        Ok(Some(with_image_rows(tables, images, &vectors, true)))
    }

    pub fn take_with_access(
        &mut self,
        engine: &mut CoreEngine,
        accessible: bool,
    ) -> Result<Option<scene::Revision>, String> {
        self.take_inner(engine, accessible, false)
    }

    #[cfg(feature = "reports")]
    pub fn take_paired_with_access(
        &mut self,
        engine: &mut CoreEngine,
        accessible: bool,
    ) -> Result<Option<scene::Revision>, String> {
        self.take_inner(engine, accessible, true)
    }

    fn take_inner(
        &mut self,
        engine: &mut CoreEngine,
        accessible: bool,
        paired: bool,
    ) -> Result<Option<scene::Revision>, String> {
        return_if!(self.producer.taken => Ok(None));
        let (delta, image_edits) = engine.take_image_update()?;
        let inner = delta.as_ref().map(|rev| {
            let h = rev.header;
            Acknowledgement::new(h.session, h.revision, h.generation)
        });
        if let Some(ack) = inner {
            if self.producer.generation != ack.generation {
                self.producer.inner = scene::Producer::new(ack.session, ack.generation)?;
                self.producer.generation = ack.generation;
            }
        } else if self.producer.snapshot().header.revision != 0 {
            return Ok(None);
        }
        let direct = match delta {
            Some(delta) if !image_edits && self.accessible == accessible => {
                self.publish_nodes(engine, &delta)?
            }
            _ => None,
        };
        let (next, list_parents) = if let Some(revision) = direct {
            (Some(revision), Vec::new())
        } else {
            let Some((core_tables, (images, vectors), list_parents)) =
                engine.project_companion_snapshot()?
            else {
                return Ok(None);
            };
            let tables = exact_core_scene::project_image_tables!(core_tables, scene, borrow);
            let tables = with_image_rows(tables, images, &vectors, accessible);
            (self.producer.inner.walked(tables)?, list_parents)
        };
        #[allow(unused_mut)]
        let mut rev = match next {
            Some(rev) => rev,
            #[cfg(exact_native)]
            None if engine.has_in_flight_commands() => self.producer.inner.effect_revision()?,
            None => {
                if let Some(ack) = inner {
                    let _ = engine.acknowledge(ack);
                    self.inner_shown =
                        Some((self.producer.snapshot().header.revision, ack.revision));
                }
                return Ok(None);
            }
        };
        #[cfg(feature = "reports")]
        if paired && rev.header.whole == 0 && !rev.removals.is_empty() && !list_parents.is_empty() {
            if let Some(held) = self.producer.inner.acknowledged_tables() {
                rev.replaces =
                    scene::row_pairs::collect_from_revision(held, &rev, &list_parents, None);
            }
        }
        #[cfg(not(feature = "reports"))]
        let _ = (paired, list_parents);
        self.inner_flight = inner;
        self.producer.taken = true;
        self.accessible = accessible;
        Ok(Some(rev))
    }

    /// A node-only edit can reuse every side row. Verify the core and image bases
    /// still agree on placement before publishing against the image revision.
    fn publish_nodes(
        &mut self,
        engine: &CoreEngine,
        delta: &exact_core_scene::Revision,
    ) -> Result<Option<scene::Revision>, String> {
        use exact_core_scene::{Header, Table};
        let producer = &mut self.producer.inner;
        let_or_return!(Some(held) = producer.acknowledged_tables() => Ok(None));
        if delta.header.whole != 0
            || delta.header.tables != Header::table_bit(Table::Node as u32)
            || !delta.removals.is_empty()
            || self.inner_shown != Some((producer.snapshot().header.revision, delta.header.base))
            || delta.children.get(..delta.header.roots as usize) != Some(held.roots.as_slice())
        {
            return Ok(None);
        }
        let mut edits = Vec::with_capacity(delta.nodes.len());
        for row in &delta.nodes {
            let_or_return!(Some((index, core)) = engine.companion_item(row.node) => Ok(None));
            let_or_return!(Some(old) = held.items.get(index) => Ok(None));
            if old.node.key() != row.key()
                || core.node.key() != row.key()
                || old.children != core.children
            {
                return Ok(None);
            }
            let item = exact_core_scene::project_image_tables!(@item core.clone(), scene);
            return_if!(old.node.kind != item.node.kind => Ok(None));
            if old.node != item.node {
                edits.push((index, item));
            }
        }
        let roots = held.roots.clone();
        let rows: Vec<_> = edits.iter().map(|(_, item)| item).collect();
        producer.publish_delta_in_place(
            &roots,
            &rows,
            &scene::Sides::default(),
            Vec::new(),
            |_, _| {},
            |tables| {
                for (index, item) in &edits {
                    tables.items[*index].node = item.node;
                }
            },
        )
    }

    fn check_flight(&self, a: Acknowledgement) -> Result<(), Verdict> {
        return_if!(a.session != self.session() => Err(Verdict::WrongSession));
        let h = self.producer.snapshot().header;
        let generation = self
            .inner_flight
            .map_or(h.generation, |inner| inner.generation);
        let current = self.producer.taken && a.revision == h.revision && a.generation == generation;
        return_if!(!current => Err(Verdict::OutOfOrder));
        Ok(())
    }

    fn acknowledge_with<T: Default>(
        &mut self,
        a: Acknowledgement,
        apply: impl FnOnce(Acknowledgement) -> Result<T, Verdict>,
    ) -> Result<T, Verdict> {
        self.check_flight(a)?;
        let scene_ack = scene::Acknowledgement::new(a.session, a.revision, a.generation);
        self.producer
            .inner
            .acknowledge(&scene_ack)
            .map_err(|_| Verdict::OutOfOrder)?;
        let value = if let Some(inner) = self.inner_flight {
            let value = apply(inner)?;
            self.inner_shown = Some((a.revision, inner.revision));
            self.inner_flight = None;
            value
        } else {
            T::default()
        };
        self.producer.taken = false;
        Ok(value)
    }

    pub fn acknowledge(&mut self, engine: &mut CoreEngine, a: Acknowledgement) -> Verdict {
        self.acknowledge_with(a, |inner| match engine.acknowledge(inner) {
            Verdict::Accepted => Ok(()),
            other => Err(other),
        })
        .err()
        .unwrap_or(Verdict::Accepted)
    }

    #[cfg(exact_native)]
    pub fn acknowledge_dialogs(
        &mut self,
        engine: &mut CoreEngine,
        a: Acknowledgement,
    ) -> Result<Vec<DialogCommand>, Verdict> {
        self.acknowledge_with(a, |inner| engine.acknowledge_dialogs(inner))
    }

    #[cfg(exact_native)]
    pub fn set_presented_dialogs(&mut self, engine: &mut CoreEngine, open: &[Node]) {
        engine.set_presented_dialogs(open);
    }

    pub fn refuse(&mut self, engine: &mut CoreEngine, a: Acknowledgement) -> Verdict {
        if let Err(v) = self.check_flight(a) {
            return v;
        }
        if let Some(inner) = self.inner_flight {
            let v = engine.refuse(inner);
            return_if!(v != Verdict::Accepted => v);
            self.inner_flight = None;
        }
        self.producer.inner.refused();
        self.producer.taken = false;
        Verdict::Accepted
    }

    pub fn sizes<const SEED: u8>(
        &mut self,
        engine: &mut CoreEngine,
        sizes: &[ImageSize],
    ) -> Verdict {
        return_if!(sizes.is_empty() => Verdict::Idle);
        let header = self.producer.snapshot().header;
        return_if!(sizes.iter().any(|s| s.session != header.session) => Verdict::WrongSession);
        let verdict =
            engine.image_sizes_for_scene(header.session, header.revision, header.generation, sizes);
        if verdict == Verdict::Accepted {
            for size in sizes {
                if size.source.is_empty() {
                    self.applied_sizes.remove(&size.node);
                } else {
                    self.applied_sizes
                        .insert(size.node, (size.width, size.height));
                }
            }
        }
        verdict
    }

    pub fn dispatch_shown(
        &self,
        engine: &mut CoreEngine,
        shown: ShownIdentity,
        target: exact_core_scene::Target,
        event: Event,
        #[cfg(exact_native)] secure: bool,
    ) -> Verdict {
        return_if!(shown.construction.session != self.session() => Verdict::WrongSession);
        let held = scene::Target::new(target.revision, target.node, target.generation);
        let live_ok = self.producer.snapshot().resolve(&held).is_ok()
            && engine.node_generation(target.node) == Some(target.generation);
        #[cfg(exact_native)]
        let use_shown = secure
            || matches!(
                event,
                Event::Native { .. } | Event::Submit { .. } | Event::Observed { .. }
            );
        #[cfg(not(exact_native))]
        let use_shown = matches!(event, Event::Observed { .. });
        if !use_shown {
            return engine.dispatch_published_shown(shown, target, event, |_, _| live_ok);
        }
        let_or_return!(Some(inner_rev) = self.inner_revision(target.revision) => Verdict::Dropped);
        #[cfg(exact_native)]
        let mut event = event;
        #[cfg(exact_native)]
        if let Event::Native { target: input, .. } | Event::Submit { target: input } = &mut event {
            if *input != target {
                return Verdict::Dropped;
            }
            input.revision = inner_rev;
        }
        #[cfg(exact_native)]
        let input: ShownInput = match event {
            Event::Text { node, text } => ShownInput::text(node, text, secure),
            Event::Native {
                target: inner_target,
                kind: exact_core_scene::NativeEvent::Key,
                value,
                ..
            } => ShownInput::key(inner_target, value, secure),
            other => ShownInput::from(other),
        };
        #[cfg(not(exact_native))]
        let input = ShownInput::from(event);
        let posted = engine.post_shown(shown, inner_rev, target.generation, input);
        return_if!(posted != Verdict::Queued => posted);
        engine.run()
    }

    #[cfg(any(feature = "reports", test))]
    pub fn scroll_target<const ALLOW_OLD: bool>(
        &self,
        engine: &CoreEngine,
        t: exact_core_scene::Target,
    ) -> Result<bool, String> {
        let shown = self.producer.snapshot();
        // UIKit may flush a callback from the acknowledged frame before confirming its replacement.
        let pending_base =
            self.producer.taken && t.revision != 0 && t.revision == shown.header.base;
        if !(t.revision == shown.header.revision
            || pending_base
            || ALLOW_OLD && t.revision != 0 && t.revision < shown.header.revision)
            || shown.inert(t.node)
            || !shown.item(t.node).is_some_and(|item| {
                item.node.generation == t.generation && item.node.flags & scene::flag::SCROLLS != 0
            })
        {
            return Ok(false);
        }
        return_if!(ALLOW_OLD => Ok(true));
        return_if!(!engine.image_scroll_visible(t.node, t.generation) => Ok(false));
        // Image and core revisions can advance independently. Match the displayed
        // image frame to the core rows that produced it, including during a take.
        if engine.current_image_frame().is_some_and(|core| {
            core.session == shown.header.session
                && core.generation == shown.header.generation
                && self.inner_revision(shown.header.revision) == Some(core.revision)
        }) {
            return Ok(true);
        }
        let_or_return!(Some(core_tables) = engine.project_tables()? => Ok(false));
        // Earlier actions in this flush can change an unrelated label. Check
        // the scroller and its rows in preorder without rebuilding image tables.
        let mut items = core_tables
            .items
            .iter()
            .skip_while(|item| item.node.node != t.node);
        let mut remaining = 1;
        while remaining != 0 {
            let_or_return!(Some(item) = items.next() => Ok(false));
            let_or_return!(Some(presented) = shown.item(item.node.node) => Ok(false));
            if item.node.generation != presented.node.generation
                || item.children != presented.children
                || item.node.width != presented.node.width
                || item.node.height != presented.node.height
                || core_tables
                    .sides
                    .scroll_extents
                    .get(&u64::from(item.node.node))
                    .map(|(r, _)| (r.width, r.height))
                    != shown
                        .row::<scene::ScrollExtent>(item.node.node)
                        .map(|(r, _)| (r.width, r.height))
            {
                return Ok(false);
            }
            remaining = remaining - 1 + item.children.len();
        }
        Ok(true)
    }
}

impl exact_apple_session::LifecyclePublisher<CoreEngine> for CoreImageScene {
    type Publication = scene::Revision;
    const SCOPED_INPUT: bool = false;

    fn run(&mut self, engine: &mut CoreEngine) -> Verdict {
        engine.run()
    }

    fn take(&mut self, engine: &mut CoreEngine) -> Result<Option<Self::Publication>, String> {
        self.take_with_access(engine, false)
    }

    fn acknowledge(&mut self, engine: &mut CoreEngine, shown: Acknowledgement) -> Verdict {
        CoreImageScene::acknowledge(self, engine, shown)
    }

    fn refuse(&mut self, engine: &mut CoreEngine, shown: Acknowledgement) -> Verdict {
        CoreImageScene::refuse(self, engine, shown)
    }
}

fn with_image_rows(
    mut tables: scene::Tables,
    images: Vec<exact_apple_session::ImageNodeRow>,
    vectors: &[exact_apple_session::VectorNodeRow],
    accessible: bool,
) -> scene::Tables {
    let sides = &mut tables.sides;
    if !accessible {
        for (authored, _) in sides.roles.values_mut() {
            authored.state = 0;
            authored.value = 0;
        }
    }
    let mut image_flags: Vec<_> = images.iter().map(|r| (r.node, r.lazy)).collect();
    image_flags.sort_unstable_by_key(|&(node, _)| node);
    for item in &mut tables.items {
        let node = &mut item.node;
        if let Ok(idx) = image_flags.binary_search_by_key(&node.node, |&(id, _)| id) {
            node.kind = scene::Kind::Image as u32;
            node.flags |= scene::Kind::Image.flags();
            if image_flags[idx].1 {
                node.flags |= scene::flag::IMAGELAZY;
            }
        }
    }
    for row in images {
        sides.images.insert(
            u64::from(row.node),
            (scene::ImageSource::new(row.node, row.kind), row.source),
        );
        if let Some(style) = scene::ImageStyle::for_image(
            row.node,
            row.fit,
            row.extend,
            row.tint,
            if row.kind == 2 {
                row.tint_role.unwrap_or(0).into()
            } else {
                0
            },
            row.symbol_rendering,
            row.palette.as_deref().unwrap_or_default(),
        ) {
            sides
                .imagery
                .insert(u64::from(row.node), (style, String::new()));
        }
    }
    #[cfg(exact_vectors)]
    for row in vectors {
        // Keep the parsed path from the same core revision as the projected paint.
        let path = sides
            .vectors
            .remove(&u64::from(row.node))
            .map(|(_, path)| path)
            .unwrap_or_default();
        sides.vectors.insert(
            u64::from(row.node),
            (
                scene::VectorPaint::new(
                    row.node,
                    row.site,
                    row.current.0,
                    row.current.1,
                    row.current.2,
                    row.fill.0,
                    row.fill.1,
                    row.fill.2,
                    row.stroke.0,
                    row.stroke.1,
                    row.stroke.2,
                    f32::from_bits(row.metrics[0]),
                    f32::from_bits(row.metrics[1]),
                    f32::from_bits(row.metrics[2]),
                ),
                path,
            ),
        );
    }
    #[cfg(not(exact_vectors))]
    let _ = vectors;
    tables
}

#[cfg(test)]
#[path = "scene_bridge_tests.rs"]
mod tests;

#[cfg(all(test, feature = "reports"))]
mod row_pairs_tests {
    use super::*;

    struct Fixed;
    impl Platform for Fixed {
        fn measure(&self, text: &str, size: f32, _: f32) -> Metrics {
            Metrics::new((text.len() as f32) * (size / 2.), size, size * 0.75)
        }
    }

    #[test]
    fn only_paired_scroll_deltas_replace_image_rows() {
        let cards = include_str!("../../tool/tests/list/row_recycle/cards.contract");
        let plan = contract::compile(cards).unwrap().encode();
        let viewport = Viewport {
            width: 390.,
            height: 844.,
            font: 17.,
        };
        let mut engine =
            exact_apple_session::core_engine(&plan, 77, Box::new(Fixed), viewport).unwrap();
        assert_eq!(engine.open("/").unwrap(), "/");
        let mut companion = CoreImageScene::new(77).unwrap();
        let mut revision = companion
            .take_paired_with_access(&mut engine, false)
            .unwrap()
            .unwrap();
        assert_eq!(revision.header.whole, 1);
        assert!(revision.replaces.is_empty());
        let list = revision
            .nodes
            .iter()
            .find(|n| n.flags & scene::flag::SCROLLS != 0)
            .unwrap()
            .node;

        // Exercise offset-only reports and the native range of 100 rows in a 96-point port.
        let maximum = 100. * 32. - 96.;
        for (offset, paired) in [(640., true), (1280., false), (1920., true), (2560., false)] {
            let h = revision.header;
            let ack = Acknowledgement::new(h.session, h.revision, h.generation);
            assert_eq!(companion.acknowledge(&mut engine, ack), Verdict::Accepted);
            let node = companion.producer.snapshot().item(list).unwrap().node;
            let target = exact_core_scene::Target::new(h.revision, list, node.generation);
            let (mut record, mut value) =
                scroll_observation(h.session, h.generation, target, offset, maximum, false);
            if offset <= 1280. {
                value = offset.to_string().into_bytes();
                record.value_count = value.len() as u32;
            }
            assert_eq!(
                engine.post(Event::Observed { record, value }),
                Verdict::Queued
            );
            assert_eq!(engine.run(), Verdict::Accepted);
            revision = if paired {
                companion.take_paired_with_access(&mut engine, false)
            } else {
                companion.take_with_access(&mut engine, false)
            }
            .unwrap()
            .expect("image scroll delta");
            assert_eq!(revision.header.whole, 0);
            assert!(revision
                .nodes
                .iter()
                .any(|n| n.kind == scene::Kind::Image as u32));
            assert_eq!(!revision.replaces.is_empty(), paired, "scroll at {offset}");
        }
    }
}
