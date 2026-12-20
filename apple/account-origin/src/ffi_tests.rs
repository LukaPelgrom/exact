use super::*;
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};

/// What a host double heard: its wakes and releases, counted in its context.
#[derive(Default)]
struct Heard {
    wakes: AtomicUsize,
    released: AtomicUsize,
}

extern "C" fn wake(context: *mut c_void) {
    // SAFETY: the context is a `Heard` the test keeps alive.
    let heard = unsafe { &*context.cast::<Heard>() };
    heard.wakes.fetch_add(1, SeqCst);
}

extern "C" fn release(context: *mut c_void) {
    // SAFETY: as in `wake`.
    let heard = unsafe { &*context.cast::<Heard>() };
    heard.released.fetch_add(1, SeqCst);
}

extern "C" fn authorize(
    _: *mut c_void,
    _: *const u8,
    _: usize,
    _: *const u8,
    _: usize,
    _: *mut c_void,
) {
}

#[allow(clippy::too_many_arguments)]
extern "C" fn send(
    _: *mut c_void,
    _: *const u8,
    _: usize,
    _: *const u8,
    _: usize,
    _: *const u8,
    _: usize,
    _: *const u8,
    _: usize,
    _: u64,
    _: *mut c_void,
) {
}

extern "C" fn cancel(_: *mut c_void, _: u64) {}

fn host(heard: &Heard) -> Arc<Host> {
    Arc::new(Host(ExactAccountHost {
        context: std::ptr::from_ref(heard).cast_mut().cast(),
        wake,
        authorize,
        send,
        cancel,
        release,
    }))
}

/// Whether a wake made by `make` still reaches a live host after the origin let its host go,
/// and the host is released once, only after that last wake has gone.
fn owned(heard: &Heard, make: fn(&Arc<Host>) -> Arc<dyn Fn() + Send + Sync>) -> Result<(), String> {
    let host = host(heard);
    let late = make(&host);
    // The origin is freed while a request or a closing partition still holds its wake.
    drop(host);
    let released = heard.released.load(SeqCst);
    late();
    drop(late);
    match (
        released,
        heard.wakes.load(SeqCst),
        heard.released.load(SeqCst),
    ) {
        (0, 1, 1) => Ok(()),
        seen => Err(format!("a late wake reached a released host: {seen:?}")),
    }
}

#[test]
fn a_late_wake_after_the_origin_is_freed_reaches_a_live_host() {
    owned(&Heard::default(), wake_of).unwrap();
}

#[test]
fn seeded_wake_without_its_host_is_refused() {
    // The seed: a wake that keeps only the host's context and callback.
    fn raw(host: &Arc<Host>) -> Arc<dyn Fn() + Send + Sync> {
        let (context, wake) = (host.0.context as usize, host.0.wake);
        Arc::new(move || wake(context as *mut c_void))
    }
    let refused = owned(&Heard::default(), raw);
    assert!(refused.is_err(), "the check passed a wake without its host");
}

#[test]
fn an_answer_carries_its_headers_and_a_redirect_reaches_the_door() {
    let (answered, heard) = std::sync::mpsc::channel();
    let done: SendDone = Box::new(move |answer| answered.send(answer).unwrap());
    let headers = encode_headers(&[("Location".into(), "https://elsewhere.example/".into())]);
    // SAFETY: `done` is boxed as `send` boxes it, and answered once.
    unsafe {
        let done = Box::into_raw(Box::new(done)).cast();
        exact_account_origin_answered(done, 307, headers.as_ptr(), headers.len(), b"x".as_ptr(), 1);
    }
    match heard.recv().unwrap() {
        Answer::Response {
            status,
            headers,
            body,
        } => {
            assert_eq!(status, 307);
            assert_eq!(
                headers,
                [(
                    "Location".to_owned(),
                    "https://elsewhere.example/".to_owned()
                )]
            );
            assert_eq!(body, b"x");
        }
        failed => panic!("{failed:?}"),
    }
}

#[cfg(target_os = "macos")]
#[test]
fn seeded_macos_account_lease_follows_the_rows_even_with_a_different_home() {
    let app = "com.exact.notes";
    let root = tempfile::tempdir().unwrap();
    let support = root.path().join(app);
    let store = account_store(app, &support).unwrap();
    assert_eq!(store.lease_path().parent(), Some(support.as_path()));
}
