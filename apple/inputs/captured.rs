//! Direct UIKit publications borrow a construction token from their selected engine.
use exact_apple_session::captured_session::{read, Session};
#[cfg(not(exact_core_product))]
use exact_apple_session::links::Registry;
use exact_apple_session::SessionLoader;
#[cfg(not(exact_apple_canvas))]
use exact_apple_session::{Measure, PlatformMeasure, PlatformStyledMeasure, StyledMeasure};
use exact_engine_api::*;
use exact_loader::Exchange;
use exact_scene::Target;
use std::{ffi::c_void, ptr, slice};

pub type Selected<const CLOCK: bool, const SHOWN: bool> = exact_apple_session::CoreEngine;
pub type Now = unsafe extern "C" fn() -> f64;

#[cfg(not(exact_core_product))]
pub type ArchiveRegistry = exact_apple_session::links::FixedRegistry;

/// # Safety
/// Transfer the returned registry once to the captured constructor.
#[cfg(not(any(exact_apple_canvas, exact_core_product)))]
#[no_mangle]
pub unsafe extern "C" fn exact_links_create() -> *mut c_void {
    ArchiveRegistry::core().into_raw()
}

/// # Safety
/// Transfer the returned registry once to the session constructor and open its URL.
#[cfg(not(any(exact_apple_canvas, exact_core_product)))]
#[no_mangle]
pub unsafe extern "C" fn exact_links_create_deferred() -> *mut c_void {
    let mut links = ArchiveRegistry::core();
    links.open_at_creation = false;
    links.into_raw()
}

/// # Safety
/// Selection belongs to this captured archive and is live and exclusive.
#[cfg(not(any(exact_apple_canvas, exact_core_product)))]
#[no_mangle]
pub unsafe extern "C" fn exact_links_lists(raw: *mut c_void) {
    (*raw.cast::<ArchiveRegistry>()).select_lists();
}

/// # Safety
/// Selection belongs to this captured archive and is live and exclusive.
#[cfg(not(any(exact_apple_canvas, exact_core_product)))]
#[no_mangle]
pub unsafe extern "C" fn exact_links_list_seek(raw: *mut c_void) {
    (*raw.cast::<ArchiveRegistry>()).select_seek();
}

#[cfg(not(exact_apple_canvas))]
fn create<E: Engine>(_: u64, engine: Result<E, String>, open: bool) -> *mut c_void {
    let session = engine
        .and_then(|engine| Session::prepare(engine, open))
        .unwrap_or_else(Session::failed);
    Box::into_raw(Box::new(session)).cast()
}

#[cfg(not(exact_apple_canvas))]
macro_rules! engine_factory {
    ($with:ident, $engine:ident, $callback:ty, |$measure:ident| $platform:expr;
        $($name:ident => $pair:literal),+) => {
        /// # Safety
        /// Plan bytes and callback are live. Links transfers exactly once.
        /// Image companions pass `PAIR = false` because they pair rows themselves (LLP 1251.000).
        pub unsafe fn $with<const PAIR: bool>(
            (bytes, len): (*const u8, usize),
            id: u64,
            viewport: Viewport,
            $measure: $callback,
            links: *mut c_void,
        ) -> Result<exact_apple_session::CoreEngine, String> {
            #[cfg(not(exact_core_product))]
            let reg = Registry::take(links);
            #[cfg(exact_core_product)]
            let _ = links;
            if bytes.is_null() || len == 0 {
                return Err("empty plan; embed a compiled plan".into());
            }
            #[allow(unused_mut)]
            let mut engine = exact_apple_session::$engine(
                slice::from_raw_parts(bytes, len),
                id,
                Box::new($platform),
                viewport,
            )?;
            #[cfg(all(not(exact_core_product), not(target_os = "android")))]
            reg.configure::<PAIR>(&mut engine);
            Ok(engine)
        }

        $(
            /// # Safety
            /// Plan bytes and callback are live. Links transfers exactly once.
            pub unsafe fn $name(
                plan: (*const u8, usize),
                id: u64,
                viewport: Viewport,
                measure: $callback,
                links: *mut c_void,
            ) -> Result<exact_apple_session::CoreEngine, String> {
                $with::<$pair>(plan, id, viewport, measure, links)
            }
        )+
    };
}

