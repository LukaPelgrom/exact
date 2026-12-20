//! The UIKit owner pumps a nonjoining shared start and transfers its certified session.
use super::{exact_apple_origin_start, OriginEngine};
use crate::presentation::Presentation;
#[cfg(feature = "startup-probe")]
use crate::probe::{Probe, ProbeWake};
use exact_apple_session::{PlatformStyledMeasure, StyledMeasure};
use exact_origin_start::{Progress, Retry, StartRefused, Started, Starting, Why};
use exact_partition_writer::Refused;
use exact_store_api::Refusal;
#[cfg(feature = "startup-probe")]
use std::sync::Arc;
use std::{
    borrow::Cow,
    ffi::{c_char, c_void, CStr, CString, OsStr},
    path::PathBuf,
    ptr,
    time::{Duration, Instant},
};

type Signal = extern "C" fn(*mut c_void, isize);
type Release = extern "C" fn(*mut c_void);

struct Wake {
    context: *mut c_void,
    attempt: isize,
    signal: Signal,
    release: Release,
}

// The host transfers the context, and both callbacks must be safe on any thread.
unsafe impl Send for Wake {}
unsafe impl Sync for Wake {}

impl Wake {
    fn signal(&self) {
        (self.signal)(self.context, self.attempt);
    }
}

impl Drop for Wake {
    fn drop(&mut self) {
        (self.release)(self.context);
    }
}

pub struct Attempt {
    phase: Phase,
    #[cfg(feature = "startup-probe")]
    pub(crate) probe: Arc<Probe>,
    #[cfg(feature = "startup-probe")]
    probe_wake: ProbeWake,
}

enum Phase {
    Waiting(Starting<OriginEngine>),
    Refused(CString, RetryAt),
    Transferred,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub enum RetryAt {
    Never,
    Later,
    Busy,
}

#[repr(C)]
pub enum Pumped {
    Waiting,
    Ready,
    Refused,
}

impl From<StartRefused> for Phase {
    fn from(refused: StartRefused) -> Self {
        let retry = match (&refused.why, refused.retry()) {
            (Why::Store(Refused::Store(Refusal::Busy)), Retry::Later) => RetryAt::Busy,
            (_, Retry::Later) => RetryAt::Later,
            (_, Retry::Never) => RetryAt::Never,
        };
        let text = refused.message().replace('\0', "�");
        Self::Refused(CString::new(text).expect("the message has no NUL"), retry)
    }
}

#[cfg(all(test, unix))]
#[test]
fn origin_paths_borrow_the_exact_unix_bytes() {
    use std::os::unix::ffi::OsStrExt;

    let source = c"notes/\xff/origin.plan";
    let path = os_path(source);
    assert_eq!(path.as_bytes(), source.to_bytes());
    assert_eq!(path.as_bytes().as_ptr(), source.to_bytes().as_ptr());
}

fn os_path(path: &CStr) -> Cow<'_, OsStr> {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        Cow::Borrowed(OsStr::from_bytes(path.to_bytes()))
    }
    #[cfg(not(unix))]
    {
        Cow::Owned(path.to_string_lossy().into_owned().into())
    }
}

/// # Safety
/// Both paths are readable and NUL-terminated. The measurer is callable on the owning
/// thread until drop. The signal context transfers once, even on immediate refusal.
/// Signal and release must return normally on any thread.
#[no_mangle]
pub unsafe extern "C" fn exact_origin_begin(
    envelope_path: *const c_char,
    path: *const c_char,
    width: f32,
    height: f32,
    font: f32,
    measure: StyledMeasure,
    attempt: isize,
    context: *mut c_void,
    signal: Signal,
    release: Release,
) -> *mut Attempt {
    let wake = Wake {
        context,
        attempt,
        signal,
        release,
    };
    #[cfg(not(feature = "startup-probe"))]
    let signal = move || wake.signal();
    #[cfg(feature = "startup-probe")]
    let probe = Arc::new(Probe::default());
    #[cfg(feature = "startup-probe")]
    let probe_wake: ProbeWake = {
        let probe = probe.clone();
        Arc::new(move || {
            probe.notification();
            wake.signal();
        })
    };
    #[cfg(feature = "startup-probe")]
    let signal = {
        let wake = probe_wake.clone();
        move || wake()
    };
    let path = PathBuf::from(os_path(CStr::from_ptr(path)).into_owned());
    let result = match std::fs::read(os_path(CStr::from_ptr(envelope_path))) {
        Ok(envelope) => exact_apple_origin_start(
            envelope,
            path,
            1,
            Box::new(PlatformStyledMeasure(measure)),
            exact_apple_session::host_viewport(width, height, font),
            Duration::from_secs(2),
            Box::new(signal),
            #[cfg(feature = "startup-probe")]
            probe.clone(),
        ),
        Err(error) => Err(StartRefused {
            name: String::new(),
            path,
            why: Why::Envelope(format!("{error}; embed origin.plan and rebuild")),
        }),
    };
    let phase = match result {
        Ok(starting) => Phase::Waiting(starting),
        Err(refused) => refused.into(),
    };
    Box::into_raw(Box::new(Attempt {
        phase,
        #[cfg(feature = "startup-probe")]
        probe,
        #[cfg(feature = "startup-probe")]
        probe_wake,
    }))
}

