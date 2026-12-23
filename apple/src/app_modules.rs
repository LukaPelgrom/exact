//! Session-owned Swift calls. Only a copy of a call's data crosses the main-actor boundary.
//! The engine retains sole authority to admit a reply (LLP 1172.008.003 D4).
use super::{let_or_return, return_if, CoreEngine, Session};
use exact_engine_api::{
    Call, CallFailure, CallFailureKind, CapabilityInfo, ContentOwnerId, Engine, Reply, Verdict,
};
use exact_js_value::Shape;
use exact_plan::{Plan, Value};
use std::collections::BTreeMap;
use std::ffi::c_void;

pub(crate) type ModuleResult = Result<Vec<u8>, CallFailure>;
type Finish = Box<dyn FnOnce(Option<ModuleResult>) + Send>;

#[cfg(feature = "ibex-carrier")]
pub(crate) struct Nested<C> {
    pub(crate) capability: C,
    pub(crate) request: exact_js_ibex::LocalRequest,
    pub(crate) complete: Completion,
}

struct Live<C> {
    capability: C,
    shape: Shape,
    sequence: u64,
    complete: Option<Completion>,
}

impl<C> Drop for Live<C> {
    fn drop(&mut self) {
        if let Some(finish) = self.complete.take() {
            (finish.send)(None);
        }
    }
}

pub struct Pending<C> {
    next: u64,
    #[cfg(feature = "ibex-carrier")]
    pub(crate) inbox: Vec<Nested<C>>,
    pub(crate) ordinary: Vec<Call<C>>,
    live: BTreeMap<u64, Live<C>>,
}

impl<C> Default for Pending<C> {
    fn default() -> Self {
        Self {
            next: 0,
            #[cfg(feature = "ibex-carrier")]
            inbox: Vec::new(),
            ordinary: Vec::new(),
            live: BTreeMap::new(),
        }
    }
}

pub type Receive = unsafe extern "C" fn(
    *mut c_void,
    u64,
    u64,
    u64,
    u64,
    bool,
    u32,
    u32,
    *const u8,
    usize,
    *const u8,
    usize,
);
pub type Cancel = unsafe extern "C" fn(*mut c_void, u64);

pub(crate) fn wire(
    plan: &Plan,
    row: &exact_plan::ModulesRow,
    args: &[u8],
) -> Result<(Vec<u8>, Shape), String> {
    let source = &plan.sources[row.source.0 as usize];
    let Value::List(values) = Value::from_bytes(args).map_err(|e| e.to_string())? else {
        return Err("native arguments must form a list".into());
    };
    let body = match (values.len(), source.params.len) {
        (0, 0) => b"{}".to_vec(),
        (1, 1) => {
            let ty = plan.source_param(source.params.iter().next().unwrap()).ty;
            let shape = Shape::from_plan(plan, ty)?;
            serde_json::to_vec(&exact_js_value::to_json(&values[0], &shape)?)
                .map_err(|e| e.to_string())?
        }
        _ => return Err("native arguments must match the declared options".into()),
    };
    Ok((body, Shape::from_plan(plan, source.ty)?))
}

pub(crate) fn decode_value(
    shape: &Shape,
    body: &[u8],
) -> Result<Vec<u8>, (CallFailureKind, String)> {
    std::str::from_utf8(body)
        .map_err(|e| (CallFailureKind::BadArguments, e.to_string()))
        .and_then(|text| {
            exact_js_value::from_json_text(text, shape)
                .map(|value| value.to_bytes())
                .map_err(|e| (CallFailureKind::BadArguments, e))
        })
}

/// Only the integer check carries a public message. Provider errors carry at most a category.
pub fn provider_reply(success: bool, body: &[u8]) -> Result<&[u8], CallFailure> {
    return_if!(success => Ok(body));
    if let Some(message) = body
        .strip_prefix(b"unsafeInteger\0")
        .and_then(|text| std::str::from_utf8(text).ok())
        .filter(|text| !text.is_empty())
    {
        return Err(CallFailure::new(CallFailureKind::Unavailable, message));
    }
    let (kind, code) = match body {
        b"busy" => (CallFailureKind::Unavailable, Some("busy")),
        b"invalidArgument" => (CallFailureKind::BadArguments, Some("invalidArgument")),
        _ => (CallFailureKind::Unavailable, None),
    };
    Err(CallFailure::with_source_code(
        kind,
        "native provider declined the request",
        code.map(str::to_owned),
    ))
}

type Ticket = <CoreEngine as Engine>::Capability;

pub(crate) struct Completion {
    #[cfg(feature = "data-actor")]
    pub(crate) actor: Option<crate::mac_calls::actor::Lease>,
    pub(crate) send: Finish,
}

fn live(engine: &CoreEngine, cap: &Ticket, _finish: Option<&Completion>) -> bool {
    #[cfg(feature = "data-actor")]
    if let Some(lease) = _finish.and_then(|f| f.actor.as_ref()) {
        return lease.live(engine.navigation_epoch());
    }
    engine.accepts_reply(cap)
}

