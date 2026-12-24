//! Revision publication (`walk_native`, `delta`) and receipt acknowledgement (`settle`).

use super::publication::Projection;
use super::*;
use exact_core::SlotId;

#[cfg(exact_native)]
pub(super) fn scroll_binding(
    reader: &exact_core::scene_delta::ReaderProjection,
    bar: Option<&exact_scene::Chrome>,
) -> (Option<bool>, Option<SlotId>) {
    let scroll = bar
        .filter(|b| b.scroll != 0)
        .and_then(|b| reader.resolve(b.scroll));
    (bar.and_then(crate::native::content_scroll_bar), scroll)
}

impl<const DATA: bool, const EDITS: bool, const ROUTES: bool, const SELECT: u32>
    CoreEngine<DATA, EDITS, ROUTES, SELECT>
where
    Self: DataPath,
{
    /// Enable or disable opt-in virtualized list row replacement pairs (`LLP 1251.000`).
    #[cfg(not(target_os = "android"))]
    pub fn set_row_pairs(&mut self, config: Option<RowPairConfig>) {
        if const { SELECT & exact_core_plan::WINDOWS != 0 } {
            self.view.row_pairs = config;
        }
    }

    #[cfg(not(target_os = "android"))]
    pub(super) fn virtualized_list_node_ids_with(
        &self,
        numbers: &exact_core::scene_names::NodeNumbers,
    ) -> Vec<u32> {
        if const { SELECT & exact_core_plan::WINDOWS == 0 } {
            return Vec::new();
        }
        self.session
            .iter()
            .flat_map(Session::virtualized_list_slots)
            .filter_map(|slot| numbers.held(slot))
            .collect()
    }

    #[cfg(not(target_os = "android"))]
    fn attach_row_pairs(
        &self,
        next: Option<&mut Revision>,
        numbers: &exact_core::scene_names::NodeNumbers,
    ) {
        if const { SELECT & exact_core_plan::WINDOWS == 0 } {
            return;
        }
        let (Some(config), Some(rev)) = (self.view.row_pairs, next) else {
            return;
        };
        if rev.header.whole != 0 || rev.removals.is_empty() {
            return;
        }
        // Only the projection's own tables share its row positions.
        let held = self.view.last.as_ref().map(|p| (&p.tables, Some(&p.rows)));
        #[cfg(exact_native)]
        let held = self
            .view
            .scene
            .acknowledged_tables()
            .map(|t| (t, None))
            .or(held);
        if let Some((tables, rows)) = held {
            let lists = self.virtualized_list_node_ids_with(numbers);
            if !lists.is_empty() {
                rev.replaces = (config.collect)(tables, rows, &self.view.numbers, &lists, rev);
            }
        }
    }

    pub(super) fn settle(&mut self, shown: Acknowledgement, present: bool) -> Verdict {
        if shown.session != self.view.scene.session() {
            return Verdict::WrongSession;
        }
        if shown.generation != self.view.generation {
            return Verdict::StaleGeneration;
        }
        let Some(session) = &mut self.session else {
            return Verdict::OutOfOrder;
        };
        let result = session.settle_receipt(&mut self.view.status, shown.revision, present);
        if result.is_err() {
            return Verdict::OutOfOrder;
        }
        if !present {
            self.view.scene.refused();
            #[cfg(exact_native)]
            if self.view.sites.submit || (self.receiver.captured && self.view.sites.native_views) {
                self.receiver.refused.push(shown.revision);
            }
            #[cfg(all(exact_native, not(exact_core_no_std)))]
            state::take_commands(&mut self.view.dialogs.in_flight, shown);
            #[cfg(not(exact_core_no_std))]
            if const { SELECT & exact_core_plan::HOST_COMMANDS != 0 } {
                state::take_commands(&mut self.window.in_flight_host_commands, shown);
            }
        } else if self.view.scene.acknowledge(&shown).is_err() {
            return Verdict::OutOfOrder;
        }
        #[cfg(not(exact_native))]
        let released = 1;
        #[cfg(exact_native)]
        let released = core::mem::replace(&mut self.view.held.0, self.view.held.1);
        session
            .core()
            .table_work()
            .count(|c| c.acknowledgement_visits += released);
        Verdict::Accepted
    }

    /// Force a whole scene revision through the regular publication path when a wrapper
    /// (such as `CoreDrawing::refuse_canvas`) needs a full resync after a non-scene refusal.
    #[cfg(all(exact_canvas_draw, feature = "canvas-draw", not(exact_core_no_std)))]
    pub(super) fn take_whole_revision(&mut self) -> Result<Option<Revision>, String> {
        if self.session.is_none() || self.view.status.in_flight() {
            return Ok(None);
        }
        // Reset the producer/publisher base so the next publication emits a `whole == 1`
        // revision with all current native chrome, dialogs, and composition overlays intact.
        self.view.scene.refused();
        #[cfg(exact_native)]
        {
            self.walk_native(false)
        }
        #[cfg(not(exact_native))]
        {
            let next = self.delta(false)?;
            self.freeze_revision(next.as_ref())?;
            Ok(next)
        }
    }

    #[cfg(exact_native)]
    fn finish_native_delta(&mut self, next: Option<Revision>) -> Result<Option<Revision>, String> {
        if next.is_some() {
            // Direct deltas leave their tables with the projection.
            self.view.held.1 = 0;
        }
        let next = self.with_dialog_commands(next);
        self.freeze_revision(next.as_ref())?;
        Ok(next)
    }

    #[cfg(exact_native)]
    fn with_dialog_commands(&mut self, next: Option<Revision>) -> Option<Revision> {
        // A close must see the dialog kind and node numbers from the same walk.
        #[cfg(not(exact_core_no_std))]
        self.resolve_dialog_commands();
        #[cfg(not(exact_core_no_std))]
        let next = match next {
            Some(rev) => Some(rev),
            None if self.has_pending_dialog_commands() => self.view.scene.effect_revision().ok(),
            None => None,
        };
        #[cfg(not(exact_core_no_std))]
        self.bind_dialog_revision(next.as_ref());
        next
    }

    /// A revision built from the pending delta's rows (in place or structurally, updating
    /// the kept native chrome and dialogs beside the projection), or from a whole projection
    /// where only a walk can publish it, then compared against the producer's tables.
    #[cfg(exact_native)]
    pub(super) fn walk_native(&mut self, allowed: bool) -> Result<Option<Revision>, String> {
        self.walk_navigation(allowed, false)
    }

    #[cfg(exact_native)]
    fn walk_navigation(&mut self, allowed: bool, retry: bool) -> Result<Option<Revision>, String> {
        let allowed = self.view.delta_allowed(
            allowed,
            #[cfg(test)]
            self.tests.seed,
        );
        let session = self.session.as_ref().expect("a booted session");
        let core = &session.style_reader();
        #[cfg(exact_positions)]
        let allowed = if let Some((base, next)) = core.pending_positions() {
            let direct =
                allowed && !self.receiver.needs_text_comparison() && !self.view.status.routed();
            if let (Some(next), Some(last)) = (next.filter(|_| direct), &mut self.view.last) {
                let scene = &mut self.view.scene;
                let first = next.first + 1;
                if let Some(r) =
                    scene.publish_positions(&mut last.tables, first, &base.values, &next.values)?
                {
                    return self.finish_native_delta(Some(r));
                }
            }
            false
        } else {
            allowed
        };
        let sites = &self.view.sites;
        let entries = &self.view.entries;
        // A snap delta reads each edit, projects it and may check its paint
        // inputs. Walk once when those visits would cover the retained tree.
        let based = allowed
            && self.view.last.as_ref().is_some_and(|last| {
                let visits = 2 + usize::from(sites.stacking);
                !sites.snap
                    || visits * (core.pending_edit_count() as usize) < last.tables.items.len()
            });
        let (mut change, structural, stacking) =
            self.view
                .pending_projection::<EDITS>(core, &self.view.numbers, based);
        let direct = based
            && self.view.scene.based()
            && (!structural || !sites.scene_wide())
            && !self.receiver.needs_text_comparison();
        #[cfg(exact_host_appkit)]
        let history = sites.history_policy || entries.history.is_some();
        // A structural change can replace a guard without touching the root.
        #[cfg(exact_host_appkit)]
        let direct = direct && !history;
        if direct && !structural {
            if let (Some(change), Some(last)) = (change.as_mut(), &mut self.view.last) {
                let original = change.updated.len();
                let scene = self.view.scene.snapshot();
                let numbers = &self.view.numbers;
                let native = (scene, &entries.pushed);
                let staged = sites.update_in_place(
                    core,
                    numbers,
                    last,
                    &mut change.updated,
                    EDITS,
                    native,
                )?;
                if let Some(mut staged) = staged {
                    let stacking_updates = core::mem::take(&mut staged.stacking_updates);
                    let next = self.view.scene.publish_projected_delta(
                        last,
                        staged,
                        |change| {
                            (
                                change.items.iter().map(|(_, item)| item).collect(),
                                core::mem::take(&mut change.rows),
                                core::mem::take(&mut change.removals),
                            )
                        },
                        |_, _| {},
                        |last, staged, rows, removals| {
                            staged.install(last, rows, removals);
                            Ok(())
                        },
                    )?;
                    // A display change can leave the scene identical and skip installation.
                    sites.update_stacking_inputs(last, &[], stacking_updates);
                    return self.finish_native_delta(next);
                }
                // The fallback computes its own dependent rows.
                change.updated.truncate(original);
            }
        }
        // Number a staged copy on fallback walks: a refused publication leaves host numbers intact.
        let (projection, numbers) = match (change, &self.view.last, stacking) {
            (Some(change), Some(last), mut fresh_stacking) if structural => {
                let pushed = &entries.pushed;
                let plan = &sites.plan;
                let removed_slots = change.removed.clone();
                match sites.structure(core, &self.view.numbers, last, change, &entries.rows)? {
                    Some(mut built) => {
                        let scene = self.view.scene.snapshot();
                        if let Some(fresh) = fresh_stacking.take_if(|_| {
                            direct
                                && (const { SELECT & exact_core_plan::NATIVE_BAR == 0 }
                                    || !sites.navigation
                                    || built.stage_nav(last, pushed, scene))
                                && (!sites.dialogs || built.stage_menus(last, scene))
                        }) {
                            #[cfg(not(target_os = "android"))]
                            let pairs = if const { SELECT & exact_core_plan::WINDOWS != 0 } {
                                self.view.row_pairs.map(|config| {
                                    let lists =
                                        self.virtualized_list_node_ids_with(&self.view.numbers);
                                    (config.collect, lists)
                                })
                            } else {
                                None
                            };
                            // Move `numbers` without cloning so `Arc::make_mut` updates in place
                            // inside the post-validation commit closure, restoring on refusal.
                            let numbers_cell =
                                core::cell::RefCell::new(core::mem::take(&mut self.view.numbers));
                            let published = self.view.scene.publish_projected_delta(
                                self.view.last.as_mut().expect("the last projection"),
                                built,
                                |change| change.native_change(),
                                |held, rev| {
                                    #[cfg(not(target_os = "android"))]
                                    if let Some((collect, lists)) = pairs {
                                        if rev.header.whole == 0
                                            && !rev.removals.is_empty()
                                            && !lists.is_empty()
                                        {
                                            let held_numbers = numbers_cell.borrow();
                                            rev.replaces = collect(
                                                &held.tables,
                                                Some(&held.rows),
                                                &held_numbers,
                                                &lists,
                                                rev,
                                            );
                                        }
                                    }
                                    #[cfg(target_os = "android")]
                                    let _ = (held, rev);
                                },
                                |last_mut, mut built, rows, _| {
                                    built.retain_native_rows(rows);
                                    let mut numbers = numbers_cell.borrow_mut();
                                    built.install(core, &mut numbers, last_mut, pushed, plan)?;
                                    sites.update_stacking_inputs(last_mut, &removed_slots, fresh);
                                    Ok(())
                                },
                            );
                            self.view.numbers = numbers_cell.into_inner();
                            return self.finish_native_delta(published?);
                        }
                        let mut numbers = self.view.numbers.clone();
                        let mut next = last.clone();
                        core.table_work()
                            .count(|c| c.bytes_copied += last.tables.extent().1);
                        built.install(core, &mut numbers, &mut next, pushed, plan)?;
                        let tables = &mut next.tables;
                        let items = Some(tables.items.as_slice());
                        sites.publish_scene_wide(core, &numbers, items, &mut tables.sides);
                        if let Some(nav) = &next.nav {
                            sites.publish_tab_bars(&core.reader(), &numbers, tables, nav.tabbed);
                        }
                        if let Some(fresh) = fresh_stacking {
                            sites.update_stacking_inputs(&mut next, &removed_slots, fresh);
                        } else {
                            sites.restack(core, &numbers, &mut next)?;
                        }
                        (next, numbers)
                    }
                    None => self.view.project::<EDITS>(core)?,
                }
            }
            (Some(change), Some(last), _) if !structural => {
                let mut numbers = self.view.numbers.clone();
                let kept =
                    sites.check_stacking_updates(core, Some(&numbers), last, &change.updated);
                let mut next = sites.update(core, &mut numbers, last, change.updated, entries)?;
                if let Some(changed) = kept {
                    sites.update_stacking_inputs(&mut next, &[], changed);
                } else {
                    sites.restack(core, &numbers, &mut next)?;
                }
                (next, numbers)
            }
            _ => self.view.project::<EDITS>(core)?,
        };
        #[cfg(any(exact_host_appkit, exact_invokers))]
        let mut projection = projection;
        // A staged delta reads the held invocations. Rebuilding a dialog
        // can change the guard even if its button did not change.
        #[cfg(exact_invokers)]
        if sites.back_guards
            && sites.modal_back
            && self.view.last.as_ref().is_some_and(|last| {
                last.tables.sides.invocations != projection.tables.sides.invocations
            })
        {
            let sides = &mut projection.tables.sides;
            sites.apply_back_guards(
                core,
                |n| numbers.id(n),
                &sides.invocations,
                &mut sides.entries,
            );
        }
        #[cfg(exact_host_appkit)]
        if history {
            self.publish_history(&mut projection.tables, &numbers);
        }
        let session = self.session.as_mut().expect("a booted session");
        if SELECT & exact_core_plan::NATIVE_BAR != 0 && self.view.sites.navigation {
            let reader = session.reader();
            let sides = &projection.tables.sides;
            // The projection has already resolved each scroll selector within its visit.
            let bars = sides.entries.values().filter_map(|(entry, _)| {
                let slot = numbers.resolve(&reader, entry.node)?;
                let bar = sides.chrome.get(&u64::from(entry.node)).map(|(bar, _)| bar);
                let (transparent, scroll) = scroll_binding(&reader, bar);
                Some((slot, transparent, scroll))
            });
            let next_covered: alloc::collections::BTreeSet<exact_core::SlotId> = sides
                .covered
                .keys()
                .filter_map(|&node| numbers.resolve(&reader, node as u32))
                .collect();
            let prior = &self.view.covered_headers;
            let (leaving, entering) = if *prior == next_covered {
                (Vec::new(), Vec::new())
            } else {
                (
                    prior.difference(&next_covered).copied().collect(),
                    next_covered.difference(prior).copied().collect(),
                )
            };
            if session
                .set_navigation_coverage(&leaving, &entering, bars)
                .map_err(|error| format!("navigation coverage: {error:?}"))?
            {
                self.view.covered_headers = next_covered;
                if retry {
                    return Err("navigation coverage did not settle".into());
                }
                drop(projection);
                return self.walk_navigation(allowed, true);
            }
        }
        let core = session.core();
        // A live design edit can discard the projection while the acknowledged
        // scene stays on screen. Recover that base only when the cache is gone.
        if self.view.last.is_none()
            && self.view.scene.based()
            && self.view.scene.acknowledged_tables().is_none()
        {
            let restored = self.view.scene.snapshot().tables();
            core.table_work().count(|c| {
                let (entries, bytes) = restored.extent();
                self.view.held.0 = entries;
                c.bytes_copied += bytes;
            });
            self.view.scene.restore_acknowledged_tables(restored);
        }
        let mut tables = alloc::borrow::Cow::Borrowed(&projection.tables);
        #[cfg(all(test, debug_assertions))]
        if self.tests.seed == Seed::RevisitComposition {
            self.receiver.hold_text(&mut tables, &numbers, session);
        }
        let retired = self.receiver.hold_text(&mut tables, &numbers, session);
        let overlay = matches!(tables, alloc::borrow::Cow::Owned(_));
        let base = self.view.last.as_ref().map(|last| &last.tables);
        let (entries, bytes) = projection.tables.extent();
        core.table_work().count(|c| {
            c.bytes_copied += bytes * (1 + u64::from(overlay));
            let held = if self.view.scene.based() && self.view.scene.acknowledged_tables().is_none()
            {
                base.map_or(0, |tables| tables.extent().0)
            } else {
                self.view.held.0
            };
            c.entries_compared += entries + held;
        });
        self.view.held.1 = if overlay { entries } else { 0 };
        #[allow(unused_mut)]
        let mut next = self.view.scene.walk_projection(base, tables)?;
        if next.is_none() {
            self.view.held.0 = self.view.held.1;
            #[cfg(exact_positions)]
            session.settle_positions();
        }
        #[cfg(not(target_os = "android"))]
        self.attach_row_pairs(next.as_mut(), &numbers);
        self.view.numbers = numbers;
        self.view.last = Some(projection);
        let next = self.with_dialog_commands(next);
        self.freeze_revision(next.as_ref())?;
        self.receiver.retire(retired);
        #[cfg(all(exact_native, exact_host_appkit))]
        self.retire_swipe();
        Ok(next)
    }

    pub(super) fn freeze_revision(&mut self, next: Option<&Revision>) -> Result<(), String> {
        // A new projection can replace boxes read earlier at the same live epoch.
        self.view.forget_frames();
        let session = self.session.as_mut().expect("a booted session");
        session
            .taken(&mut self.view.status, next.map(|r| r.header.revision))
            .map_err(|e| format!("freeze published core epoch: {e:?}"))?;
        if ROUTES || cfg!(exact_native) {
            self.view.covered.forget();
        }
        #[cfg(exact_positions)]
        if next.is_some_and(|r| !r.nodes.is_empty()) {
            session.mount_positions(self.view.scene.snapshot());
        }
        // Release bulk pending record pools and idle scratch pages while the take still pays for
        // the size of this revision.
        if EDITS && next.is_some() {
            session.release_records();
        }
        #[cfg(not(exact_core_no_std))]
        if let Some(revision) = next {
            #[cfg(exact_selection_events)]
            session.forget_selection_frame();
            self.retire_image_sizes(revision);
        }
        #[cfg(not(exact_core_no_std))]
        if const { SELECT & exact_core_plan::HOST_COMMANDS != 0 } {
            self.resolve_host_commands();
            if let Some(rev) = next {
                let h = rev.header;
                let ack = exact_scene::Acknowledgement::new(h.session, h.revision, h.generation);
                let cmds = core::mem::take(&mut self.window.resolved_host_commands);
                if !cmds.is_empty() {
                    self.window.in_flight_host_commands = Some((ack, cmds));
                }
            }
        }
        Ok(())
    }

    /// A revision built from the pending delta's rows: from the rows it updates when it only
    /// updates rows in place, from its records and child lists when it creates, removes or
    /// moves nodes or the route changes, and from a diff of the whole projection where only
    /// a walk can publish it.
    #[cfg(not(exact_native))]
    pub(super) fn delta(&mut self, allowed: bool) -> Result<Option<Revision>, String> {
        let allowed = self.view.delta_allowed(
            allowed,
            #[cfg(test)]
            self.tests.seed,
        );
        let session = self.session.as_ref().expect("a booted session");
        let core = &session.style_reader();
        let based = allowed && self.view.scene.based() && self.view.last.is_some();
        let (change, structural, stacking) =
            self.view
                .pending_projection::<EDITS>(core, &self.view.numbers, based);
        let (change, last) = match (change, &self.view.last, stacking) {
            (Some(change), Some(last), Some(fresh_stacking)) if structural => {
                let removed_slots = change.removed.clone();
                let rows = &self.view.entries.rows;
                let built =
                    (self.view.sites).structure(core, &self.view.numbers, last, change, rows)?;
                (
                    None,
                    built.map(|b| (b, last, removed_slots, fresh_stacking)),
                )
            }
            (change, _, _) => (change, None),
        };
        if let Some((mut built, last, removed_slots, fresh_stacking)) = last {
            #[allow(unused_mut)]
            let mut change = built.change();
            #[cfg(test)]
            if self.tests.seed == Seed::Unordered {
                change.items.reverse();
            }
            #[allow(unused_mut)]
            let mut next = self.view.scene.change(&last.tables.roots, change)?;
            #[cfg(not(target_os = "android"))]
            self.attach_row_pairs(next.as_mut(), &self.view.numbers);
            #[cfg(test)]
            let held = (self.tests.check.is_some())
                .then(|| (last.tables.clone(), self.view.numbers.clone()));
            let last = self.view.last.as_mut().expect("the last projection");
            built.install(core, &mut self.view.numbers, last)?;
            self.view
                .sites
                .update_stacking_inputs(last, &removed_slots, fresh_stacking);
            #[cfg(test)]
            if let Some((held, before)) = held {
                let updated = self.view.last.as_ref().unwrap().tables.clone();
                self.compare_publication(&held, before, next.as_ref(), &updated);
            }
            return Ok(next);
        }
        let updates = change.filter(|_| !structural).map(|c| c.updated);
        if let (Some(mut updates), Some(last)) = (updates, &self.view.last) {
            #[cfg(test)]
            let before = self.view.numbers.clone();
            let staged = self.view.sites.update_in_place(
                core,
                &self.view.numbers,
                last,
                &mut updates,
                EDITS,
            )?;
            if let Some(mut staged) = staged {
                #[cfg(test)]
                match self.tests.seed {
                    Seed::Unordered => staged.removals.reverse(),
                    Seed::DropRow => staged.drop_last_row(),
                    _ => {}
                }
                let rows = core::mem::take(&mut staged.rows);
                let removals = core::mem::take(&mut staged.removals);
                let removals_copy = removals.clone();
                let change = publisher::Change {
                    items: staged.items.iter().map(|(_, item)| item).collect(),
                    rows: rows.clone(),
                    removals,
                };
                let next = self.view.scene.change(&last.tables.roots, change)?;
                #[cfg(test)]
                let held =
                    (self.tests.check.is_some()).then(|| (last.tables.clone(), before.clone()));
                let last = self.view.last.as_mut().expect("the last projection");
                let stacking_updates = core::mem::take(&mut staged.stacking_updates);
                staged.install(last, rows, &removals_copy);
                self.view
                    .sites
                    .update_stacking_inputs(last, &[], stacking_updates);
                #[cfg(test)]
                if let Some((held, before)) = held {
                    let updated = self.view.last.as_ref().unwrap().tables.clone();
                    self.compare_publication(&held, before, next.as_ref(), &updated);
                }
                return Ok(next);
            }
        }
        // Number a staged copy: a refused publication leaves the host numbers.
        let (projection, numbers) = self.view.project::<EDITS>(core)?;
        let (entries, _) = projection.tables.extent();
        let held = self.view.last.as_ref().map(|l| &l.tables);
        core.table_work().count(|c| {
            c.entries_compared += entries + held.map_or(0, |t| t.extent().0);
            c.whole_projections += u64::from(self.view.scene.based() && held.is_some());
        });
        #[allow(unused_mut)]
        let mut next = self.view.scene.make(held, &projection.tables)?;
        #[cfg(not(target_os = "android"))]
        self.attach_row_pairs(next.as_mut(), &numbers);
        self.view.numbers = numbers;
        self.view.last = Some(projection);
        Ok(next)
    }
}

