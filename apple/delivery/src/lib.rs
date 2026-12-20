//! Opt-in signed OTA delivery and crash-rollback link unit for Apple hosts
//! (LLP 1172.014 E1, E3, E4, E5; LLP 1193 D1; P9, P12).
//!
//! A separate static archive, linked beside whatever archive the app selected only when the
//! app ships `delivery.json`; it holds zero process-wide mutable state. Every handle returned
//! by [`exact_delivery_open`] owns one [`exact_delivery::host::HostSession`]. A crash-marker
//! handle from [`exact_delivery_crash_marker_retain`] shares only the session's marker slot,
//! so a fault handler writes it without touching the session handle.

pub use exact_delivery::host::{
    BootstrapTrust, CrashMarkerSlot, HostConfig, HostSession, SignedUpdateBundle,
    SignedUpdateMetadata,
};
use exact_delivery::{decode_hex, host::prior_from_boot_id, PriorTermination, ReleaseId};
use std::ffi::c_void;
use std::fmt::{Display, Write};
use std::fs::File;
use std::path::PathBuf;
use std::slice;

/// Session-owned Apple delivery handle with borrowed FFI output and error buffers.
pub struct AppleDeliveryHost {
    session: Option<HostSession>,
    reply: Vec<u8>,
    error: String,
}

/// Safely borrows a byte slice from raw FFI parts without invoking UB on empty/null inputs.
///
/// # Safety
/// When `len > 0`, `ptr` must be valid for reads of `len` bytes.
unsafe fn borrowed_slice<'a>(ptr: *const u8, len: usize) -> Result<&'a [u8], &'static str> {
    if len == 0 {
        return Ok(&[]);
    }
    if ptr.is_null() {
        return Err("non-zero length paired with null pointer");
    }
    Ok(slice::from_raw_parts(ptr, len))
}

/// # Safety
/// When `len > 0`, `ptr` must be valid for reads of `len` bytes.
unsafe fn borrowed_str<'a>(ptr: *const u8, len: usize) -> Result<&'a str, &'static str> {
    let bytes = borrowed_slice(ptr, len)?;
    std::str::from_utf8(bytes).map_err(|_| "input must be valid UTF-8")
}

/// # Safety
/// Each non-null output must be writable.
unsafe fn clear_out(out_ptr: *mut *const u8, out_len: *mut usize) {
    if !out_ptr.is_null() {
        *out_ptr = std::ptr::null();
    }
    if !out_len.is_null() {
        *out_len = 0;
    }
}

impl AppleDeliveryHost {
    pub fn open_json(config_json: &[u8]) -> Result<Self, String> {
        Self::open_json_with_prior(config_json, PriorTermination::Unknown)
    }

    pub fn open_json_with_prior(
        config_json: &[u8],
        prior: PriorTermination,
    ) -> Result<Self, String> {
        let session = HostSession::launch_json(config_json, prior).map_err(|e| e.to_string())?;
        Ok(Self {
            session: Some(session),
            reply: Vec::new(),
            error: String::new(),
        })
    }

    /// Opens from the author's `delivery.json`, checked once and without the device clock
    /// ([`exact_delivery::DeliveryBootstrap::parse_for_launch`]).
    pub fn open_bootstrap_json(
        bootstrap_json: &[u8],
        store_root: PathBuf,
        embedded_dir: PathBuf,
        embedded_assets_json: &[u8],
        prior: PriorTermination,
    ) -> Result<Self, String> {
        let session = HostSession::launch_bootstrap_assets_json(
            bootstrap_json,
            store_root,
            embedded_dir,
            embedded_assets_json,
            prior,
        )
        .map_err(|e| e.to_string())?;
        Ok(Self {
            session: Some(session),
            reply: Vec::new(),
            error: String::new(),
        })
    }

    pub fn session(&self) -> Option<&HostSession> {
        self.session.as_ref()
    }

    pub fn session_mut(&mut self) -> Option<&mut HostSession> {
        self.session.as_mut()
    }

    fn perform<T, E: Display>(
        &mut self,
        apply: impl FnOnce(&mut HostSession) -> Result<T, E>,
    ) -> Option<T> {
        match apply(self.session.as_mut()?) {
            Ok(value) => {
                self.error.clear();
                Some(value)
            }
            Err(err) => {
                self.fail(err);
                None
            }
        }
    }

    fn fail(&mut self, msg: impl Display) -> bool {
        // Input errors must preserve a failed open's diagnostic and its borrowed pointer.
        if self.session.is_some() {
            self.error.clear();
            write!(self.error, "{msg}").expect("write delivery error to string");
        }
        false
    }
}

