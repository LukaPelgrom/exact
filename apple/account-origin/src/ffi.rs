//! The C entries the Swift host calls; see `include/exact_apple_account_origin.h`. The origin
//! is the host controller's own value (P12): the controller begins it once the app is active,
//! pumps it on the main thread after each wake, and frees it after every view made from it.
//! The host's callbacks are owned by every wake the origin hands out, so a late answer, a
//! closing partition's or a cancelled request's, reaches a live host whatever freed the origin.
use crate::carrier::SheetDone;
use crate::carrier::{decode_headers, encode_headers, Answer, Carrier, Request, SendDone};
use crate::host::{AccountOrigin, Prepared};
use crate::launch::{read_record, Launch, Measure};
use exact_apple_auth::{KeychainBackend, Security, SheetEnd};
use exact_engine_api::{FailureKind, Viewport};
use std::ffi::{c_char, c_void, CStr};
use std::{path::PathBuf, ptr::NonNull, sync::Arc, time::Instant};

/// The Keychain service the account's records are kept under.
pub const SERVICE: &str = "exact.secrets";

type Backend = KeychainBackend<Security>;

fn account_store(app_id: &str, support: &std::path::Path) -> Result<Backend, String> {
    // AppKit supplies the app's own directory. A second launch can have a different HOME.
    if cfg!(target_os = "macos") {
        KeychainBackend::in_directory(Security, app_id, SERVICE, support)
    } else {
        KeychainBackend::for_app(Security, app_id, SERVICE)
    }
    .map_err(|error| format!("{error}. Reinstall the app."))
}

/// The origin the host holds.
struct Product {
    origin: AccountOrigin<Backend>,
    /// The refusal `exact_account_origin_refused` lends.
    lent: String,
}

/// The host's callbacks: each may be called on any thread and must return at once.
#[repr(C)]
pub struct ExactAccountHost {
    context: *mut c_void,
    wake: extern "C" fn(*mut c_void),
    authorize: extern "C" fn(*mut c_void, *const u8, usize, *const u8, usize, *mut c_void),
    send: extern "C" fn(
        *mut c_void,
        *const u8,
        usize,
        *const u8,
        usize,
        *const u8,
        usize,
        *const u8,
        usize,
        u64,
        *mut c_void,
    ),
    cancel: extern "C" fn(*mut c_void, u64),
    release: extern "C" fn(*mut c_void),
}

/// The host as a carrier, released once, when the last wake and the origin have gone.
struct Host(ExactAccountHost);

// SAFETY: the host's callbacks are safe to call on any thread, with its context.
unsafe impl Send for Host {}
unsafe impl Sync for Host {}

impl Drop for Host {
    fn drop(&mut self) {
        (self.0.release)(self.0.context);
    }
}

/// A wake that owns the host it calls, so the host's context lives as long as any wake.
fn wake_of(host: &Arc<Host>) -> Arc<dyn Fn() + Send + Sync> {
    let host = host.clone();
    Arc::new(move || (host.0.wake)(host.0.context))
}

impl Carrier for Host {
    fn authorize(&self, url: &str, callback: &str, done: SheetDone) {
        let done = Box::into_raw(Box::new(done)).cast();
        let (u, c) = (url.as_bytes(), callback.as_bytes());
        (self.0.authorize)(
            self.0.context,
            u.as_ptr(),
            u.len(),
            c.as_ptr(),
            c.len(),
            done,
        );
    }

    fn send(&self, request: Request, done: SendDone) {
        let done = Box::into_raw(Box::new(done)).cast();
        let headers = encode_headers(&request.headers);
        let (m, u, h, b) = (
            request.method.as_bytes(),
            request.url.as_bytes(),
            &headers,
            &request.body,
        );
        (self.0.send)(
            self.0.context,
            m.as_ptr(),
            m.len(),
            u.as_ptr(),
            u.len(),
            h.as_ptr(),
            h.len(),
            b.as_ptr(),
            b.len(),
            request.id,
            done,
        );
    }

