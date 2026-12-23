//! Opt-in runtime-only `ibex3` app carrier for Apple sessions (`LLP 1208` S1, P9, P12).
//!
//! Links zero compiler / Oxc crates and holds all VM state strictly inside the session-owned
//! handle returned by [`exact_ibex_carrier_create`].

use exact_engine_api::Reply;
use exact_js_api::EngineConfig;
pub use exact_js_ibex::IbexAppCarrier;
use std::ffi::c_void;
use std::slice;

/// Drain pending app-source calls from `session`, execute each through `carrier`, and deliver its
/// reply back into `session`. Returns `true` if at least one call reply was delivered.
pub fn pump_session_calls<E: exact_engine_api::Engine + exact_engine_api::Calls>(
    session: &mut crate::SessionState<E>,
    carrier: &mut AppleIbexCarrier,
) -> bool {
    let mut delivered = false;
    for _ in 0..64 {
        let Ok(calls) = session.ordinary_calls() else {
            break;
        };
        if calls.is_empty() {
            break;
        }
        let Ok(loaded) = session.engine() else {
            break;
        };
        for call in calls {
            let reply = carrier.reply(
                Some((&call.target, E::info(&call.capability).kind())),
                &call.source,
                &call.args,
            );
            let _ = loaded.engine.deliver(&call.capability, reply);
            delivered = true;
        }
    }
    delivered
}

/// Session-owned Apple carrier wrapping [`IbexAppCarrier`] with borrowed FFI reply buffers.
pub struct AppleIbexCarrier {
    carrier: Option<IbexAppCarrier>,
    reply: Vec<u8>,
    error: String,
}

impl AppleIbexCarrier {
    /// Open a precompiled `.ibc` carrier for `plan_bytes` and `ibc_bytes`.
    pub fn open(
        plan_bytes: &[u8],
        ibc_bytes: Vec<u8>,
        config: EngineConfig,
    ) -> Result<Self, String> {
        let carrier = IbexAppCarrier::from_bytes(plan_bytes, ibc_bytes, config)?;
        Ok(Self {
            carrier: Some(carrier),
            reply: Vec::new(),
            error: String::new(),
        })
    }

    /// Execute one app call and return its [`Reply`].
    pub fn call(&mut self, source: &str, args_bytes: &[u8]) -> Reply {
        self.reply(None, source, args_bytes)
    }

    /// Execute one app call the engine issued for `target` ([`IbexAppCarrier::reply`]).
    pub fn reply(
        &mut self,
        target: Option<(&str, exact_engine_api::Kind)>,
        source: &str,
        args_bytes: &[u8],
    ) -> Reply {
        match self.carrier.as_mut() {
            Some(carrier) => carrier.reply(target, source, args_bytes),
            None => Reply::Called(Err(exact_engine_api::CallFailure::new(
                exact_engine_api::CallFailureKind::Unavailable,
                self.error.clone(),
            ))),
        }
    }

    /// Both output slots must be writable. The returned bytes live until the next call.
    unsafe fn write_reply(&mut self, reply: Reply, out: *mut *const u8, len: *mut usize) -> bool {
        match reply {
            Reply::Called(Ok(bytes)) => {
                self.reply = bytes;
                self.error.clear();
                *out = self.reply.as_ptr();
                *len = self.reply.len();
                true
            }
            Reply::Called(Err(failure)) => {
                self.error = failure.message;
                *out = std::ptr::null();
                *len = 0;
                false
            }
            _ => false,
        }
    }

    pub fn carrier(&self) -> Option<&IbexAppCarrier> {
        self.carrier.as_ref()
    }
}

