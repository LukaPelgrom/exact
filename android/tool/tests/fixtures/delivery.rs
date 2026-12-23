//! A signed `delivery.json` for the Android tool's tests (LLP 1172.014).

use ring::signature::{Ed25519KeyPair, KeyPair};

pub(crate) const DAY: u64 = 86_400;

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

pub(crate) fn signed_root(key: &Ed25519KeyPair, issued_at: u64) -> String {
    let public = key.public_key().as_ref();
    let id = hex(ring::digest::digest(&ring::digest::SHA256, public).as_ref());
    let role = format!("{id} {}", hex(public));
    let payload = format!(
        "exact-trust-v1:root\ndomain app.exact.android\nchannel prod\nversion 1\n\
         issued_at {issued_at}\nexpires_at {}\nfreshness automated:86400\n\
         max_targets_validity 86400\nroot_threshold 1\nroot_keys 1\n{role}\n\
         targets_threshold 1\ntargets_keys 1\n{role}\ntimestamp_threshold 1\n\
         timestamp_keys 1\n{role}",
        issued_at + 90 * DAY
    );
    let signature = hex(key.sign(payload.as_bytes()).as_ref());
    format!("{payload}\n---\nsig {id} {signature}\n")
}

pub(crate) fn app_with(root_text: &str) -> tempfile::TempDir {
    let app = tempfile::tempdir().unwrap();
    let bootstrap = serde_json::json!({
        "domain": "app.exact.android",
        "channel": "prod",
        "origin": "https://updates.example/app",
        "root_version": 1,
        "root_text": root_text,
        "target": "android-arm64",
        "runtime_abi": 1,
        "plan_format": 1,
        "schema_version": 1,
    });
    std::fs::write(
        app.path().join("delivery.json"),
        serde_json::to_vec(&bootstrap).unwrap(),
    )
    .unwrap();
    app
}

pub(crate) fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

pub(crate) fn key() -> Ed25519KeyPair {
    Ed25519KeyPair::from_seed_unchecked(&[44; 32]).unwrap()
}
