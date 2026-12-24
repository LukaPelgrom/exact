//! Evaluate an action against the committed snapshot and stage its intents together.
use super::*;

/// Follow each binding out to its caller and evaluate its curried arguments there.
/// The resolved action runs in the final caller's context (LLP 1243.002 D2).
pub(super) fn resolve_action_prop<const DATA: bool, const SELECT: u32>(
    plan: &Plan,
    scope: &mut Image<'_, DATA, SELECT>,
    mut action: ActionsId,
    mut args: Vec<Value>,
) -> Result<(ActionsId, Vec<Value>), ActionError> {
    let argument = |trap| ActionError::Event(EventError::Argument(trap));
    let state = scope.state;
    let mut depth = 0usize;
    while let Some((def_id, prop_idx)) = plan.component_action_prop(action) {
        if depth >= 16 {
            return Err(argument(Trap::CallDepth { pc: 0 }));
        }
        depth += 1;
        let (use_id, caller_context) = scope
            .context
            .enclosing_component_use()
            .ok_or(ActionError::UnknownAction(action))?;
        scope.context = caller_context;
        let site = exact_plan::ComponentUsesId(use_id);
        if plan.component_use(site).def != def_id {
            continue;
        }
        let binding = plan
            .use_frame(site)
            .and_then(|frame| frame.action_args.iter().nth(prop_idx as usize))
            .ok_or(ActionError::UnknownAction(action))?;
        let ua = plan.component_use_action(binding);
        action = ua.target;
        if ua.curried.is_empty() {
            continue;
        }
        let mut combined = Vec::with_capacity(ua.curried.len as usize + args.len());
        for arg_id in ua.curried.iter() {
            let expr = plan.arg(arg_id).expr;
            let steps = state
                .bodies
                .resolve(plan, expr)
                .map_err(|_| argument(Trap::Malformed { pc: 0 }))?;
            combined.push(eval(state.run, &steps, plan, scope).map_err(argument)?);
        }
        combined.extend(args);
        args = combined;
    }
    Ok((action, args))
}

impl<const DATA: bool, const SELECT: u32> Session<DATA, SELECT> {
    pub(super) fn press_invocation(
        &self,
        target: SlotId,
        mouse: impl FnOnce() -> Option<Value>,
    ) -> Result<(ActionsId, Vec<Value>, Context<Value>), ActionError> {
        let (action, mut args, context) = self.invocation(target, EventKind::Press, None)?;
        if args.len() < self.plan.action(action).params.len as usize {
            args.push(mouse().unwrap_or_else(|| mouse_record(0, 0., 0., 0.)));
        }
        Ok((action, args, context))
    }

    /// Resolve component bindings before allocating a mouse record.
    pub fn dispatch_press_at(
        &mut self,
        target: SlotId,
        now: Option<f64>,
        record: &dyn Fn() -> Value,
    ) -> Result<Vec<SlotsId>, ActionError> {
        self.dispatch_input(target, EventKind::Press, None, now, Some(record), false)
    }

    /// Only the resolved action can tell us whether to build a keyboard record.
    #[cfg(not(exact_core_no_std))]
    pub fn dispatch_terminal_key(
        &mut self,
        target: SlotId,
        chord: &str,
        record: impl FnOnce() -> Value,
    ) -> Result<Vec<SlotsId>, ActionError> {
        let missing = ActionError::Event(EventError::UnknownTarget(target));
        self.sampled(None, missing, |s| {
            let (action, mut args, context) = s.invocation(target, EventKind::Key, None)?;
            args.push(Value::str(chord));
            if args.len() < s.plan.action(action).params.len as usize {
                args.push(record());
            }
            s.invoke(action, &args, context, |_, _| Ok(()))
        })
    }

    pub fn action(&mut self, id: ActionsId, params: &[Value]) -> Result<(), ActionError> {
        self.invoke(id, params, Context::default(), |_, _| Ok(()))
            .map(drop)
    }

