//! Off-main app work for Apple sessions (LLP 1208, LLP 1252, P2, P14).
//! Only owned requests cross the thread boundary. Session pointers stay on the caller's thread.
#[cfg(all(feature = "ibex-carrier", any(exact_app_http, test)))]
use crate::url_session;
use crate::{BootBytes, Interim, Session};
use exact_engine_api::{Call, CallFailure, CallFailureKind, Engine, Reply};
#[cfg(feature = "ibex-carrier")]
use exact_js_ibex::IbexAppCarrier;
use std::{
    ffi::{c_char, c_void, CStr},
    slice,
    sync::mpsc,
    thread,
};

#[cfg(exact_mac_store)]
mod app_store {
    // Invalidate this crate when an app library changes at the same path.
    const _: Option<&str> = option_env!("EXACT_MAC_STORE_REVISION");
    include!(env!("EXACT_MAC_STORE"));
}

type Ticket = <Interim as Engine>::Capability;
#[cfg(all(feature = "ibex-carrier", any(exact_app_http, test)))]
type Calls = exact_js_ibex::capsec_carriers::HttpCalls<Ticket>;
type Batch = Vec<Call<Ticket>>;
type Answers = Vec<(Ticket, Reply)>;
type Callback = unsafe extern "C" fn(*mut c_void);
type Notify = unsafe extern "C" fn(*mut c_void, bool);

struct Wake {
    context: *mut c_void,
    notify: Notify,
    release: Callback,
}

// Swift hands over a retained callback box. It can only post to the main queue.
unsafe impl Send for Wake {}
impl Wake {
    fn post(&self, refused: bool) {
        unsafe { (self.notify)(self.context, refused) }
    }
}
impl Drop for Wake {
    fn drop(&mut self) {
        unsafe { (self.release)(self.context) }
    }
}

struct Runtime {
    #[cfg(all(feature = "ibex-carrier", any(exact_app_http, test)))]
    http: std::sync::Weak<Calls>,
    #[cfg(exact_mac_store)]
    store: Result<app_store::Store, String>,
    #[cfg(feature = "ibex-carrier")]
    ibex: Result<IbexAppCarrier, String>,
}

impl Runtime {
    fn open(plan: &[u8], bytecode: Vec<u8>, library: String) -> Self {
        #[cfg(not(exact_mac_store))]
        drop(library);
        #[cfg(not(feature = "ibex-carrier"))]
        let _ = (plan, bytecode);
        Self {
            #[cfg(all(feature = "ibex-carrier", any(exact_app_http, test)))]
            http: Default::default(),
            #[cfg(feature = "ibex-carrier")]
            ibex: IbexAppCarrier::from_bytes(plan, bytecode, Default::default()),
            #[cfg(exact_mac_store)]
            store: app_store::Store::open(library.into()),
        }
    }

    fn unavailable(message: &str) -> Reply {
        Reply::Called(Err(CallFailure::new(CallFailureKind::Unavailable, message)))
    }

    #[cfg(exact_mac_store)]
    fn discard(&mut self) -> bool {
        use exact_plan::Value;
        let args = Value::list(vec![]).to_bytes();
        let Reply::Called(Ok(bytes)) = self.call(None, "discardDraft", &args) else {
            return false;
        };
        Value::from_bytes(&bytes).ok() == Some(Value::Bool(true))
    }

    #[cfg(any(exact_mac_store, not(feature = "app-modules")))]
    fn call(
        &mut self,
        target: Option<(&str, exact_engine_api::Kind)>,
        name: &str,
        args: &[u8],
    ) -> Reply {
        // The compiled archive fixes which calls may reach local storage. A JavaScript
        // exception must never cause a request to fall through to the other provider.
        #[cfg(exact_mac_store)]
        if !cfg!(feature = "ibex-carrier")
            || env!("EXACT_MAC_STORE_SOURCES").lines().any(|n| n == name)
        {
            return match &mut self.store {
                Ok(store) => store.call(name, args),
                Err(error) => Self::unavailable(error),
            };
        }
        #[cfg(feature = "ibex-carrier")]
        {
            match &mut self.ibex {
                Ok(ibex) => ibex.reply(target, name, args),
                Err(error) => Self::unavailable(error),
            }
        }
        #[cfg(not(feature = "ibex-carrier"))]
        unreachable!()
    }
}

