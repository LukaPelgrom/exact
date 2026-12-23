//! One actor per session and login (LLP 1192 D1, LLP 1209.001 D1).
//! Only StatefulActor retains the live module between turns.

use crate::{
    carrier::local::Host, turn_host, ArgsInput, CachedBytes, IbexAppCarrier, IbexEngine,
    LocalRequest, ModuleRef,
};
use exact_engine_api::{CallFailure, Reply};
use exact_grants::{origin_of, Origin};
use exact_js_api::{
    ActorIdentity, CallOutcome, CallSignature, CompiledModule, EngineConfig, ExecutionMode,
    JsEngine, RuntimeFault,
};
use exact_js_value::Shape;
use exact_plan::Value as PlanValue;
use ibex_vm::{Vm, VmError};
use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
    sync::Arc,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ActorState {
    Running,
    ShuttingDown,
    Closed,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ScheduledTimer {
    pub id: u64,
    pub fire_at_ms: i64,
    pub repeat_ms: Option<i64>,
    pub label: String,
}

/// Every call and reply carries the full key and a token renewed on retirement.
/// A guest failure ends only its own ticket. Containment or retirement ends
/// every pending ticket once. Operations belong to the instance because
/// several callers can await the same promise. A throw during a provider pump
/// or an unobserved rejection has no ticket and goes to take_diagnostics.
#[derive(Clone, Debug)]
pub struct ActorInstance(Arc<ActorIdentity>);

impl PartialEq for ActorInstance {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl ActorInstance {
    pub fn identity(&self) -> ActorIdentity {
        *self.0
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ActorTicket {
    pub instance: ActorInstance,
    pub id: u64,
}

#[derive(Debug)]
pub struct ActorOperation(ActorInstance, u64);

struct Pending {
    ticket: ActorTicket,
    source: String,
    result: Option<Shape>,
}

#[derive(Default)]
struct Diagnostics {
    entries: Vec<(ActorInstance, RuntimeFault)>,
    bytes: usize,
    first_drop: Option<ActorInstance>,
    dropped: u64,
    vm_overflow: u64,
}

struct Realm {
    module: CachedBytes,
    exports: usize,
    clock: bool,
    fixed: Rc<Cell<Option<i64>>>,
    local: Option<Rc<RefCell<Host>>>,
    _binding: Option<turn_host::BoundCall>,
    pending: Vec<Pending>,
}

pub struct IbexActorRuntime {
    mode: ExecutionMode,
    instance: ActorInstance,
    state: ActorState,
    config: EngineConfig,
    engine: Option<IbexEngine>,
    realm: Option<Realm>,
    last_ticket: u64,
    replies: Vec<(ActorTicket, Reply)>,
    diagnostics: Diagnostics,
    allowed_origins: BTreeSet<Origin>,
    now_ms: i64,
    next_timer_id: u64,
    timers: BTreeMap<u64, ScheduledTimer>,
}

impl IbexActorRuntime {
    pub fn new(
        config: EngineConfig,
        account_partition_epoch: u64,
        mode: ExecutionMode,
        allowed_origins: impl IntoIterator<Item = String>,
    ) -> Result<Self, RuntimeFault> {
        let mut engine = IbexEngine::new(config.clone())?;
        if matches!(mode, ExecutionMode::DrivenVerify | ExecutionMode::BuildBake) {
            engine.set_fixed_now_ms(Some(0));
        }
        let mut normalized_origins = BTreeSet::new();
        for raw in allowed_origins {
            let origin = parse_actor_origin(&raw).ok_or_else(|| RuntimeFault::BadArguments {
                detail: format!("invalid allowed origin: {raw}"),
            })?;
            normalized_origins.insert(origin);
        }
        Ok(Self {
            mode,
            instance: ActorInstance(Arc::new(ActorIdentity {
                account_partition_epoch,
                ..Default::default()
            })),
            state: ActorState::Running,
            config,
            engine: Some(engine),
            realm: None,
            last_ticket: 0,
            replies: Vec::new(),
            diagnostics: Diagnostics::default(),
            allowed_origins: normalized_origins,
            now_ms: 0,
            next_timer_id: 1,
            timers: BTreeMap::new(),
        })
    }

    pub fn account_partition_epoch(&self) -> u64 {
        self.instance.0.account_partition_epoch
    }

    /// Only the session owner may rebind. Calls with a stale identity are refused.
    pub fn bind(&mut self, identity: ActorIdentity) {
        if identity != self.instance.identity() {
            self.retire();
            *Arc::make_mut(&mut self.instance.0) = identity;
        }
    }

    /// End this instance. Drain terminal replies even after shutdown.
    pub fn retire(&mut self) {
        self.fail(&RuntimeFault::EngineRetired {
            prior_fault: "actor retired".into(),
        });
    }

    fn fail(&mut self, fault: &RuntimeFault) {
        if let Some(realm) = self.realm.take() {
            for call in realm.pending {
                self.replies.push((
                    call.ticket,
                    Reply::Called(Err(fault.to_call_failure(&call.source))),
                ));
            }
        }
        self.instance = ActorInstance(Arc::new(self.instance.identity()));
        self.timers.clear();
        if let Some(engine) = &mut self.engine {
            engine.release_idle_vm();
            engine.replace_retired_runtime();
            engine.turn_host = None;
        }
    }

    fn prepare(
        &mut self,
        module: ModuleRef<'_>,
        carrier: Option<&IbexAppCarrier>,
    ) -> Result<(), RuntimeFault> {
        let engine = self.engine.as_mut().unwrap();
        engine.check_engine_and_format(module.module())?;
        let config = carrier.map_or(&self.config, |app| app.engine().config());
        if let Some(realm) = &self.realm {
            if !module.matches(&realm.module) || *config != engine.config {
                return Err(RuntimeFault::EngineRetired {
                    prior_fault: "actor artifact or configuration changed".into(),
                });
            }
            Self::resume(engine);
            return Ok(());
        }
        if *config != engine.config {
            let fixed = engine.fixed_now_ms;
            *engine = IbexEngine::new(config.clone())?;
            engine.fixed_now_ms = fixed;
        }
        engine.counters.reset();
        engine.host_state.borrow_mut().reset_for_turn();
        let verified = crate::verified_module(&module.module().bytes)?;
        let grants = engine.apply_grant_limit(verified.grants);
        let local = carrier.map(Host::open).transpose()?;
        engine.turn_host = local.as_ref().map(|_| turn_host::HostBinding::default());
        let binding = engine
            .turn_host
            .as_ref()
            .zip(local.as_ref())
            .map(|(binding, host)| binding.bind(host.clone()));
        let fixed = Rc::new(Cell::new(engine.fixed_now_ms));
        let read = fixed.clone();
        let state = engine.host_state.clone();
        let callbacks = crate::prelude_callbacks(state.clone(), grants, move || read.get());
        let initial = engine.evaluate_fresh(verified.ibc, grants, state, callbacks)?;
        let exports = engine.pooled_vm.as_mut().unwrap().push_root(initial);
        self.realm = Some(Realm {
            module: module.cache_key(),
            exports,
            clock: grants.clock,
            fixed,
            local,
            _binding: binding,
            pending: Vec::new(),
        });
        Ok(())
    }

    fn resume(engine: &mut IbexEngine) {
        engine.counters.reset();
        engine.host_state.borrow_mut().reset_for_turn();
        let fuel = engine.turn_fuel_budget();
        let deadline = engine.deadline();
        let vm = engine.pooled_vm.as_mut().unwrap();
        vm.set_fuel_budget(fuel);
        vm.set_deadline(deadline);
    }

    /// Capture before queueing. Even a restart under the same key has a fresh token.
    pub fn instance(&self) -> ActorInstance {
        self.instance.clone()
    }

    fn admit(&self, instance: &ActorInstance) -> Result<(), RuntimeFault> {
        if self.state != ActorState::Running || instance != &self.instance {
            return Err(RuntimeFault::EngineRetired {
                prior_fault: "inactive actor instance".into(),
            });
        }
        Ok(())
    }

    pub fn start_local_call(
        &mut self,
        instance: &ActorInstance,
        carrier: &IbexAppCarrier,
        source: &str,
        args: &[u8],
    ) -> Result<ActorTicket, RuntimeFault> {
        self.admit(instance)?;
        if self.mode != ExecutionMode::StatefulActor {
            return Err(RuntimeFault::BadArguments {
                detail: "local turns require a stateful actor".into(),
            });
        }
        let signature = carrier.local_signature(source, args)?;
        let id = self
            .last_ticket
            .checked_add(1)
            .ok_or_else(|| RuntimeFault::runtime_error("actor ticket limit reached"))?;
        self.guarded(|a| a.prepare(ModuleRef::Carrier(&carrier.bytecode), Some(carrier)))?;
        self.last_ticket = id;
        let ticket = ActorTicket {
            instance: instance.clone(),
            id,
        };
        self.realm.as_mut().unwrap().pending.push(Pending {
            ticket: ticket.clone(),
            source: source.into(),
            result: signature.result.clone(),
        });
        self.run_local(source, Some((args, signature)));
        Ok(ticket)
    }

    pub fn take_requests(&mut self) -> Vec<(ActorOperation, LocalRequest)> {
        let Some(host) = self.realm.as_ref().and_then(|r| r.local.as_ref()) else {
            return Vec::new();
        };
        host.borrow_mut()
            .requests
            .drain(..)
            .map(|r| (ActorOperation(self.instance(), r.id), r))
            .collect()
    }

    pub fn take_replies(&mut self) -> Vec<(ActorTicket, Reply)> {
        std::mem::take(&mut self.replies)
    }

    pub fn complete(&mut self, operation: &ActorOperation, result: Result<Vec<u8>, String>) {
        self.complete_reply(operation, result.map_err(Host::unavailable));
    }

    pub fn complete_reply(
        &mut self,
        operation: &ActorOperation,
        result: Result<Vec<u8>, CallFailure>,
    ) {
        let ActorOperation(instance, id) = operation;
        if &self.instance != instance {
            return;
        }
        let host = self.realm.as_ref().unwrap().local.as_ref().unwrap();
        if host.borrow_mut().complete(*id, result).is_err() {
            return;
        }
        self.run_local("__exactLocalPump", None);
    }

    /// Keep the first 64 diagnostics within the console byte limit. Drop the
    /// first that exceeds either limit and all later entries until drained.
    /// Retirement preserves this bounded log. The first dropped entry's
    /// instance identifies the overflow even if the VM has since retired.
    pub fn take_diagnostics(&mut self) -> Vec<(ActorInstance, RuntimeFault)> {
        let mut log = std::mem::take(&mut self.diagnostics);
        if let Some(instance) = log.first_drop {
            let message = match (log.dropped, log.vm_overflow) {
                (0, n) => format!("{n} more unhandled rejections"),
                (n, 0) => format!("{n} actor diagnostics dropped"),
                (n, r) => {
                    let total = n.saturating_add(r);
                    format!("{total} actor diagnostics dropped ({r} omitted by the VM)")
                }
            };
            log.entries
                .push((instance, RuntimeFault::runtime_error(message)));
        }
        log.entries
    }

    fn guarded<T>(
        &mut self,
        run: impl FnOnce(&mut Self) -> Result<T, RuntimeFault>,
    ) -> Result<T, RuntimeFault> {
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(self)))
            .unwrap_or_else(|_| {
                Err(RuntimeFault::EngineRetired {
                    prior_fault: "actor runtime panicked".into(),
                })
            });
        if let Err(fault) = &result {
            if fault.retires_vm() {
                self.fail(fault);
            }
        }
        result
    }

    fn run_local(&mut self, source: &str, call: Option<(&[u8], &CallSignature)>) {
        // Once a ticket is issued, even a trap is delivered through take_replies.
        let _ = self.guarded(|a| {
            let realm = a.realm.as_mut().unwrap();
            let host = realm.local.as_ref().unwrap();
            let engine = a.engine.as_mut().unwrap();
            if call.is_none() {
                Self::resume(engine);
            }
            let mut turn = Turn {
                vm: engine.pooled_vm.as_mut().unwrap(),
                config: &engine.config,
                instance: &a.instance,
                diagnostics: &mut a.diagnostics,
            };
            let base = realm.exports + 1;
            if let Some((args, sig)) = call {
                let result = turn.invoke(realm.exports, source, ArgsInput::Bytes(args), Some(sig));
                if let Err(fault) = result {
                    let i = realm.pending.len() - 1;
                    a.replies
                        .push(Pending::finish(&mut realm.pending, i, Err(fault))?);
                }
            } else {
                let pumped = Host::invoke(turn.vm, turn.config, realm.exports, source, 0..0);
                if let Err(fault) = turn.drain(pumped) {
                    if fault.retires_vm() {
                        return Err(fault);
                    }
                    turn.report(fault);
                }
                if host.borrow_mut().response.take().is_some() {
                    turn.report(RuntimeFault::runtime_error(
                        "local pump did not consume its reply",
                    ));
                }
            }
            // Slots after exports mirror pending. A getter can settle another
            // promise, so scan again after encoding each reply.
            while !realm.pending.is_empty() {
                let ready = (0..realm.pending.len())
                    .find(|i| !turn_host::promise_pending(turn.vm, turn.vm.root_at(base + i)));
                let i = match ready {
                    Some(i) => i,
                    None if !host.borrow().pending.is_empty() => break,
                    // No provider can make progress. Reject the unsettled roots.
                    None => 0,
                };
                let call = &realm.pending[i];
                let result = turn.encode(base + i, &call.source, call.result.as_ref());
                a.replies
                    .push(Pending::finish(&mut realm.pending, i, result)?);
                turn.vm.roots.handles.swap_remove(base + i);
            }
            turn.park();
            Ok(())
        });
    }

    pub fn state(&self) -> ActorState {
        self.state
    }

    pub fn mode(&self) -> ExecutionMode {
        self.mode
    }

    pub fn live_vm_count(&self) -> usize {
        self.engine.as_ref().map_or(0, JsEngine::live_vm_count)
    }

    /// Checks whether `origin` is permitted by this actor's declared network grants.
    pub fn check_origin_grant(&self, url: &str) -> Result<(), RuntimeFault> {
        if !matches!(
            self.mode,
            ExecutionMode::StatefulActor | ExecutionMode::DrivenVerify
        ) {
            return Err(RuntimeFault::ForbiddenGlobal {
                name: "fetch".into(),
            });
        }
        let origin = parse_actor_origin(url).ok_or_else(|| RuntimeFault::BadArguments {
            detail: format!("invalid URL origin: {url}"),
        })?;
        if !self.allowed_origins.contains(&origin) {
            return Err(RuntimeFault::ForbiddenGlobal {
                name: format!("fetch({}://{}:{})", origin.scheme, origin.host, origin.port),
            });
        }
        Ok(())
    }

    /// Execute a turn on the instance captured at dispatch.
    /// In `BuildBake` mode, any clock or entropy read taints and refuses the call (`LLP 1209.001` D1).
    pub fn call_turn(
        &mut self,
        instance: &ActorInstance,
        module: &CompiledModule,
        export: &str,
        args: &[PlanValue],
        signature: Option<&CallSignature>,
    ) -> Result<(ActorInstance, CallOutcome), RuntimeFault> {
        self.admit(instance)?;
        if self.mode == ExecutionMode::StatefulActor {
            return self.guarded(|a| {
                a.prepare(ModuleRef::Borrowed(module), None)?;
                let engine = a.engine.as_mut().unwrap();
                let exports = a.realm.as_ref().unwrap().exports;
                let mut turn = Turn {
                    vm: engine.pooled_vm.as_mut().unwrap(),
                    config: &engine.config,
                    instance,
                    diagnostics: &mut a.diagnostics,
                };
                let bytes = turn
                    .invoke(exports, export, ArgsInput::Values(args), signature)
                    .and_then(|root| {
                        turn.encode(root, export, signature.and_then(|s| s.result.as_ref()))
                    });
                turn.vm.pop_roots(exports + 1);
                if !bytes.as_ref().is_err_and(|fault| fault.retires_vm()) {
                    turn.park();
                }
                Ok((instance.clone(), engine.outcome(bytes?, &engine.host_state)))
            });
        }
        let engine = self.engine.as_mut().unwrap();
        let outcome = engine.call_stateless(module, export, args, signature)?;
        if self.mode == ExecutionMode::BuildBake
            && (outcome.entropy_draws > 0 || outcome.clock_reads > 0)
        {
            return Err(RuntimeFault::ForbiddenGlobal {
                name: "render=build tainted by a clock or entropy read".into(),
            });
        }
        Ok((instance.clone(), outcome))
    }

    /// Deterministic actor timer scheduling for `StatefulActor` / `DrivenVerify`.
    pub fn schedule_timer(
        &mut self,
        delay_ms: i64,
        repeat_ms: Option<i64>,
        label: impl Into<String>,
    ) -> Result<u64, RuntimeFault> {
        if self.state != ActorState::Running {
            return Err(RuntimeFault::EngineRetired {
                prior_fault: "actor is shutting down".into(),
            });
        }
        if matches!(
            self.mode,
            ExecutionMode::StatelessCall | ExecutionMode::BuildBake
        ) {
            return Err(RuntimeFault::ForbiddenGlobal {
                name: "setTimeout".into(),
            });
        }
        let id = self.next_timer_id;
        self.next_timer_id = self.next_timer_id.saturating_add(1);
        let fire_at_ms = self.now_ms.saturating_add(delay_ms.max(0));
        self.timers.insert(
            id,
            ScheduledTimer {
                id,
                fire_at_ms,
                repeat_ms: repeat_ms.map(|r| r.max(1)),
                label: label.into(),
            },
        );
        Ok(id)
    }

    pub fn cancel_timer(&mut self, id: u64) -> bool {
        self.timers.remove(&id).is_some()
    }

    /// Advances the seekable actor clock and returns due timers in deterministic `(fire_at_ms, id)` order.
    pub fn advance_clock_ms(&mut self, delta_ms: i64) -> Vec<ScheduledTimer> {
        self.now_ms = self.now_ms.saturating_add(delta_ms.max(0));
        if let Some(engine) = &mut self.engine {
            let fixed = Some(self.now_ms);
            if let Some(realm) = &self.realm {
                engine.fixed_now_ms = fixed;
                realm.fixed.set(fixed);
                let vm = engine.pooled_vm.as_mut().unwrap();
                crate::clock::bind(vm, realm.clock, fixed, engine.counters.clone());
            } else {
                engine.set_fixed_now_ms(fixed);
            }
        }
        let mut due: Vec<ScheduledTimer> = self
            .timers
            .values()
            .filter(|t| t.fire_at_ms <= self.now_ms)
            .cloned()
            .collect();
        due.sort_by_key(|t| (t.fire_at_ms, t.id));
        for timer in &due {
            if let Some(period) = timer.repeat_ms {
                if let Some(entry) = self.timers.get_mut(&timer.id) {
                    entry.fire_at_ms = self.now_ms.saturating_add(period);
                }
            } else {
                self.timers.remove(&timer.id);
            }
        }
        due
    }

    /// Orderly `LLP 1192` D4 shutdown: refuses new turns, cancels pending timers, and drops the VM.
    pub fn begin_shutdown(&mut self) -> usize {
        self.state = ActorState::ShuttingDown;
        let cancelled = self.timers.len();
        self.retire();
        self.engine = None;
        self.state = ActorState::Closed;
        cancelled
    }
}

impl Pending {
    fn finish(
        pending: &mut Vec<Self>,
        i: usize,
        result: Result<Vec<u8>, RuntimeFault>,
    ) -> Result<(ActorTicket, Reply), RuntimeFault> {
        let reply = match result {
            Ok(bytes) => Ok(bytes),
            Err(fault) if fault.retires_vm() => return Err(fault),
            Err(fault) => Err(fault.to_call_failure(&pending[i].source)),
        };
        Ok((pending.swap_remove(i).ticket, Reply::Called(reply)))
    }
}

struct Turn<'a> {
    vm: &'a mut Vm,
    config: &'a EngineConfig,
    instance: &'a ActorInstance,
    diagnostics: &'a mut Diagnostics,
}

impl Turn<'_> {
    fn invoke(
        &mut self,
        exports: usize,
        source: &str,
        args: ArgsInput<'_>,
        sig: Option<&CallSignature>,
    ) -> Result<usize, RuntimeFault> {
        let shapes = sig.map(|s| s.args.as_slice());
        let params = match args {
            ArgsInput::Values(values) => crate::encode_plan_args_to_vm(self.vm, values, shapes),
            ArgsInput::Bytes(bytes) | ArgsInput::ValidatedBytes(bytes) => {
                crate::decode_plan_bytes_args_to_vm(self.vm, bytes, shapes)
            }
        }?;
        let saved = params.start;
        let value = Host::invoke(self.vm, self.config, exports, source, params);
        self.vm.pop_roots(saved);
        let root = value.map(|v| self.vm.push_root(v));
        self.drain(root).inspect_err(|_| self.vm.pop_roots(saved))
    }

    fn encode(
        &mut self,
        root: usize,
        source: &str,
        shape: Option<&Shape>,
    ) -> Result<Vec<u8>, RuntimeFault> {
        let value = self.vm.root_at(root);
        self.vm.mark_promise_rejection_observed(value);
        let result = crate::unwrap_promise(self.vm, value, source, self.config)
            .and_then(|v| Host::encode(self.vm, self.config, v, shape));
        self.drain(result)
    }

    fn report(&mut self, fault: RuntimeFault) {
        // Reserve space for both counts, even at u64::MAX. Charge the
        // allocated strings, including an application error's optional code.
        const TEXT_LIMIT: usize = crate::host::CONSOLE_BYTES_PER_CALL - 128;
        const ENTRY_LIMIT: usize = 64;
        let log = &mut *self.diagnostics;
        let bytes = match &fault {
            RuntimeFault::RuntimeError {
                detail,
                source_code,
            } => detail.capacity() + source_code.as_ref().map_or(0, String::capacity),
            _ => fault.to_string().len(),
        };
        if log.first_drop.is_some()
            || log.entries.len() == ENTRY_LIMIT
            || bytes > TEXT_LIMIT - log.bytes
        {
            log.first_drop.get_or_insert_with(|| self.instance.clone());
            log.dropped = log.dropped.saturating_add(1);
        } else {
            log.bytes += bytes;
            log.entries.push((self.instance.clone(), fault));
        }
    }

    fn park(&mut self) {
        self.vm.set_deadline(None);
        let (reasons, overflow) = self.vm.take_unhandled_rejections();
        for reason in reasons {
            let text = self.vm.inspect_thrown(reason).summary;
            self.report(RuntimeFault::runtime_error(crate::one_line(&text)));
        }
        if overflow > 0 {
            let log = &mut *self.diagnostics;
            log.first_drop.get_or_insert_with(|| self.instance.clone());
            log.vm_overflow = log.vm_overflow.saturating_add(overflow as u64);
        }
    }

    // Keep draining after a guest throw so its remaining jobs cannot escape
    // into the next turn. A containment fault always takes precedence.
    fn drain<T>(&mut self, mut result: Result<T, RuntimeFault>) -> Result<T, RuntimeFault> {
        loop {
            if result.as_ref().is_err_and(|f| f.retires_vm()) {
                return result;
            }
            let vm = &mut *self.vm;
            let jobs = vm.drain_microtasks();
            let timed = vm.budget_exhausted() || matches!(jobs, Err(VmError::BudgetExceeded));
            let oom = vm.memory_exhausted() || matches!(jobs, Err(VmError::OutOfMemory));
            if timed || oom {
                return Err(crate::exc_fault(
                    self.config,
                    crate::ExcFacts::contained(timed, oom),
                ));
            }
            match jobs {
                Ok(()) => return result,
                Err(VmError::Thrown(_)) => {
                    let fault = crate::exc_fault(
                        self.config,
                        crate::exc_facts(vm, vm.roots.pending_exception),
                    );
                    if result.is_ok() || fault.retires_vm() {
                        result = Err(fault);
                    } else {
                        self.report(fault);
                    }
                }
                Err(e) => {
                    return Err(RuntimeFault::EngineRetired {
                        prior_fault: e.to_string(),
                    })
                }
            }
        }
    }
}

fn parse_actor_origin(url: &str) -> Option<Origin> {
    let origin = origin_of(url).ok()?;
    matches!(origin.scheme.as_str(), "https" | "http" | "wss" | "ws").then_some(origin)
}

#[test]
fn runtime_panic_retires_the_live_instance() {
    let mut actor =
        IbexActorRuntime::new(EngineConfig::default(), 1, ExecutionMode::StatefulActor, [])
            .unwrap();
    let module = exact_js_ibex_compile::compile_module(
        "actor.ts",
        "let n = 0; export function count() { return ++n; }",
    )
    .unwrap();
    let old = actor.instance();
    actor.call_turn(&old, &module, "count", &[], None).unwrap();
    let fault = actor.guarded::<()>(|_| panic!("VM trap")).unwrap_err();
    assert!(matches!(fault, RuntimeFault::EngineRetired { .. }));
    assert_eq!(actor.live_vm_count(), 0);
    assert_ne!(actor.instance(), old);
    let (_, result) = actor
        .call_turn(&actor.instance(), &module, "count", &[], None)
        .unwrap();
    assert_eq!(result.value_bytes, PlanValue::Number(1.).to_bytes());
}
