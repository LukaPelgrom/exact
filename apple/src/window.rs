//! Multi-window `ExactApp` lifecycle, `WindowIntent` drain, auth-fence synchronization,
//! and fenced `NavSnapshot` export/restore C ABI for Apple hosts (`LLP 1212.000` D1, D3, D4).
//!
//! Zero process-wide mutable state (`P12`): every `ExactApp` handle is heap-allocated
//! and owned by the host app instance; every `Session` owns its own reply/output buffers.

use crate::{read, Session, SessionState};
#[cfg(exact_core_product)]
use crate::{Measure, PlatformMeasure, StyledMeasure};
use core::{ffi::c_void, ptr, slice};
#[cfg(exact_core_product)]
use exact_engine_api::Viewport;
use exact_engine_api::{Engine, WindowIntent};

/// Retain a host wake callback through all in-flight notifications (LLP 1212.003 D1).
#[doc(hidden)]
pub struct WakeBox {
    ctx: usize,
    wake: Option<unsafe extern "C" fn(*mut c_void)>,
    drop_fn: Option<unsafe extern "C" fn(*mut c_void)>,
}

impl WakeBox {
    /// # Safety
    /// The callbacks must accept `ctx` on any thread until the last owner releases it.
    pub unsafe fn new(
        ctx: *mut c_void,
        wake: Option<unsafe extern "C" fn(*mut c_void)>,
        drop_fn: Option<unsafe extern "C" fn(*mut c_void)>,
    ) -> Self {
        Self {
            ctx: ctx as usize,
            wake,
            drop_fn,
        }
    }

    pub fn call(&self) {
        if let Some(f) = self.wake {
            unsafe { f(self.ctx as *mut c_void) };
        }
    }
}

impl Drop for WakeBox {
    fn drop(&mut self) {
        if let Some(d) = self.drop_fn {
            unsafe { d(self.ctx as *mut c_void) };
        }
    }
}

#[derive(Default)]
#[cfg_attr(not(exact_core_product), allow(dead_code))]
pub struct WindowIo {
    pub intent_url: String,
    pub intent_target: String,
    pub nav_bytes: Vec<u8>,
    #[cfg(not(exact_core_product))]
    pub(crate) wake_guard: Option<WakeBox>,
}