#[cfg(not(exact_apple_canvas))]
engine_factory! {
    unstyled_engine_with, core_engine, Option<Measure>, |measure| PlatformMeasure(
        measure.ok_or("missing text measurer; supply the platform callback")?
    );
    unstyled_engine => false,
    unstyled_engine_paired => true
}

#[cfg(not(exact_apple_canvas))]
engine_factory! {
    styled_engine_with, core_styled_engine, StyledMeasure, |measure| PlatformStyledMeasure(measure);
    styled_engine => false,
    styled_engine_paired => true
}

pub fn capture_shown<E: ShownInputs>(session: &mut Session<E>) -> *mut ShownIdentity {
    session.engine().map_or(ptr::null_mut(), |e| {
        Box::into_raw(Box::new(e.engine.shown_identity()))
    })
}

fn post_shown<E: ShownInputs>(
    session: &mut Session<E>,
    target: Target,
    shown: ShownIdentity,
    input: impl Into<ShownInput>,
    queued: &mut bool,
) -> bool {
    *queued = false;
    let result = session.engine().map(|e| {
        e.engine
            .post_shown(shown, target.revision, target.generation, input)
    });
    match result {
        Ok(Verdict::Queued) => {
            *queued = true;
            session.record(Ok(()))
        }
        Ok(Verdict::WrongSession | Verdict::StaleGeneration) => true,
        Ok(v) => session.record(Err(format!(
            "post shown {v:?}; check the displayed target and queue"
        ))),
        Err(error) => session.record(Err(error)),
    }
}

pub fn lend<E: Deadlines>(
    session: &mut Session<E>,
    now: Now,
    engine_now: impl FnOnce(&E) -> f64,
) -> bool {
    let result = (|| {
        let floor = engine_now(&session.engine()?.engine);
        let base = session.resolve_uptime_anchor(|| unsafe { now() }, floor)?;
        let verdict = session
            .engine()?
            .engine
            .live_clock(Box::new(move || unsafe { now() } - base));
        match verdict {
            Verdict::Accepted => {
                session.commit_uptime_anchor(base);
                Ok(())
            }
            v => Err(format!(
                "live clock {v:?}; select a live clock when building the session"
            )),
        }
    })();
    session.record(result)
}

pub fn deadline<E: Deadlines>(
    session: &mut Session<E>,
    now: f64,
    when: &mut f64,
    leeway: &mut f64,
) -> *mut ArmedDeadline {
    let Some(arm) = session
        .engine()
        .ok()
        .and_then(|e| e.engine.armed_deadline())
    else {
        return ptr::null_mut();
    };
    (*when, *leeway) = crate::entries::project_deadline(arm.time, now, session.uptime_at_zero());
    Box::into_raw(Box::new(arm))
}

pub fn run_captured<E: Engine>(
    session: &mut Session<E>,
    run: impl FnOnce(&mut SessionLoader<E>) -> Verdict,
) -> Result<(Verdict, bool), String> {
    session.run_recorded(run)
}

/// Handle one queued clock or shown input at a time, leaving settlement to the session.
pub fn drain<E: Engine>(session: &mut Session<E>, ran: &mut bool) -> Result<(), String> {
    loop {
        let (verdict, recorded) = run_captured(session, Engine::run)?;
        *ran |= recorded;
        match verdict {
            Verdict::Idle => return Ok(()),
            Verdict::Accepted
            | Verdict::Dropped
            | Verdict::WrongSession
            | Verdict::StaleGeneration
            | Verdict::OwnerGone => {}
            v => return Err(format!("turn {v:?}; inspect the engine record")),
        }
    }
}

