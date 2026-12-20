//! The Apple account-origin link unit (LLP 1172.026.006 §8, LLP 1172.009 E5, E11, E15). An app
//! whose plan declares `partition account keep-sealed` and whose `app.json` signs in links it
//! beside the sign-in unit (`exact-apple-auth`); every other app links none of it, and its
//! generated `Links.swift` names none of its code (P9).
//!
//! [`AccountOrigin`] owns the account door over the Keychain store and hands the host what the
//! door asks of it: the sign-in sheet, the token request, the single refresh a 401 waits on,
//! and every HTTP request, each answered through the origin's inbox, never on the pumping
//! thread's time. The host's Swift side is `swift/AccountOriginHost.swift`; the session view
//! reaches the shown engine through the view entries `Links.swift` names.

#[cfg(feature = "app-sources")]
mod app;
mod carrier;
#[cfg(target_vendor = "apple")]
mod ffi;
mod host;
mod launch;
mod startup;
mod view;

pub use carrier::{decode_headers, encode_headers};
pub use carrier::{Answer, Carrier, Request, SendDone, SheetDone, TOKEN_WAIT};
#[cfg(target_vendor = "apple")]
pub use ffi::SERVICE;
pub use host::{wait_ns, AccountOrigin, Launcher, Prepared, Startup};
pub use launch::{read_record, write_record, Launch, Measure, RECORD, SESSION, SILENT};
pub use startup::{prime, Answers, Trying};
pub use view::*;
