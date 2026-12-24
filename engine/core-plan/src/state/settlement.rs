//! Prepare the graph, work and mounted scene in the same core turn.
use super::*;
use exact_core_data::cell;
use exact_core_eval::ResourcePart;

// One reply or clock sample can commit several actions before the two host drains.
#[cfg(any(exact_modal_blur, not(exact_core_product)))]
fn pair_modal_blurs(commands: &mut [(String, Vec<Value>)]) {
    let mut modal = None;
    for (name, args) in commands.iter_mut().rev() {
        match name.as_str() {
            "showModal" => modal = args.first(),
            "focus" | "selectText" | "setRangeText" if !args.is_empty() => modal = None,
            "blur" if args.is_empty() => {
                if let Some(target) = modal.take() {
                    *name = crate::BLUR_BEFORE_MODAL.to_owned();
                    args.push(target.clone());
                }
            }
            _ => {}
        }
    }
}

impl StyleTarget {
    pub(super) fn publish(
        &self,
        plan: &Plan,
        paint: Option<&crate::paint::PaintRows>,
        turn: &mut Turn<'_>,
        value: Option<&Value>,
        journal: &mut Vec<String>,
        refused: &crate::field::RefusedStyle,
    ) -> Result<(), CoreFault> {
        let Self(site, field, forms, view, binding) = self;
        let value = value.ok_or(CoreFault::TypeMismatch)?;
        let result = forms.publish(
            value,
            crate::StyleWrite {
                plan,
                paint,
                turn,
                site: *site,
                field: *field,
                journal,
                view: *view,
            },
        );
        if result == Err(CoreFault::MalformedStyle) || crate::field::unreadable(*field, result) {
            refused.set(Some(*binding));
        }
        result
    }
}

impl State {
    fn eval_binding<const DATA: bool>(
        &self,
        plan: &Plan,
        index: usize,
        target: &Destination,
        scope: &mut Image<'_, DATA>,
        scratch: &mut exact_core_eval::Scratch,
    ) -> Result<(Value, usize), Trap> {
        let run = self.run.ok_or(Trap::Malformed { pc: 0 })?;
        let standard = core::ptr::fn_addr_eq(run, exact_core_eval::run as crate::RunLink);
        let steps = if let Some(patched) = self.patched_bodies.get(&index) {
            patched.clone()
        } else {
            let code = match target {
                Destination::Derive(_, _, id) => plan.derive(*id).body,
                Destination::Property(_, _, id) => plan.binding(*id).expr,
                Destination::Style(style) => plan.binding(style.4).expr,
                Destination::Resource(_) => return Err(Trap::Malformed { pc: 0 }),
            };
            const RET: u8 = Opcode::Return as u8;
            if standard {
                if let [op, a, b, c, d, RET] = *plan.code_at(code) {
                    let id = u32::from_le_bytes([a, b, c, d]);
                    if op == Opcode::LoadDerive as u8
                        && (id as usize) < plan.derives.len()
                        && plan.unsettled_body(id).is_none()
                    {
                        return Ok((scope.derive(id, 0)?, 5));
                    }
                    if op == Opcode::LoadSlot as u8 && (id as usize) < plan.slots.len() {
                        return Ok((scope.slot(SlotsId(id), 0)?, 5));
                    }
                }
            }
            self.bodies
                .resolve(plan, code)
                .map_err(|_| Trap::Malformed { pc: 0 })?
        };
        let value = if standard {
            scratch.run(&steps, plan, scope)
        } else {
            run(&steps, plan, scope)
        }?;
        Ok((value, steps.last().map_or(0, |s| s.pc)))
    }
}

fn check_derive(
    plan: &Plan,
    ty: exact_plan::TypesId,
    id: DerivesId,
    v: &Value,
    pc: usize,
) -> Result<(), ActionError> {
    if v.conforms(plan, ty) {
        return Ok(());
    }
    if v.typed(plan, ty) {
        Err(ActionError::NonFiniteDerive {
            name: plan.str(plan.derive(id).name).into(),
        })
    } else {
        let invalid = Trap::TypeMismatch {
            pc,
            op: Opcode::Return,
        };
        Err(ActionError::Trap(invalid.at(ReadSite::Derive(id))))
    }
}

