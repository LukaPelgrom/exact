//! Worker transport and clock C FFI entries (`LLP 1250.001`).
use super::*;

type Request = Work<WorkerCapability>;
pub(super) type FixturesRx = Arc<(AtomicBool, Mutex<Option<Vec<u8>>>)>;

pub(super) fn take_faults(rx: &FixturesRx) -> Option<Faults> {
    if !rx.0.load(Ordering::Acquire) {
        return None;
    }
    let bytes = {
        let mut g = rx.1.lock().unwrap();
        rx.0.store(false, Ordering::Release);
        g.take()?
    };
    let text = core::str::from_utf8(&bytes).ok()?;
    Faults::new(exact_apple_session::parse_fixture_rows(text).ok()?).ok()
}

worker_ffi! {
    unsafe fn exact_worker_fixtures(&mut s, bytes: *const u8, len: usize) -> bool {
        if bytes.is_null() || len == 0 {
            return false;
        }
        let data = slice::from_raw_parts(bytes, len).to_vec();
        *s.fixtures_rx.1.lock().unwrap() = Some(data);
        s.fixtures_rx.0.store(true, Ordering::Release);
        // Queue a non-blocking open("/") so the worker applies fixtures and settles all
        // resource fetches on the worker thread, then wakes main once the populated scene lands.
        if let Some(ref worker) = s.worker {
            let _ = worker.open("/");
        }
        true
    }
}

impl WorkerSession {
    pub(super) fn receive_requests(
        &mut self,
        work: Vec<Work<WorkerCapability>>,
        cancelled: Vec<Ticket>,
    ) {
        self.work_queue.extend(work);
        if !cancelled.is_empty() {
            // A request and its cancellation can arrive between carrier polls.
            // Only abort requests the host has actually started.
            // Duplicate tickets share the bit at their first position.
            let mut taken = 0u8;
            let mut large: Option<std::collections::BTreeSet<_>> =
                (cancelled.len() > u8::BITS as usize).then(|| cancelled.iter().copied().collect());
            let mut take = |ticket: Ticket| {
                if let Some(set) = &mut large {
                    return set.remove(&ticket);
                }
                let Some(i) = cancelled.iter().position(|&t| t == ticket) else {
                    return false;
                };
                let bit = 1 << i;
                let first = taken & bit == 0;
                taken |= bit;
                first
            };
            self.work_queue
                .retain(|request| !take(request.capability.ticket));
            self.pending_replies.retain(|(capability, _)| {
                #[cfg(exact_mac_modules)]
                if capability.module.is_some() {
                    return true;
                }
                #[cfg(exact_mac_calls)]
                if capability.app_call.is_some() {
                    return true;
                }
                !take(capability.ticket)
            });
            self.cancelled_queue
                .extend(cancelled.iter().copied().filter(|&ticket| take(ticket)));
        }
    }

    pub(super) fn retry_replies(&mut self) {
        if self.pending_replies.is_empty() {
            return;
        }
        if let Some(worker) = &self.worker {
            if let Err(error) = worker.deliver_pending(&mut self.pending_replies) {
                self.error = format!("response delivery refused: {error:?}");
            }
            trim_deque(&mut self.pending_replies);
        }
    }
}

#[no_mangle]
pub unsafe extern "C" fn exact_worker_carrier_poll(
    raw: *mut c_void,
    context: *mut c_void,
    start: extern "C" fn(*mut c_void, *mut c_void),
    abort: extern "C" fn(*mut c_void, u64),
) {
    let s = &mut *raw.cast::<WorkerSession>();
    if let Some(ref worker) = s.worker {
        let (work, cancelled) = worker.take_requests();
        s.receive_requests(work, cancelled);
    }
    while let Some(ticket) = s.cancelled_queue.pop_front() {
        abort(context, ticket);
    }
    trim_deque(&mut s.cancelled_queue);
    while let Some(request) = s.work_queue.pop_front() {
        start(context, Box::into_raw(Box::new(request)).cast());
    }
    trim_deque(&mut s.work_queue);
}