/// # Safety
/// `raw` is live and exclusive or null. Non-null outputs must be writable.
unsafe fn write_reply<T>(
    raw: *mut c_void,
    out_ptr: *mut *const u8,
    out_len: *mut usize,
    input: Result<T, &'static str>,
    read: impl FnOnce(&mut HostSession, T) -> exact_delivery::Result<Vec<u8>>,
) -> bool {
    let Some(holder) = raw.cast::<AppleDeliveryHost>().as_mut() else {
        clear_out(out_ptr, out_len);
        return false;
    };
    let input = match input {
        Ok(value) => value,
        Err(msg) => {
            clear_out(out_ptr, out_len);
            return holder.fail(msg);
        }
    };
    let Some(bytes) = holder.perform(|session| read(session, input)) else {
        clear_out(out_ptr, out_len);
        return false;
    };
    if out_ptr.is_null() || out_len.is_null() {
        return holder.fail("output pointers must be non-null");
    }
    holder.reply = bytes;
    *out_ptr = holder.reply.as_ptr();
    *out_len = holder.reply.len();
    true
}

fn boxed_handle(result: Result<AppleDeliveryHost, String>) -> *mut c_void {
    Box::into_raw(Box::new(result.unwrap_or_else(|error| AppleDeliveryHost {
        session: None,
        reply: Vec::new(),
        error,
    })))
    .cast()
}

/// # Safety
/// `config` must be readable for `config_len` bytes when `config_len > 0`. Release once with [`exact_delivery_close`].
#[no_mangle]
pub unsafe extern "C" fn exact_delivery_open(config: *const u8, config_len: usize) -> *mut c_void {
    exact_delivery_open_with_prior(config, config_len, 0)
}

/// # Safety
/// `config` must be readable for `config_len` bytes when `config_len > 0`.
#[no_mangle]
pub unsafe extern "C" fn exact_delivery_open_with_prior(
    config: *const u8,
    config_len: usize,
    prior_os_boot_id: u64,
) -> *mut c_void {
    let result = match borrowed_slice(config, config_len) {
        Ok(bytes) if !bytes.is_empty() => {
            AppleDeliveryHost::open_json_with_prior(bytes, prior_from_boot_id(prior_os_boot_id))
        }
        Ok(_) => Err("delivery config JSON must be non-empty".into()),
        Err(msg) => Err(msg.into()),
    };
    boxed_handle(result)
}

/// Expands a unified author-facing `delivery.json` bootstrap with Apple container paths.
///
/// # Safety
/// All byte buffers must be readable for their declared lengths when non-zero.
#[no_mangle]
pub unsafe extern "C" fn exact_delivery_open_bootstrap(
    bootstrap: *const u8,
    bootstrap_len: usize,
    store_root: *const u8,
    store_root_len: usize,
    embedded_dir: *const u8,
    embedded_dir_len: usize,
    embedded_assets: *const u8,
    embedded_assets_len: usize,
    prior_os_boot_id: u64,
) -> *mut c_void {
    let result = (|| -> Result<AppleDeliveryHost, String> {
        let bs = borrowed_slice(bootstrap, bootstrap_len)?;
        if bs.is_empty() {
            return Err("delivery.json must be non-empty".into());
        }
        let store = borrowed_str(store_root, store_root_len)?;
        let emb = borrowed_str(embedded_dir, embedded_dir_len)?;
        if store.is_empty() || emb.is_empty() {
            return Err("store_root and embedded_dir must be non-empty".into());
        }
        let assets = borrowed_slice(embedded_assets, embedded_assets_len)?;
        AppleDeliveryHost::open_bootstrap_json(
            bs,
            PathBuf::from(store),
            PathBuf::from(emb),
            if assets.is_empty() { b"{}" } else { assets },
            prior_from_boot_id(prior_os_boot_id),
        )
    })();
    boxed_handle(result)
}

/// # Safety
/// `raw` is live and exclusive (or null); `out_ptr` and `out_len` are writable when non-null.
#[no_mangle]
pub unsafe extern "C" fn exact_delivery_status(
    raw: *mut c_void,
    out_ptr: *mut *const u8,
    out_len: *mut usize,
) -> bool {
    write_reply(raw, out_ptr, out_len, Ok(()), |session, ()| {
        Ok(session.status_json().into_bytes())
    })
}