pub fn run_wake<E: Engine + Deadlines>(
    session: &mut Session<E>,
    arm: ArmedDeadline,
    now: f64,
    ran: &mut bool,
) -> bool {
    let result = (|| {
        let now = now - session.uptime_at_zero();
        let verdict = session.engine()?.engine.post_deadline(arm, now);
        let verdict = if verdict == Verdict::Queued {
            let (verdict, recorded) = run_captured(session, Engine::run)?;
            *ran |= recorded;
            verdict
        } else {
            verdict
        };
        match verdict {
            Verdict::Accepted => Ok(true),
            Verdict::WrongSession | Verdict::StaleGeneration | Verdict::OwnerGone => Ok(false),
            v => Err(format!("wake {v:?}; inspect the clock input and queue")),
        }
    })();
    match result {
        Ok(false) => true,
        Ok(true) => session.record(Ok(())),
        Err(error) => session.record(Err(error)),
    }
}

/// Both tokens own a copy of the authority. The native source keeps its original token.
///
/// # Safety
/// Both pointers must refer to live arms returned by the deadline query and remain readable during the comparison.
#[cfg(not(feature = "shown-archive"))]
#[no_mangle]
pub unsafe extern "C" fn exact_armed_deadline_same(
    first: *const ArmedDeadline,
    second: *const ArmedDeadline,
) -> bool {
    (*first).construction == (*second).construction && (*first).owner == (*second).owner
}

/// # Safety
/// The pointer is an unfreed arm from the deadline query, or null when it returned no arm.
#[cfg(not(feature = "shown-archive"))]
#[no_mangle]
pub unsafe extern "C" fn exact_armed_deadline_release(raw: *mut ArmedDeadline) {
    if !raw.is_null() {
        drop(Box::from_raw(raw));
    }
}

/// # Safety
/// Pass an owned, non-null pointer returned by a shown-identity query exactly once, after all borrows have ended.
#[no_mangle]
pub unsafe extern "C" fn exact_shown_identity_release(raw: *mut ShownIdentity) {
    drop(Box::from_raw(raw));
}

/// # Safety
/// Both identities are owned by live publications for the duration of this call.
#[cfg(exact_native)]
#[no_mangle]
pub unsafe extern "C" fn exact_shown_identity_same(
    first: *const ShownIdentity,
    second: *const ShownIdentity,
) -> bool {
    *first == *second
}

#[cfg(exact_native)]
pub fn live_alert_target(engine: &exact_apple_session::CoreEngine, target: Target) -> bool {
    engine.live_alert_target(target)
}

macro_rules! shown_entries {
    ($prefix:literal, $e:ty) => {
        #[cfg(exact_native)]
        #[export_name = concat!($prefix, "alert_target")]
        unsafe extern "C" fn alert_target(raw: *mut c_void, target: *const Target) -> bool {
            (&mut *raw.cast::<Session<$e>>()).engine().is_ok_and(|e| live_alert_target(&e.engine, *target))
        }

        #[export_name = concat!($prefix, "run_shown")]
        pub(crate) unsafe extern "C" fn run_shown(raw: *mut c_void, ran: *mut bool) -> bool {
            let session = &mut *raw.cast::<Session<$e>>();
            *ran = false;
            match run_captured(session, Engine::run) {
                Ok((Verdict::Dropped | Verdict::WrongSession | Verdict::StaleGeneration, _)) => true,
                Ok((verdict, recorded)) => {
                    *ran = recorded;
                    let result = match verdict {
                        Verdict::Accepted | Verdict::Idle => Ok(()),
                        v => session.engine().and_then(|e| Err(e.engine.turn_error(v))),
                    };
                    session.record(result)
                }
                Err(error) => session.record(Err(error)),
            }
        }

        #[export_name = concat!($prefix, "shown_identity")]
        unsafe extern "C" fn shown_identity(raw: *mut c_void) -> *mut ShownIdentity {
            capture_shown(&mut *raw.cast::<Session<$e>>())
        }

        #[export_name = concat!($prefix, "press")]
        unsafe extern "C" fn press(raw: *mut c_void, target: *const Target, identity: *const ShownIdentity, queued: *mut bool) -> bool {
            post_shown(&mut *raw.cast::<Session<$e>>(), *target, *identity, Event::Press { node: (*target).node }, &mut *queued)
        }

        #[export_name = concat!($prefix, "text")]
        pub(crate) unsafe extern "C" fn text(raw: *mut c_void, target: *const Target, identity: *const ShownIdentity, bytes: *const u8, len: usize, queued: *mut bool) -> bool {
            let session = &mut *raw.cast::<Session<$e>>();
            *queued = false;
            match read(bytes, len) {
                Ok(value) => post_shown(session, *target, *identity, Event::Text { node: (*target).node, text: value.into() }, &mut *queued),
                Err(error) => session.record(Err(error)),
            }
        }
    }
}