/// Owned call data for a synchronous Swift callback, or for the AppKit worker mailbox.
pub enum Notice {
    Cancel(u64),
    Start {
        id: u64,
        stamp: CapabilityInfo,
        stream: bool,
        gesture: bool,
        origin: Option<ContentOwnerId>,
        target: String,
        args: Vec<u8>,
    },
}

impl Notice {
    /// # Safety
    /// The callbacks copy borrowed bytes synchronously and must not reenter the session.
    pub unsafe fn send(self, owner: *mut c_void, receive: Receive, cancel: Cancel) {
        match self {
            Self::Cancel(id) => cancel(owner, id),
            Self::Start {
                id,
                stamp,
                gesture,
                origin,
                target,
                args,
                ..
            } => receive(
                owner,
                id,
                stamp.session,
                stamp.generation,
                stamp.owner,
                gesture,
                origin.map_or(0, |id| id.node),
                origin.map_or(0, |id| id.generation),
                target.as_ptr(),
                target.len(),
                args.as_ptr(),
                args.len(),
            ),
        }
    }
}

#[derive(Default)]
pub struct Inbox {
    #[cfg(feature = "ibex-carrier")]
    pub(crate) requests: Vec<Nested<Ticket>>,
}

impl Pending<Ticket> {
    pub fn append(&mut self, _inbox: &mut Inbox) {
        #[cfg(feature = "ibex-carrier")]
        self.inbox.append(&mut _inbox.requests);
    }

    pub fn take_ordinary(&mut self) -> Vec<Call<Ticket>> {
        std::mem::take(&mut self.ordinary)
    }

    pub fn collect(&mut self, engine: &mut CoreEngine, activated: bool) -> Vec<Notice> {
        let mut changes = Vec::new();
        self.live.retain(|ticket, request| {
            let live = live(engine, &request.capability, request.complete.as_ref());
            if !live {
                changes.push(Notice::Cancel(*ticket));
            }
            live
        });
        let mut ready: Vec<(_, _, _, Option<Completion>, _, _)> = Vec::new();
        for (call, activated, origin) in engine.take_module_calls(activated) {
            let plan = engine.plan();
            let Some(row) = plan
                .module_named(&call.source)
                .filter(|m| plan.str(m.package).starts_with("local/"))
            else {
                self.ordinary.push(call);
                continue;
            };
            let gesture = activated
                && plan
                    .mutations
                    .iter()
                    .any(|m| plan.str(m.name) == call.target);
            ready.push((call.capability, row, call.args, None, gesture, origin));
        }
        #[cfg(feature = "ibex-carrier")]
        for nested in self.inbox.drain(..) {
            let plan = engine.plan();
            let Some(row) = plan.modules.iter().find(|m| {
                plan.str(m.package) == nested.request.package
                    && plan.str(m.declared) == nested.request.operation
                    && nested.request.package.starts_with("local/")
            }) else {
                (nested.complete.send)(Some(Err(CallFailure::new(
                    CallFailureKind::UnknownSource,
                    "unlinked app operation",
                ))));
                continue;
            };
            ready.push((
                nested.capability,
                row,
                nested.request.args,
                Some(nested.complete),
                false,
                None,
            ));
        }
        #[cfg(feature = "ibex-carrier")]
        if self.inbox.capacity() > 32 {
            self.inbox.shrink_to(16);
        }
        let mut rejections = vec![];
        for (capability, row, bytes, complete, gesture, origin) in ready {
            if !live(engine, &capability, complete.as_ref()) {
                if let Some(finish) = complete {
                    (finish.send)(None);
                }
                continue;
            }
            let plan = engine.plan();
            let target = format!("{}.{}", plan.str(row.package), plan.str(row.declared));
            let (args, shape) = match wire(plan, row, &bytes) {
                Ok(result) => result,
                Err(message) => {
                    let failure = CallFailure::new(CallFailureKind::BadArguments, message);
                    if let Some(finish) = complete {
                        (finish.send)(Some(Err(failure)));
                    } else {
                        rejections.push((capability, failure));
                    }
                    continue;
                }
            };
            let stamp = CoreEngine::info(&capability);
            self.next += 1;
            let id = self.next;
            self.live.insert(
                id,
                Live {
                    capability,
                    shape,
                    complete,
                    sequence: 0,
                },
            );
            changes.push(Notice::Start {
                id,
                stamp,
                stream: row.live,
                gesture,
                origin,
                target,
                args,
            });
        }
        for (capability, failure) in rejections {
            let _ = engine.deliver(&capability, Reply::Called(Err(failure)));
        }

        changes
    }