impl<const DATA: bool, const SELECT: u32> Session<DATA, SELECT> {
    pub(super) fn settle(
        &mut self,
        context: &Context<Value>,
        writes: impl FnOnce(&Plan, &State) -> Result<ActionIntents, ActionError>,
        before_settlement: impl FnOnce(&mut Turn<'_>, &State) -> Result<(), CoreFault>,
    ) -> Result<Vec<SlotsId>, ActionError> {
        self.settle_with_reply(
            context,
            writes,
            before_settlement,
            None,
            false,
            [],
            #[cfg(feature = "app-modules")]
            None,
        )
    }
    pub(super) fn settle_with_reply(
        &mut self,
        context: &Context<Value>,
        writes: impl FnOnce(&Plan, &State) -> Result<ActionIntents, ActionError>,
        before_settlement: impl FnOnce(&mut Turn<'_>, &State) -> Result<(), CoreFault>,
        reply: Option<(exact_core_data::Capability, exact_core_data::Answer)>,
        landed: bool,
        overlays: impl IntoIterator<Item = (usize, Value)>,
        #[cfg(feature = "app-modules")] sample: Option<(usize, Value)>,
    ) -> Result<Vec<SlotsId>, ActionError> {
        if SELECT & crate::STATEFUL == 0 {
            return Err(ActionError::MissingRouter);
        }
        let (state, font) = self.state.parts_mut().ok_or(ActionError::MissingRouter)?;
        #[cfg(exact_localized)]
        let mut previous_locale = None;
        #[cfg(exact_localized)]
        let mut locale_override = None;
        let mut next_size = None;
        let paint_rows = self.styles.as_ref().and_then(|s| s.paint());
        let refused_style = crate::field::RefusedStyle::default();
        let mut refusal = None;
        let mut turn_did_reset = false;
        let mut pane_styles_before = None;
        let mut settled_view = state.settled_guard_resources.clone();
        let mut refuse = |error, fault| {
            refusal = Some(error);
            fault
        };
        let (cap, reply) = if DATA {
            (reply.as_ref().map(|(cap, _)| *cap), reply)
        } else {
            (None, None)
        };
        // The target comes from the live issuing record, and the value is checked
        // against it, before anything is reserved or staged.
        let target = match (cap, delivered::door(&reply, &self.core)) {
            (Some(cap), Some((_, value))) => {
                use exact_core::door::DoorVerdict;
                let data = state.data.as_mut().ok_or(ActionError::MissingRouter)?;
                let target = data.target(cap).ok_or(ActionError::Core(CoreVerdict::Door(
                    DoorVerdict::InvalidIdentity,
                )))?;
                let ty = data.reply_type(&self.plan, target);
                if value.as_ref().is_ok_and(|v| !v.conforms(&self.plan, ty)) {
                    return Err(ActionError::Core(CoreVerdict::Door(
                        DoorVerdict::WrongClass,
                    )));
                }
                data.reserve_failure()
                    .map_err(|_| ActionError::Core(CoreVerdict::ResourceExhausted))?;
                Some(target)
            }
            _ => None,
        };
        let reply_outcome = match &reply {
            Some((_, Ok(_))) => Ok(()),
            Some((_, Err(_))) if landed => Ok(()),
            Some((_, Err(cause))) => Err(cause.message().map(str::to_owned)),
            None => Err(None),
        };
        #[cfg(not(exact_core_no_std))]
        let account_landed = match (target, &reply) {
            (Some(crate::WorkTarget::Resource(resource)), Some((_, Ok(value))))
                if DATA
                    && self.plan.str(self.plan.resources[resource].source) == "exactAccount" =>
            {
                Some((resource, value.clone()))
            }
            _ => None,
        };
        #[cfg(not(exact_core_product))]
        let mut staged_sends = Vec::new();
        let operation = |turn: &mut Turn<'_>| {
            let ActionIntents {
                mut writes,
                mut journal,
                mut demands,
                sends,
                mut commands,
                head,
                #[cfg(exact_localized)]
                    locale_override: choice,
                did_reset: action_did_reset,
            } = writes(&self.plan, state).map_err(|e| refuse(e, CoreFault::InvalidPlan))?;
            #[cfg(not(exact_core_no_std))]
            if !state.pending_direct_slots.is_empty() {
                let mut merged = state.pending_direct_slots.clone();
                merged.extend(writes);
                writes = merged;
            }
            let (reply, mutation_reply, member_reply) = match (reply, target) {
                (Some((cap, value)), Some(crate::WorkTarget::Mutation { .. })) => {
                    (None, Some((cap, value)), None)
                }
                (Some((_, value)), Some(crate::WorkTarget::Resource(resource))) => {
                    (Some((resource, value)), None, None)
                }
                (Some((_, value)), Some(crate::WorkTarget::Member { family, id })) => {
                    (None, None, Some((family, id, value)))
                }
                _ => (None, None, None),
            };
            // Transport consumes the typed arguments here. Publish them only after commit.
            #[cfg(not(exact_core_product))]
            if state.sent.is_some() {
                staged_sends.extend(sends.iter().map(|s| (s.source.0, s.args.clone())));
            }
            let mutation_changes = if DATA {
                state
                    .data
                    .as_ref()
                    .map(|data| {
                        data.mutations(&self.plan, sends, &mut writes, head, mutation_reply)
                    })
                    .transpose()?
                    .flatten()
            } else {
                None
            };
            if let (true, Some(mutations)) = (DATA, &mutation_changes) {
                writes.extend(mutations.value.clone());
                demands.extend(
                    mutations
                        .refresh
                        .iter()
                        .map(|&resource| (resource, Demand::Refresh)),
                );
            }
            for (id, value) in &writes {
                let row = self.plan.slot(*id);
                let name = self.plan.str(row.name);
                check_value(&self.plan, row.ty, value, false)
                    .map_err(|e| refuse(ActionError::write(e, name), CoreFault::TypeMismatch))?;
            }
            let mut locals = LocalWrites::new();
            // Only the last assignment to the router reaches admission.
            let mut did_reset = false;
            if let Some(slot) = self.plan.router {
                if let Some((_, value)) = writes.iter().rev().find(|(id, _)| *id == slot) {
                    let (routes, link) = state
                        .routing()
                        .filter(|(routes, link)| link.admits(&self.plan, routes, value))
                        .ok_or_else(|| {
                            refuse(ActionError::RouterRefused, CoreFault::InvalidPlan)
                        })?;
                    did_reset = action_did_reset
                        && (link.operations.reset)(
                            routes,
                            &state.graph.slots[slot.0 as usize].value,
                            value,
                        );
                }
            }
            if const { SELECT & crate::ROOT_FONT != 0 } {
                if let Some(font) = font.as_deref() {
                    next_size = font.stage(turn, &mut commands, &mut journal)?;
                }
            }
            if let Some((routes, link)) = state.routing() {
                (link.operations.windows)(routes, &mut commands)
                    .map_err(|e| refuse(e, CoreFault::InvalidPlan))?;
            }
            #[cfg(exact_localized)]
            if choice.is_some() {
                locale_override = choice;
                if DATA {
                    previous_locale = locale::project(&self.plan, state, &writes, &mut demands);
                }
            }
            let clock = state.graph.clock_source();
            let clock_changed = state.now_ms != state.settled_ms;
            let mut staging = data::Staging {
                plan: &self.plan,
                state,
                candidate: Candidate::default(),
                affected: state.graph.clock_readers(clock_changed),
                questions: BTreeMap::new(),
            };
            #[cfg(feature = "app-modules")]
            if let Some((resource, value)) = sample {
                staging.reply(turn, resource, Ok(value))?;
            }
            if did_reset && !self.plan.route_guards.is_empty() {
                settled_view.clear();
            }
            if let (true, Some(mutations)) = (DATA, &mutation_changes) {
                staging.mutations(turn, mutations)?;
            }
            if let (true, Some(data)) = (DATA, &state.data) {
                staging
                    .affected
                    .extend(demands.keys().map(|&resource| data.binding(resource)));
                let owed = data
                    .pending_failures()
                    .iter()
                    .filter_map(|(target, _, cause)| match *target {
                        crate::WorkTarget::Resource(resource) => {
                            Some((resource, Err(cause.clone()), false))
                        }
                        _ => None,
                    });
                let live = reply.map(|(resource, value)| (resource, value, true));
                for (resource, answer, is_live) in owed.chain(live) {
                    if !state.route_guards.is_empty() {
                        settled_view.insert(resource);
                    }
                    if SELECT & crate::PAGINATED != 0
                        && self
                            .plan
                            .pagination(exact_plan::ResourcesId(resource as u32))
                            .is_some()
                    {
                        let mut scope = Image::<DATA>::new(state, &staging.candidate.changes);
                        scope.questions = Some(&staging.questions);
                        let run = state.run.ok_or(CoreFault::InvalidPlan)?;
                        let question = data
                            .page_answer(resource, &self.plan, run, &mut scope, answer)
                            .map_err(|e| {
                                refuse(
                                    ActionError::Trap(e.at(ReadSite::Resource(resource))),
                                    CoreFault::InvalidPlan,
                                )
                            })?;
                        staging.question::<SELECT>(turn, resource, question)?;
                    } else {
                        // Only the live reply can own the list retained by the decoder.
                        if is_live && SELECT & delivered::DELIVERED != 0 {
                            delivered::stage_reply(&mut staging, turn, resource, answer)?;
                        } else {
                            staging.reply(turn, resource, answer)?;
                        }
                    }
                }
                let owed = data
                    .pending_failures()
                    .iter()
                    .filter_map(|(target, _, cause)| match *target {
                        crate::WorkTarget::Member { family, id } => {
                            Some((family, id, Err(cause.clone())))
                        }
                        _ => None,
                    });
                for (family, id, answer) in owed.chain(member_reply) {
                    let question =
                        data.member_answer(family, id, answer, staging.questions.remove(&family));
                    staging.question::<SELECT>(turn, family, question)?;
                }
            }
            // An optimistic value changes readers without settling the outstanding load.
            for (index, value) in overlays {
                let row = self
                    .plan
                    .resources
                    .get(index)
                    .ok_or(CoreFault::InvalidPlan)?;
                if !value.conforms(&self.plan, row.ty) {
                    return Err(CoreFault::TypeMismatch);
                }
                staging.value(turn, index, value)?;
            }
            // Stable sorting keeps the final write first within each slot.
            writes.reverse();
            writes.sort_by_key(|&(id, _)| id);
            writes.dedup_by_key(|(id, _)| *id);
            for (id, value) in writes {
                if self.plan.slot(id).owner.is_none() {
                    staging.stage(turn, id.0 as usize, value)?;
                } else {
                    context.stage(&mut locals, id.0, value, exact_core_eval::equivalent)?;
                }
            }
            let edited_visit = DATA && state.visit_inputs.is_some() && !locals.is_empty();
            if edited_visit {
                let data = state.data.as_ref().ok_or(CoreFault::InvalidPlan)?;
                for input in &self.plan.visit_inputs {
                    if !input.initial_only
                        && locals
                            .values()
                            .any(|writes| writes.contains_key(&input.slot.0))
                    {
                        staging
                            .affected
                            .insert(data.binding(input.resource.0 as usize));
                    }
                }
            }
            // A demand can wake other requests through a root resource's flags.
            let local_only = edited_visit
                && demands.is_empty()
                && staging.candidate.changes.is_empty()
                && !clock_changed;
            let mut names = self.mounted.names.clone();
            let mut runs = 0;
            let mut scratch = exact_core_eval::Scratch::default();
            let mut pool = BTreeSet::new();
            let finish = |cand: &mut Candidate<Value>,
                          i: usize,
                          mut reads: BTreeSet<usize>,
                          pool: &mut BTreeSet<usize>| {
                if reads != *cand.reads(&state.graph, i) {
                    cand.subscribe(&state.graph, i, reads);
                } else if reads.len() <= 11 {
                    while reads.pop_first().is_some() {}
                    *pool = reads;
                }
            };

            // Settle independent derives before route guards (LLP 1212.001 D1).
            // The same evaluator then settles the rest against the admitted route.
            let mut guarding = !self.plan.route_guards.is_empty();
            let router = self.plan.router.map(|s| s.0 as usize);
            let hold = self.plan.route_hold_slot().map(|s| s.0 as usize);
            let mut deferred = Vec::new();
            loop {
                while let Some(index) = staging.affected.pop_first() {
                    let binding = &state.graph.bindings[index];
                    if guarding
                        && (!matches!(binding.target, Destination::Derive(..))
                            || binding
                                .reads
                                .iter()
                                .any(|&r| Some(r) == router || Some(r) == hold))
                    {
                        deferred.push(index);
                        continue;
                    }
                    runs += 1;
                    let mut scope = Image::<DATA>::new(state, &staging.candidate.changes);
                    scope.reads = core::mem::take(&mut pool);
                    scope.questions = Some(&staging.questions);
                    if let (true, Destination::Resource(resource)) = (DATA, &binding.target) {
                        let resource = *resource;
                        // Earlier requests can change a shared input during settlement.
                        let local_only = local_only
                            && !binding
                                .reads
                                .iter()
                                .any(|id| staging.candidate.changes.contains_key(id));
                        let question = data::ask(
                            &self.plan,
                            state,
                            resource,
                            &mut scope,
                            demands.get(&resource).copied().unwrap_or(Demand::Observe),
                            staging.questions.get(&resource),
                            Some(visits::Edits {
                                state,
                                writes: &locals,
                                only: local_only.then_some(context),
                            }),
                        )
                        .map_err(|e| {
                            refuse(
                                ActionError::Trap(e.at(ReadSite::Resource(resource))),
                                CoreFault::InvalidPlan,
                            )
                        })?;
                        let mut reads = scope.reads;
                        if local_only {
                            // A skipped sibling still owns its root subscriptions.
                            reads.extend(&binding.reads);
                        }
                        finish(&mut staging.candidate, index, reads, &mut pool);
                        if let Some(question) = question {
                            staging.question::<SELECT>(turn, resource, question)?;
                        }
                        continue;
                    }
                    let site = match binding.target {
                        Destination::Property(.., id) => ReadSite::Binding(id),
                        Destination::Style(ref style) => ReadSite::Binding(style.4),
                        Destination::Derive(.., id) => ReadSite::Derive(id),
                        Destination::Resource(i) => ReadSite::Resource(i),
                    };
                    if state.order_members {
                        if let Destination::Derive(_, _, id) = binding.target {
                            scope.deriving = id.0;
                        }
                    }
                    let outcome = state.eval_binding(
                        &self.plan,
                        index,
                        &binding.target,
                        &mut scope,
                        &mut scratch,
                    );
                    let (value, pc) = match outcome {
                        Err(e)
                            if e.refused()
                                && matches!(binding.target, Destination::Property(_, f, _) if f.unsets_on_refusal()) =>
                        {
                            (None, 0)
                        }
                        other => {
                            let (v, pc) = other.map_err(|trap| {
                                refuse(ActionError::Trap(trap.at(site)), CoreFault::InvalidPlan)
                            })?;
                            (Some(v), pc)
                        }
                    };
                    journal.append(&mut scope.turn.journal);
                    let reads = scope.reads;
                    finish(&mut staging.candidate, index, reads, &mut pool);
                    match binding.target {
                        Destination::Resource(_) => unreachable!("settled resource question"),
                        Destination::Property(node, field, _) => {
                            let value = match &state.theme {
                                Some(t) => value.map(|v| t.themed(&self.plan, field, v)),
                                None => value,
                            };
                            if let Err(err) = crate::field::publish::<SELECT>(
                                &self.plan,
                                state.columns::<SELECT>(),
                                field,
                                turn,
                                &mut names,
                                node,
                                value.as_ref(),
                                Some(&mut journal),
                            ) {
                                if !(SELECT & crate::CONTROLS != 0
                                    && matches!(err, CoreFault::MalformedStyle))
                                {
                                    return Err(err);
                                }
                            }
                        }
                        Destination::Style(..) if SELECT & crate::BOUND_STYLE == 0 => {
                            return Err(CoreFault::InvalidPlan);
                        }
                        Destination::Style(ref style) => style.publish(
                            &self.plan,
                            paint_rows,
                            turn,
                            value.as_ref(),
                            &mut journal,
                            &refused_style,
                        )?,
                        Destination::Derive(slot, ty, id) => {
                            let v = value.ok_or(CoreFault::TypeMismatch)?;
                            check_derive(&self.plan, ty, id, &v, pc)
                                .map_err(|cause| refuse(cause, CoreFault::TypeMismatch))?;
                            staging.stage(turn, slot.0 as usize, v)?;
                        }
                    }
                }
                if !guarding {
                    break;
                }
                guarding = false;
                staging.affected.extend(deferred.drain(..));
                let (_, link) = state.routing().ok_or(CoreFault::InvalidPlan)?;
                let writes = (link.operations.guards)(
                    &self.plan,
                    state,
                    &staging.candidate.changes,
                    &settled_view,
                    false,
                )
                .ok_or_else(|| refuse(ActionError::RouterRefused, CoreFault::InvalidPlan))?;
                for (index, value) in writes.slots.into_iter().flatten() {
                    staging.stage(turn, index, value)?;
                }
                if writes.reset {
                    did_reset = true;
                    settled_view.clear();
                }
            }
            let data::Staging {
                candidate,
                questions,
                ..
            } = staging;
            if did_reset && !self.plan.route_guards.is_empty() {
                commands.retain(|(cmd, _)| cmd != "openWindow");
            }
            turn_did_reset = did_reset;

            turn.table_work().count(|c| c.bindings_run += runs as u64);
            let mut region_reads = None;
            if let Some(region) = &state.region {
                use exact_core_regions::template::Sole;
                let mut changed: BTreeSet<usize> = candidate.changes.keys().copied().collect();
                if clock_changed {
                    changed.insert(clock);
                }
                let windows = if const { SELECT & crate::WINDOWS != 0 } {
                    region.windows()
                } else {
                    None
                };
                let reads_changed = match &region.rows {
                    Some((k, rows)) => (k.fns.reads_any)(rows.as_ref(), &changed),
                    None => region.reads.reads_any(&changed),
                };
                let inputs_changed =
                    reads_changed || windows.is_some_and(|w| w.reads_changed(&changed));
                if !inputs_changed && !locals.is_empty() && region.live.unread(&locals) {
                    region_reads = Some(RegionChange::Unread(locals));
                } else if inputs_changed || !locals.is_empty() {
                    let publish_row = crate::field::repeated::<SELECT>(
                        &self.plan,
                        state.columns::<SELECT>(),
                        self.styles.as_deref(),
                        state.theme.as_ref(),
                        region.descriptions,
                        &refused_style,
                    );
                    let mut image = Image::<DATA>::new(state, &candidate.changes);
                    image.selecting = locals.is_empty()
                        && questions.is_empty()
                        && changed
                            .iter()
                            .all(|&id| self.plan.slots.get(id).is_some_and(|s| s.owner.is_none()));
                    image.questions = Some(&questions);
                    // A family aggregate and each page projection read the
                    // value cell of the resource whose draft they consult.
                    if DATA && region.rows.is_none() {
                        for &resource in questions.keys() {
                            changed.insert(cell(&self.plan, resource, ResourcePart::Value));
                        }
                    }
                    let base = region.kept_links.map(|links| {
                        let mut program = rows::Program::new::<SELECT>(
                            state,
                            links,
                            region.program::<SELECT>(),
                            region.positions,
                            &publish_row,
                        );
                        if DATA && !questions.is_empty() {
                            program.member_questions =
                                state.data.as_deref().map(|book| (book, &questions));
                            if const { SELECT & crate::PAGINATED != 0 }
                                && !self.plan.resource_pages.is_empty()
                            {
                                program.page_append = Some(append::appended);
                            }
                        }
                        program
                    });
                    let sites = windows.map(|windows| {
                        core::cell::RefCell::new(windows.sites(
                            base.expect("window link"),
                            &changed,
                            &locals,
                            region.rows.as_ref().map(|(_, kept)| kept.as_ref()),
                        ))
                    });
                    let outer = sites
                        .as_ref()
                        .map(|sites| sites.borrow_mut().prepare_turn(turn.table_work()));
                    let outer = outer.as_ref().unwrap_or(&locals);
                    let program = base.map(|mut program| {
                        program.hook = list::forest::row_hook::<SELECT>(sites.as_ref());
                        program
                    });
                    let whole;
                    if reads_changed || !outer.is_empty() {
                        if region.rows.is_none() {
                            image.siblings = Some(region.reads.candidate(&changed, &locals));
                        }
                        let kept = match (&region.rows, &program) {
                            #[cfg(test)]
                            _ if state.force_whole => None,
                            (Some((k, rows)), Some(program)) => (k.fns.turn)(
                                rows.as_ref(),
                                program,
                                &self.plan,
                                turn,
                                region.position.parent,
                                &mut image,
                                &changed,
                                &region.live,
                                outer,
                            )
                            .map_err(|e| region_fault(&self.plan, e, &mut refuse))?
                            .map(|patch| (*k, patch)),
                            _ => None,
                        };
                        whole = kept.is_none();
                        let change = match kept {
                            Some((_k, patch)) => {
                                #[cfg(test)]
                                {
                                    runs += (_k.fns.rendered)(patch.as_ref());
                                }
                                RegionChange::Rows(patch)
                            }
                            None => {
                                if let Some(sites) = &sites {
                                    sites.borrow_mut().begin();
                                }
                                let (change, rendered) = region
                                    .render_whole::<DATA, SELECT>(
                                        &self.plan,
                                        program.as_ref(),
                                        &mut image,
                                        outer,
                                        turn,
                                        sites.as_ref(),
                                        &publish_row,
                                    )
                                    .map_err(|e| region_fault(&self.plan, e, &mut refuse))?;
                                if cfg!(test) {
                                    runs += rendered;
                                }
                                change
                            }
                        };
                        region_reads = Some(change);
                    } else {
                        whole = false;
                    }
                    if let Some(sites) = sites {
                        let (change, rendered) = region
                            .finish_windows::<DATA, SELECT>(
                                &self.plan,
                                base.expect("window link"),
                                &mut image,
                                outer,
                                turn,
                                sites,
                                &mut region_reads,
                                whole,
                            )
                            .map_err(|e| region_fault(&self.plan, e, &mut refuse))?;
                        if cfg!(test) {
                            runs += rendered;
                        }
                        if !change.is_empty() {
                            region_reads =
                                Some(RegionChange::WithWindows(Box::new((region_reads, change))));
                        }
                    }
                    journal.append(&mut image.turn.journal);
                }
            }
            if let Some(columns) = state.columns::<SELECT>() {
                (columns.store.lines)(turn, &mut journal);
            }
            let live_times = if let Some(lt) = state.live_times.as_deref() {
                let (next, _) = lt.stage(turn, &mut names, state.now_ms, &lt.context)?;
                Some(Box::new(next))
            } else {
                None
            };
            let lines = if journal.len() <= 1 {
                journal
            } else {
                once(journal)
            };
            self.journal
                .try_reserve(lines.len())
                .map_err(|_| CoreFault::AllocationRefused)?;
            // The host journal records a changed encoded value. A sign change
            // across zero still reaches demand readers.
            let written: Vec<_> = candidate
                .written(self.plan.slots.len())
                .filter(|&slot| {
                    state.graph.slots[slot as usize].value != candidate.changes[&(slot as usize)]
                })
                .map(SlotsId)
                .collect();
            // Each instance's gate, key and delay read the turn's candidate state, so a
            // refusal refuses the turn as a root timer's does.
            let instance_timers = (const { SELECT & crate::TIMERS != 0 }
                && !self.plan.component_def_timers.is_empty())
            .then(|| {
                let lives = super::instance_lives::<SELECT>(state, region_reads.as_ref());
                // Unread local writes reach the standing frames only at the commit.
                let unread = match &region_reads {
                    Some(RegionChange::Unread(writes)) => writes,
                    _ => &LocalWrites::new(),
                };
                timers::reconcile::<DATA>(
                    &self.plan,
                    state,
                    &lives,
                    &candidate.changes,
                    unread,
                    Some(&questions),
                    state.now_ms,
                )
            })
            .transpose()
            .map_err(|e| refuse(e, CoreFault::InvalidPlan))?;
            let timer_updates = if const { SELECT & crate::TIMERS != 0 } && !state.timers.is_empty()
            {
                timers::gate_step::<DATA>(
                    &self.plan,
                    state,
                    &candidate.changes,
                    Some(&questions),
                    state.now_ms,
                )
                .map_err(|e| refuse(e, CoreFault::InvalidPlan))?
            } else {
                Vec::new()
            };
            let work = if !DATA || (questions.is_empty() && mutation_changes.is_none()) {
                None
            } else {
                Some(state.data.as_mut().ok_or(CoreFault::InvalidPlan)?.prepare(
                    &self.plan,
                    turn,
                    questions,
                    mutation_changes,
                    &|i| data::root_reads(&state.graph, Some(&candidate), i),
                )?)
            };
            // Every write, reader, ticket, cancellation and writer count is staged here.
            before_settlement(turn, state)?;
            if state.dialog_host.is_some() {
                use exact_core::DialogTarget::{Anchor, Modal, Popover};
                let prop = crate::vocab::PropId::Popover as u16;
                let ok = |v: &Value, k| {
                    v.as_str()
                        .is_some_and(|id| turn.has_dialog_target(id, prop, k))
                };
                if !commands
                    .iter()
                    .all(|(name, args)| match (name.as_str(), args.as_slice()) {
                        ("close", []) => true,
                        ("showModal" | "close", [id, ..]) => ok(id, Modal),
                        ("showPopover", [id, Value::Option(None)]) | ("hidePopover", [id]) => {
                            ok(id, Popover)
                        }
                        ("showPopover", [id, src]) => {
                            id != src && ok(id, Popover) && ok(src, Anchor)
                        }
                        ("showModal" | "showPopover" | "hidePopover", _) => false,
                        _ => true,
                    })
                {
                    return Err(CoreFault::InvalidPlan);
                }
                #[cfg(any(exact_modal_blur, not(exact_core_product)))]
                if state.dialog_host == Some(crate::AdmissionHost::UIKit) {
                    pair_modal_blurs(&mut commands);
                }
            }
            if let Some((_, link)) = state.routing() {
                (link.operations.stage_columns)(
                    &self.plan,
                    state,
                    &candidate.changes,
                    !demands.is_empty(),
                    turn,
                    &mut pane_styles_before,
                )?;
            }
            let effects = (!commands.is_empty()
                || !timer_updates.is_empty()
                || instance_timers.is_some()
                || live_times.is_some())
            .then(|| {
                Box::new(PreparedEffects {
                    commands,
                    timer_updates,
                    instance_timers,
                    live_times,
                })
            });
            Ok((
                Prepared {
                    candidate,
                    region_reads,
                    names,
                    runs,
                    lines,
                    work,
                    effects,
                },
                written,
            ))
        };
        let baked = self.styles.as_ref().and_then(|s| s.values());
        let publish = |turn: &mut Turn<'_>| turn.with_baked_styles(baked, operation);
        let result = if let Some(cap) = cap {
            use exact_core::door::{CapabilityClass, Completion};
            self.core.deliver(
                cap.record(),
                Completion {
                    class: CapabilityClass::Resource,
                    seq: None,
                },
                publish,
            )
        } else {
            self.core.turn(publish)
        };
        if let Some(exact_plan::BindingsId(binding)) = refused_style.get() {
            refusal = Some(ActionError::MalformedStyle { binding });
        }
        if let (Some(cap), Some(data)) = (cap, state.data.as_mut()) {
            if matches!(result, Ok(_) | Err(CoreVerdict::Refused(_))) {
                let cause = result.as_ref().err().map(|verdict| {
                    let message = match refusal.as_ref() {
                        Some(
                            ActionError::NonFiniteDerive { name }
                            | ActionError::NonFiniteValue { name },
                        ) => format!("NonFiniteValue {{ name: {name:?} }}"),
                        Some(ActionError::Trap(trap)) => trap.request_message(&self.plan),
                        Some(ActionError::MalformedStyle { binding }) => {
                            crate::style_refusal(&self.plan, *binding)
                        }
                        Some(other) => format!("{other:?}"),
                        None => match verdict {
                            CoreVerdict::Refused(exact_core::RefusalCause::Fault(
                                CoreFault::LayoutRefused(key),
                            )) => format!("{}: {}", key.key(), key.fix()),
                            _ => format!("{verdict:?}"),
                        },
                    };
                    exact_core_data::Failure::new("error", &message, "")
                });
                let outcome = match (&result, &reply_outcome) {
                    (Ok(_), Ok(())) => Ok(()),
                    (Ok(_), Err(msg)) => Err(msg.as_deref()),
                    _ => Err(None),
                };
                data.spent(cap, cause, outcome);
            }
        }
        if result.is_err() {
            #[cfg(exact_localized)]
            if let (Some(tag), Some(data)) = (previous_locale, state.data.as_mut()) {
                data.replace_resolved_locale(tag);
            }
            if let Some(prev) = pane_styles_before {
                state.split_saved_styles = prev;
            }
        }
        #[cfg(not(exact_core_no_std))]
        if let Some(hook) = &state.action_hook {
            hook.borrow_mut().commit_concluded(result.is_err());
        }
        let (prepared, written) = result.map_err(|v| refusal.unwrap_or(ActionError::Core(v)))?;
        if const { SELECT & crate::ROOT_FONT != 0 } {
            if let (Some(font), Some(size)) = (font, next_size) {
                font.size = size;
            }
        }
        #[cfg(not(exact_core_no_std))]
        {
            state.pending_direct_slots.clear();
            if let (Some((resource, value)), Some(data)) = (account_landed, state.data.as_mut()) {
                data.note_account_answer(resource, &value);
            }
        }
        #[cfg(exact_localized)]
        if let (Some(choice), Some(device)) = (locale_override, state.locale.as_mut()) {
            device.overridden = choice;
        }
        state.last_turn_reset = turn_did_reset;
        state.settled_guard_resources = settled_view;
        let commit =
            || install::<DATA, SELECT>(state, &mut self.mounted, &mut self.journal, prepared);
        #[cfg(test)]
        work_tests::count_install(commit);
        #[cfg(not(test))]
        commit();
        #[cfg(not(exact_core_product))]
        if let Some(sent) = &mut state.sent {
            for (source, args) in staged_sends {
                let (count, last) = sent.entry(source).or_default();
                *count += 1;
                *last = args;
            }
        }
        #[cfg(not(exact_core_no_std))]
        if let Some(store) = &state.settings {
            for &id in &written {
                let row = self.plan.slot(id);
                if row.persist && row.owner.is_none() {
                    store.save(&self.plan, id, &state.graph.slots[id.0 as usize].value);
                }
            }
        }
        Ok(self.rested(written))
    }
}

fn region_fault(
    plan: &Plan,
    failure: rows::Failure,
    refuse: &mut impl FnMut(ActionError, CoreFault) -> CoreFault,
) -> CoreFault {
    match failure {
        rows::Failure::Trap(trap) => refuse(region_refusal(plan, trap), CoreFault::InvalidPlan),
        rows::Failure::Fault(fault) => fault,
    }
}

/// A region's refusal as its turn reports it. A row slot's refused value is the refusal
/// a root slot's write has, naming the slot: a number that is not finite, or a value of
/// another kind (LLP 1190 C10).
pub(super) fn region_refusal(plan: &Plan, e: Trap) -> ActionError {
    match e {
        Trap::SlotValue { slot, typed } => {
            let cause = if typed {
                exact_core_eval::ValueError::NonFinite
            } else {
                exact_core_eval::ValueError::Type
            };
            ActionError::write(cause, plan.str(plan.slots[slot].name))
        }
        e => ActionError::Trap(e),
    }
}