    pub fn action_at(
        &mut self,
        id: ActionsId,
        params: &[Value],
        now: Option<f64>,
    ) -> Result<(), ActionError> {
        self.sampled(now, ActionError::UnknownAction(id), |s| {
            s.action(id, params)
        })
    }

    /// Sample live time for a multi-argument event delivery (`LLP 1215.003` D3).
    pub fn dispatch_at_args(
        &mut self,
        target: SlotId,
        kind: EventKind,
        extra_args: &[Value],
        now: Option<f64>,
    ) -> Result<Vec<SlotsId>, ActionError> {
        let missing = ActionError::Event(EventError::UnknownTarget(target));
        self.sampled(now, missing, |s| {
            let (action, mut args, context) = s.invocation(target, kind, None)?;
            let remaining = (s.plan.action(action).params.len as usize).saturating_sub(args.len());
            args.extend_from_slice(selection::event_args(kind, extra_args, remaining));
            #[cfg(exact_host_appkit)]
            let before = s.commands().len();
            let changed = s.invoke(action, &args, context, |_, _| Ok(()))?;
            #[cfg(exact_host_appkit)]
            if kind == EventKind::Wheel {
                // AppKit applied the veto at hit testing. Only this turn's veto is spent.
                s.state
                    .as_mut()
                    .unwrap()
                    .commands
                    .extract_if(before.., |(name, _)| name == "preventDefault")
                    .for_each(drop);
            }
            Ok(changed)
        })
    }
    pub(super) fn invoke(
        &mut self,
        id: ActionsId,
        params: &[Value],
        context: Context<Value>,
        before_settlement: impl FnOnce(&mut Turn<'_>, &State) -> Result<(), CoreFault>,
    ) -> Result<Vec<SlotsId>, ActionError> {
        let input = Call::new(&self.plan, id, params)?;
        let writes = |plan: &Plan, state: &State| {
            let snapshot = BTreeMap::new();
            let mut scope = Image::<DATA, SELECT>::new(state, &snapshot);
            scope.context = context.clone();
            scope.evaluate(plan, input)?;
            scope.intents()
        };
        self.settle(&context, writes, before_settlement)
    }
}

/// Refuse an invalid input before reserving a turn. Calls made within a turn use the same check.
pub(super) struct Call<'a>(ActionsId, &'a [Value]);

impl<'a> Call<'a> {
    pub(super) fn new(plan: &Plan, id: ActionsId, args: &'a [Value]) -> Result<Self, ActionError> {
        let Some(row) = plan.actions.get(id.0 as usize) else {
            return Err(ActionError::UnknownAction(id));
        };
        if args.len() != row.params.len as usize {
            return Err(ActionError::Arity {
                action: plan.str(row.name).into(),
                expected: row.params.len as usize,
                actual: args.len(),
            });
        }
        for (id, value) in row.params.iter().zip(args) {
            let param = plan.param(id);
            let name = plan.str(param.name);
            check_value(plan, param.ty, value, name.starts_with('@'))
                .map_err(|e| ActionError::argument(e, plan.str(row.name), name))?;
        }
        Ok(Self(id, args))
    }
}