    pub fn publish(&mut self, engine: &mut CoreEngine, ticket: u64, body: &[u8]) -> Verdict {
        let_or_return!(Some(request) = self.live.get_mut(&ticket) => Verdict::Dropped);
        return_if!(request.complete.is_some() => Verdict::Dropped);
        let Ok(value) = std::str::from_utf8(body)
            .map_err(|e| e.to_string())
            .and_then(|text| exact_js_value::from_json_text(text, &request.shape))
        else {
            return Verdict::Dropped;
        };
        let_or_return!(Some(sequence) = request.sequence.checked_add(1) => Verdict::Dropped);
        let verdict = engine.publish_module_value(&request.capability, sequence, value);
        if verdict == Verdict::Accepted {
            request.sequence = sequence;
        }
        verdict
    }

    pub fn complete(
        &mut self,
        engine: &mut CoreEngine,
        ticket: u64,
        result: Result<impl AsRef<[u8]>, CallFailure>,
    ) -> Verdict {
        let_or_return!(Some(mut request) = self.live.remove(&ticket) => Verdict::Dropped);
        return_if!(!live(engine, &request.capability, request.complete.as_ref()) => Verdict::Dropped);
        let value = result.and_then(|body| {
            decode_value(&request.shape, body.as_ref())
                .map_err(|(kind, message)| CallFailure::new(kind, message))
        });
        if let Some(finish) = request.complete.take() {
            (finish.send)(Some(value));
            return Verdict::Idle;
        }

        engine.deliver(&request.capability, Reply::Called(value))
    }
}

/// # Safety
/// The pointer is a live, exclusive Core session. The callbacks copy borrowed
/// bytes synchronously and must not reenter the session.
#[no_mangle]
pub unsafe extern "C" fn exact_app_modules_take(
    raw: *mut c_void,
    owner: *mut c_void,
    activated: bool,
    receive: Receive,
    cancel: Cancel,
) {
    let Some(session) = raw.cast::<Session>().as_mut() else {
        return;
    };
    let settle = session.settler();
    let Some(loaded) = session.engine.as_mut() else {
        return;
    };

    let pending = session.modules.get_or_insert_with(Pending::default);
    let before = loaded.engine.next_turn_index();
    for notice in pending.collect(&mut loaded.engine, activated) {
        notice.send(owner, receive, cancel);
    }
    if before != loaded.engine.next_turn_index() {
        settle(loaded);
    }
}

/// # Safety
/// The pointer is an exclusively borrowed Core session.
#[no_mangle]
pub unsafe extern "C" fn exact_app_modules_live(raw: *mut c_void, ticket: u64) -> bool {
    let_or_return!(Some(session) = raw.cast::<Session>().as_ref() => false);
    let_or_return!(Some(pending) = session.modules.as_ref() => false);
    let_or_return!(Some(request) = pending.live.get(&ticket) => false);
    session.engine.as_ref().is_some_and(|loaded| {
        live(
            &loaded.engine,
            &request.capability,
            request.complete.as_ref(),
        )
    })
}

// Publishing a sample settles on acceptance. Completing a call settles only
// when the reply advanced the engine, which a nested call need not do.
unsafe fn update_modules(
    raw: *mut c_void,
    update: impl FnOnce(&mut Pending<Ticket>, &mut CoreEngine) -> bool,
) -> bool {
    let_or_return!(Some(session) = raw.cast::<Session>().as_mut() => false);
    let settle = session.settler();
    let_or_return!(Some(pending) = session.modules.as_mut() => false);
    let_or_return!(Some(loaded) = session.engine.as_mut() => false);
    return_if!(!update(pending, &mut loaded.engine) => false);
    settle(loaded);
    true
}

/// # Safety
/// The caller exclusively owns this live session.
#[cfg(not(exact_host_appkit))]
#[no_mangle]
pub unsafe extern "C" fn exact_app_modules_retire(raw: *mut c_void, ticket: u64) -> bool {
    update_modules(raw, |pending, engine| {
        let_or_return!(Some(request) = pending.live.remove(&ticket) => false);
        engine.retire_module_call(&request.capability) == Verdict::Accepted
    })
}

/// # Safety
/// The caller exclusively owns this live session. The sample bytes remain
/// readable until return and the provider does not reenter the engine.
#[no_mangle]
pub unsafe extern "C" fn exact_app_modules_publish(
    raw: *mut c_void,
    ticket: u64,
    bytes: *const u8,
    length: usize,
) -> bool {
    update_modules(raw, |pending, engine| {
        !bytes.is_null()
            && pending.publish(engine, ticket, std::slice::from_raw_parts(bytes, length))
                == Verdict::Accepted
    })
}

/// # Safety
/// The caller exclusively owns this live Core session. The byte range remains
/// readable until return. Each ticket may be redeemed at most once.
#[no_mangle]
pub unsafe extern "C" fn exact_app_modules_reply(
    raw: *mut c_void,
    ticket: u64,
    success: bool,
    bytes: *const u8,
    length: usize,
) -> bool {
    update_modules(raw, |pending, engine| {
        let body = if bytes.is_null() {
            &[]
        } else {
            std::slice::from_raw_parts(bytes, length)
        };
        let before = engine.next_turn_index();
        let _ = pending.complete(engine, ticket, provider_reply(success, body));
        before != engine.next_turn_index()
    })
}
