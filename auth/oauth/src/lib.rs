#![forbid(unsafe_code)]

//! Native authorization code sign-in with S256 PKCE and typed credential storage.

mod config;
mod error;
mod session;
mod transport;

pub use config::{callback_scheme, parse_endpoint, AuthConfig};
pub use error::{AuthError, AuthOutcome};
pub use session::committed_revision;
pub use session::{AccountSnapshot, AccountState, AuthSessionController, PendingAuthRequest};
pub use session::{Commit, Prepared, Refresh, RefreshCompletion, RefreshRequest, Refreshed};
pub use transport::{HttpsTokenTransport, LoopbackHttpTransport, TokenResponse, TokenTransport};

use sha2::{Digest, Sha256};

const HEX: &[u8; 16] = b"0123456789abcdef";

pub(crate) fn hex_digest(digest: &[u8]) -> [u8; 64] {
    let mut out = [0u8; 64];
    for (i, &b) in digest.iter().take(32).enumerate() {
        (out[i * 2], out[i * 2 + 1]) = (HEX[(b >> 4) as usize], HEX[(b & 0xf) as usize]);
    }
    out
}

pub(crate) fn account_key_hex(issuer: &str, subject: &str) -> [u8; 64] {
    let mut hash = Sha256::new();
    for field in [issuer, subject] {
        let length = u32::try_from(field.len()).expect("account identity must fit in 32 bits");
        hash.update(length.to_be_bytes());
        hash.update(field.as_bytes());
    }
    hex_digest(&hash.finalize())
}

/// A stable key for the issuer and subject, each prefixed by its UTF-8 byte length.
pub fn account_key(issuer: &str, subject: &str) -> String {
    String::from_utf8(account_key_hex(issuer, subject).to_vec()).expect("hex")
}