/// # Safety
/// `plan` is readable for `plan_len` and `ibc` is readable for `ibc_len`. Release once via
/// [`exact_ibex_carrier_free`].
#[no_mangle]
pub unsafe extern "C" fn exact_ibex_carrier_create(
    plan: *const u8,
    plan_len: usize,
    ibc: *const u8,
    ibc_len: usize,
) -> *mut c_void {
    let result = if plan.is_null() || plan_len == 0 || ibc.is_null() || ibc_len == 0 {
        Err("plan and .ibc bytecode must be non-empty".into())
    } else {
        let plan_bytes = slice::from_raw_parts(plan, plan_len);
        let ibc_bytes = slice::from_raw_parts(ibc, ibc_len).to_vec();
        AppleIbexCarrier::open(plan_bytes, ibc_bytes, EngineConfig::default())
    };
    Box::into_raw(Box::new(result.unwrap_or_else(|error| AppleIbexCarrier {
        carrier: None,
        reply: Vec::new(),
        error,
    })))
    .cast()
}

/// # Safety
/// `raw` is live and exclusive; `source`, `args`, `out_ptr`, and `out_len` are valid for the call.
#[no_mangle]
pub unsafe extern "C" fn exact_ibex_carrier_call(
    raw: *mut c_void,
    source: *const u8,
    source_len: usize,
    args: *const u8,
    args_len: usize,
    out_ptr: *mut *const u8,
    out_len: *mut usize,
) -> bool {
    let holder = &mut *raw.cast::<AppleIbexCarrier>();
    holder.reply.clear();
    let Ok(name) = std::str::from_utf8(slice::from_raw_parts(source, source_len)) else {
        holder.error = "source name must be valid UTF-8".into();
        return false;
    };
    let arg_bytes = if args.is_null() {
        &[]
    } else {
        slice::from_raw_parts(args, args_len)
    };
    let reply = holder.call(name, arg_bytes);
    holder.write_reply(reply, out_ptr, out_len)
}

/// # Safety
/// `raw` is live and exclusive; `len` is writable.
#[no_mangle]
pub unsafe extern "C" fn exact_ibex_carrier_error(raw: *mut c_void, len: *mut usize) -> *const u8 {
    let holder = &*raw.cast::<AppleIbexCarrier>();
    *len = holder.error.len();
    holder.error.as_ptr()
}

/// # Safety
/// `raw` is null or an unfreed handle returned by [`exact_ibex_carrier_create`].
#[no_mangle]
pub unsafe extern "C" fn exact_ibex_carrier_free(raw: *mut c_void) {
    if !raw.is_null() {
        drop(Box::from_raw(raw.cast::<AppleIbexCarrier>()));
    }
}

/// # Safety
/// `session` is a live exclusive `Session` (or `#[repr(C)]` wrapper with `Session<CoreEngine>`
/// first) and `carrier` is a live exclusive handle returned by [`exact_ibex_carrier_create`].
#[no_mangle]
pub unsafe extern "C" fn exact_ibex_carrier_pump_session(
    session: *mut c_void,
    carrier: *mut c_void,
) -> bool {
    if session.is_null() || carrier.is_null() {
        return false;
    }
    pump_session_calls(
        &mut *session.cast::<crate::Session>(),
        &mut *carrier.cast::<AppleIbexCarrier>(),
    )
}

#[cfg(feature = "app-modules")]
mod local_background {
    use super::AppleIbexCarrier;
    use crate::app_modules;
    use exact_engine_api::CallFailure;
    use exact_js_value::Shape;
    use std::collections::{BTreeMap, VecDeque};
    use std::ffi::c_void;
    use std::slice;
    use std::sync::{Arc, Condvar, Mutex};

    enum LocalEvent {
        Done { id: u64, ok: bool, body: Vec<u8> },
        Cancel,
    }

    #[derive(Default)]
    struct BridgeState {
        cancelled: bool,
        events: VecDeque<LocalEvent>,
    }

    #[derive(Default)]
    struct LocalBridge {
        state: Mutex<BridgeState>,
        wake: Condvar,
    }

    impl LocalBridge {
        fn is_cancelled(&self) -> bool {
            self.state.lock().map(|s| s.cancelled).unwrap_or(true)
        }