#[no_mangle]
pub unsafe extern "C" fn exact_worker_carrier_release(raw: *mut c_void) {
    if !raw.is_null() {
        drop(Box::from_raw(raw.cast::<Request>()));
    }
}

#[no_mangle]
pub unsafe extern "C" fn exact_worker_carrier_ticket(raw: *const c_void) -> u64 {
    (*raw.cast::<Request>()).capability.ticket
}

request_bytes!(Request, exact_worker_carrier_url, url);
request_bytes!(Request, exact_worker_carrier_method, method);
request_bytes!(Request, exact_worker_carrier_request_body, body);

#[no_mangle]
pub unsafe extern "C" fn exact_worker_carrier_header_count(raw: *const c_void) -> usize {
    (*raw.cast::<Request>()).headers.len()
}

request_header!(Request, exact_worker_carrier_header_name, 0);
request_header!(Request, exact_worker_carrier_header_value, 1);

#[no_mangle]
pub unsafe extern "C" fn exact_worker_carrier_request_debug(
    raw: *const c_void,
    len: *mut usize,
) -> *const u8 {
    let w = &*raw.cast::<Request>();
    let value = serde_json::json!({
        "capability": w.capability.info,
        "target": w.target,
        "method": w.method,
        "url": w.url,
        "headers": w.headers,
        "body": w.body,
        "forced": w.forced
    })
    .to_string();
    let bytes = value.into_bytes().into_boxed_slice();
    *len = bytes.len();
    Box::into_raw(bytes).cast()
}

#[no_mangle]
pub unsafe extern "C" fn exact_worker_carrier_deliver(
    raw: *mut c_void,
    request: *const c_void,
    reply: *mut c_void,
    len: *mut usize,
) -> *const u8 {
    let s = &mut *raw.cast::<WorkerSession>();
    let reply = *Box::from_raw(reply.cast::<Reply>());
    let req = &*request.cast::<Request>();
    let bytes: &[u8] = match &s.worker {
        Some(w) => {
            let res = w.deliver_or_push(
                &mut s.pending_replies,
                Some((req.capability.clone(), reply)),
            );
            trim_deque(&mut s.pending_replies);
            match res {
                Ok(()) => b"Accepted",
                Err(Verdict::Ended) => b"Ended",
                Err(v) => {
                    s.output = format!("{v:?}");
                    s.output.as_bytes()
                }
            }
        }
        None => b"Ended",
    };
    *len = bytes.len();
    bytes.as_ptr()
}

#[no_mangle]
pub unsafe extern "C" fn exact_worker_carrier_open_kept(
    raw: *mut c_void,
    url: *const u8,
    url_len: usize,
    kept: *const u8,
    kept_len: usize,
) -> bool {
    let s = &mut *raw.cast::<WorkerSession>();
    if !kept.is_null() && kept_len > 0 {
        let bytes = slice::from_raw_parts(kept, kept_len).to_vec();
        *s.pending_kept_seed.lock().unwrap() = Some(bytes);
    }
    exact_worker_open(raw, url, url_len)
}

worker_ffi! {
    unsafe fn exact_worker_carrier_take_kept(&mut s, len: *mut usize) -> *const u8 {
        let Some(bytes) = s.meta.0.lock().unwrap().kept_bytes.take() else {
            *len = 0;
            return ptr::null();
        };
        let mut boxed = bytes.into_boxed_slice();
        *len = boxed.len();
        let out = boxed.as_mut_ptr();
        std::mem::forget(boxed);
        out
    }
}

#[cfg(not(any(exact_host_appkit, test)))]
#[no_mangle]
pub unsafe extern "C" fn exact_worker_identifiers(
    _raw: *mut c_void,
    _cursor: *mut c_void,
    _ctx: *mut c_void,
    _receive: extern "C" fn(*mut c_void, u32, u32, *const u8, usize),
) -> *mut c_void {
    ptr::null_mut()
}