/// # Safety
/// The attempt is live and exclusive and the output is writable. Ready transfers
/// exactly one session, which the applier frees independently from the attempt.
#[no_mangle]
pub unsafe extern "C" fn exact_origin_pump(raw: *mut Attempt, ready: *mut *mut c_void) -> Pumped {
    let attempt = &mut *raw;
    *ready = ptr::null_mut();
    if let Phase::Waiting(_) = attempt.phase {
        let Phase::Waiting(waiting) = std::mem::replace(&mut attempt.phase, Phase::Transferred)
        else {
            unreachable!()
        };
        attempt.phase = match waiting.pump() {
            Progress::Waiting(waiting) => Phase::Waiting(waiting),
            Progress::Refused(refused) => refused.into(),
            Progress::Ready(started) => {
                #[cfg(feature = "startup-probe")]
                attempt.probe.certify();
                *ready = Presentation::new(
                    started,
                    #[cfg(feature = "startup-probe")]
                    attempt.probe.clone(),
                    #[cfg(feature = "startup-probe")]
                    attempt.probe_wake.clone(),
                );
                Phase::Transferred
            }
        };
    }
    match attempt.phase {
        Phase::Waiting(_) => Pumped::Waiting,
        Phase::Refused(..) => Pumped::Refused,
        Phase::Transferred => {
            assert!(!(*ready).is_null(), "an origin attempt transfers only once");
            Pumped::Ready
        }
    }
}

impl Attempt {
    fn waiting(&self) -> Option<&Starting<OriginEngine>> {
        match &self.phase {
            Phase::Waiting(starting) => Some(starting),
            _ => None,
        }
    }
    fn refusal(&self) -> Option<(&CString, RetryAt)> {
        match &self.phase {
            Phase::Refused(message, retry) => Some((message, *retry)),
            _ => None,
        }
    }
}

/// # Safety
/// The attempt is live and waiting. Ships only the duration left on its monotonic clock.
#[no_mangle]
pub unsafe extern "C" fn exact_origin_deadline_ns(raw: *const Attempt) -> u64 {
    (*raw)
        .waiting()
        .expect("read a waiting attempt's deadline")
        .deadline()
        .saturating_duration_since(Instant::now())
        .as_nanos() as u64
}

/// # Safety
/// The attempt is live and refused. Borrow the message only until drop.
#[no_mangle]
pub unsafe extern "C" fn exact_origin_message(raw: *const Attempt) -> *const c_char {
    (*raw).refusal().expect("read a refused attempt").0.as_ptr()
}

/// # Safety
/// The attempt is live and refused.
#[no_mangle]
pub unsafe extern "C" fn exact_origin_retry(raw: *const Attempt) -> RetryAt {
    (*raw).refusal().expect("read a refused attempt").1
}

/// # Safety
/// The pointer owns an attempt and transfers once. Drops without joining.
#[no_mangle]
pub unsafe extern "C" fn exact_origin_drop(raw: *mut Attempt) {
    drop(Box::from_raw(raw));
}

/// # Safety
/// The applier's session is live and exclusive on its owning thread.
#[no_mangle]
pub unsafe extern "C" fn exact_origin_session_pump(raw: *mut c_void) {
    (*raw.cast::<Presentation>()).pump();
}

/// # Safety
/// The applier's session is live and exclusive on its owning thread.
#[no_mangle]
pub unsafe extern "C" fn exact_origin_post_released(raw: *mut c_void) {
    (*raw.cast::<Presentation>()).post_released();
}

pub(super) type Certified = Started<OriginEngine>;
