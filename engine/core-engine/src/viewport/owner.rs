use super::*;
use exact_engine_api::{
    ControllerMargins, ScrollMeasurement, SegmentRect, SheetGeometry, WindowFrames,
};

const NO_BANDS: NativeReport<'static> = NativeReport::chain(&[]);

impl<const DATA: bool, const EDITS: bool, const ROUTES: bool, const SELECT: u32>
    CoreEngine<DATA, EDITS, ROUTES, SELECT>
where
    Self: DataPath,
{
    /// Requested UIKit view measurements. Bit zero selects layout regions,
    /// bit one selects the readable content guide. Bits two through five
    /// restrict regions to the requested families when nonzero.
    pub fn next_view_geometry(&self, cursor: &mut usize) -> Option<(ContentOwnerId, u8)> {
        if self.view.status.in_flight() || self.view.status.recovering() {
            return None;
        }
        let session = self.session.as_ref()?;
        let snapshot = self.view.scene.snapshot();
        while let Some((slot, fields)) = session.next_view_target(cursor) {
            let Some(node) = self.view.numbers.held(slot) else {
                continue;
            };
            let Some(item) = snapshot.item(node) else {
                continue;
            };
            let generation = item.node.generation;
            if session.shown_target(&self.view.numbers, node, generation) == Some(slot) {
                return Some((ContentOwnerId { node, generation }, fields));
            }
        }
        None
    }

    pub fn update_view_geometry(
        &mut self,
        revision: u64,
        owner: ContentOwnerId,
        regions: exact_engine_api::LayoutRegions,
        guide: Option<SafeAreaInsets>,
    ) -> Verdict {
        let bands = regions.units();
        if regions.present && bands.is_none() {
            return Verdict::AppRefused;
        }
        let guide = if let Some(g) = guide {
            let Some(edges) = LayoutEnv::edges_units(inset_edges(g)) else {
                return Verdict::AppRefused;
            };
            Some(edges)
        } else {
            None
        };
        self.report_geometry(revision, owner, 0, |session, slot| {
            session.set_view_geometry(slot, owner.generation, bands, guide)
        })
    }

    /// Return only mounted scroll ports requested by a geometry reader.
    pub fn next_scroll_geometry(&self, cursor: &mut usize) -> Option<(ContentOwnerId, u8)> {
        self.next_acknowledged_scroll_geometry(cursor)
            .map(|(id, fields, _)| (id, fields))
    }

    pub fn next_acknowledged_scroll_geometry(
        &self,
        cursor: &mut usize,
    ) -> Option<(ContentOwnerId, u8, Option<ScrollMeasurement>)> {
        if self.view.status.in_flight() || self.view.status.recovering() {
            return None;
        }
        self.next_projected_scroll_geometry(cursor)
    }

    /// The worker pins these identities to its outgoing frame. Reports still
    /// require the matching revision to have been acknowledged.
    pub fn next_projected_scroll_geometry(
        &self,
        cursor: &mut usize,
    ) -> Option<(ContentOwnerId, u8, Option<ScrollMeasurement>)> {
        if !DATA {
            return None;
        }
        let session = self.session.as_ref()?;
        let snapshot = self.view.scene.snapshot();
        while let Some((slot, fields, measured)) = session.next_scroll_target(cursor) {
            let Some(node) = self.view.numbers.held(slot) else {
                continue;
            };
            let Some(item) = snapshot.item(node) else {
                continue;
            };
            let generation = item.node.generation;
            if item.node.flags & exact_scene::flag::SCROLLS != 0
                && session.shown_target(&self.view.numbers, node, generation) == Some(slot)
            {
                let prior = measured.filter(|(stamp, _)| *stamp == generation).map(
                    |(_, [edges, frame, content])| {
                        let rect = |[x, y, w, h]: [f32; 4]| SegmentRect::new(x, y, w, h);
                        ScrollMeasurement {
                            adjusted: insets(edges),
                            frame: rect(frame),
                            content: rect(content),
                        }
                    },
                );
                return Some((ContentOwnerId { node, generation }, fields, prior));
            }
        }
        None
    }

    /// Observe one native layout without changing the port's policy or position.
    pub fn update_scroll_geometry(
        &mut self,
        revision: u64,
        owner: ContentOwnerId,
        sample: Option<ScrollMeasurement>,
    ) -> Verdict {
        if !DATA {
            return Verdict::Idle;
        }
        let values = if let Some(sample) = sample {
            let edges = inset_edges(sample.adjusted);
            if !edges.into_iter().all(f32::is_finite)
                || !sample.frame.is_valid()
                || !sample.content.is_valid()
            {
                return Verdict::AppRefused;
            }
            let rect = |r: SegmentRect| [r.x, r.y, r.width, r.height];
            Some([edges, rect(sample.frame), rect(sample.content)])
        } else {
            None
        };
        self.report_geometry(
            revision,
            owner,
            exact_scene::flag::SCROLLS,
            |session, slot| session.set_scroll_geometry(slot, owner.generation, values),
        )
    }

    fn report_geometry(
        &mut self,
        revision: u64,
        owner: ContentOwnerId,
        flags: u32,
        apply: impl FnOnce(&mut exact_core_plan::Session<DATA, SELECT>, exact_core::SlotId) -> bool,
    ) -> Verdict {
        if revision == 0 || self.view.status.in_flight() || self.view.status.recovering() {
            return Verdict::Idle;
        }
        let snapshot = self.view.scene.snapshot();
        if revision != snapshot.header.revision
            || !snapshot.item(owner.node).is_some_and(|item| {
                item.node.flags & flags == flags && item.node.generation == owner.generation
            })
        {
            return Verdict::StaleGeneration;
        }
        let Some(session) = self.session.as_mut() else {
            return Verdict::Idle;
        };
        let Some(slot) = session.shown_target(&self.view.numbers, owner.node, owner.generation)
        else {
            return Verdict::StaleGeneration;
        };
        if !apply(session, slot) {
            return Verdict::Idle;
        }
        self.view.status.changed(false);
        Verdict::Accepted
    }

    /// Supply a mounted route's allocation, or withdraw it to resume projected sizing.
    pub fn update_owner(&mut self, owner: ContentOwnerId, report: Option<OwnerSample>) -> Verdict {
        #[cfg(exact_host_appkit)]
        let report = report.map(|mut sample| {
            sample.safe_area = window::clearance(sample.safe_area);
            sample
        });
        self.report_owner(owner, report, None, None, None, NO_BANDS)
    }

    /// Accept a sheet's allocation and its presentation hierarchy together.
    pub fn update_sheet(
        &mut self,
        owner: ContentOwnerId,
        report: OwnerSample,
        g: SheetGeometry,
    ) -> Verdict {
        self.appkit_owner(owner, report, g, None)
    }

    /// An embedded column has a split parent and shares the document window.
    #[cfg(exact_host_appkit)]
    pub fn update_column(
        &mut self,
        owner: ContentOwnerId,
        report: OwnerSample,
        g: SheetGeometry,
        frames: WindowFrames,
    ) -> Verdict {
        self.appkit_owner(owner, report, g, Some(frames))
    }

    fn appkit_owner(
        &mut self,
        owner: ContentOwnerId,
        mut report: OwnerSample,
        g: SheetGeometry,
        column: Option<WindowFrames>,
    ) -> Verdict {
        use window::band;
        // The sheet's pane is also its content view and window root.
        let (content, root, pane, parent) = match column {
            Some(f) => (f.content, f.content_safe, g.pane_safe, 0),
            None => (g.pane, report.safe_area, report.safe_area, 1),
        };
        let mut chain = [
            band(0, g.pane, Some(pane)),
            band(parent, g.presenter, Some(g.presenter_safe)),
            band(2, g.session, Some(g.session_safe)),
            band(3, content, Some(root)),
            band(4, content, Some(root)),
            band(6, content, Some(g.content)),
            band(7, g.display, (g.has_screen == 1).then_some(g.screen)),
        ];
        if column.is_some() {
            chain[0].kinds = 8;
            chain[1].kinds = 4;
        }
        let native = NativeReport {
            auxiliary: (g.has_screen == 1 && g.reads_auxiliary).then_some(&g.auxiliary),
            ..NativeReport::chain(&chain)
        };
        if g.has_screen > 1 || !native.valid_appkit() {
            return Verdict::AppRefused;
        }
        report.safe_area = window::clearance(report.safe_area);
        let margins = column.map(|_| [0.; 2].into());
        self.report_owner(owner, Some(report), None, margins, None, native)
    }

    /// Report physical occupancy in the mounted controller's own coordinates.
    pub fn update_owner_with_keyboard(
        &mut self,
        owner: ContentOwnerId,
        report: Option<OwnerSample>,
        keyboard: f32,
    ) -> Verdict {
        self.report_owner(owner, report, Some(keyboard), None, None, NO_BANDS)
    }

    /// Install the local margin of an inset list before opening the session.
    pub fn set_grouped_card_floor(&mut self, points: f32) -> Result<(), &'static str> {
        self.host.grouped_card_floor = Some(
            exact_core::layout_seam::point_units(points)
                .map_err(|_| "invalid grouped list margin")?,
        );
        Ok(())
    }

    /// Report one controller's allocation and physical minimum margins atomically.
    pub fn update_controller(
        &mut self,
        owner: ContentOwnerId,
        report: OwnerSample,
        keyboard: Option<f32>,
        minimum: [f32; 2],
    ) -> Verdict {
        let margins = Some(minimum.into());
        self.report_owner(owner, Some(report), keyboard, margins, None, NO_BANDS)
    }

    /// Submit the measured regions with the same allocation and keyboard sample.
    pub fn update_controller_regions(
        &mut self,
        owner: ContentOwnerId,
        report: OwnerSample,
        keyboard: Option<f32>,
        minimum: [f32; 2],
        regions: exact_engine_api::LayoutRegions,
    ) -> Verdict {
        self.update_controller_chain(owner, report, keyboard, minimum, regions, &[])
    }

    /// The chain and allocation describe the same mounted controller at the same instant.
    pub fn update_controller_chain(
        &mut self,
        owner: ContentOwnerId,
        report: OwnerSample,
        keyboard: Option<f32>,
        minimum: [f32; 2],
        regions: exact_engine_api::LayoutRegions,
        chain: &[exact_core_plan::NativeBand],
    ) -> Verdict {
        let native = NativeReport::chain(chain);
        self.update_controller_native(owner, report, keyboard, minimum, regions, native)
    }

    pub fn update_controller_native(
        &mut self,
        owner: ContentOwnerId,
        report: OwnerSample,
        keyboard: Option<f32>,
        minimum: impl Into<ControllerMargins>,
        regions: exact_engine_api::LayoutRegions,
        chain: NativeReport<'_>,
    ) -> Verdict {
        if !chain.valid() {
            return Verdict::AppRefused;
        }
        let bands = regions.units();
        if regions.present && bands.is_none() {
            return Verdict::AppRefused;
        }
        self.report_owner(
            owner,
            Some(report),
            keyboard,
            Some(minimum.into()),
            bands,
            chain,
        )
    }

    fn report_owner(
        &mut self,
        owner: ContentOwnerId,
        report: Option<OwnerSample>,
        keyboard: Option<f32>,
        minimum: Option<ControllerMargins>,
        regions: Option<[[i32; 4]; 5]>,
        chain: NativeReport<'_>,
    ) -> Verdict {
        let next = if let Some(sample) = report {
            if sample.cover > 1 {
                return Verdict::AppRefused;
            }
            let Some(mut block) = exact_core_plan::OwnerBlock::from_points(
                sample.width,
                sample.height,
                inset_edges(sample.safe_area),
                sample.cover == 1,
            ) else {
                return Verdict::AppRefused;
            };
            block.regions = regions;
            if let Some(widths) = chain.bands.first().and_then(|b| b.bar_widths()) {
                block.bar = widths;
            }
            if let Some(height) = keyboard {
                if !height.is_finite() || height < 0. || height > sample.height {
                    return Verdict::AppRefused;
                }
                block.keyboard = Some((f64::from(height) * 64. + 0.5) as i32);
            }
            if let Some(margins) = minimum {
                let sides = [margins.left, margins.right];
                let Ok(top) = exact_core::layout_seam::point_units(margins.first_section_top)
                else {
                    return Verdict::AppRefused;
                };
                block.first_section_top = top;
                if sides
                    .iter()
                    .any(|&v| !v.is_finite() || v < 0. || v > sample.width)
                {
                    return Verdict::AppRefused;
                }
                block.grouped_card_floor = self.host.grouped_card_floor;
                block.minimum_margins = Some(sides.map(|v| (f64::from(v) * 64. + 0.5) as i32));
            }
            Some(block)
        } else {
            None
        };
        let resize_content = keyboard.is_some()
            && matches!(
                self.keyboard_policy(),
                None | Some(KeyboardPolicy::ResizeContent)
            );
        self.drain();
        let Some(session) = &mut self.session else {
            return Verdict::Idle;
        };
        let Some(slot) = session.shown_target(&self.view.numbers, owner.node, owner.generation)
        else {
            return Verdict::AppRefused;
        };
        let reader = session.reader();
        let Some(row) = reader.get(slot) else {
            return Verdict::AppRefused;
        };
        let snapshot = self.view.scene.snapshot();
        let mounted = row
            .properties
            .string(exact_core::scene_delta::StringProperty::NavigationKey)
            .is_some();
        #[cfg(exact_native)]
        let dialog = snapshot
            .row::<exact_scene::Dialog>(owner.node)
            .is_some_and(|(row, _)| matches!(row.kind, 1 | 3));
        #[cfg(not(exact_native))]
        let dialog = false;
        #[cfg(exact_native)]
        let mounted = mounted
            || dialog
            || (next.is_none() && session.has_content_owner(slot))
            || crate::carried::controller_child(snapshot, owner.node);
        if !mounted || row.layout.and_then(|l| l.parent).is_none() {
            return Verdict::AppRefused;
        }
        let epoch = reader.epoch();
        let modal_route = self.view.owner_modal_route(
            &snapshot,
            owner.node,
            #[cfg(all(test, not(exact_native)))]
            &self.tests.entries_read,
        );
        // A transparent bar releases only the top edge of a bound scroller.
        #[cfg(exact_native)]
        let binding = crate::publish::scroll_binding(
            &reader,
            minimum
                .and_then(|_| snapshot.row::<exact_scene::Chrome>(owner.node))
                .map(|(bar, _)| bar),
        );
        #[cfg(not(exact_native))]
        let binding = (None, None);
        let Ok(changed) =
            session.update_owner(slot, next, modal_route, resize_content, binding, dialog)
        else {
            return Verdict::CommitRefused;
        };
        let chain_changed = session.reads_native_chain() && session.set_native_chain(slot, chain);
        if chain_changed
            || (changed && (session.reader().epoch() != epoch || session.reads_geometry()))
        {
            self.view.status.changed(false);
            Verdict::Accepted
        } else {
            Verdict::Idle
        }
    }
}