#[cfg(not(feature = "shown-archive"))]
macro_rules! clock_entries {
    ($prefix:literal, $shown:literal) => {
        #[export_name = concat!($prefix, "live_clock")]
        unsafe extern "C" fn live(raw: *mut c_void, now: Now) -> bool {
            lend(
                &mut *raw.cast::<Session<Selected<true, $shown>>>(),
                now,
                |e| e.now_ms(),
            )
        }

        /// # Safety
        /// Call on the owning thread with a live, exclusive session of this constructor family.
        /// The three output pointers must be aligned, writable and disjoint from one another and the session.
        #[export_name = concat!($prefix, "deadline")]
        pub unsafe extern "C" fn read_deadline(
            raw: *mut c_void,
            now: f64,
            at: *mut f64,
            leeway: *mut f64,
            arm: *mut *mut ArmedDeadline,
        ) -> bool {
            *arm = deadline(
                &mut *raw.cast::<Session<Selected<true, $shown>>>(),
                now,
                &mut *at,
                &mut *leeway,
            );
            !(*arm).is_null()
        }

        /// # Safety
        /// Call on the owning thread with a live, exclusive session of this constructor family.
        /// The queried arm must remain readable and `ran` must be writable without aliasing it or the session.
        #[export_name = concat!($prefix, "wake")]
        pub unsafe extern "C" fn fire(
            raw: *mut c_void,
            arm: *const ArmedDeadline,
            now: f64,
            ran: *mut bool,
        ) -> bool {
            let session = &mut *raw.cast::<Session<Selected<true, $shown>>>();
            *ran = false;
            match drain(session, &mut *ran) {
                Ok(()) => run_wake(session, *arm, now, &mut *ran),
                Err(error) => session.record(Err(error)),
            }
        }
    };
}

