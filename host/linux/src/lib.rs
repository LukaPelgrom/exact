//! The Linux host (LLP 1231): one session's scene painted in whole pixels, into a frame
//! with no display or onto a Wayland surface, and driven by a keyboard, a keypad, a
//! pointer or a finger. What one device's system gives its apps (a keypad's table, an
//! on-screen keyboard, the background) the app gives the host.
//!
//! The Windows CPU trial uses the same display without the Wayland surface (LLP 1197).

pub mod answer;
#[cfg(all(target_os = "linux", feature = "desktop"))]
pub mod desktop;
pub mod font;
pub mod frame;
pub mod host;
#[cfg(any(feature = "loopback", all(target_os = "linux", feature = "http-tls")))]
mod http_agent;
#[cfg(any(test, feature = "script-worker"))]
mod idle;
pub mod keymap;
pub mod keys;
#[cfg(all(target_os = "linux", feature = "queries"))]
pub mod live;
#[cfg(all(target_os = "linux", feature = "local"))]
pub mod local;
mod navigation;
pub mod paint;
#[cfg(all(target_os = "linux", any(test, feature = "providers")))]
pub mod providers;
#[cfg(all(target_os = "linux", feature = "reads"))]
pub mod reads;
#[cfg(all(feature = "loopback", not(all(target_os = "linux", feature = "reads"))))]
mod reads;
#[cfg(feature = "loopback")]
pub use reads::Loopback;
pub mod remote;
#[cfg(all(target_os = "linux", feature = "sends"))]
mod sends;
#[cfg(target_os = "linux")]
pub mod wayland;
#[cfg(feature = "script-worker")]
pub mod worker;

pub use answer::{Answer, HttpAnswer, Typed};
#[cfg(feature = "desktop-audio")]
pub use exact_core_engine::{AudioEvent, AudioTrack};
pub use frame::{Frame, Picture, Rect};
pub use host::{After, Calls, Host, Http, Keyboard, Leave, Pictures, Search, TOUCH_SLOP};
pub use keys::{Held, Key, Keys};
pub use paint::Painted;
pub use remote::Direction;