#[no_mangle]
pub unsafe extern "C" fn exact_worker_live_clock(
    raw: *mut c_void,
    now: unsafe extern "C" fn() -> f64,
) -> bool {
    if raw.is_null() {
        return false;
    }
    let s = &mut *raw.cast::<WorkerSession>();
    let result = s.clock.lock().unwrap().set_host(now);
    match result {
        Ok(()) => true,
        Err(message) => {
            s.error = message.into();
            false
        }
    }
}

worker_ffi! {
    /// # Safety
    /// The caller exclusively owns this worker handle during the post.
    #[cfg(exact_wall_clock)]
    unsafe fn exact_worker_refresh_wall_clock(&mut session) -> bool {
        match session.queue_signal(WorkerSignal::WallClock) {
            Ok(_) => true,
            Err(error) => {
                session.error = format!("wall clock refresh refused ({error:?})");
                false
            }
        }
    }

    unsafe fn exact_worker_deadline(
        &s,
        now: f64,
        when: *mut f64,
        leeway: *mut f64,
        out_arm: *mut *mut ArmedDeadline,
    ) -> bool {
        let m = s.meta.0.lock().unwrap();
        let Some(arm) = m.armed_deadline else {
            return false;
        };
        let (host_at, tol) = s.clock.lock().unwrap().project_deadline(arm.time, now);
        if !when.is_null() {
            *when = host_at;
        }
        if !leeway.is_null() {
            *leeway = tol;
        }
        if !out_arm.is_null() {
            *out_arm = Box::into_raw(Box::new(arm));
        }
        true
    }

    unsafe fn exact_worker_wake(
        &mut s,
        arm: *const ArmedDeadline,
        now: f64,
        ran: *mut bool,
    ) -> bool {
        if !ran.is_null() {
            *ran = false;
        }
        if arm.is_null() {
            return true;
        }
        let engine_now = s.clock.lock().unwrap().to_engine_ms(now);
        let mut m = s.meta.0.lock().unwrap();
        let queued = s
            .queue_signal(WorkerSignal::Deadline(*arm, engine_now))
            .is_ok();
        if queued {
            m.armed_deadline
                .take_if(|a| a.construction == (*arm).construction && a.owner == (*arm).owner);
        }
        if !ran.is_null() {
            *ran = queued;
        }
        queued
    }
}

#[cfg(exact_canvas_images)]
#[no_mangle]
pub unsafe extern "C" fn exact_worker_image_sizes(
    raw: *mut c_void,
    records: *const exact_scene::NaturalImageSize,
    n: usize,
    arena: *const u8,
    len: usize,
) -> bool {
    exact_worker_image_sizes_try(raw, records, n, arena, len) == 1
}

/// # Safety
/// The session, records and source arena must be live for this call.
/// Returns one on admission, minus one on backpressure and zero on refusal.
#[cfg(exact_canvas_images)]
#[no_mangle]
pub unsafe extern "C" fn exact_worker_image_sizes_try(
    raw: *mut c_void,
    records: *const exact_scene::NaturalImageSize,
    n: usize,
    arena: *const u8,
    len: usize,
) -> i32 {
    if n == 0 {
        return 1;
    }
    if raw.is_null() {
        return 0;
    }
    let s = &mut *raw.cast::<WorkerSession>();
    let decoded = match exact_apple_session::decode_image_sizes(records, n, arena, len) {
        Ok(d) => d,
        Err(msg) => {
            s.error = msg.into();
            return 0;
        }
    };
    match s.queue_signal(WorkerSignal::ImageSizes(decoded)) {
        Ok(_) => 1,
        Err(Verdict::QueueFull) => -1,
        Err(error) => {
            s.error = format!("image sizes refused ({error:?})");
            0
        }
    }
}