macro_rules! host_entries {
    ($prefix:literal, $e:ty) => {
        /// # Safety
        /// Call on the owning thread with a live, exclusive session of this constructor family
        /// and a readable, aligned target record outside the session's storage.
        /// Pass the publication generation captured with the target.
        #[export_name = concat!($prefix, "scrolled")]
        pub unsafe extern "C" fn scrolled(
            raw: *mut c_void,
            session: u64,
            publication_generation: u32,
            target: *const Target,
            offset: f64,
            maximum: f64,
            completed: bool,
        ) -> bool {
            let s = &mut *raw.cast::<Session<$e>>();
            let (record, value) = exact_engine_api::scroll_observation(
                session, publication_generation, *target, offset, maximum, completed,
            );
            match drain(s, &mut false) {
                Ok(()) => s.post(Event::Observed { record, value }) && s.run(),
                Err(error) => s.record(Err(error)),
            }
        }
        /// # Safety
        /// Call on the owning thread with a live, exclusive session of this constructor family
        /// and a readable, aligned target record outside the session's storage. Answers a
        /// list's placement request, or with sequence 0 reports a gesture's input epoch.
        #[cfg(exact_native)]
        #[export_name = concat!($prefix, "placed")]
        pub unsafe extern "C" fn placed(
            raw: *mut c_void,
            session: u64,
            publication_generation: u32,
            target: *const Target,
            sequence: u32,
            epoch: u32,
            run: u32,
            applied: f64,
            offset: f64,
            cancelled: bool,
        ) -> bool {
            let s = &mut *raw.cast::<Session<$e>>();
            let (record, value) = exact_engine_api::placement_observation(
                session, publication_generation, *target, [sequence, epoch, run], applied, offset, cancelled,
            );
            match drain(s, &mut false) {
                Ok(()) => s.post(Event::Observed { record, value }) && s.run(),
                Err(error) => s.record(Err(error)),
            }
        }
        /// # Safety
        /// Session is live and exclusive. The host applies list placement requests;
        /// `pixel` is its points per physical pixel, or zero when unknown.
        #[cfg(exact_native)]
        #[export_name = concat!($prefix, "place_lists")]
        pub unsafe extern "C" fn place_lists(raw: *mut c_void, pixel: f64) {
            if let Ok(e) = (&mut *raw.cast::<Session<$e>>()).engine() {
                e.engine.set_list_placement(true, pixel);
            }
        }
        /// # Safety
        /// Supply the live, exclusive session and two writable, disjoint bounds.
        #[cfg(exact_native)]
        #[export_name = concat!($prefix, "list_coast")]
        pub unsafe extern "C" fn list_coast(
            raw: *mut c_void, node: u32, lo: *mut f64, hi: *mut f64,
        ) -> bool {
            let s = &mut *raw.cast::<Session<$e>>();
            let Some(bounds) = s.engine().ok().and_then(|e| e.engine.scroll_coast_interval(node)) else {
                return false;
            };
            (*lo, *hi) = bounds;
            true
        }
        crate::entries::scroll_entries!(
            $prefix, Session<$e>, all(), scroll_quiet, scroll_interactive, take_renewed
        );
        /// # Safety
        /// Supply the live, exclusive session for this constructor family
        /// and a null or writable end tolerance.
        #[cfg(exact_host_appkit)]
        #[export_name = concat!($prefix, "list_rows")]
        pub unsafe extern "C" fn list_rows(raw: *mut c_void, node: u32, end_slack: *mut f64) -> usize {
            let s = &mut *raw.cast::<Session<$e>>();
            let rows = s.engine().ok().and_then(|e| e.engine.list_rows(node)).unwrap_or_default();
            if !end_slack.is_null() {
                *end_slack = rows.end_slack;
            }
            rows.count
        }

        /// Report host-decoded natural image sizes to a captured CoreEngine session (`LLP 1252`).
        ///
        /// # Safety
        /// Session, records, and arena follow the `exact_images_sizes` contract.
        #[cfg(exact_canvas_images)]
        #[export_name = concat!($prefix, "image_sizes")]
        pub unsafe extern "C" fn image_sizes(
            raw: *mut c_void,
            records: *const exact_scene::NaturalImageSize,
            n: usize,
            arena: *const u8,
            len: usize,
        ) -> bool {
            let s = &mut *raw.cast::<Session<$e>>();
            if n == 0 {
                return true;
            }
            let decoded = match exact_apple_session::decode_image_sizes(records, n, arena, len) {
                Ok(d) => d,
                Err(msg) => return s.record(Err(msg.into())),
            };
            let verdict = s.engine().map(|loaded| {
                let v = exact_apple_session::CoreEngine::image_sizes(&mut loaded.engine, &decoded);
                if v == Verdict::Accepted {
                    let _ = loaded.engine.run();
                }
                v
            });
            match verdict {
                Ok(Verdict::Accepted | Verdict::Idle | Verdict::Dropped | Verdict::WrongSession | Verdict::StaleGeneration) => true,
                Ok(v) => s.record(Err(format!("image sizes {v:?}; report the shown source"))),
                Err(e) => s.record(Err(e)),
            }
        }

    }
}

#[cfg(all(not(exact_apple_canvas), any(exact_core_product, test)))]
pub(crate) fn prepare_window(
    engine: exact_apple_session::CoreEngine,
    initial: Option<&str>,
    open_default: bool,
) -> Result<Session<exact_apple_session::CoreEngine>, String> {
    #[cfg(exact_native)]
    let engine = select_dialog_carrier(engine)?;
    Session::prepare_with_url(engine, initial.or_else(|| open_default.then_some("/")))
}