#[cfg(all(feature = "app-modules", feature = "ibex-carrier"))]
mod modules;

#[cfg(feature = "data-actor")]
pub(crate) mod actor;

enum Request {
    #[cfg(all(feature = "ibex-carrier", any(exact_app_http, test)))]
    Configure(url_session::Sender<Ticket>),
    #[cfg(feature = "data-actor")]
    Reset(actor::Scope),
    #[cfg(feature = "data-actor")]
    Close,
    #[cfg(all(feature = "app-modules", feature = "ibex-carrier"))]
    Complete(modules::Completion),
    Calls(Batch, #[cfg(feature = "data-actor")] actor::Lease),
    #[cfg(exact_mac_store)]
    Discard(Wake),
}

struct Worker {
    #[cfg(all(feature = "ibex-carrier", any(exact_app_http, test)))]
    http: std::sync::Arc<Calls>,
    requests: mpsc::Sender<Request>,
    replies: mpsc::Receiver<Answers>,
    #[cfg(feature = "data-actor")]
    issued: actor::Issued,
    #[cfg(feature = "data-actor")]
    scope: actor::Scope,
    waiting: usize,
    #[cfg(all(feature = "app-modules", feature = "ibex-carrier"))]
    nested: mpsc::Receiver<modules::Dispatch>,
}

impl Worker {
    fn start(
        plan: BootBytes,
        bytecode: Vec<u8>,
        library: String,
        wake: Wake,
        #[cfg(feature = "data-actor")] source: &'static str,
    ) -> Result<Self, String> {
        let (requests, receive) = mpsc::channel();
        let (send, replies) = mpsc::channel();
        #[cfg(all(feature = "app-modules", feature = "ibex-carrier"))]
        let (dispatch, nested) = mpsc::channel();
        #[cfg(feature = "data-actor")]
        let scope = actor::Scope::default();
        #[cfg(feature = "data-actor")]
        let initial = scope.clone();
        thread::Builder::new()
            .name("exact.mac.calls".into())
            .spawn(move || {
                #[cfg(feature = "data-actor")]
                let Ok(actor) = actor::Actor::new(source, initial, &bytecode) else {
                    wake.post(true);
                    return;
                };
                let mut runtime = Runtime::open(&plan, bytecode, library);
                drop(plan);
                #[cfg(all(feature = "app-modules", feature = "ibex-carrier"))]
                let mut jobs = modules::Jobs::new(
                    dispatch,
                    #[cfg(feature = "data-actor")]
                    actor,
                );
                #[cfg(feature = "ibex-carrier")]
                if runtime.ibex.is_err() {
                    wake.post(true);
                }
                for request in receive {
                    let answers = match request {
                        #[cfg(all(feature = "ibex-carrier", any(exact_app_http, test)))]
                        Request::Configure(sender) => {
                            runtime.http = sender.owner.clone();
                            runtime.ibex = runtime.ibex.and_then(|ibex| {
                                ibex.with_http_transport(std::sync::Arc::new(sender))
                            });
                            if runtime.ibex.is_err() {
                                wake.post(true);
                            }
                            continue;
                        }
                        #[cfg(feature = "data-actor")]
                        Request::Reset(scope) => jobs.actor.reset(scope),
                        #[cfg(feature = "data-actor")]
                        Request::Close => break,
                        #[cfg(all(feature = "app-modules", feature = "ibex-carrier"))]
                        Request::Complete(done) => {
                            #[cfg(any(exact_app_http, test))]
                            Calls::enter(&runtime.http, done.ticket);
                            jobs.complete(done)
                        }
                        #[cfg(feature = "data-actor")]
                        Request::Calls(batch, lease) => jobs.start(&mut runtime, batch, lease),
                        #[cfg(all(
                            feature = "app-modules",
                            feature = "ibex-carrier",
                            not(feature = "data-actor")
                        ))]
                        Request::Calls(batch) => jobs.start(&mut runtime, batch),
                        #[cfg(not(all(feature = "app-modules", feature = "ibex-carrier")))]
                        Request::Calls(batch) => batch
                            .into_iter()
                            .map(|call| {
                                #[cfg(all(feature = "ibex-carrier", any(exact_app_http, test)))]
                                Calls::enter(&runtime.http, Interim::info(&call.capability).ticket);
                                let result = runtime.call(
                                    Some((&call.target, Interim::info(&call.capability).kind())),
                                    &call.source,
                                    &call.args,
                                );
                                (call.capability, result)
                            })
                            .collect::<Answers>(),
                        #[cfg(exact_mac_store)]
                        Request::Discard(done) => {
                            done.post(!runtime.discard());
                            continue;
                        }
                    };
                    if !answers.is_empty() && send.send(answers).is_err() {
                        break;
                    }
                    wake.post(false);
                }
                #[cfg(feature = "data-actor")]
                {
                    jobs.actor.vm.begin_shutdown();
                    drop(jobs.actor.answers());
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(Self {
            requests,
            replies,
            #[cfg(all(feature = "ibex-carrier", any(exact_app_http, test)))]
            http: Default::default(),
            waiting: 0,
            #[cfg(feature = "data-actor")]
            issued: actor::Issued::new(source),
            #[cfg(feature = "data-actor")]
            scope,
            #[cfg(all(feature = "app-modules", feature = "ibex-carrier"))]
            nested,
        })
    }