        fn recv(&self) -> LocalEvent {
            let Ok(mut guard) = self.state.lock() else {
                return LocalEvent::Cancel;
            };
            loop {
                if guard.cancelled {
                    return LocalEvent::Cancel;
                }
                if let Some(event) = guard.events.pop_front() {
                    return event;
                }
                guard = match self.wake.wait(guard) {
                    Ok(g) => g,
                    Err(_) => return LocalEvent::Cancel,
                };
            }
        }
    }

    pub type LocalStartCallback =
        unsafe extern "C" fn(*mut c_void, u64, *const u8, usize, *const u8, usize);

    /// Create a reference-counted completion/cancellation bridge for one background
    /// `local/*` invocation. Release once via [`exact_ibex_local_bridge_free`].
    #[no_mangle]
    pub extern "C" fn exact_ibex_local_bridge_create() -> *mut c_void {
        Arc::into_raw(Arc::new(LocalBridge::default())) as *mut c_void
    }

    /// Deliver one `local/*` operation reply into `raw`. Safe to call from any thread
    /// and after cancellation (post-cancel replies are ignored).
    ///
    /// # Safety
    /// `raw` is a live handle returned by [`exact_ibex_local_bridge_create`], kept alive by a
    /// strong owner for the duration of every concurrent FFI call. When `body` is non-null and
    /// `body_len > 0`, `body..body.add(body_len)` must be readable for the duration of the call.
    #[no_mangle]
    pub unsafe extern "C" fn exact_ibex_local_bridge_complete(
        raw: *mut c_void,
        id: u64,
        ok: bool,
        body: *const u8,
        body_len: usize,
    ) {
        if raw.is_null() {
            return;
        }
        let bridge = &*raw.cast::<LocalBridge>();
        let bytes = if body.is_null() || body_len == 0 {
            Vec::new()
        } else {
            slice::from_raw_parts(body, body_len).to_vec()
        };
        if let Ok(mut guard) = bridge.state.lock() {
            if !guard.cancelled {
                guard.events.push_back(LocalEvent::Done {
                    id,
                    ok,
                    body: bytes,
                });
                bridge.wake.notify_one();
            }
        }
    }

    /// Cancel `raw` and wake any blocked [`exact_ibex_carrier_call_local`] immediately.
    ///
    /// # Safety
    /// `raw` is null or a live handle returned by [`exact_ibex_local_bridge_create`].
    #[no_mangle]
    pub unsafe extern "C" fn exact_ibex_local_bridge_cancel(raw: *mut c_void) {
        if raw.is_null() {
            return;
        }
        let bridge = &*raw.cast::<LocalBridge>();
        if let Ok(mut guard) = bridge.state.lock() {
            guard.cancelled = true;
            guard.events.clear();
            bridge.wake.notify_all();
        }
    }

    /// Release the caller's reference to `raw`.
    ///
    /// # Safety
    /// `raw` is null or an unfreed handle returned by [`exact_ibex_local_bridge_create`].
    #[no_mangle]
    pub unsafe extern "C" fn exact_ibex_local_bridge_free(raw: *mut c_void) {
        if !raw.is_null() {
            drop(Arc::from_raw(raw.cast::<LocalBridge>()));
        }
    }