macro_rules! host {
    ($module:ident, $prefix:literal, $clock:literal, $shown:literal; $($extra:ident $(($flag:literal))?),*) => {
        pub mod $module {
            use super::*;
            pub type E = Selected<$clock, $shown>;
            exact_apple_session::core_entries!($prefix, E);
            host_entries!($prefix, E);
            session_transport!(
                $prefix, Session<E>, carrier_poll, carrier_deliver, carrier_open_kept, carrier_take_kept
            );
            exact_apple_session::drive_entries!($prefix, E);
            exact_apple_session::window_entries!($prefix, E);
            #[cfg(exact_native)]
            exact_apple_session::viewport_entries!($prefix, E);
            $(enable!($extra, $prefix $(, $flag)?);)*
            #[cfg(not(exact_apple_canvas))]
            exact_apple_session::input_constructors!(@archive $prefix, create, registry = not(exact_core_product);
                pub plain: "create", unstyled_engine_paired, Option<Measure>;
                pub styled: "create_styled", styled_engine_paired, StyledMeasure;
                pub plain_scroll: "create_inputs", unstyled_engine_paired, Option<Measure>;
                pub styled_scroll: "create_styled_inputs", styled_engine_paired, StyledMeasure;
            );
            #[cfg(all(exact_core_product, not(exact_apple_canvas)))]
            exact_apple_session::window_entries!(
                @constructors $prefix, all(), create_in_app, create_styled_in_app
            );
        }
    }
}

macro_rules! enable {
    (shown, $prefix:literal) => {
        shown_entries!($prefix, E);
        #[cfg(exact_native)]
        exact_apple_session::native_entries!($prefix, E);
        #[cfg(exact_native)]
        exact_apple_session::native_input_installers!(
            $prefix,
            Session<E>,
            install_field_policy,
            install_key_receiver,
            install_hover_receiver,
            install_gesture_receiver,
        );
    };
    (clock, $prefix:literal, $shown:literal) => {
        clock_entries!($prefix, $shown);
    };
}

#[cfg(not(feature = "shown-archive"))]
host!(both, "exact_clock_shown_", true, true; shown, clock(true));
#[cfg(feature = "shown-archive")]
host!(shown, "exact_clock_shown_", false, true; shown);

type ShownSession = Session<Selected<{ !cfg!(feature = "shown-archive") }, true>>;

/// # Safety
/// Session is live and exclusive.
#[no_mangle]
pub unsafe extern "C" fn exact_clock_shown_field_edit_queued(
    raw: *mut c_void,
    node: u32,
    generation: u32,
) -> bool {
    (*raw.cast::<ShownSession>()).field_edit_queued(Target::new(0, node, generation))
}

#[cfg(exact_native)]
#[no_mangle]
unsafe extern "C" fn exact_clock_shown_submit(
    raw: *mut c_void,
    target: *const Target,
    identity: *const ShownIdentity,
    queued: *mut bool,
) -> bool {
    let target = *target;
    post_shown(
        &mut *raw.cast::<ShownSession>(),
        target,
        *identity,
        Event::Submit { target },
        &mut *queued,
    )
}

#[cfg(exact_native)]
exact_apple_session::native_input_installers!(
    "exact_clock_shown_",
    ShownSession,
    install_field_submit,
);

#[cfg(exact_native)]
pub use exact_apple_session::captured_session::{deliver_dialog_commands, DialogReceiver};

#[cfg(exact_native)]
pub fn select_dialog_carrier(
    mut engine: exact_apple_session::CoreEngine,
) -> Result<exact_apple_session::CoreEngine, String> {
    engine.select_dialog_commands()?;
    Ok(engine)
}

#[cfg(exact_native)]
pub(crate) mod dialogs {
    use super::*;

    #[cfg(not(exact_apple_canvas))]
    exact_apple_session::input_constructors!(@archive "exact_clock_shown_", create, registry = not(exact_core_product);
        pub(crate) exact_clock_shown_create_dialogs: "create_dialogs", unstyled_engine_paired, Option<Measure>, select_dialog_carrier;
        pub(crate) exact_clock_shown_create_inputs_dialogs: "create_inputs_dialogs", unstyled_engine_paired, Option<Measure>, select_dialog_carrier;
        pub(crate) exact_clock_shown_create_styled_dialogs: "create_styled_dialogs", styled_engine_paired, StyledMeasure, select_dialog_carrier;
        pub(crate) exact_clock_shown_create_styled_inputs_dialogs: "create_styled_inputs_dialogs", styled_engine_paired, StyledMeasure, select_dialog_carrier;
    );