/// # Safety
/// `raw` is live and exclusive or null. Non-null outputs must be writable.
/// `name` is readable for `name_len` bytes when the length is nonzero.
#[no_mangle]
pub unsafe extern "C" fn exact_delivery_open_asset(
    raw: *mut c_void,
    name: *const u8,
    name_len: usize,
    out_ptr: *mut *const u8,
    out_len: *mut usize,
) -> bool {
    let name = borrowed_str(name, name_len);
    write_reply(raw, out_ptr, out_len, name, |session, name| {
        session.open_asset(name)
    })
}

enum Reply {
    Keep,
    Release,
}

/// # Safety
/// `raw` is live and exclusive or null.
unsafe fn change_session<T, E: Display>(
    raw: *mut c_void,
    reply: Reply,
    change: impl FnOnce(&mut HostSession) -> Result<T, E>,
) -> bool {
    let Some(holder) = raw.cast::<AppleDeliveryHost>().as_mut() else {
        return false;
    };
    // Swift copies the launch assets before reporting first pixel or leaving the session.
    if let Reply::Release = reply {
        holder.reply = Vec::new();
    }
    holder.perform(change).is_some()
}

/// # Safety
/// `raw` is live and exclusive (or null).
#[no_mangle]
pub unsafe extern "C" fn exact_delivery_mark_first_pixel(raw: *mut c_void, now_ms: u64) -> bool {
    change_session(raw, Reply::Release, |session| {
        session.mark_first_pixel(now_ms)
    })
}

/// # Safety
/// `raw` is live and exclusive (or null).
#[no_mangle]
pub unsafe extern "C" fn exact_delivery_mark_healthy(raw: *mut c_void, now_ms: u64) -> bool {
    change_session(raw, Reply::Keep, |session| session.mark_healthy(now_ms))
}

/// # Safety
/// `raw` is live and exclusive (or null).
#[no_mangle]
pub unsafe extern "C" fn exact_delivery_mark_abnormal_exit(raw: *mut c_void, now_ms: u64) -> bool {
    change_session(raw, Reply::Keep, |session| {
        session.mark_abnormal_exit(now_ms)
    })
}

/// # Safety
/// `raw` is live and exclusive (or null).
#[no_mangle]
pub unsafe extern "C" fn exact_delivery_mark_clean_exit(raw: *mut c_void) -> bool {
    change_session(raw, Reply::Keep, HostSession::mark_clean_exit)
}

/// # Safety
/// A non-null handle must remain live without mutation for the borrow.
unsafe fn pinned_session<'a>(raw: *const c_void) -> Option<&'a HostSession> {
    raw.cast::<AppleDeliveryHost>().as_ref()?.session()
}

/// Returns a crash-marker handle sharing this session's marker slot, or null. The handle never
/// refers to the session handle: write it with [`exact_delivery_crash_marker_mark`] from any
/// thread, and release it with [`exact_delivery_crash_marker_release`] once nothing can write it.
///
/// # Safety
/// `raw` is live and exclusive (or null).
#[no_mangle]
pub unsafe extern "C" fn exact_delivery_crash_marker_retain(raw: *mut c_void) -> *mut c_void {
    match pinned_session(raw) {
        Some(session) => Box::into_raw(Box::new(session.crash_marker_slot())).cast(),
        None => std::ptr::null_mut(),
    }
}

/// Writes the marker if the session has one armed, without blocking or allocating.
///
/// # Safety
/// `marker` is null or an unreleased handle from [`exact_delivery_crash_marker_retain`].
#[no_mangle]
pub unsafe extern "C" fn exact_delivery_crash_marker_mark(
    marker: *const c_void,
    now_ms: u64,
) -> bool {
    marker
        .cast::<CrashMarkerSlot>()
        .as_ref()
        .is_some_and(|slot| slot.mark(now_ms))
}

/// # Safety
/// `marker` is null or an unreleased handle from [`exact_delivery_crash_marker_retain`],
/// and no thread writes it during or after this call.
#[no_mangle]
pub unsafe extern "C" fn exact_delivery_crash_marker_release(marker: *mut c_void) {
    if !marker.is_null() {
        drop(Box::from_raw(marker.cast::<CrashMarkerSlot>()));
    }
}

/// # Safety
/// `raw` is live and exclusive (or null).
#[no_mangle]
pub unsafe extern "C" fn exact_delivery_suspend(raw: *mut c_void) -> bool {
    change_session(raw, Reply::Release, HostSession::suspend)
}