impl<'a, const DATA: bool, const SELECT: u32> Image<'a, DATA, SELECT> {
    pub(super) fn evaluate(&mut self, plan: &'a Plan, input: Call<'a>) -> Result<(), ActionError> {
        let Call(id, params) = input;
        let state = self.state;
        let row = plan.action(id);
        let body = state
            .bodies
            .resolve(plan, row.body)
            .map_err(|_| ActionError::Trap(Trap::Malformed { pc: 0 }))?;
        self.params = params;
        self.allowed = Some((plan, row.writes));
        #[cfg(exact_core_no_std)]
        eval(state.run, &body, plan, self).map_err(ActionError::Trap)?;
        #[cfg(not(exact_core_no_std))]
        {
            let caller = state.running_action.replace(Some(id.0));
            if caller.is_none() && self.turn.writes.is_empty() {
                state.last_write_pcs.borrow_mut().clear();
            }
            let hooked = state
                .action_hook
                .as_ref()
                .filter(|h| h.borrow().markers(id).is_some());
            let result = if let Some(hook) = hooked {
                let mut slots: Vec<_> = state
                    .graph
                    .slots
                    .iter()
                    .take(plan.slots.len())
                    .map(|cell| cell.value.clone())
                    .collect();
                for (slot, value) in state.pending_direct_slots.iter().chain(&self.turn.writes) {
                    if let Some(cell) = slots.get_mut(slot.0 as usize) {
                        *cell = value.clone();
                    }
                }
                let mut writes = Vec::new();
                let mut journal = Vec::new();
                let result = hook.borrow_mut().eval_marked(
                    plan,
                    id,
                    &body,
                    self,
                    &slots,
                    &mut writes,
                    &mut journal,
                );
                if result.is_ok() {
                    self.turn.writes.extend(writes);
                    self.turn.journal.extend(journal);
                }
                result
            } else {
                eval(state.run, &body, plan, self).map(drop)
            };
            state.running_action.set(caller);
            result.map_err(ActionError::Trap)?;
        }
        Ok(())
    }

    fn intents(self) -> Result<ActionIntents, ActionError> {
        if DATA {
            for send in &self.turn.sends {
                send.check_arguments().map_err(ActionError::Trap)?;
            }
        }
        Ok(self.turn)
    }
}

#[cfg(exact_host_appkit)]
pub enum HistoryStep<'a> {
    Modal(&'a mut bool),
    Navigate(Value),
    Guard(SlotId),
    Route(Value),
}

#[cfg(exact_host_appkit)]
impl<const DATA: bool, const SELECT: u32> Session<DATA, SELECT> {
    /// Resolve both handlers against the displayed root. A router write by
    /// the swipe owns the step, including any refusal by router admission.
    pub fn dispatch_history(
        &mut self,
        root: SlotId,
        record: Value,
        step: HistoryStep<'_>,
        now: Option<f64>,
    ) -> Result<Vec<SlotsId>, ActionError> {
        self.sampled(now, ActionError::MissingRouter, |s| {
            let router = s.plan.router.ok_or(ActionError::MissingRouter)?;
            let (report, mut args, context) = s.invocation(root, EventKind::Historyswipe, None)?;
            if args.len() < s.plan.action(report).params.len as usize {
                args.push(record);
            }
            let report = Call::new(&s.plan, report, &args)?;
            let next = match step {
                HistoryStep::Navigate(ref url) => {
                    Some(s.invocation(root, EventKind::Navigate, Some(url.clone()))?)
                }
                HistoryStep::Guard(id) => Some(s.press_invocation(id, || None)?),
                HistoryStep::Route(_) | HistoryStep::Modal(_) => None,
            };
            let owner = next.as_ref().map_or(&context, |n| &n.2);
            s.settle(
                owner,
                |plan, state| {
                    let changes = BTreeMap::new();
                    let mut scope = Image::<DATA, SELECT>::new(state, &changes);
                    scope.context = context.clone();
                    scope.evaluate(plan, report)?;
                    if !scope.turn.writes.iter().any(|(slot, _)| *slot == router) {
                        if let Some((action, params, frame)) = &next {
                            let staged = scope
                                .turn
                                .writes
                                .iter()
                                .map(|(slot, value)| (slot.0 as usize, value.clone()))
                                .collect();
                            scope.changes = &staged;
                            scope.context = frame.clone();
                            scope.evaluate(plan, Call::new(plan, *action, params)?)?;
                            return scope.intents();
                        }
                        match step {
                            HistoryStep::Route(value) => scope.turn.writes.push((router, value)),
                            HistoryStep::Modal(open) => *open = true,
                            _ => {}
                        }
                    }
                    scope.intents()
                },
                |_, _| Ok(()),
            )
        })
    }
}