    #[no_mangle]
    extern "C" fn exact_clock_shown_acknowledge_dialogs(
        session: &mut ShownSession,
        ack: &Acknowledgement,
        context: *mut c_void,
        receive: DialogReceiver,
    ) -> bool {
        let result = session.engine().and_then(|loaded| {
            loaded.engine.acknowledge_dialogs(*ack).map_err(|verdict| {
                format!("dialog acknowledgement {verdict:?}; acknowledge the applied revision")
            })
        });
        session.record_acknowledgement(
            result.and_then(|commands| deliver_dialog_commands(commands, context, receive)),
        )
    }

    #[no_mangle]
    unsafe extern "C" fn exact_clock_shown_set_presented_dialogs(
        session: &mut ShownSession,
        nodes: *const u32,
        count: usize,
    ) {
        let loaded = session
            .engine()
            .expect("report the dialog stack to a live session");
        let open = if count == 0 {
            &[]
        } else {
            slice::from_raw_parts(nodes, count)
        };
        loaded.engine.set_presented_dialogs(open);
    }

    #[cfg(any(not(exact_core_product), exact_sheet_return))]
    mod sheet_return {
        use super::{ShownSession, Target};
        use exact_apple_session::ListAnchor;

        #[no_mangle]
        extern "C" fn exact_clock_shown_list_anchor(
            session: &mut ShownSession,
            target: &Target,
        ) -> Option<Box<ListAnchor>> {
            let engine = &session.engine().ok()?.engine;
            engine.list_anchor(*target).map(Box::new)
        }

        #[no_mangle]
        extern "C" fn exact_clock_shown_release_anchor(_: Box<ListAnchor>) {}

        #[no_mangle]
        extern "C" fn exact_clock_shown_resolve_anchor(
            session: &mut ShownSession,
            anchor: &ListAnchor,
            target: &mut Target,
            top: &mut f64,
        ) -> bool {
            let resolved = session
                .engine()
                .ok()
                .and_then(|s| s.engine.resolve_list_anchor(anchor));
            let Some((mount, reveal)) = resolved else {
                return false;
            };
            *target = mount;
            *top = reveal.unwrap_or(f64::NAN);
            true
        }
    }
}

pub fn select_back_guard_carrier(
    mut engine: exact_apple_session::CoreEngine,
) -> Result<exact_apple_session::CoreEngine, String> {
    engine.select_back_guards()?;
    Ok(engine)
}

#[cfg(not(exact_apple_canvas))]
mod back_guards {
    use super::*;

    exact_apple_session::input_constructors!(@archive "exact_clock_shown_", create, registry = not(exact_core_product);
        pub plain: "create_back_guards", unstyled_engine_paired, Option<Measure>, select_back_guard_carrier;
        pub styled: "create_styled_back_guards", styled_engine_paired, StyledMeasure, select_back_guard_carrier;
        pub plain_scroll: "create_inputs_back_guards", unstyled_engine_paired, Option<Measure>, select_back_guard_carrier;
        pub styled_scroll: "create_styled_inputs_back_guards", styled_engine_paired, StyledMeasure, select_back_guard_carrier;
    );
}

/// # Safety
/// The session is live and exclusive. The target and identity must be readable,
/// the text must contain `len` readable bytes, and `queued` must be writable.
#[cfg(exact_native)]
#[no_mangle]
pub unsafe extern "C" fn exact_clock_shown_text_with_capture(
    raw: *mut c_void,
    target: *const Target,
    identity: *const ShownIdentity,
    bytes: *const u8,
    len: usize,
    secure_at_capture: bool,
    queued: *mut bool,
) -> bool {
    let session = &mut *raw.cast::<ShownSession>();
    *queued = false;
    match read(bytes, len) {
        Ok(text) => post_shown(
            session,
            *target,
            *identity,
            ShownInput::text((*target).node, text.into(), secure_at_capture),
            &mut *queued,
        ),
        Err(error) => session.record(Err(error)),
    }
}