#[doc(hidden)]
pub unsafe fn read_optional_utf8(bytes: *const u8, len: usize) -> Option<String> {
    read_utf8_slice(bytes, len)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

#[doc(hidden)]
pub unsafe fn read_utf8_slice<'a>(bytes: *const u8, len: usize) -> Option<&'a str> {
    read(bytes, len).ok()
}

#[doc(hidden)]
pub unsafe fn write_target_id_out<E: Engine>(
    s: &mut SessionState<E>,
    target: Option<String>,
    len: *mut usize,
) -> *const u8 {
    let value = target.filter(|id| !id.is_empty()).map(|id| s.output(id));
    borrowed_bytes(value, len)
}

unsafe fn borrowed_bytes(bytes: Option<&[u8]>, len: *mut usize) -> *const u8 {
    *len = bytes.map_or(0, <[u8]>::len);
    bytes.map_or(ptr::null(), <[u8]>::as_ptr)
}

#[inline]
unsafe fn set_out<T>(out: *mut T, value: T) {
    if !out.is_null() {
        *out = value;
    }
}

#[doc(hidden)]
#[allow(clippy::too_many_arguments)]
pub unsafe fn write_window_intent_out(
    io: &mut WindowIo,
    intent: Option<WindowIntent>,
    url_out: *mut *const u8,
    url_len_out: *mut usize,
    target_out: *mut *const u8,
    target_len_out: *mut usize,
    flag_out: *mut bool,
    epoch_out: *mut u64,
) -> u32 {
    set_out(url_out, ptr::null());
    set_out(url_len_out, 0);
    set_out(target_out, ptr::null());
    set_out(target_len_out, 0);
    set_out(flag_out, false);
    set_out(epoch_out, 0);
    let Some(intent) = intent else {
        return 0;
    };
    match intent {
        WindowIntent::Open {
            url,
            target_id,
            reuse,
            issued_epoch,
        } => {
            io.intent_url = url;
            io.intent_target = target_id.unwrap_or_default();
            set_out(url_out, io.intent_url.as_ptr());
            set_out(url_len_out, io.intent_url.len());
            if !io.intent_target.is_empty() {
                set_out(target_out, io.intent_target.as_ptr());
                set_out(target_len_out, io.intent_target.len());
            }
            set_out(flag_out, reuse);
            set_out(epoch_out, issued_epoch);
            1
        }
        WindowIntent::Close {
            force,
            issued_epoch,
        } => {
            set_out(flag_out, force);
            set_out(epoch_out, issued_epoch);
            2
        }
    }
}

#[doc(hidden)]
pub unsafe fn write_export_nav_out<E: Engine>(
    s: &mut SessionState<E>,
    exported: Option<Vec<u8>>,
    len: *mut usize,
) -> *const u8 {
    let value = exported.filter(|nav| !nav.is_empty()).map(|nav| {
        let io = s.window_io();
        io.nav_bytes = nav;
        io.nav_bytes.as_slice()
    });
    borrowed_bytes(value, len)
}

#[cfg(exact_apple_world)]
#[doc(hidden)]
pub unsafe fn write_surface_message_out<E: Engine>(
    s: &mut SessionState<E>,
    message: Option<(String, String)>,
    target_out: *mut *const u8,
    target_len_out: *mut usize,
    text_out: *mut *const u8,
    text_len_out: *mut usize,
) -> bool {
    set_out(target_out, ptr::null());
    set_out(target_len_out, 0);
    set_out(text_out, ptr::null());
    set_out(text_len_out, 0);
    let Some((target, text)) = message else {
        return false;
    };
    let io = s.window_io();
    io.intent_target = target;
    io.intent_url = text;
    set_out(target_out, io.intent_target.as_ptr());
    set_out(target_len_out, io.intent_target.len());
    set_out(text_out, io.intent_url.as_ptr());
    set_out(text_len_out, io.intent_url.len());
    true
}

/// Both session families own the wake callback even when opening the initial URL
/// fails (LLP 1212.003 D1 and D2).
#[cfg(exact_core_product)]
macro_rules! window_builder {
    ($name:ident, $callback:ty, $build:ident, |$handle:ident, $measure:ident| ($app:expr, $platform:expr)) => {
        /// # Safety
        /// The app is live, a supplied URL is readable, and the wake context
        /// transfers to this call. Its callbacks may run on any thread.
        #[allow(clippy::too_many_arguments)]
        pub unsafe fn $name(
            app_raw: *mut c_void,
            id: u64,
            primary: bool,
            rooted: bool,
            viewport: Viewport,
            $measure: $callback,
            initial_url: *const u8,
            initial_url_len: usize,
            wake_ctx: *mut c_void,
            wake_fn: Option<unsafe extern "C" fn(*mut c_void)>,
            wake_drop: Option<unsafe extern "C" fn(*mut c_void)>,
        ) -> Result<(crate::CoreEngine, Option<String>), String> {
            let wake = WakeBox::new(wake_ctx, wake_fn, wake_drop);
            let initial = initial_location(initial_url, initial_url_len)?.map(str::to_owned);
            let $handle = app_raw
                .cast::<AppHandle>()
                .as_ref()
                .ok_or("missing ExactApp handle")?;
            let engine = $build($app, id, primary, rooted, viewport, $platform, move || {
                wake.call()
            })?;
            Ok((engine, initial))
        }
    };
}

unsafe fn initial_location<'a>(bytes: *const u8, len: usize) -> Result<Option<&'a str>, String> {
    if bytes.is_null() || len == 0 {
        Ok(None)
    } else {
        read(bytes, len).map(Some)
    }
}

#[cfg(exact_core_product)]
window_builder!(
    build_core_in_app,
    Option<Measure>,
    window,
    |app, measure| (
        app,
        Box::new(PlatformMeasure(
            measure.ok_or("missing text measurer; supply the platform callback")?
        )) as Box<dyn exact_engine_api::Platform>
    )
);
#[cfg(exact_core_product)]
window_builder!(
    build_core_styled_in_app,
    StyledMeasure,
    styled_window,
    |app, measure| (app.clone(), Box::new(crate::PlatformStyledMeasure(measure)))
);

#[cfg(exact_core_product)]
mod launch;
#[cfg(exact_core_product)]
pub use launch::*;

#[cfg(not(exact_core_product))]
struct AppHandle {
    plan_bytes: Vec<u8>,
}

/// # Safety
/// `bytes` is readable for `len`. Release with `exact_app_destroy`.
#[no_mangle]
pub unsafe extern "C" fn exact_app_create(bytes: *const u8, len: usize) -> *mut c_void {
    if bytes.is_null() || len == 0 {
        return ptr::null_mut();
    }
    let slice = slice::from_raw_parts(bytes, len);
    #[cfg(exact_core_product)]
    {
        let Ok(input) =
            crate::core_product::decode::<{ crate::core_product::INSPECTION_TABLES }>(slice, false)
        else {
            return ptr::null_mut();
        };
        Box::into_raw(Box::new(AppHandle {
            product: crate::core_product::WindowProduct::new(input).into(),
            #[cfg(exact_host_appkit)]
            window_name: None,
        }))
        .cast()
    }
    #[cfg(not(exact_core_product))]
    {
        Box::into_raw(Box::new(AppHandle {
            plan_bytes: slice.to_vec(),
        }))
        .cast()
    }
}

/// # Safety
/// `raw` is an owned app handle and is destroyed at most once.
#[no_mangle]
pub unsafe extern "C" fn exact_app_destroy(raw: *mut c_void) {
    if !raw.is_null() {
        drop(Box::from_raw(raw.cast::<AppHandle>()));
    }
}

/// # Safety
/// `raw` was returned by `exact_app_create`; `target_ptr` is readable for `target_len`.
/// Returns the matching live session ID, or `0` when no live window matches `target`.
#[no_mangle]
pub unsafe extern "C" fn exact_app_find_window_by_target(
    raw: *mut c_void,
    target_ptr: *const u8,
    target_len: usize,
) -> u64 {
    if raw.is_null() || target_ptr.is_null() || target_len == 0 {
        return 0;
    }
    let Ok(target) = read(target_ptr, target_len) else {
        return 0;
    };
    #[cfg(exact_core_product)]
    return (&*raw.cast::<AppHandle>())
        .product
        .app
        .find_window_by_target(target)
        .unwrap_or(0);
    #[cfg(not(exact_core_product))]
    {
        let _ = target;
        0
    }
}

/// # Safety
/// `raw` was returned by `exact_app_create`. Returns the monotonic auth-fence epoch, or `0` if null.
#[no_mangle]
pub unsafe extern "C" fn exact_app_auth_epoch(_raw: *mut c_void) -> u64 {
    #[cfg(exact_core_product)]
    if let Some(handle) = _raw.cast::<AppHandle>().as_ref() {
        return handle.product.app.auth_epoch();
    }
    0
}

/// # Safety
/// `raw` was returned by `exact_app_create`. Returns the shared app-level scheme preference
/// (`0 = system`, `1 = light`, `2 = dark`).
#[no_mangle]
pub unsafe extern "C" fn exact_app_scheme(_raw: *mut c_void) -> u8 {
    #[cfg(exact_core_product)]
    if let Some(handle) = _raw.cast::<AppHandle>().as_ref() {
        return handle.product.app.app_scheme();
    }
    0
}

/// Both catalogue sessions and plan-specific products resolve commands in Core.
/// The engine selects the command set and holds scene-bound work until presentation.
///
/// # Safety
/// The receiver must accept the context for this call without reentering the session.
#[doc(hidden)]
pub unsafe fn deliver_host_commands(
    engine: &mut crate::CoreEngine,
    shown: Option<exact_scene::Acknowledgement>,
    context: *mut c_void,
    receive: Option<unsafe extern "C" fn(*mut c_void, u32, u32)>,
) -> u32 {
    let commands = match shown {
        Some(ack) => engine.take_acknowledged_host_commands(ack),
        None => engine.take_host_commands(),
    };
    let count = commands.len() as u32;
    if let Some(cb) = receive {
        for (kind, arg) in commands.into_iter().flat_map(host_command_wire) {
            cb(context, kind, arg);
        }
    }
    count
}

#[cfg(not(exact_core_product))]
unsafe fn create_non_core_in_app(
    app_raw: *mut c_void,
    links: *mut c_void,
    initial_url: *const u8,
    initial_url_len: usize,
    wake_ctx: *mut c_void,
    wake_fn: Option<unsafe extern "C" fn(*mut c_void)>,
    wake_drop: Option<unsafe extern "C" fn(*mut c_void)>,
    boot: impl FnOnce(&[u8], crate::links::Registry) -> Result<Session, String>,
) -> *mut c_void {
    let wake_box = WakeBox::new(wake_ctx, wake_fn, wake_drop);
    let mut links = if links.is_null() {
        crate::links::Registry::core()
    } else {
        crate::links::Registry::take(links)
    };
    let url = initial_location(initial_url, initial_url_len);
    let result: Result<Session, String> = (|| {
        let initial = url?;
        if app_raw.is_null() {
            return Err("missing ExactApp handle".into());
        }
        let handle = &*app_raw.cast::<AppHandle>();
        if initial.is_some() {
            links.open_at_creation = false;
        }
        let mut session = boot(&handle.plan_bytes, links)?;
        session.window_io.wake_guard = Some(wake_box);
        if let Some(u) = initial {
            session.engine()?.open(u).map_err(|e| format!("{e:?}"))?;
        }
        Ok(session)
    })();
    Box::into_raw(Box::new(result.unwrap_or_else(Session::failed))).cast()
}

#[cfg(exact_core_product)]
fn prepare_window(
    engine: crate::CoreEngine,
    initial: Option<&str>,
    _open_default: bool,
) -> Result<Session, String> {
    Session::prepare_with_url(engine, initial)
}

#[doc(hidden)]
pub use exact_core_engine::HostCommand;

/// Shared by the direct, captured and worker presenters (LLP 1258.001 D3).
#[doc(hidden)]
pub fn host_command_wire(command: HostCommand) -> impl Iterator<Item = (u32, u32)> {
    let mut rest = [0; 6];
    let mut len = 0;
    let mut fixed = |kind, first, words: &[u32]| {
        rest[..words.len()].copy_from_slice(words);
        len = words.len();
        (kind, first)
    };
    let mut parts = Vec::new();
    let first = match command {
        HostCommand::Share(None) => (15, 0),
        HostCommand::Share(Some(request)) => share::encode(*request, &mut parts),
        HostCommand::RevealInsets(node, values) => fixed(48, node, &values.map(|v| v as u32)),
        HostCommand::ScrollBy(node, deltas) => fixed(54, node, &deltas),
        HostCommand::SetPageZoom(bits) => fixed(74, bits as u32, &[(bits >> 32) as u32]),
        // Start, one word per scalar, then the word that opens it.
        HostCommand::OpenUrl(url) => {
            parts.reserve(url.chars().count() + 1);
            parts.extend(url.chars().map(|c| (58, u32::from(c))));
            parts.push((59, 0));
            (57, 0)
        }
        #[cfg(exact_mac_text_export)]
        HostCommand::TextExport(token, request) => {
            let (name, text) = *request;
            parts.reserve(name.len() + text.len().div_ceil(4) + 1);
            parts.extend(name.chars().map(|c| (77, u32::from(c))));
            for chunk in text.as_bytes().chunks(4) {
                let mut word = [0; 4];
                word[..chunk.len()].copy_from_slice(chunk);
                parts.push((78, u32::from_le_bytes(word)));
            }
            parts.push((79, text.len() as u32));
            (76, token)
        }
        HostCommand::SetScheme(v) => (1, u32::from(v)),
        HostCommand::Focus(node) => (2, node),
        HostCommand::SelectText(node) => (60, node),
        HostCommand::RemoveAllRanges => (66, 0),
        HostCommand::TextRange(node, range) => fixed(
            67,
            node,
            &[
                range.generation,
                range.revision as u32,
                (range.revision >> 32) as u32,
                range.offsets[0],
                range.offsets[1],
                range.mode as u32,
            ],
        ),
        HostCommand::ReplaceText(node, edit) => {
            parts.reserve(usize::from(edit.range.is_some()) * 2 + edit.text.chars().count() + 1);
            if let Some([start, end]) = edit.range {
                parts.extend([(62, start), (63, end)]);
            }
            parts.extend(edit.text.chars().map(|c| (64, u32::from(c))));
            parts.push((65, edit.selection as u32));
            (61, node)
        }
        HostCommand::Blur => (3, 0),
        #[cfg(any(exact_modal_blur, not(exact_core_product)))]
        HostCommand::BlurBeforeModal(node) => (3, node),
        // Kind 4 releases a context menu request on the worker.
        HostCommand::FocusWindow => (5, 0),
        HostCommand::HideWindow => (6, 0),
        HostCommand::SetWindowOpacity(bits) => (7, bits),
        HostCommand::ExitFullscreen => (8, 0),
        // Kind 9 releases a worker shortcut. Keep the full node id in the second word.
        HostCommand::Reveal(node, position) => {
            let kind = match position {
                exact_core_engine::RevealPosition::Align {
                    block,
                    inline,
                    smooth,
                } => 16 + u32::from(block) + 4 * u32::from(inline) + 16 * u32::from(smooth),
                // Invert the exponent so every finite signed offset clears the small tags.
                exact_core_engine::RevealPosition::Offset(bits) => bits ^ f32::INFINITY.to_bits(),
            };
            (kind, node)
        }
    };
    core::iter::once(first)
        .chain(
            rest.into_iter()
                .take(len)
                .enumerate()
                .map(move |(i, value)| (first.0 + 1 + i as u32, value)),
        )
        .chain(parts)
}

#[cfg(test)]
mod command_tests;
mod controller;
mod share;
pub use exact_core_plan::NativeBand;

/// The plain and captured ABIs bind the same window operations to their
/// respective session types (LLP 1212.003 D1).
#[macro_export]
macro_rules! window_entries {
    ($prefix:literal, $engine:ty) => {
        $crate::window_entries!(@shared $prefix, $crate::captured_session::Session<$engine>, all());
    };
    // Both constructor families transfer the same initial URL and wake callbacks.
    // Captured sessions also consult the links handle for the default route.
    (@constructors $prefix:literal, $export:meta, $plain:ident, $styled:ident) => {
        $crate::window_entries!(@constructor
            cfg_attr($export, export_name = concat!($prefix, "create_in_app")),
            $plain, Option<$crate::Measure>, build_core_in_app, boot_selected,
            |measure| $crate::PlatformMeasure(
                measure.ok_or("missing text measurer; supply the platform callback")?
            )
        );
        $crate::window_entries!(@constructor
            cfg_attr($export, export_name = concat!($prefix, "create_styled_in_app")),
            $styled, $crate::StyledMeasure, build_core_styled_in_app, boot_styled_selected,
            |measure| $crate::PlatformStyledMeasure(measure)
        );
    };
    (@constructor $attr:meta, $name:ident, $callback:ty, $core:ident, $boot:ident, |$measure:ident| $adapter:expr) => {
        /// # Safety
        /// The app handle is live and ownership of links transfers once.
        /// A non-null initial URL is readable for its length. The wake callbacks
        /// accept the context until the last wake owner calls the drop callback.
        #[$attr]
        #[allow(clippy::too_many_arguments)]
        pub unsafe extern "C" fn $name(
            app_raw: *mut c_void,
            id: u64,
            primary: bool,
            rooted: bool,
            width: f32,
            height: f32,
            font: f32,
            $measure: $callback,
            links: *mut c_void,
            initial_url: *const u8,
            initial_url_len: usize,
            wake_ctx: *mut c_void,
            wake_fn: Option<unsafe extern "C" fn(*mut c_void)>,
            wake_drop: Option<unsafe extern "C" fn(*mut c_void)>,
        ) -> *mut c_void {
            let viewport = $crate::host_viewport(width, height, font);
            #[cfg(exact_core_product)]
            {
                let result = $crate::window::$core(
                    app_raw,
                    id,
                    primary,
                    rooted,
                    viewport,
                    $measure,
                    initial_url,
                    initial_url_len,
                    wake_ctx,
                    wake_fn,
                    wake_drop,
                )
                .and_then(|(engine, initial)| {
                    prepare_window(engine, initial.as_deref(), links.is_null())
                });
                Box::into_raw(Box::new(result.unwrap_or_else(Session::failed))).cast()
            }
            #[cfg(not(exact_core_product))]
            {
                let _ = (primary, rooted);
                create_non_core_in_app(
                    app_raw,
                    links,
                    initial_url,
                    initial_url_len,
                    wake_ctx,
                    wake_fn,
                    wake_drop,
                    |plan_bytes, links| {
                        Session::$boot::<true>(plan_bytes, id, viewport, Box::new($adapter), links)
                    },
                )
            }
        }
    };
    (@commands $prefix:literal, $session:ty;
        $($name:ident($($shown:ident)?) => $symbol:literal, $ack:expr;)+
    ) => {$(
        /// Drain command-only turns in wire order (LLP 1258.001 D3).
        /// # Safety
        /// The session is exclusive. A non-null acknowledgement is readable.
        /// The receiver must not reenter the session.
        #[export_name = concat!($prefix, $symbol)]
        pub unsafe extern "C" fn $name(
            raw: *mut c_void,
            $($shown: *const exact_scene::Acknowledgement,)?
            context: *mut c_void,
            receive: Option<unsafe extern "C" fn(*mut c_void, u32, u32)>,
        ) -> u32 {
            if raw.is_null() $(|| $shown.is_null())? {
                return 0;
            }
            let Ok(loaded) = (*raw.cast::<$session>()).engine() else {
                return 0;
            };
            $crate::window::deliver_host_commands(&mut loaded.engine, $ack, context, receive)
        }
    )+};
    (@reports $prefix:literal, $session:ty, $export:meta;
        $($name:ident($($arg:ident: $ty:ty),*) => $symbol:literal, $canvas:expr,
          $target:expr => $method:ident($($value:expr),*);)*
    ) => {$(
        /// Record the layout or interaction change for the next publication.
        /// # Safety
        /// The session is live and exclusive. Non-null samples are readable for this call.
        #[cfg_attr($export, export_name = concat!($prefix, $symbol))]
        pub unsafe extern "C" fn $name(raw: *mut c_void, $($arg: $ty),*) -> i32 {
            let s = &mut *raw.cast::<$session>();
            #[cfg(not(exact_apple_canvas))]
            {
                s.report_layout($target, |engine| engine.$method($($value),*))
            }
            #[cfg(exact_apple_canvas)]
            {
                let _ = (s, $($arg),*);
                $canvas
            }
        }
    )*};
    (@shared $prefix:literal, $session:ty, $export:meta) => {
        /// # Safety
        /// The session is live and exclusive. A zero-width hinge clears the fold.
        #[cfg_attr($export, export_name = concat!($prefix, "set_dual_screen"))]
        pub unsafe extern "C" fn exact_session_set_dual_screen(
            raw: *mut c_void,
            dual_screen: bool,
        ) {
            exact_session_set_fold_geometry(raw, dual_screen, 0, 0);
        }

        /// # Safety
        /// The session is live and exclusive. Pass the hinge in outlet coordinates.
        #[cfg_attr($export, export_name = concat!($prefix, "set_fold_geometry"))]
        pub unsafe extern "C" fn exact_session_set_fold_geometry(
            raw: *mut c_void,
            dual_screen: bool,
            hinge_x: u32,
            hinge_w: u32,
        ) {
            let s = &mut *raw.cast::<$session>();
            #[cfg(exact_core_product)]
            if let Ok(loaded) = s.engine() {
                loaded
                    .engine
                    .set_fold_geometry(dual_screen, hinge_x, hinge_w);
            }
            #[cfg(not(exact_core_product))]
            let _ = (s, dual_screen, hinge_x, hinge_w);
        }

        $crate::controller_entry!($prefix, $session, $export);
        $crate::window_entries!(@reports $prefix, $session, $export;
            exact_session_set_modal_bounds(modal_group: u32, width: f32, height: f32)
                => "set_modal_bounds", 0, None => set_modal_container_bounds(modal_group, width, height);
            exact_session_set_search_selection(visit: u64, field: $crate::ContentOwnerId, active: bool)
                => "set_search_selection", -1, None => set_search_selection(visit, field, active);
            exact_session_attach_inspector(visit: u64, owner: $crate::ContentOwnerId, attached: bool)
                => "attach_inspector", -1, None => attach_inspector(visit, owner, attached);
            exact_session_set_sheet_interaction(visit: u64, owner: $crate::ContentOwnerId, live: bool)
                => "set_sheet_interaction", -1, None => set_sheet_interaction(visit, owner, live);
        );

        /// # Safety
        /// The session is live and exclusive. Returns true after a cross-window reset.
        #[cfg_attr($export, export_name = concat!($prefix, "sync_auth_fence"))]
        pub unsafe extern "C" fn exact_session_sync_auth_fence(raw: *mut c_void) -> bool {
            let s = &mut *raw.cast::<$session>();
            #[cfg(exact_core_product)]
            if let Ok(loaded) = s.engine() {
                return loaded.engine.sync_auth_fence();
            }
            #[cfg(not(exact_core_product))]
            let _ = s;
            false
        }

        /// # Safety
        /// The session is exclusive. The name and any non-null record are readable.
        #[cfg(exact_apple_world)]
        #[cfg_attr($export, export_name = concat!($prefix, "set_surface_record"))]
        pub unsafe extern "C" fn exact_session_set_surface_record(
            raw: *mut c_void,
            name: *const u8,
            name_len: usize,
            json: *const u8,
            json_len: usize,
        ) -> bool {
            let s = &mut *raw.cast::<$session>();
            let Some(name) = $crate::window::read_utf8_slice(name, name_len) else {
                return false;
            };
            let json = if json.is_null() {
                None
            } else {
                let Some(text) = $crate::window::read_utf8_slice(json, json_len) else {
                    return false;
                };
                Some(text)
            };
            #[cfg(exact_core_product)]
            if let Ok(loaded) = s.engine() {
                return loaded.engine.set_surface_record(name, json)
                    == exact_engine_api::Verdict::Accepted;
            }
            #[cfg(not(exact_core_product))]
            let _ = (s, name, json);
            false
        }

        /// # Safety
        /// The session is exclusive. Non-null output pointers are writable.
        #[cfg(exact_apple_world)]
        #[cfg_attr($export, export_name = concat!($prefix, "take_surface_message"))]
        pub unsafe extern "C" fn exact_session_take_surface_message(
            raw: *mut c_void,
            target_out: *mut *const u8,
            target_len_out: *mut usize,
            text_out: *mut *const u8,
            text_len_out: *mut usize,
        ) -> bool {
            let s = &mut *raw.cast::<$session>();
            #[cfg(exact_core_product)]
            let message = s
                .engine()
                .ok()
                .and_then(|loaded| loaded.engine.pop_surface_message())
                .map(|msg| (msg.target, msg.text));
            #[cfg(not(exact_core_product))]
            let message = None;
            $crate::window::write_surface_message_out(
                s,
                message,
                target_out,
                target_len_out,
                text_out,
                text_len_out,
            )
        }

        /// # Safety
        /// `raw` is a live exclusive `Session` pointer; `bytes` is readable for `len`.
        #[cfg_attr($export, export_name = concat!($prefix, "set_webpage_origin"))]
        pub unsafe extern "C" fn exact_session_set_webpage_origin(
            raw: *mut c_void,
            bytes: *const u8,
            len: usize,
        ) {
            let s = &mut *raw.cast::<$session>();
            let origin = $crate::window::read_optional_utf8(bytes, len);
            if let Ok(loaded) = s.engine() {
                loaded.engine.set_webpage_origin(origin);
            }
        }

        /// # Safety
        /// `raw` is a live exclusive `Session` pointer; `len` is writable.
        /// Returns the canonical `targetContentIdentifier` borrowed until the next session output,
        /// or null with `*len = 0` when the active route has no entity key.
        #[cfg_attr($export, export_name = concat!($prefix, "target_id"))]
        pub unsafe extern "C" fn exact_session_target_id(raw: *mut c_void, len: *mut usize) -> *const u8 {
            let s = &mut *raw.cast::<$session>();
            let target = s
                .engine()
                .ok()
                .and_then(|loaded| loaded.engine.target_content_identifier());
            $crate::window::write_target_id_out(s, target, len)
        }

        /// # Safety
        /// `raw` is a live exclusive `Session` pointer; out pointers are writable when non-null.
        /// Drains one pending `WindowIntent`: returns `0` if empty, `1` for `Open`, `2` for `Close`.
        #[cfg_attr($export, export_name = concat!($prefix, "take_window_intent"))]
        pub unsafe extern "C" fn exact_session_take_window_intent(
            raw: *mut c_void,
            url_out: *mut *const u8,
            url_len_out: *mut usize,
            target_out: *mut *const u8,
            target_len_out: *mut usize,
            flag_out: *mut bool,
            epoch_out: *mut u64,
        ) -> u32 {
            let s = &mut *raw.cast::<$session>();
            let intent = s
                .engine()
                .ok()
                .and_then(|loaded| loaded.engine.pop_window_intent());
            $crate::window::write_window_intent_out(
                s.window_io(),
                intent,
                url_out,
                url_len_out,
                target_out,
                target_len_out,
                flag_out,
                epoch_out,
            )
        }

        /// # Safety
        /// `raw` is a live exclusive `Session` pointer; `len` is writable.
        #[cfg_attr($export, export_name = concat!($prefix, "export_nav"))]
        pub unsafe extern "C" fn exact_session_export_nav(raw: *mut c_void, len: *mut usize) -> *const u8 {
            let s = &mut *raw.cast::<$session>();
            let exported = s
                .engine()
                .ok()
                .and_then(|loaded| loaded.engine.export_nav_snapshot());
            $crate::window::write_export_nav_out(s, exported, len)
        }

        /// # Safety
        /// `raw` is a live exclusive `Session` pointer; `bytes` is readable for `len`.
        #[cfg_attr($export, export_name = concat!($prefix, "restore_nav"))]
        pub unsafe extern "C" fn exact_session_restore_nav(
            raw: *mut c_void,
            bytes: *const u8,
            len: usize,
        ) -> bool {
            let s = &mut *raw.cast::<$session>();
            if bytes.is_null() || len == 0 {
                return false;
            }
            let bytes = ::core::slice::from_raw_parts(bytes, len);
            let result = s
                .engine()
                .and_then(|loaded| loaded.engine.restore_nav_snapshot(bytes));
            s.record(result)
        }

        // Captured archives export both sets of names for host commands and the scheme.

        $crate::window_entries!(@commands $prefix, $session;
            exact_session_take_host_commands() => "take_host_commands", None;
            exact_session_acknowledge_host_commands(shown) => "acknowledge_host_commands", Some(*shown);
        );

        /// # Safety
        /// The session is live and exclusive.
        #[export_name = concat!($prefix, "app_scheme")]
        pub unsafe extern "C" fn exact_session_app_scheme(raw: *mut c_void) -> u8 {
            if raw.is_null() {
                return 0;
            }
            let s = &mut *raw.cast::<$session>();
            #[cfg(all(exact_core_product, not(exact_core_no_std)))]
            {
                s.engine()
                    .ok()
                    .map_or(0, |loaded| loaded.engine.app_scheme())
            }
            #[cfg(not(all(exact_core_product, not(exact_core_no_std))))]
            {
                let _ = s;
                0
            }
        }
    };
}

window_entries!(
    @constructors "exact_session_", any(not(feature = "captured-archive"), exact_apple_canvas),
    exact_session_create_in_app, exact_session_create_styled_in_app
);
window_entries!(
    @shared "exact_session_", Session,
    any(not(feature = "captured-archive"), exact_apple_canvas)
);