/// # Safety
/// `raw` is live and exclusive (or null).
#[no_mangle]
pub unsafe extern "C" fn exact_delivery_resume(raw: *mut c_void) -> bool {
    change_session(raw, Reply::Keep, HostSession::resume)
}

/// # Safety
/// `raw` is live and exclusive (or null).
#[no_mangle]
pub unsafe extern "C" fn exact_delivery_reject_launch(raw: *mut c_void) -> bool {
    change_session(raw, Reply::Keep, HostSession::reject_launch)
}

/// # Safety
/// `raw` is live and exclusive (or null).
#[no_mangle]
pub unsafe extern "C" fn exact_delivery_abandon(raw: *mut c_void) -> bool {
    change_session(raw, Reply::Release, |session| {
        session.abandon();
        Ok::<_, std::convert::Infallible>(())
    })
}

/// The pinned launch stays fixed when activation selects a successor.
///
/// # Safety
/// `raw` is null or a live host with no concurrent mutation.
#[no_mangle]
pub unsafe extern "C" fn exact_delivery_launch_sequence(raw: *const c_void) -> u64 {
    match pinned_session(raw).map(HostSession::active_release) {
        Some(exact_delivery::ActiveRelease::Staged(release)) => release.sequence,
        _ => 0,
    }
}

/// Another launch can own the boot attempt for the staged release.
///
/// # Safety
/// `raw` is null or a live host with no concurrent mutation.
#[no_mangle]
pub unsafe extern "C" fn exact_delivery_is_staged(raw: *const c_void) -> bool {
    pinned_session(raw)
        .is_some_and(|s| matches!(s.active_release(), exact_delivery::ActiveRelease::Staged(_)))
}

/// # Safety
/// `raw` is null or a live host with no concurrent mutation.
#[no_mangle]
pub unsafe extern "C" fn exact_delivery_has_boot_attempt(raw: *const c_void) -> bool {
    pinned_session(raw).and_then(HostSession::boot_id).is_some()
}

/// # Safety
/// `raw` is live and exclusive or null. Non-null outputs must be writable.
/// `reason` is readable for `reason_len` bytes when the length is nonzero.
#[no_mangle]
pub unsafe extern "C" fn exact_delivery_report_unhealthy(
    raw: *mut c_void,
    reason: *const u8,
    reason_len: usize,
    now_ms: u64,
    out_ptr: *mut *const u8,
    out_len: *mut usize,
) -> bool {
    let reason = borrowed_str(reason, reason_len);
    write_reply(raw, out_ptr, out_len, reason, |session, reason| {
        let next = session.report_unhealthy(reason, now_ms)?;
        Ok(HostSession::active_release_json(next).into_bytes())
    })
}

/// Phase 1 of streaming updates: verifies bounded signed metadata and returns missing blob descriptors as JSON.
///
/// # Safety
/// `raw` is live and exclusive or null. Non-null outputs must be writable.
/// `metadata` is readable for `metadata_len` bytes when the length is nonzero.
#[no_mangle]
pub unsafe extern "C" fn exact_delivery_stage_metadata(
    raw: *mut c_void,
    metadata: *const u8,
    metadata_len: usize,
    now_unix_secs: u64,
    out_ptr: *mut *const u8,
    out_len: *mut usize,
) -> bool {
    let metadata = match borrowed_slice(metadata, metadata_len) {
        Ok([]) => Err("metadata JSON must be non-empty"),
        other => other,
    };
    write_reply(raw, out_ptr, out_len, metadata, |session, bytes| {
        session
            .stage_metadata_reply_json(bytes, now_unix_secs)
            .map(String::into_bytes)
    })
}

fn release_id(sequence: u64, hex: &str) -> Result<ReleaseId, &'static str> {
    Ok(ReleaseId {
        sequence,
        manifest_sha256: decode_hex(hex).ok_or("invalid manifest_sha256 hex")?,
    })
}

/// Phase 2 of streaming updates: streams one declared missing blob from the file at `path`,
/// verifying its signed length and SHA-256 as it is read; the caller deletes the file after.
///
/// # Safety
/// `raw` is live and exclusive (or null); buffers are readable for their lengths when non-zero.
#[no_mangle]
pub unsafe extern "C" fn exact_delivery_stage_blob_file(
    raw: *mut c_void,
    sequence: u64,
    manifest_hex: *const u8,
    manifest_len: usize,
    digest_hex: *const u8,
    digest_len: usize,
    path: *const u8,
    path_len: usize,
) -> bool {
    change_session(raw, Reply::Keep, |session| -> Result<(), String> {
        let id = release_id(sequence, borrowed_str(manifest_hex, manifest_len)?)?;
        let digest =
            decode_hex(borrowed_str(digest_hex, digest_len)?).ok_or("invalid blob digest hex")?;
        let path = borrowed_str(path, path_len)?;
        if path.is_empty() {
            return Err("blob file path must be non-empty".into());
        }
        let file = File::open(path).map_err(|e| format!("open staged blob {path}: {e}"))?;
        session
            .stage_blob_reader(id, digest, file)
            .map_err(|e| e.to_string())
    })
}