impl<const SELECT: u32> publication::Sites<SELECT> {
    pub(super) fn update_stacking_inputs(
        &self,
        projection: &mut Projection,
        removed: &[SlotId],
        created: Vec<(SlotId, crate::stacking::Inputs)>,
    ) {
        if removed.is_empty() && created.is_empty() {
            return;
        }
        if projection.stacking_inputs.is_none() && !created.is_empty() {
            projection.stacking_inputs = Some(alloc::rc::Rc::new(crate::stacking::Retained::new(
                &self.stacking_written,
            )));
        }
        if let Some(rc) = &mut projection.stacking_inputs {
            let map = alloc::rc::Rc::make_mut(rc);
            for id in removed {
                map.remove(id);
            }
            for (id, inputs) in created {
                map.insert(id, inputs);
            }
            if map.is_empty() {
                projection.stacking_inputs = None;
            }
        }
    }

    /// A new stacking context can change ranks outside the edited subtree.
    /// Recompute ranks from the staged projection in tree order. Its host
    /// records and side tables already reflect the pending delta.
    #[cfg(exact_native)]
    fn restack(
        &self,
        core: &exact_core_plan::paint::Reader<'_>,
        numbers: &exact_core::scene_names::NodeNumbers,
        next: &mut publication::Projection,
    ) -> Result<(), String> {
        let reader = core.reader();
        let mut order = stacking::Stacking::with_capacity(next.tables.items.len());
        let mut retained = stacking::Retained::new(&self.stacking_written);
        for item in &next.tables.items {
            let node = item.node.node;
            let id = numbers.id(node).ok_or("missing stacking node")?;
            let row = reader.get(id).ok_or("missing stacking row")?;
            let (kind, site) = self.site(core, id).ok_or("missing mounted site")?;
            let inputs = Self::stacking_inputs(core, &row, kind, site);
            if stacking::can_change(&self.plan, site) {
                retained.insert(id, inputs);
            }
            order.visit(inputs);
        }
        let compared = order.publish(&mut next.tables);
        core.table_work().count(|c| c.entries_compared += compared);
        next.stacking_inputs = (!retained.is_empty()).then(|| alloc::rc::Rc::new(retained));
        Ok(())
    }
}