    fn exchange(
        &mut self,
        next: impl FnOnce(&mut Self, Answers) -> Result<Batch, String>,
    ) -> Result<(), String> {
        let mut answers = Vec::new();
        while self.waiting != 0 {
            match self.replies.try_recv() {
                Ok(replies) => {
                    self.waiting -= replies.len();
                    if answers.is_empty() {
                        answers = replies;
                    } else {
                        answers.extend(replies);
                    }
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    return Err("Mac app worker stopped".into())
                }
            };
        }
        #[cfg(not(all(feature = "app-modules", feature = "ibex-carrier")))]
        if self.waiting != 0 {
            return Ok(());
        }
        #[cfg(all(feature = "ibex-carrier", any(exact_app_http, test)))]
        self.http
            .finish(answers.iter().map(|a| Interim::info(&a.0).ticket));
        let calls = next(self, answers)?;
        #[cfg(all(feature = "ibex-carrier", any(exact_app_http, test)))]
        for call in &calls {
            let ticket = Interim::info(&call.capability).ticket;
            self.http.issue(ticket, call.capability.clone());
        }
        #[cfg(feature = "data-actor")]
        self.issued.record(&calls, self.scope.epoch);
        if !calls.is_empty() {
            self.waiting += calls.len();
            self.requests
                .send(Request::Calls(
                    calls,
                    #[cfg(feature = "data-actor")]
                    self.scope.capture(),
                ))
                .map_err(|_| "Mac app worker closed")?;
        }
        Ok(())
    }

    #[cfg(all(feature = "app-modules", feature = "ibex-carrier"))]
    fn drain_nested(&self) -> impl Iterator<Item = crate::app_modules::Nested<Ticket>> + '_ {
        self.nested
            .try_iter()
            .map(move |work| work.bind(self.requests.clone()))
    }

    fn pump(&mut self, session: &mut Session) -> Result<(), String> {
        #[cfg(all(feature = "ibex-carrier", any(exact_app_http, test)))]
        {
            let engine = &session.engine()?.engine;
            self.http.retain(|cap| engine.accepts_reply(cap));
        }
        #[cfg(all(feature = "app-modules", feature = "ibex-carrier"))]
        for work in self.drain_nested() {
            let pending = session.modules.as_mut().ok_or("provider host missing")?;
            pending.inbox.push(work);
        }
        self.exchange(|_worker, answers| {
            for (ticket, reply) in answers {
                // Only the engine can decide whether a reply still applies after navigation.
                let settle = session.settler();
                let loaded = session.engine()?;
                let before = loaded.engine.next_turn_index();
                #[cfg(feature = "data-actor")]
                let reply = _worker.issued.settle(
                    ticket.info().ticket,
                    loaded.engine.navigation_epoch(),
                    reply,
                );
                let _ = loaded.engine.deliver(&ticket, reply);
                if before != loaded.engine.next_turn_index() {
                    settle(loaded);
                }
            }
            #[cfg(feature = "data-actor")]
            {
                // A reply handler can itself reset navigation before issuing the next call.
                let engine = &mut session.engine()?.engine;
                engine.sync_auth_fence();
                let epoch = engine.navigation_epoch();
                if epoch != _worker.scope.epoch {
                    _worker.scope.advance(epoch);
                    _worker
                        .requests
                        .send(Request::Reset(_worker.scope.clone()))
                        .map_err(|_| "actor worker closed")?;
                }
            }
            session.ordinary_calls()
        })
    }
}

