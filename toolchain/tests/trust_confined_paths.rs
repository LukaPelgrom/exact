#![cfg(unix)]

//! Confined destination and symlink-ancestor refusal tests for origin trust
//! metadata installation (LLP 1193 S2).
use exact_toolchain::{
    local::directory,
    release::ReleaseHead,
    trust_bridge::{load_state, save_state},
    trust_publish,
};
use exact_trust::{FreshnessPolicy, TrustState};
use ring::{
    rand::SystemRandom,
    signature::{Ed25519KeyPair, KeyPair},
};
use rustix::fs::CWD;
use std::fs;

fn make_key() -> (Ed25519KeyPair, [u8; 32]) {
    let rng = SystemRandom::new();
    let pkcs8 = Ed25519KeyPair::generate_pkcs8(&rng).unwrap();
    let kp = Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).unwrap();
    let pub32: [u8; 32] = kp.public_key().as_ref().try_into().unwrap();
    (kp, pub32)
}

fn sample_head(seq: u64, signed_at: u64) -> ReleaseHead {
    ReleaseHead {
        sequence: seq,
        signed_at,
        target: "aarch64-apple-darwin".into(),
        commit: format!("{seq:040x}"),
        record_sha256: "b".repeat(64),
        core_sha256: "c".repeat(64),
        signature: "0".repeat(128),
    }
}

#[test]
fn confined_origin_destinations_and_symlink_ancestors_refuse() {
    let tmp = tempfile::tempdir().unwrap();
    let now = 1_800_000_000u64;
    let (r1, _) = make_key();
    let (t1, t1_pub) = make_key();
    let (ts1, ts1_pub) = make_key();
    let root1 = trust_publish::init_root(
        "exact.toolchain",
        "stable",
        FreshnessPolicy::Automated {
            max_age_secs: 86_400,
        },
        30 * 86_400,
        now,
        now + 365 * 86_400,
        &[&r1],
        &[t1_pub],
        &[ts1_pub],
        1,
        1,
        1,
    )
    .unwrap();
    let head = sample_head(1, now);
    let (targets1, ts_bytes1) = trust_publish::sign_targets_and_timestamp(
        &root1,
        &head,
        512,
        None,
        1,
        now,
        &[&t1],
        &[&ts1],
    )
    .unwrap();
    let cp1 = trust_publish::sign_origin_checkpoint(
        &root1,
        &targets1,
        ts_bytes1.as_deref(),
        0,
        0,
        &[&t1],
    )
    .unwrap();

    // Non-directory `origin/trust` must refuse before head exposure.
    let bad_origin = tmp.path().join("bad-origin");
    fs::create_dir_all(&bad_origin).unwrap();
    fs::write(bad_origin.join("trust"), b"not-a-dir").unwrap();
    let bad_fd = directory(CWD, &bad_origin).unwrap();
    assert_eq!(
        trust_publish::PreparedOriginTrust::prepare(
            &bad_fd,
            1,
            root1.clone(),
            &targets1,
            ts_bytes1.as_deref(),
            &cp1,
        )
        .err()
        .expect("regular file trust destination must refuse")
        .code,
        "toolchain.origin-invalid"
    );

    // Non-regular targets.txt or timestamp.txt destinations must refuse during preparation.
    let dir_dest_origin = tmp.path().join("dir-dest-origin");
    fs::create_dir_all(dir_dest_origin.join("trust/targets.txt")).unwrap();
    let dir_dest_fd = directory(CWD, &dir_dest_origin).unwrap();
    assert_eq!(
        trust_publish::PreparedOriginTrust::prepare(
            &dir_dest_fd,
            1,
            root1.clone(),
            &targets1,
            ts_bytes1.as_deref(),
            &cp1,
        )
        .err()
        .expect("directory at targets.txt must refuse")
        .code,
        "toolchain.origin-invalid"
    );
    fs::remove_dir(dir_dest_origin.join("trust/targets.txt")).unwrap();
    fs::create_dir_all(dir_dest_origin.join("trust/timestamp.txt")).unwrap();
    assert_eq!(
        trust_publish::PreparedOriginTrust::prepare(
            &dir_dest_fd,
            1,
            root1.clone(),
            &targets1,
            ts_bytes1.as_deref(),
            &cp1,
        )
        .err()
        .expect("directory at timestamp.txt must refuse")
        .code,
        "toolchain.origin-invalid"
    );

    // Symlinked ancestor must refuse before creating subdirectories outside target.
    let outside = tmp.path().join("outside");
    fs::create_dir_all(&outside).unwrap();
    let link = tmp.path().join("sym-ancestor");
    std::os::unix::fs::symlink(&outside, &link).unwrap();
    assert_eq!(
        trust_publish::ensure_directory_confined(&link.join("nested"))
            .unwrap_err()
            .code,
        "toolchain.origin-invalid"
    );
    assert!(!outside.join("nested").exists());
}

#[test]
fn trust_state_writes_follow_the_locked_workspace() {
    let root = tempfile::tempdir().unwrap();
    let app = root.path().join("app");
    let moved = root.path().join("moved");
    fs::create_dir(&app).unwrap();
    let held = directory(CWD, &app).unwrap();
    held.lock().unwrap();
    fs::rename(&app, &moved).unwrap();
    fs::create_dir_all(app.join(".exact")).unwrap();
    let replacement = app.join(".exact/trust-state.json");
    fs::write(&replacement, b"replacement checkpoint").unwrap();
    let state = TrustState {
        domain: "exact.toolchain".into(),
        channel: "stable".into(),
        root_version: 1,
        root_bytes: b"root bytes".to_vec(),
        timestamp_seq_floor: 0,
        timestamp_sha256: None,
        timestamp_floor_keys: None,
        targets_seq_floor: 0,
        targets_sha256: [0; 32],
        time_floor: 1,
    };
    save_state(&held, &state).unwrap();
    assert_eq!(fs::read(replacement).unwrap(), b"replacement checkpoint");
    assert!(moved.join(".exact/trust-state.json").is_file());
    assert_eq!(
        load_state(&held).unwrap().unwrap().root_bytes,
        state.root_bytes
    );
}