    fn cancel(&self, id: u64) {
        (self.0.cancel)(self.0.context, id);
    }
}

fn text(ptr: *const c_char) -> String {
    match ptr.is_null() {
        true => String::new(),
        // SAFETY: the caller passes a NUL-terminated string.
        false => unsafe { CStr::from_ptr(ptr) }
            .to_string_lossy()
            .into_owned(),
    }
}

/// Begin the origin with the app active: its own thread reads the envelope at `envelope`, opens
/// the Keychain store for `app_id` and makes the door's first read of it, and the first pump
/// after it wakes the host opens the door from that read and wakes it again. Nothing here
/// waits.
///
/// # Safety
/// The strings are NUL-terminated, `measure` is callable on the main thread until the origin
/// is freed, and the host's callbacks are safe on any thread. The host's context transfers
/// once.
#[no_mangle]
pub unsafe extern "C" fn exact_account_origin_begin(
    envelope: *const c_char,
    record: *const c_char,
    support: *const c_char,
    app_id: *const c_char,
    width: f32,
    height: f32,
    font: f32,
    measure: Measure,
    host: ExactAccountHost,
) -> *mut c_void {
    let host = Arc::new(Host(host));
    let wake = wake_of(&host);
    let (envelope, app_id, record) = (text(envelope), text(app_id), text(record));
    let (read, support) = (record.clone(), PathBuf::from(text(support)));
    let directory = support.clone();
    let prepare = move || {
        let (auth, _) = read_record(&read)?;
        #[cfg(feature = "app-sources")]
        let script = std::fs::read(PathBuf::from(&envelope).with_file_name("app.ibc"))
            .map_err(|error| format!("{error}; embed app.ibc beside origin.plan and rebuild"))?;
        let envelope = std::fs::read(&envelope)
            .map_err(|error| format!("{error}; embed origin.plan and rebuild"))?;
        let backend = account_store(&app_id, &directory)?;
        Ok(Prepared {
            #[cfg(feature = "app-sources")]
            script: Some(script),
            envelope,
            backend,
            auth,
        })
    };
    let viewport = Viewport {
        width,
        height,
        font,
    };
    let launch = move |envelope| Launch::native(envelope, &record, support, viewport, measure);
    let product = Product {
        origin: AccountOrigin::begin(host, wake, prepare, Box::new(launch)),
        lent: String::new(),
    };
    Box::into_raw(Box::new(product)).cast()
}

unsafe fn product<'a>(raw: *mut c_void) -> &'a mut Product {
    &mut *raw.cast::<Product>()
}

/// Pump on the main thread after a wake: whether the host mounts again. The first pump after
/// the start, or an unlock's read, lands only opens or reloads the door from it.
///
/// # Safety
/// The origin is live and exclusive.
#[no_mangle]
pub unsafe extern "C" fn exact_account_origin_pump(raw: *mut c_void) -> bool {
    product(raw).origin.pump()
}

/// The engine shown now, counted from 1; 0 while none is.
///
/// # Safety
/// The origin is live.
#[no_mangle]
pub unsafe extern "C" fn exact_account_origin_mount(raw: *mut c_void) -> u64 {
    product(raw).origin.mount()
}

/// A session view's handle for the mount shown now.
///
/// # Safety
/// The origin is live and outlives the view.
#[no_mangle]
pub unsafe extern "C" fn exact_account_origin_view(raw: *mut c_void) -> *mut c_void {
    let product = raw.cast::<Product>();
    // The view's pointer comes from the origin's allocation, not from a borrow of it.
    let origin = NonNull::new_unchecked(std::ptr::addr_of_mut!((*product).origin));
    AccountOrigin::view(origin)
}

/// Why the origin could not begin or open its door, lent until the next call; NULL while it
/// began.
///
/// # Safety
/// The origin is live and exclusive; `len` is writable.
#[no_mangle]
pub unsafe extern "C" fn exact_account_origin_refused(
    raw: *mut c_void,
    len: *mut usize,
) -> *const u8 {
    let product = product(raw);
    let Some(why) = product.origin.begin_failure() else {
        *len = 0;
        return std::ptr::null();
    };
    product.lent = why.to_owned();
    *len = product.lent.len();
    product.lent.as_ptr()
}

