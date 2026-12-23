//! Session storage shared by the selected UIKit entries and image companion.
pub type Session<E> = crate::SessionState<E>;

#[cfg(exact_native)]
pub use crate::native::native_input;

/// A dialog command: its node, invocation code, target generation, source node and mount.
#[cfg(exact_native)]
pub type DialogReceiver = extern "C" fn(*mut core::ffi::c_void, u32, u32, u32, u32, u32);

#[cfg(exact_native)]
pub fn deliver_dialog_commands(
    commands: Vec<exact_engine_api::DialogCommand>,
    context: *mut core::ffi::c_void,
    receive: DialogReceiver,
) -> Result<(), String> {
    for c in commands {
        let (action, generation, source, mount) = c.native_arguments();
        receive(context, c.target, action, generation, source, mount);
    }
    Ok(())
}

#[doc(hidden)]
pub unsafe fn read<'a>(bytes: *const u8, len: usize) -> Result<&'a str, String> {
    super::read(bytes, len)
}

#[doc(hidden)]
#[macro_export]
macro_rules! core_entries {
    (@forward $prefix:literal;
        $($(#[$attr:meta])* $name:ident($($arg:ident: $ty:ty),+) $(-> $result:ty)?
            => $symbol:literal;)+
    ) => {$(
        $(#[$attr])*
        #[export_name = concat!($prefix, $symbol)]
        pub unsafe extern "C" fn $name($($arg: $ty),+) $(-> $result)? {
            $crate::$name($($arg),+)
        }
    )+};
    (@identifiers $session:ty, $export:meta) => {
        /// # Safety
        /// All pointers belong to the current exclusive UIKit session turn.
        #[$export]
        pub unsafe extern "C" fn exact_session_identifiers(
            raw: *mut c_void,
            cursor: *mut $crate::identifiers::Cursor,
            context: *mut c_void,
            receive: $crate::identifiers::Receive,
        ) -> *mut $crate::identifiers::Cursor {
            let session = &mut *raw.cast::<$session>();
            if let Ok(loaded) = session.engine() {
                return $crate::identifiers::read(&loaded.engine, cursor, context, receive);
            }
            cursor
        }
    };
    ($prefix:literal, $engine:ty) => {
        $crate::core_entries!(@identifiers $crate::captured_session::Session<$engine>,
            export_name = concat!($prefix, "identifiers")
        );
        $crate::session_entries!($prefix, $crate::captured_session::Session<$engine>, all());
        $crate::core_entries!(@forward $prefix;
            /// # Safety
            /// The session is live and exclusive. The receiver must not reenter it.
            #[cfg(feature = "clipboard-writer")]
            exact_session_take_clipboard(raw: *mut $crate::Session, context: *mut c_void, emit: $crate::ClipboardEmit)
                => "take_clipboard";
            /// # Safety
            /// The session is live and `out` is writable.
            #[cfg(exact_wakelock)]
            exact_session_wakelock(raw: *const $crate::Session, out: *mut $crate::WakeRecord) -> bool
                => "wakelock";
            /// # Safety
            /// The session is live and exclusive and `out` is writable.
            #[cfg(exact_orientationlock)]
            exact_session_orientationlock(
                raw: *mut $crate::Session, sample: $crate::OrientationSample, out: *mut $crate::OrientationRecord
            ) -> bool => "orientationlock";
            /// # Safety
            /// The session is live and exclusive.
            #[cfg(not(exact_apple_canvas))]
            exact_session_take_delivery_check(raw: *mut $crate::Session) -> bool => "take_delivery_check";
            /// # Safety
            /// The session is live and exclusive.
            #[cfg(not(exact_apple_canvas))]
            exact_session_delivery_checked(raw: *mut $crate::Session, status: u8, seq: u64, staged: bool)
                -> bool => "delivery_checked";
            // Canvas drains haptics from its drawing session through the unprefixed entry.
            #[cfg(not(exact_apple_canvas))]
            exact_session_take_haptics(
                raw: *mut $crate::captured_session::Session<$engine>, context: *mut c_void, emit: $crate::HapticEmit
            ) => "take_haptics";
        );
    };
}

// Share only the C signature. Some entries allow queued to overlap an input,
// so each body controls when it reads the records and borrows or clears the flag.
// Stale input and decoding failures both leave the flag clear.
#[doc(hidden)]
#[macro_export]
macro_rules! shown_posts {
    (|$raw:ident, $target:ident, $shown:ident, $queued:ident| $(
        $(#[$attr:meta])*
        $vis:vis unsafe fn $name:ident($($arg:ident: $ty:ty),* $(,)?) $body:block
    )+) => {$(
        $(#[$attr])*
        $vis unsafe extern "C" fn $name(
            $raw: *mut core::ffi::c_void,
            $target: *const Target,
            $shown: *const ShownIdentity,
            $($arg: $ty,)*
            $queued: *mut bool,
        ) -> bool $body
    )+};
}

// Boundary calls have different idle, stale and refusal values. Keep each
// fallback at its call site and evaluate it only when the guard fails.
#[doc(hidden)]
#[macro_export]
macro_rules! let_or_return {
    ($pattern:pat = $value:expr => $fallback:expr) => {
        let $pattern = $value else {
            return $fallback;
        };
    };
}

#[doc(hidden)]
#[macro_export]
macro_rules! return_if {
    ($condition:expr => $fallback:expr) => {
        if $condition {
            return $fallback;
        }
    };
}