/// The device's wall clock. Activation reads it after verifying the candidate and its
/// recovery, so metadata that expires while they are verified is refused.
fn host_clock() -> Option<u64> {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .map(|time| time.as_secs())
        .filter(|&secs| secs > 0)
}

/// Phase 3 of streaming updates: activates a staged release against the host clock, read
/// when activation asks for it.
///
/// # Safety
/// `raw` is live and exclusive (or null); `manifest_hex` is readable for `manifest_len` when non-zero.
#[no_mangle]
pub unsafe extern "C" fn exact_delivery_activate(
    raw: *mut c_void,
    sequence: u64,
    manifest_hex: *const u8,
    manifest_len: usize,
) -> bool {
    activate_with_clock(raw, sequence, manifest_hex, manifest_len, host_clock)
}

/// [`exact_delivery_activate`] against `now`, which activation calls once, after it has
/// verified the candidate and its recovery.
///
/// # Safety
/// As for [`exact_delivery_activate`].
pub unsafe fn activate_with_clock(
    raw: *mut c_void,
    sequence: u64,
    manifest_hex: *const u8,
    manifest_len: usize,
    now: impl FnOnce() -> Option<u64>,
) -> bool {
    let Some(holder) = raw.cast::<AppleDeliveryHost>().as_mut() else {
        return false;
    };
    let manifest = borrowed_str(manifest_hex, manifest_len);
    let id = match manifest.and_then(|hex| release_id(sequence, hex)) {
        Ok(id) => id,
        Err(msg) => return holder.fail(msg),
    };
    holder
        .perform(|session| session.activate(id, now))
        .is_some()
}

/// Verifies and stages `bundle` at `now_unix_secs`, then activates it against the host clock.
///
/// # Safety
/// `raw` is live and exclusive (or null); `bundle` is readable for `bundle_len` when non-zero.
#[no_mangle]
pub unsafe extern "C" fn exact_delivery_apply_update(
    raw: *mut c_void,
    bundle: *const u8,
    bundle_len: usize,
    now_unix_secs: u64,
) -> bool {
    apply_update_with_clock(raw, bundle, bundle_len, now_unix_secs, host_clock)
}

/// [`exact_delivery_apply_update`] activating against `now`, which activation calls once,
/// after it has verified the candidate and its recovery.
///
/// # Safety
/// As for [`exact_delivery_apply_update`].
pub unsafe fn apply_update_with_clock(
    raw: *mut c_void,
    bundle: *const u8,
    bundle_len: usize,
    now_unix_secs: u64,
    now: impl FnOnce() -> Option<u64>,
) -> bool {
    let Some(holder) = raw.cast::<AppleDeliveryHost>().as_mut() else {
        return false;
    };
    let bytes = match borrowed_slice(bundle, bundle_len) {
        Ok(b) if !b.is_empty() => b,
        Ok(_) => return holder.fail("update bundle JSON must be non-empty"),
        Err(msg) => return holder.fail(msg),
    };
    holder
        .perform(|session| session.stage_and_activate_json(bytes, now_unix_secs, now))
        .is_some()
}

/// # Safety
/// `raw` is live and exclusive (or null); `len` is writable when non-null.
#[no_mangle]
pub unsafe extern "C" fn exact_delivery_error(raw: *mut c_void, len: *mut usize) -> *const u8 {
    let error = raw
        .cast::<AppleDeliveryHost>()
        .as_ref()
        .map(|host| &host.error);
    if let Some(len) = len.as_mut() {
        *len = error.map_or(0, String::len);
    }
    error.map_or(std::ptr::null(), |message| message.as_ptr())
}

/// # Safety
/// `raw` is null or an unfreed handle returned by [`exact_delivery_open`].
#[no_mangle]
pub unsafe extern "C" fn exact_delivery_close(raw: *mut c_void) {
    if !raw.is_null() {
        drop(Box::from_raw(raw.cast::<AppleDeliveryHost>()));
    }
}

#[cfg(test)]
mod tests;