/// Protected data became available: the origin reads the store again on a thread of its own
/// and wakes the host, whose pump then reloads the door.
///
/// # Safety
/// The origin is live and exclusive.
#[no_mangle]
pub unsafe extern "C" fn exact_account_origin_protected_data(raw: *mut c_void) {
    product(raw).origin.protected_data_available();
}

/// Nanoseconds until the host pumps again with no wake, or `u64::MAX` while it waits for one.
///
/// # Safety
/// The origin is live.
#[no_mangle]
pub unsafe extern "C" fn exact_account_origin_deadline_ns(raw: *mut c_void) -> u64 {
    product(raw).origin.wait_ns(Instant::now())
}

/// The most bytes of a response body the host buffers before it cancels the request.
#[no_mangle]
pub extern "C" fn exact_account_origin_body_ceiling() -> usize {
    exact_apple_session::BODY_CEILING
}

/// # Safety
/// The pointer owns an origin, transfers once, and every view made from it is freed.
#[no_mangle]
pub unsafe extern "C" fn exact_account_origin_free(raw: *mut c_void) {
    drop(Box::from_raw(raw.cast::<Product>()));
}

/// How a sheet ended, for the `done` its `authorize` was given: `0` with the callback URL, `1`
/// when the person closed it, `2` for any other end. Its signature is the sign-in hooks' `done`.
///
/// # Safety
/// `done` came from `authorize` and is answered once; `callback` holds `len` bytes.
#[no_mangle]
pub unsafe extern "C" fn exact_account_origin_authorized(
    done: *mut c_void,
    end: i32,
    callback: *const u8,
    len: usize,
) {
    let done = *Box::from_raw(done.cast::<SheetDone>());
    let end = match end {
        0 => SheetEnd::Callback,
        1 => SheetEnd::Cancelled,
        _ => SheetEnd::Failed,
    };
    done(
        end,
        String::from_utf8_lossy(bytes(callback, len)).into_owned(),
    );
}

/// What a request's `done` heard: an HTTP `status`, its headers as `encode_headers` writes
/// them, and its body; or a failure whose negative status names its kind (`-1` network, `-2`
/// timeout, `-3` refused) with the carrier's text as its body.
///
/// # Safety
/// `done` came from `send` and is answered once; `headers` and `body` hold their lengths.
#[no_mangle]
pub unsafe extern "C" fn exact_account_origin_answered(
    done: *mut c_void,
    status: i32,
    headers: *const u8,
    headers_len: usize,
    body: *const u8,
    len: usize,
) {
    let done = *Box::from_raw(done.cast::<SendDone>());
    let body = bytes(body, len).to_vec();
    let headers = decode_headers(bytes(headers, headers_len));
    done(match (u16::try_from(status), headers) {
        (Ok(status), Some(headers)) => Answer::Response {
            status,
            headers,
            body,
        },
        (Ok(_), None) => Answer::Failed {
            kind: FailureKind::Refused,
            message:
                "the carrier's headers do not decode; answer them as encode_headers writes them"
                    .into(),
        },
        (Err(_), _) => Answer::Failed {
            kind: match status {
                -2 => FailureKind::Timeout,
                -3 => FailureKind::Refused,
                _ => FailureKind::Network,
            },
            message: String::from_utf8_lossy(&body).into_owned(),
        },
    });
}

/// # Safety
/// `ptr` holds `len` bytes, or `len` is zero.
unsafe fn bytes<'a>(ptr: *const u8, len: usize) -> &'a [u8] {
    match ptr.is_null() || len == 0 {
        true => &[],
        // SAFETY: the caller's contract.
        false => std::slice::from_raw_parts(ptr, len),
    }
}

#[cfg(test)]
#[path = "ffi_tests.rs"]
mod tests;
