//! The Windows application package and its admission (LLP 1271.000).
//!
//! Nothing here needs Windows. The CLI checks and builds an app with the same
//! function that the packaged runner calls on the bytes it loads.
mod admit;
mod art;
mod package;

pub use admit::{admit, scrolling, Refusal, Runner};
pub use art::Art;
pub use package::{decode, describe, encode, keeps, writes, App, Window};

/// Names the runner that can read a package. The digest covers
/// the lists of what this crate accepts.
pub fn protocol(runner: Runner) -> String {
    format!(
        "exact-windows/{}/{}/{}",
        env!("CARGO_PKG_VERSION"),
        runner.name(),
        admit::digest()
    )
}
