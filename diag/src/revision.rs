//! A source revision: the SHA-256 of a file's bytes. A fix names the revision
//! it was computed against, and applies only to that content.

use sha2::{Digest, Sha256};

/// `sha256:` and the hex digest of `bytes`.
pub fn revision(bytes: &[u8]) -> String {
    format!("sha256:{:x}", Sha256::digest(bytes))
}

#[cfg(test)]
mod tests {
    #[test]
    fn empty_input_has_the_known_digest() {
        assert_eq!(
            super::revision(b""),
            "sha256:e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }
}