/// Forward nested app.ts calls to the thread that owns the plan and engine.
/// An idle turn leaves the shared inbox unlocked.
///
/// # Safety
/// The live app worker belongs to the session and is exclusively borrowed on main.
#[doc(hidden)]
#[cfg(feature = "app-modules")]
pub unsafe fn take_worker_modules(
    raw: *mut c_void,
    push: impl FnOnce(&mut dyn FnMut(&mut crate::app_modules::Inbox)),
) -> bool {
    #[cfg(feature = "ibex-carrier")]
    if let Some(worker) = raw.cast::<Worker>().as_mut() {
        let mut iter = worker.drain_nested();
        if let Some(first) = iter.next() {
            // Drain the channel before locking the inbox. A single call needs no batch allocation.
            let mut batch = core::iter::once(first).chain(iter.collect::<Vec<_>>());
            push(&mut |inbox| inbox.requests.extend(&mut batch));
            return true;
        }
    }
    #[cfg(not(feature = "ibex-carrier"))]
    let _ = (raw, push);
    false
}

/// Report nested imports ready for Swift without redeeming any engine replies.
///
/// # Safety
/// Non-null pointers belong to the same live window, exclusively borrowed on main.
#[cfg(all(feature = "app-modules", feature = "ibex-carrier"))]
#[no_mangle]
pub unsafe extern "C" fn exact_mac_calls_transfer(raw: *mut c_void, session: *mut c_void) -> bool {
    let (Some(worker), Some(session)) = (
        raw.cast::<Worker>().as_ref(),
        session.cast::<Session>().as_mut(),
    ) else {
        return false;
    };
    if session.engine.is_none() {
        return false;
    }
    let modules = &mut session.modules;
    for work in worker.drain_nested() {
        modules.get_or_insert_default().inbox.push(work);
    }
    // The last pump before a take may already have moved a request ahead of its wake.
    modules.as_ref().is_some_and(|p| !p.inbox.is_empty())
}

/// # Safety
/// The owner exclusively borrows a live worker before pumping it. The callbacks live for the
/// worker's lifetime. The sender borrows the buffers only during preparation. The delegate
/// serializes events off the worker and waits for resume before reporting any response.
#[cfg(all(feature = "ibex-carrier", any(exact_app_http, test)))]
#[no_mangle]
pub unsafe extern "C" fn exact_http_sender_install(
    raw: *mut c_void,
    start: url_session::Start,
    control: url_session::Control,
) -> bool {
    let Some(worker) = raw.cast::<Worker>().as_ref() else {
        return false;
    };
    let sender = url_session::Sender {
        owner: std::sync::Arc::downgrade(&worker.http),
        start,
        control,
    };
    worker.requests.send(Request::Configure(sender)).is_ok()
}

/// Exchange owned application calls. Only the engine thread can redeem the answers.
///
/// # Safety
/// The live call worker belongs to this window and is exclusively borrowed on main.
#[doc(hidden)]
#[cfg(not(feature = "data-actor"))]
pub unsafe fn exchange_worker_calls(
    raw: *mut c_void,
    #[cfg(all(feature = "ibex-carrier", any(exact_app_http, test)))] retired: &[u64],
    next: impl FnOnce(Answers) -> Result<Batch, String>,
) -> Result<(), String> {
    let worker = raw.cast::<Worker>().as_mut().ok_or("missing app worker")?;
    #[cfg(all(feature = "ibex-carrier", any(exact_app_http, test)))]
    worker.http.finish(retired.iter().copied());
    worker.exchange(|_, answers| next(answers))
}

