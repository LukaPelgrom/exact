//! Host-reported image natural sizes and read-only image/vector row snapshots on [`CoreEngine`].
#![cfg(not(exact_core_no_std))]

use super::*;
use exact_image_api::ImageSize;

/// Snapshot row for a mounted `Image` node (`ImageSource` + optional `ImageStyle` + colour role).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImageNodeRow {
    pub node: u32,
    pub kind: u32,
    pub source: String,
    pub fit: u32,
    pub extend: u32,
    pub tint: Option<[u32; 2]>,
    pub tint_role: Option<u8>,
    pub symbol_rendering: u32,
    pub palette: Option<exact_core_plan::paint::Palette>,
    pub lazy: bool,
    pub observes_result: bool,
}

/// Snapshot row for a mounted `Svg` / `SvgPart` node (`VectorPaint`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VectorNodeRow {
    pub node: u32,
    pub site: u32,
    pub current: (u32, u32, u32),
    pub fill: (u32, u32, u32),
    pub stroke: (u32, u32, u32),
    #[cfg(exact_vectors)]
    pub metrics: [u32; 3],
}

type ImageRows = (Vec<ImageNodeRow>, Vec<VectorNodeRow>);
#[cfg(not(target_os = "android"))]
type CompanionFrame<'a> = (&'a exact_scene::Tables, ImageRows, Vec<u32>);

fn image_site((k, s): &(exact_scene::Kind, exact_core_plan::Site)) -> bool {
    s.node_type == NodeType::Image as u8
        || matches!(k, exact_scene::Kind::Svg | exact_scene::Kind::SvgPart)
}

impl<const DATA: bool, const EDITS: bool, const ROUTES: bool, const SELECT: u32>
    CoreEngine<DATA, EDITS, ROUTES, SELECT>
