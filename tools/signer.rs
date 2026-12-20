//! Cargo entry point for the same signer as exact keys and exact sign.
mod signing;
use signing::{keys, sign};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

fn main() -> signing::Result<()> {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
    match args.as_slice() {
        [op, dir, config] if op == "keys" => keys(Path::new(dir), Path::new(config), now),
        [op, dir, bootstrap, manifest, digest, seq, commit] if op == "sign" => {
            sign(Path::new(dir), Path::new(bootstrap), Path::new(manifest), digest, seq.parse()?, commit, now)
        }
        _ => Err("Use keys NEW_DIRECTORY CONFIG.json or sign RELEASE_DIRECTORY delivery.json manifest.json SHA256 SEQUENCE COMMIT".into()),
    }
}