/// # Safety
/// The plan and optional bytecode buffers are readable for their lengths. library is null
/// or a UTF-8 C string, copied before returning. The callback box is transferred
/// even on failure. Both callbacks must be callable on the worker until release.
#[no_mangle]
pub unsafe extern "C" fn exact_mac_calls_start(
    plan: *const u8,
    plan_len: usize,
    input: *const u8,
    input_len: usize,
    library: *const c_char,
    context: *mut c_void,
    notify: Notify,
    release: Callback,
) -> *mut c_void {
    let wake = Wake {
        context,
        notify,
        release,
    };
    if plan.is_null()
        || plan_len == 0
        || (input_len != 0 && input.is_null())
        || cfg!(feature = "ibex-carrier") != (input_len > 0)
        || cfg!(exact_mac_store) != !library.is_null()
    {
        return std::ptr::null_mut();
    }
    let library = if library.is_null() {
        String::new()
    } else {
        match CStr::from_ptr(library).to_str() {
            Ok(s) if !s.is_empty() => s.to_owned(),
            _ => return std::ptr::null_mut(),
        }
    };
    // Only the script carrier reads the plan, so a store-only worker takes no copy.
    let plan = if cfg!(feature = "ibex-carrier") {
        BootBytes::from(slice::from_raw_parts(plan, plan_len))
    } else {
        BootBytes::from(&[][..])
    };
    let input = if input_len == 0 {
        Vec::new()
    } else {
        slice::from_raw_parts(input, input_len).to_vec()
    };
    Worker::start(
        plan,
        input,
        library,
        wake,
        #[cfg(feature = "data-actor")]
        option_env!("EXACT_DATA_ACTOR").unwrap_or(""),
    )
    .map_or(std::ptr::null_mut(), |worker| {
        Box::into_raw(Box::new(worker)).cast()
    })
}

/// # Safety
/// The live, exclusive session and worker belong to the same window. Call only on main.
#[no_mangle]
pub unsafe extern "C" fn exact_mac_calls_pump(raw: *mut c_void, session: *mut c_void) -> bool {
    let (Some(worker), Some(session)) = (
        raw.cast::<Worker>().as_mut(),
        session.cast::<Session>().as_mut(),
    ) else {
        return false;
    };
    worker.pump(session).is_ok()
}

/// # Safety
/// Only the owning window may inspect the live worker on the main thread.
#[no_mangle]
pub unsafe extern "C" fn exact_mac_calls_idle(raw: *mut c_void) -> bool {
    raw.cast::<Worker>()
        .as_ref()
        .is_some_and(|worker| worker.waiting == 0)
}

/// An acknowledged discard is never queued behind a save already publishing.
/// # Safety
/// Only the owning window may call this after the user confirms discard. As with
/// start, the worker owns the callback box even if it cannot take the request.
#[cfg(exact_mac_store)]
#[no_mangle]
pub unsafe extern "C" fn exact_mac_calls_discard(
    raw: *mut c_void,
    context: *mut c_void,
    notify: Notify,
    release: Callback,
) {
    let reply = Wake {
        context,
        notify,
        release,
    };
    let Some(worker) = raw.cast::<Worker>().as_mut() else {
        return;
    };
    if worker.waiting == 0
        && env!("EXACT_MAC_STORE_SOURCES")
            .lines()
            .any(|name| name == "discardDraft")
    {
        let _ = worker.requests.send(Request::Discard(reply));
    }
}

/// # Safety
/// Transfer a worker returned by start exactly once. A running call owns no session reference.
#[no_mangle]
pub unsafe extern "C" fn exact_mac_calls_close(raw: *mut c_void) {
    if !raw.is_null() {
        let worker = Box::from_raw(raw.cast::<Worker>());
        // A concurrent start can briefly own a strong reference during close.
        #[cfg(all(feature = "ibex-carrier", any(exact_app_http, test)))]
        worker.http.retain(|_| false);
        drop(worker);
    }
}

#[cfg(feature = "data-actor")]
impl Drop for Worker {
    fn drop(&mut self) {
        self.scope.invalidate();
        // Provider callbacks can still own senders after the window closes.
        let _ = self.requests.send(Request::Close);
    }
}

#[cfg(all(test, feature = "data-actor"))]
mod actor_tests;