    /// Execute one bundled JS background handler with parked `local/*` async module calls
    /// (`LLP 1266.003`, `LLP 1172.008.003`).
    ///
    /// # Safety
    /// `raw` is a live exclusive [`AppleIbexCarrier`]; `bridge_raw` is a live
    /// [`exact_ibex_local_bridge_create`] handle; `source`, `args`, `out_ptr`, and
    /// `out_len` are valid for the call; `start_cb` copies borrowed bytes synchronously.
    #[no_mangle]
    pub unsafe extern "C" fn exact_ibex_carrier_call_local(
        raw: *mut c_void,
        bridge_raw: *mut c_void,
        source: *const u8,
        source_len: usize,
        args: *const u8,
        args_len: usize,
        swift_ctx: *mut c_void,
        start_cb: LocalStartCallback,
        out_ptr: *mut *const u8,
        out_len: *mut usize,
    ) -> bool {
        if raw.is_null()
            || bridge_raw.is_null()
            || source.is_null()
            || out_ptr.is_null()
            || out_len.is_null()
        {
            return false;
        }
        *out_ptr = std::ptr::null();
        *out_len = 0;
        let holder = &mut *raw.cast::<AppleIbexCarrier>();
        holder.reply.clear();
        let Ok(name) = std::str::from_utf8(slice::from_raw_parts(source, source_len)) else {
            holder.error = "source name must be valid UTF-8".into();
            return false;
        };
        let arg_bytes = if args.is_null() || args_len == 0 {
            &[]
        } else {
            slice::from_raw_parts(args, args_len)
        };
        Arc::increment_strong_count(bridge_raw.cast::<LocalBridge>());
        let bridge = Arc::from_raw(bridge_raw.cast::<LocalBridge>());
        if bridge.is_cancelled() {
            holder.error = "background wake expired".into();
            return false;
        }
        let Some(carrier) = holder.carrier.as_ref() else {
            return false;
        };
        let plan = carrier.plan();
        let mut job = carrier.start_local_call(name, arg_bytes);
        let mut pending: BTreeMap<u64, Shape> = BTreeMap::new();
        loop {
            if bridge.is_cancelled() {
                holder.error = "background wake expired".into();
                return false;
            }
            if let Some(reply) = job.take_reply() {
                return holder.write_reply(reply, out_ptr, out_len);
            }
            let mut completed_inline = false;
            for req in job.take_requests() {
                if bridge.is_cancelled() {
                    holder.error = "background wake expired".into();
                    return false;
                }
                let Some(row) = plan.modules.iter().find(|m| {
                    plan.str(m.package) == req.package
                        && plan.str(m.declared) == req.operation
                        && req.package.starts_with("local/")
                        && m.send
                        && !m.live
                        && !req.operation.contains('.')
                }) else {
                    let _ = job.complete(req.id, Err("unlinked app operation".into()));
                    completed_inline = true;
                    continue;
                };
                let (body, shape) = match app_modules::wire(plan, row, &req.args) {
                    Ok(wired) => wired,
                    Err(message) => {
                        let _ = job.complete(req.id, Err(message));
                        completed_inline = true;
                        continue;
                    }
                };
                let target = format!("{}.{}", plan.str(row.package), plan.str(row.declared));
                pending.insert(req.id, shape);
                start_cb(
                    swift_ctx,
                    req.id,
                    target.as_ptr(),
                    target.len(),
                    body.as_ptr(),
                    body.len(),
                );
            }
            if completed_inline {
                continue;
            }
            if pending.is_empty() {
                holder.error = "background handler stalled without pending module calls".into();
                return false;
            }
            match bridge.recv() {
                LocalEvent::Cancel => {
                    holder.error = "background wake expired".into();
                    return false;
                }
                LocalEvent::Done { id, ok, body } => {
                    let Some(shape) = pending.remove(&id) else {
                        continue;
                    };
                    let decoded = app_modules::provider_reply(ok, &body).and_then(|bytes| {
                        app_modules::decode_value(&shape, bytes)
                            .map_err(|(kind, message)| CallFailure::new(kind, message))
                    });
                    let _ = job.complete_reply(id, decoded);
                }
            }
        }
    }
}

#[cfg(feature = "app-modules")]
pub use local_background::{
    exact_ibex_carrier_call_local, exact_ibex_local_bridge_cancel,
    exact_ibex_local_bridge_complete, exact_ibex_local_bridge_create, exact_ibex_local_bridge_free,
    LocalStartCallback,
};
