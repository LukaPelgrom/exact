//! The Linux host (LLP 1231): one session's scene painted in whole pixels, into a frame
//! with no display or onto a Wayland surface, and driven by a keyboard, a keypad, a
//! pointer or a finger. What one device's system gives its apps (a keypad's table, an
//! on-screen keyboard, the background) the app gives the host.
//!
//! The Windows CPU trial uses the same display without the Wayland surface (LLP 1197).

/// Keep each desktop binary's provider selection local to its entry point.
/// Only Linux resolves the presenter and its platform dependencies.
#[cfg(feature = "desktop")]
#[macro_export]
macro_rules! desktop_main {
    ($launch:expr) => {
        #[cfg(target_os = "linux")]
        fn main() -> Result<(), String> {
            $launch
        }

        #[cfg(not(target_os = "linux"))]
        fn main() -> Result<(), String> {
            Err("Linux x86-64 required".into())
        }
    };
}

#[cfg(feature = "web-links")]
mod address;
pub mod answer;
#[cfg(feature = "pointing")]
pub mod bars;
#[cfg(all(target_os = "linux", feature = "desktop"))]
pub mod desktop;
pub mod font;
pub mod frame;
pub mod host;
#[cfg(any(
    feature = "loopback",
    feature = "web-reads",
    all(target_os = "linux", feature = "http-tls")
))]
mod http_agent;
#[cfg(any(test, feature = "script-worker"))]
mod idle;
pub mod keymap;
pub mod keys;
#[cfg(all(target_os = "linux", feature = "queries"))]
pub mod live;
#[cfg(any(feature = "web-writes", all(target_os = "linux", feature = "local")))]
pub mod local;
mod navigation;
pub mod paint;
#[cfg(all(target_os = "linux", any(test, feature = "providers")))]
pub mod providers;
#[cfg(any(feature = "web-reads", all(target_os = "linux", feature = "reads")))]
pub mod reads;
#[cfg(all(
    feature = "loopback",
    not(any(feature = "web-reads", all(target_os = "linux", feature = "reads")))
))]
mod reads;
#[cfg(any(feature = "pointing", all(target_os = "linux", feature = "desktop")))]
mod snap;
#[cfg(feature = "loopback")]
pub use reads::Loopback;
#[cfg(feature = "loopback-stream")]
mod ndjson;
#[cfg(feature = "loopback-stream")]
pub use exact_core_link::PostStream;
#[cfg(feature = "place")]
pub mod place;
#[cfg(any(
    feature = "web-writes",
    all(target_os = "linux", any(feature = "sends", feature = "local"))
))]
pub mod record;
pub mod remote;
#[cfg(any(feature = "web-writes", all(target_os = "linux", feature = "sends")))]
pub mod sends;
#[cfg(target_os = "linux")]
pub mod wayland;
#[cfg(feature = "script-worker")]
pub mod worker;

#[cfg(feature = "web-links")]
pub use address::web_address;
pub use answer::{Answer, HttpAnswer, Typed};
#[cfg(feature = "desktop-audio")]
pub use exact_core_engine::{AudioEvent, AudioTrack};
#[cfg(feature = "range-text")]
pub use exact_core_engine::{ReplacementSelection, TextReplacement};
pub use frame::{Frame, Picture, Rect};
#[cfg(feature = "headless")]
pub use host::headless;
pub use host::{After, Calls, Host, Http, Keyboard, Leave, Pictures, Search, TOUCH_SLOP};
pub use keys::{Held, Key, Keys};
pub use paint::Painted;
pub use remote::Direction;