/// # Safety
/// The session must be live and exclusive and must have issued a shown identity.
/// The target and identity must be readable, the arena must contain `len` readable
/// bytes with the settled value at `offset`, and `queued` must be writable.
#[cfg(exact_native)]
#[no_mangle]
pub unsafe extern "C" fn exact_clock_shown_field_completed(
    raw: *mut c_void,
    target: *const Target,
    shown: *const ShownIdentity,
    generation: u32,
    interaction: u32,
    offset: u32,
    bytes: *const u8,
    len: usize,
    secure_at_capture: bool,
    queued: *mut bool,
) -> bool {
    let session = &mut *raw.cast::<ShownSession>();
    *queued = false;
    let result = session.engine().and_then(|e| {
        let shown = *shown;
        let current = e.engine.shown_identity();
        if current.construction.session != shown.construction.session {
            return Err("field completion WrongSession; use the issuing session".into());
        }
        if current != shown {
            return Err("field completion StaleGeneration; use the issuing construction".into());
        }
        let text = read(bytes, len)?;
        let settled = text
            .get(offset as usize..)
            .ok_or("field completion offset must separate the starting and settled UTF-8 values")?;
        let value_count = u32::try_from(settled.len()).map_err(|_| {
            "field value exceeds the observation arena; report a smaller editor value"
        })?;
        let target = *target;
        let record = Observation {
            session: shown.construction.session,
            revision: target.revision,
            generation,
            node: target.node,
            node_generation: target.generation,
            interaction,
            kind: exact_scene::Observed::Value as u32,
            phase: exact_scene::Phase::Completed as u32,
            value_offset: offset,
            value_count,
        };
        let verdict = e.engine.post_observation(ShownInput::observation(
            record,
            text.as_bytes().to_vec(),
            secure_at_capture,
        ));
        if verdict != Verdict::Queued {
            return Err(format!(
                "post field completion {verdict:?}; check the field and input queue"
            ));
        }
        *queued = true;
        Ok(())
    });
    session.record(result)
}

/// # Safety
/// The pointers have the same requirements as a field completion post. The
/// writable cursor names the first possible turn of the queued interaction.
#[cfg(all(exact_native, not(feature = "shown-archive")))]
#[no_mangle]
pub unsafe extern "C" fn exact_clock_shown_field_completed_with_cursor(
    raw: *mut c_void,
    target: *const Target,
    shown: *const ShownIdentity,
    generation: u32,
    interaction: u32,
    offset: u32,
    bytes: *const u8,
    len: usize,
    secure_at_capture: bool,
    queued: *mut bool,
    cursor: *mut usize,
) -> bool {
    let session = &mut *raw.cast::<ShownSession>();
    let from = session
        .engine()
        .map_or(0, |loaded| loaded.engine.next_turn_index());
    let accepted = exact_clock_shown_field_completed(
        raw,
        target,
        shown,
        generation,
        interaction,
        offset,
        bytes,
        len,
        secure_at_capture,
        queued,
    );
    if *queued {
        (*raw.cast::<ShownSession>()).read_turns();
        *cursor = from as usize;
    }
    accepted
}

/// # Safety
/// The session must be live and exclusive. The writable cursor starts at the
/// value returned by the post for this interaction. The outcome is written only
/// when that interaction has run.
#[cfg(all(exact_native, not(feature = "shown-archive")))]
#[no_mangle]
pub unsafe extern "C" fn exact_clock_shown_field_verdict(
    raw: *mut c_void,
    interaction: u32,
    cursor: *mut usize,
    accepted: *mut bool,
) -> bool {
    let session = &mut *raw.cast::<ShownSession>();
    let Ok(loaded) = session.engine() else {
        return false;
    };
    // Heads borrow the cause and verdict; exporting a record would encode its written values.
    let found = loaded
        .engine
        .call_turn_heads(*cursor as u64)
        .find(|turn| {
            *cursor = turn.index as usize + 1;
            matches!(turn.cause, Cause::Event(Event::Observed { record, .. })
                if record.interaction == interaction
                    && record.kind == exact_scene::Observed::Value as u32
                    && record.phase == exact_scene::Phase::Completed as u32)
        })
        .map(|turn| turn.verdict);
    let Some(verdict) = found else { return false };
    *accepted = verdict == Verdict::Accepted;
    session.finish_reading_turns();
    true
}