where
    Self: DataPath,
{
    /// Resolve the picture and list through the live scene before reading ahead.
    pub fn next_image_sources(&self, list: u32, image: u32, forward: bool) -> Option<Vec<&str>> {
        let session = self.session.as_ref()?;
        let reader = session.reader();
        let list = self.view.numbers.resolve(&reader, list)?;
        let image = self.view.numbers.resolve(&reader, image)?;
        session.next_image_sources(list, image, forward)
    }

    // A bundled document belongs to a plan declaration. List instances can share the
    // bytes, but only a live instance can authorize a load or change its layout.
    fn webview_target(&self, session: u64, target: Target) -> Option<(exact_core::SlotId, u32)> {
        if self.view.scene.session() != session {
            return None;
        }
        let slot = self.displayed(target, |scene, t| {
            t.revision > 0
                && t.revision <= scene.header.revision
                && scene
                    .item(t.node)
                    .is_some_and(|item| item.node.generation == t.generation)
        })?;
        let (_, site) = self.view.sites.site(self.session.as_ref()?.core(), slot)?;
        (site.node_type == NodeType::WebView as u8).then_some((slot, site.declaration + 1))
    }

    /// Only the initial local load can request a document. Zero denotes cancellation on the wire.
    pub fn webview_policy(&self, session: u64, target: Target) -> Option<u32> {
        self.webview_target(session, target)
            .map(|(_, resource)| resource)
    }

    /// Resolve only the reader rows in this revision. Copy new source bytes on the
    /// owner thread so a delayed measurement can still name the exact document.
    #[cfg(any(exact_native, feature = "document-reader"))]
    pub fn webview_grant(&self, node: u32) -> Option<(Target, u32, alloc::sync::Arc<str>)> {
        let (session, target) = {
            let scene = self.view.scene.snapshot();
            let target = Target::new(
                scene.header.revision,
                node,
                scene.item(node)?.node.generation,
            );
            (scene.header.session, target)
        };
        #[cfg(exact_native)]
        {
            let document = self.webview_policy(session, target)?;
            let scene = self.view.scene.snapshot();
            let (_, source) = scene.row::<exact_scene::WebViewSource>(node)?;
            Some((target, document, source.as_str().into()))
        }
        #[cfg(not(exact_native))]
        {
            // An in-process reader has no native scene column. Only copy
            // the source after the current revision has been projected.
            if self.view.status.dirty() {
                return None;
            }
            let (slot, document) = self.webview_target(session, target)?;
            Some((target, document, self.document_source(slot)?.into()))
        }
    }

    #[cfg(any(exact_native, feature = "document-reader"))]
    fn document_source(&self, slot: exact_core::SlotId) -> Option<alloc::string::String> {
        use exact_core::scene_delta::columns::Value;
        let reader = self.session.as_ref()?.reader();
        let row = reader.get(slot)?;
        let columns = row.properties.carried()?;
        let Value::Str(current) = columns.get(PropId::Src as u16)? else {
            return None;
        };
        current.try_string().ok()
    }

    /// The owner may already have replaced the body at the same node and width.
    #[cfg(any(exact_native, feature = "document-reader"))]
    pub fn webview_size_for_source(
        &mut self,
        session: u64,
        target: Target,
        resource: u32,
        source: &str,
        width: f32,
        height: f32,
    ) -> bool {
        self.webview_source_matches(session, target, source)
            && self.webview_size(session, target, resource, width, height)
    }

    #[cfg(feature = "document-reader")]
    fn webview_current(&self, session: u64, target: Target, resource: u32, source: &str) -> bool {
        self.webview_target(session, target)
            .is_some_and(|(slot, current)| {
                resource == current && self.document_source(slot).as_deref() == Some(source)
            })
    }

    /// Report the first measured load of this mount while its source is still current.
    #[cfg(feature = "document-reader")]
    pub fn webview_loaded(
        &mut self,
        session: u64,
        target: Target,
        resource: u32,
        source: &str,
    ) -> Result<(), String> {
        if self.webview_current(session, target, resource, source) {
            self.companion_event(target.node, exact_plan::EventKind::Load, None)?;
        }
        Ok(())
    }

    /// Deliver a string from the worker's current first-party page (LLP 1231.000 D30).
    #[cfg(feature = "document-reader")]
    pub fn webview_message(
        &mut self,
        session: u64,
        target: Target,
        resource: u32,
        source: &str,
        message: &str,
    ) -> Result<(), String> {
        if message.len() <= 4096 && self.webview_current(session, target, resource, source) {
            self.companion_event(
                target.node,
                exact_plan::EventKind::Message,
                Some(exact_plan::Value::str(message)),
            )?;
        }
        Ok(())
    }

    /// A shown document can still be delivering events while its replacement is pending.
    #[cfg(any(exact_native, feature = "document-reader"))]
    pub fn webview_source_matches(&self, session: u64, target: Target, source: &str) -> bool {
        let Some((slot, _)) = self.webview_target(session, target) else {
            return false;
        };
        self.document_source(slot).as_deref() == Some(source)
    }

    /// Accept an isolated height observation at the width of this frame (LLP 1253.002 D3).
    pub fn webview_size(
        &mut self,
        session: u64,
        target: Target,
        resource: u32,
        width: f32,
        height: f32,
    ) -> bool {
        let Some((slot, current)) = self.webview_target(session, target) else {
            return false;
        };
        if current != resource
            || !width.is_finite()
            || !height.is_finite()
            || width <= 0.
            || height <= 0.
            || self
                .view
                .scene
                .snapshot()
                .item(target.node)
                .is_none_or(|item| item.node.width != width)
        {
            return false;
        }
        let Some(session) = self.session.as_mut() else {
            return false;
        };
        if session
            .set_intrinsic_size(slot, Some((width, height)))
            .is_err()
        {
            return false;
        }
        self.view.status.changed(false);
        true
    }

    /// Whether any currently mounted node is an `Image`.
    pub fn has_image_nodes(&self) -> bool {
        let Some(session) = self.session.as_ref() else {
            return false;
        };
        let core = session.core();
        self.mounted_slots(&session.reader()).any(|slot| {
            self.view
                .sites
                .site(core, slot)
                .is_some_and(|(_, site)| site.node_type == NodeType::Image as u8)
        })
    }

    /// Freeze image-only edits so the companion can publish a change such as a tint.
    pub fn take_image_revision(&mut self) -> Result<Option<Revision>, String> {
        self.take_image_update().map(|(revision, _)| revision)
    }

    /// Return whether an image or vector was edited, even if only another node
    /// changed in the core tables. The image publisher needs both facts from one take.
    pub fn take_image_update(&mut self) -> Result<(Option<Revision>, bool), String> {
        let mut changed = false;
        let next = self.take_revision_observing_edits(|e| {
            let core = e.session.as_ref().expect("open session").core();
            changed = core
                .pending_edit_ids()
                .any(|slot| e.view.sites.site(core, slot).filter(image_site).is_some());
        })?;
        if changed && next.is_none() {
            return Ok((Some(self.metadata_revision()?), true));
        }
        Ok((next, changed))
    }

    /// Position in the same preorder borrowed by the full image conversion.
    #[cfg(not(target_os = "android"))]
    pub fn companion_item(&self, node: u32) -> Option<(usize, &exact_scene::Item)> {
        let frame = self.current_image_projection()?;
        let index = frame.rows.index(self.view.numbers.id(node)?)?;
        let item = frame.tables.items.get(index)?;
        (item.node.node == node).then_some((index, item))
    }

    /// Non-mutating scene tables projection of the live session.
    pub fn project_tables(&self) -> Result<Option<exact_scene::Tables>, String> {
        let Some(session) = &self.session else {
            return Ok(None);
        };
        let (projection, _) = self.view.project::<EDITS>(&session.style_reader())?;
        Ok(Some(projection.tables))
    }

    /// Read the installed frame and its node numbers together after a take (LLP 1251.000).
    #[cfg(not(target_os = "android"))]
    pub fn project_companion_snapshot(&self) -> Result<Option<CompanionFrame<'_>>, String> {
        let (Some(session), Some(frame)) = (&self.session, self.current_image_projection()) else {
            return Ok(None);
        };
        let numbers = &self.view.numbers;
        let rows = self.collect_image_and_vector_rows(&session.style_reader(), numbers)?;
        let list_parents = self.virtualized_list_node_ids_with(numbers);
        Ok(Some((&frame.tables, rows, list_parents)))
    }

    /// The frame still describes the rows while only the native offset has moved.
    fn current_image_projection(&self) -> Option<&publication::Projection> {
        let frame = self.view.last.as_ref()?;
        let status = &self.view.status;
        let clean = !status.dirty() && !status.recovering();
        (clean || status.offset_only(self.session.as_ref()?.core())).then_some(frame)
    }

    pub fn current_image_frame(&self) -> Option<exact_scene::Header> {
        self.current_image_projection()?;
        Some(self.view.scene.snapshot().header)
    }

    /// Snapshot all currently mounted `Image` and `Svg`/`SvgPart` side rows for hosts that
    /// project companion image/vector tables.
    pub fn image_and_vector_rows(&self) -> Result<ImageRows, String> {
        let Some(session) = self.session.as_ref() else {
            return Ok((Vec::new(), Vec::new()));
        };
        let style_reader = session.style_reader();
        if self.current_image_projection().is_some() {
            return self.collect_image_and_vector_rows(&style_reader, &self.view.numbers);
        }
        let (_, numbers) = self.view.project::<EDITS>(&style_reader)?;
        self.collect_image_and_vector_rows(&style_reader, &numbers)
    }

    fn image_source(
        &self,
        row: &TextNode,
    ) -> Result<Option<(u32, String, Option<[u32; 2]>)>, String> {
        let resolve = exact_schema::apple_symbol_name;
        #[cfg(exact_canvas_images)]
        let resolve: fn(&str) -> &str = if self.view.sites.portable_symbols {
            |s| s
        } else {
            resolve
        };
        row.image(resolve)
            .map(|opt| opt.map(|f| (f.kind, f.source, f.tint)))
            .map_err(|e| format!("{e:?}"))
    }

    fn collect_image_and_vector_rows(
        &self,
        styles: &exact_core_plan::paint::Reader<'_>,
        numbers: &exact_core::scene_names::NodeNumbers,
    ) -> Result<ImageRows, String> {
        use exact_core_plan::paint::Tint;
        use exact_plan::EventKind::{Error, Load};

        let (mut images, mut vectors) = (Vec::new(), Vec::new());
        let reader = styles.reader();
        let sites = &self.view.sites;
        for slot in self.mounted_slots(&reader) {
            let Some((kind, site)) = sites.site(styles, slot).filter(image_site) else {
                continue;
            };
            let (Some(node), Some(row)) = (numbers.held(slot), reader.get(slot)) else {
                continue;
            };
            let size = row.layout.map_or([0.; 2], |l| {
                [l.rect.width as f32 / 64., l.rect.height as f32 / 64.]
            });
            let paint = styles.paint(site.declaration, &row, size);
            let paint = paint.as_ref();
            if site.node_type != NodeType::Image as u8 {
                let data =
                    crate::border::resolve_vector_paint(kind, site, &row, paint, styles, |p| {
                        sites.site(styles, p).map(|(_, s)| s)
                    })?;
                vectors.push(VectorNodeRow {
                    node,
                    site: data.site,
                    current: data.current,
                    fill: data.fill,
                    stroke: data.stroke,
                    #[cfg(exact_vectors)]
                    metrics: data.metrics.map(f32::to_bits),
                });
                continue;
            }
            let Some((kind, source, symbol)) = self.image_source(&row)? else {
                continue;
            };
            let tint = sites.image_paint(styles, &row, kind, symbol, paint.and_then(|p| p.tint));
            let (tint, tint_role) = match tint {
                Some(Tint::Role(id)) => ((kind != 2).then_some([0; 2]), Some(id)),
                Some(Tint::Pair(ink)) => (Some(ink), None),
                Some(Tint::Current) => {
                    let ink = row.layout.map(|l| match l.text {
                        t if t.paired_ink() => [l.color, l.dark],
                        t if t.colour() => [l.color; 2],
                        _ => [0; 2],
                    });
                    (ink, None)
                }
                None => (None, None),
            };
            let (symbol_rendering, colors) = paint.map(|p| p.symbol(kind)).unwrap_or_default();
            let observes_result = site.declaration != exact_core_plan::lists::VIEW && {
                let image = self.plan.node(exact_plan::NodesId(site.declaration));
                image
                    .handlers
                    .iter()
                    .any(|id| matches!(self.plan.handler(id).event, Load | Error))
            };
            images.push(ImageNodeRow {
                node,
                kind,
                source,
                fit: paint.map_or(0, |p| p.object_fit),
                extend: crate::carried::image_edges(&row).map_err(|e| format!("{e:?}"))?,
                tint,
                tint_role,
                symbol_rendering,
                palette: paint
                    .filter(|_| !colors.is_empty())
                    .and_then(|p| p.symbol_palette.clone()),
                lazy: crate::carried::image_is_lazy(&row.properties),
                observes_result,
            });
        }
        Ok((images, vectors))
    }

    /// A recycled row must report its dimensions even if it got the same picture.
    pub(super) fn retire_image_sizes(&mut self, revision: &Revision) {
        let sizes = &mut self.host.image_intrinsics;
        if sizes.is_empty() {
            return;
        }
        if revision.header.whole != 0 {
            let snapshot = self.view.scene.snapshot();
            sizes.retain(|&id, (generation, _)| {
                snapshot
                    .item(id)
                    .is_some_and(|row| row.node.generation == *generation)
            });
            return;
        }
        for gone in &revision.removals {
            if gone.table == exact_scene::Table::Node as u32 {
                sizes.remove(&(gone.key as u32));
            }
        }
        for node in &revision.nodes {
            if sizes
                .get(&node.node)
                .is_some_and(|(generation, _)| *generation != node.generation)
            {
                sizes.remove(&node.node);
            }
        }
    }

    /// Validate and apply a batch of host-reported natural image sizes against the shown scene.
    pub fn image_sizes(&mut self, sizes: &[ImageSize]) -> Verdict {
        let header = self.view.scene.snapshot().header;
        self.apply_image_sizes(
            header.session,
            header.revision,
            header.generation,
            sizes,
            true,
        )
    }

    /// Validate and apply host-reported natural image sizes against a companion scene header
    /// (`session`, `revision`, `generation`), skipping primary-scene revision comparison.
    pub fn image_sizes_for_scene(
        &mut self,
        session_id: u64,
        revision: u64,
        generation: u32,
        sizes: &[ImageSize],
    ) -> Verdict {
        self.apply_image_sizes(session_id, revision, generation, sizes, false)
    }

    /// Validate and apply raw `exact_scene::NaturalImageSize` rows against `snapshot`.
    #[cfg(exact_canvas_images)]
    pub fn image_sizes_raw(
        &mut self,
        snapshot: &exact_scene::Snapshot,
        sizes: &[exact_scene::NaturalImageSize],
        arena: &[u8],
    ) -> Verdict {
        let header = snapshot.header;
        if header.session != self.view.scene.session() {
            return Verdict::WrongSession;
        }
        let mut decoded = Vec::with_capacity(sizes.len());
        let mut any_stale = false;
        for size in sizes {
            if size.session != header.session {
                return Verdict::WrongSession;
            }
            let Some(source) = arena
                .get(size.source_offset as usize..)
                .and_then(|bytes| bytes.get(..size.source_count as usize))
                .and_then(|bytes| core::str::from_utf8(bytes).ok())
            else {
                return Verdict::AppRefused;
            };
            if size.revision != header.revision {
                any_stale = true;
                continue;
            }
            let shown = snapshot
                .row::<exact_scene::ImageSource>(size.node)
                .map(|(_, s)| s.as_str())
                .unwrap_or("");
            if snapshot
                .item(size.node)
                .is_none_or(|item| item.node.generation != size.generation)
                || shown != source
            {
                any_stale = true;
                continue;
            }
            decoded.push(ImageSize {
                session: size.session,
                revision: size.revision,
                node: size.node,
                generation: size.generation,
                source: source.to_owned(),
                width: size.width,
                height: size.height,
            });
        }
        if decoded.is_empty() && any_stale {
            return Verdict::Dropped;
        }
        self.apply_image_sizes(
            header.session,
            header.revision,
            header.generation,
            &decoded,
            false,
        )
    }

    fn apply_image_sizes(
        &mut self,
        scene_session: u64,
        scene_revision: u64,
        scene_generation: u32,
        sizes: &[ImageSize],
        check_primary_snapshot: bool,
    ) -> Verdict {
        if sizes.is_empty() {
            return Verdict::Idle;
        }
        if scene_session != self.view.scene.session() {
            return Verdict::WrongSession;
        }
        let mut updates: Vec<(exact_core::SlotId, u32, u32, Option<(f32, f32)>)> = Vec::new();
        let mut any_live = false;
        {
            let Some(session) = self.session.as_ref() else {
                return Verdict::Ended;
            };

            let style_reader = session.style_reader();
            let core = session.core();
            let reader = style_reader.reader();
            let snapshot = self.view.scene.snapshot();
            for size in sizes {
                if size.session != scene_session {
                    return Verdict::WrongSession;
                }
                let dimensions = match (size.width, size.height) {
                    (0., 0.) if size.source.is_empty() || self.host.native_button_sizing => None,
                    (w, h)
                        if !size.source.is_empty()
                            && w.is_finite()
                            && h.is_finite()
                            && w > 0.
                            && h > 0. =>
                    {
                        Some((w, h))
                    }
                    _ => return Verdict::AppRefused,
                };
                if scene_revision == 0 || size.revision == 0 || size.revision > scene_revision {
                    continue;
                }
                if check_primary_snapshot
                    && snapshot
                        .item(size.node)
                        .is_none_or(|item| item.node.generation != size.generation)
                {
                    continue;
                }
                let Some(slot) = self.view.numbers.resolve(&reader, size.node) else {
                    continue;
                };
                let Some(row) = reader.get(slot) else {
                    continue;
                };
                let live_gen = if const { SELECT & exact_core_plan::WINDOWS != 0 } {
                    style_reader
                        .list_generation(slot)
                        .unwrap_or(row.mount_generation)
                } else {
                    row.mount_generation
                };
                if live_gen != size.generation {
                    continue;
                }
                let is_image = self
                    .view
                    .sites
                    .site(core, slot)
                    .is_some_and(|(_, site)| site.node_type == NodeType::Image as u8);
                if !is_image {
                    continue;
                }
                let (kind, current_source, _) =
                    self.image_source(&row).ok().flatten().unwrap_or_default();
                if current_source != size.source {
                    continue;
                }
                any_live = true;
                if dimensions.is_none() {
                    let caption = kind == 2 && self.view.sites.button_caption(core, &row);
                    if !current_source.is_empty() && !caption {
                        return Verdict::AppRefused;
                    }
                    #[cfg(all(
                        exact_host_appkit,
                        any(not(exact_core_product), exact_canvas_images)
                    ))]
                    if self.host.native_button_sizing && caption {
                        // Only layout keeps the zero pair. No entry there means
                        // the cell has yet to report its first measurement.
                        if !core
                            .layout_driver()
                            .is_some_and(|d| d.button_symbol_missing(slot))
                        {
                            updates.push((slot, size.node, size.generation, Some((0., 0.))));
                        }
                        continue;
                    }
                }
                let existing = self
                    .host
                    .image_intrinsics
                    .get(&size.node)
                    .filter(|(generation, _)| *generation == size.generation)
                    .map(|(_, dimensions)| *dimensions);
                if existing != dimensions {
                    updates.push((slot, size.node, size.generation, dimensions));
                }
            }
        }
        if !any_live {
            return Verdict::Dropped;
        }
        let Some(&(_, first_node, first_gen, _)) = updates.first() else {
            return Verdict::Idle;
        };
        let Some(session) = self.session.as_mut() else {
            return Verdict::Ended;
        };
        let sizes = updates.iter().map(|&(slot, _, _, size)| (slot, size));
        if session.set_intrinsic_sizes(sizes).is_err() {
            return Verdict::AppRefused;
        }
        for &(_, node, generation, dimensions) in &updates {
            #[cfg(all(exact_host_appkit, any(not(exact_core_product), exact_canvas_images)))]
            let dimensions = dimensions.filter(|&size| size != (0., 0.));
            match dimensions {
                Some(dim) => {
                    self.host.image_intrinsics.insert(node, (generation, dim));
                }
                None => {
                    self.host.image_intrinsics.remove(&node);
                }
            }
        }
        self.view.status.changed(false);
        let natural_size_kind = exact_scene::Observed::Value as u32 + 1;
        let record = exact_scene::Observation {
            session: scene_session,
            revision: scene_revision,
            generation: scene_generation,
            node: first_node,
            node_generation: first_gen,
            kind: natural_size_kind,
            phase: exact_scene::Phase::Completed as u32,
            value_count: 0,
            ..Default::default()
        };
        self.record(
            Cause::Event(Event::Observed {
                record,
                value: Vec::new(),
            }),
            Verdict::Accepted,
            Vec::new(),
        );
        Verdict::Accepted
    }

    /// A receipt can outlive a mount or a change of source at the same node.
    pub fn terminal_image_result(
        &mut self,
        image: &ImageNodeRow,
        generation: u32,
        loaded: bool,
    ) -> Result<(), String> {
        let Some(row) = self.shown_row(image.node, generation) else {
            return Ok(());
        };

        if self
            .image_source(&row)?
            .is_none_or(|(kind, src, _)| kind != image.kind || src != image.source)
        {
            return Ok(());
        }
        if loaded {
            self.companion_event(image.node, EventKind::Load, None)
        } else {
            self.companion_event(
                image.node,
                EventKind::Error,
                Some(exact_plan::Value::str("error")),
            )
        }
    }

    /// The computed font size of `node`, in points. It sets a symbol's natural size.
    pub fn font_size(&self, node: u32) -> Option<f32> {
        let (session, slot) = self.mounted_node(node)?;
        let layout = session.reader().get(slot)?.layout?;
        Some(layout.text.size(layout.font_size))
    }

    /// Live generation of host node `node` in the current mounted session, if mounted.
    pub fn node_generation(&self, node: u32) -> Option<u32> {
        self.slot_generation(self.mounted_node(node)?.1)
    }

    /// A companion can still show the old frame after an action covers or removes a scroller.
    pub fn image_scroll_visible(&self, node: u32, generation: u32) -> bool {
        self.shown_node(node, generation)
            .is_some_and(|(_, id)| !self.covers(id, node))
    }

    /// Record one scroll resolved by a companion scene publisher that presented its target.
    pub fn image_scroll(&mut self, record: Observation, value: Vec<u8>, resolved: bool) -> Verdict {
        let mut writes = Vec::new();
        let verdict = if !resolved {
            Verdict::Dropped
        } else {
            match exact_engine_api::observation_text(record, &value) {
                Ok(text) => self.report_scroll(record, text, &mut writes),
                Err(verdict) => verdict,
            }
        };
        self.record(
            Cause::Event(Event::Observed { record, value }),
            verdict,
            writes,
        );
        verdict
    }
}
