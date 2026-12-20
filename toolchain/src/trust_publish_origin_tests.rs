use super::*;
use crate::release::ReleaseHead;
use crate::trust_publish::{init_root, sign_origin_checkpoint, sign_targets_and_timestamp};
use exact_trust::FreshnessPolicy;
use ring::signature::{Ed25519KeyPair, KeyPair};
use rustix::fs::CWD;
use std::fs;

#[test]
fn checkpoint_fsync_failure_after_rename_preserves_forward_recovery_and_refuses_rollback() {
    let tmp = tempfile::tempdir().unwrap();
    let origin = tmp.path().join("origin");
    fs::create_dir_all(&origin).unwrap();
    let origin_fd = directory(CWD, &origin).unwrap();
    origin_fd.lock().unwrap();
    let rng = SystemRandom::new();
    let mk = || {
        let pkcs8 = Ed25519KeyPair::generate_pkcs8(&rng).unwrap();
        let kp = Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).unwrap();
        let pub32: [u8; 32] = kp.public_key().as_ref().try_into().unwrap();
        (kp, pub32)
    };
    let (r1, _) = mk();
    let (t1, t1_pub) = mk();
    let (ts1, ts1_pub) = mk();
    let now = 1_800_000_000u64;
    let root1 = init_root(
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
    let mk_head = |seq: u64, signed_at: u64| ReleaseHead {
        sequence: seq,
        signed_at,
        target: "aarch64-apple-darwin".into(),
        commit: format!("{seq:040x}"),
        record_sha256: "b".repeat(64),
        core_sha256: "c".repeat(64),
        signature: "0".repeat(128),
    };
    let head1 = mk_head(1, now + 10);
    let (t_seq1, ts_seq1) =
        sign_targets_and_timestamp(&root1, &head1, 1024, None, 1, now + 10, &[&t1], &[&ts1])
            .unwrap();
    let cp1 = sign_origin_checkpoint(&root1, &t_seq1, ts_seq1.as_deref(), 0, 0, &[&t1]).unwrap();
    write_origin_trust_metadata_at(&origin_fd, 1, &root1, &t_seq1, ts_seq1.as_deref(), &cp1)
        .unwrap();

    // Advance to targets seq 2 / ts seq 2, injecting a `sync_after_replace`
    // failure immediately after `.trust-active.1.txt` rename succeeds.
    let head2 = mk_head(2, now + 20);
    let (t_seq2, ts_seq2) =
        sign_targets_and_timestamp(&root1, &head2, 1024, None, 2, now + 20, &[&t1], &[&ts1])
            .unwrap();
    let cp2 =
        sign_origin_checkpoint(&root1, &t_seq2, ts_seq2.as_deref(), 1, now + 10, &[&t1]).unwrap();
    let prepared2 = PreparedOriginTrust::prepare(
        &origin_fd,
        1,
        root1.clone(),
        &t_seq2,
        ts_seq2.as_deref(),
        &cp2,
    )
    .unwrap();
    let mut injected = false;
    let err = prepared2
        .install_with_sync_hook(&origin_fd, |dir, obj| {
            if obj == ".trust-active.1.txt" {
                injected = true;
                return Err(refuse(
                    "toolchain.durability-uncertain",
                    "injected checkpoint fsync failure",
                ));
            }
            sync_after_replace(dir, obj)
        })
        .unwrap_err();
    assert!(injected);
    assert_eq!(err.code, "toolchain.io");
    // Checkpoint is already at seq 2 while `targets.txt` remained at seq 1
    // (with `.trust-prev-targets.1.txt` preserving seq 1).
    assert_eq!(
        fs::read(origin.join("trust/.trust-active.1.txt")).unwrap(),
        cp2
    );
    assert_eq!(fs::read(origin.join("trust/targets.txt")).unwrap(), t_seq1);
    assert!(origin.join("trust/.trust-prev-targets.1.txt").is_file());

    // Attempting to roll back to targets seq 1 / ts seq 1 must be refused.
    assert_eq!(
        write_origin_trust_metadata_at(&origin_fd, 1, &root1, &t_seq1, ts_seq1.as_deref(), &cp1)
            .unwrap_err()
            .code,
        "toolchain.trust-refused"
    );

    // Retrying seq 2 (exact same targets/timestamp) recovers forward cleanly.
    write_origin_trust_metadata_at(&origin_fd, 1, &root1, &t_seq2, ts_seq2.as_deref(), &cp2)
        .unwrap();
    assert_eq!(fs::read(origin.join("trust/targets.txt")).unwrap(), t_seq2);
    assert_eq!(
        fs::read(origin.join("trust/timestamp.txt")).unwrap(),
        ts_seq2.as_deref().unwrap()
    );
    assert!(!origin.join("trust/.trust-prev-targets.1.txt").exists());
}

#[test]
fn seeded_origin_install_crash_and_error_boundaries() {
    origin_install_matrix(false);
}

#[test]
#[ignore = "toolchain-origin-install runs every cut hourly"]
fn origin_install_every_cut_crash_and_error_matrix() {
    origin_install_matrix(true);
}

fn origin_install_matrix(every_cut: bool) {
    use crate::trust_publish::{rotate_root, verify_origin_checkpoint};
    use crate::trust_publish_install::InstallOp;
    use exact_trust::{verify_release, verify_root_chain, TrustState, VerifierPolicy};
    use std::path::Path;

    let rng = SystemRandom::new();
    let mk_key = || {
        let pkcs8 = Ed25519KeyPair::generate_pkcs8(&rng).unwrap();
        let kp = Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).unwrap();
        let pub32: [u8; 32] = kp.public_key().as_ref().try_into().unwrap();
        (kp, pub32)
    };
    let mk_head = |seq: u64, signed_at: u64| ReleaseHead {
        sequence: seq,
        signed_at,
        target: "aarch64-apple-darwin".into(),
        commit: format!("{seq:040x}"),
        record_sha256: "b".repeat(64),
        core_sha256: "c".repeat(64),
        signature: "0".repeat(128),
    };
    let copy_dir = |src: &Path, dst: &Path| {
        fs::create_dir_all(dst).unwrap();
        for entry in fs::read_dir(src).unwrap() {
            let entry = entry.unwrap();
            let p = entry.path();
            let target = dst.join(entry.file_name());
            if p.is_file() {
                fs::copy(&p, &target).unwrap();
            }
        }
    };
    let check_clean_trust_dir = |trust_dir: &Path, sc: &Scenario| {
        assert_eq!(
            fs::read(trust_dir.join(format!("root.{}.txt", sc.cand_v))).unwrap(),
            sc.cand_root
        );
        assert_eq!(
            fs::read(trust_dir.join("targets.txt")).unwrap(),
            sc.cand_targets
        );
        match sc.cand_ts {
            Some(ts) => assert_eq!(fs::read(trust_dir.join("timestamp.txt")).unwrap(), ts),
            None => assert!(!trust_dir.join("timestamp.txt").exists()),
        }
        assert_eq!(
            fs::read(trust_dir.join(active_marker_name(sc.cand_v))).unwrap(),
            sc.cand_cp
        );
        for entry in fs::read_dir(trust_dir).unwrap() {
            let name = entry.unwrap().file_name().to_string_lossy().into_owned();
            assert!(
                !name.starts_with(".trust-stage-")
                    && !name.starts_with(".trust-prev-targets.")
                    && !name.starts_with(".trust-ts-targets."),
                "stale artifact survived recovery: {name}"
            );
        }
    };
    let verify_consumer_snapshot = |trust_dir: &Path, pinned_root_v1: &[u8], sc: &Scenario| {
        let Ok((_, prev_meta)) = parse_root(pinned_root_v1) else {
            return;
        };
        let state = TrustState {
            domain: prev_meta.domain,
            channel: prev_meta.channel,
            root_version: prev_meta.version,
            root_bytes: pinned_root_v1.to_vec(),
            timestamp_seq_floor: 0,
            timestamp_sha256: None,
            timestamp_floor_keys: None,
            targets_seq_floor: 0,
            targets_sha256: [0u8; 32],
            time_floor: prev_meta.issued_at,
        };
        let mut updates: Vec<Vec<u8>> = Vec::new();
        for v in 2..=3u64 {
            let p = trust_dir.join(format!("root.{v}.txt"));
            if let Ok(bytes) = fs::read(&p) {
                updates.push(bytes);
            }
        }
        let update_refs: Vec<&[u8]> = updates.iter().map(Vec::as_slice).collect();
        let Ok(vr) = verify_root_chain(
            &state,
            Some(sc.now_check),
            &update_refs,
            &RingEd25519Verifier,
            VerifierPolicy::default(),
        ) else {
            return; // Mid-swap refusal fails closed cleanly.
        };
        let Ok(targets) = fs::read(trust_dir.join("targets.txt")) else {
            return;
        };
        let ts = fs::read(trust_dir.join("timestamp.txt")).ok();
        if let Ok(_outcome) = verify_release(
            &vr,
            Some(sc.now_check),
            ts.as_deref(),
            &targets,
            &RingEd25519Verifier,
            VerifierPolicy::default(),
        ) {
            // SignedHead ignores a timestamp left by the previous root until unlink.
            let candidate = vr.next_state.root_bytes == sc.cand_root
                && targets == sc.cand_targets
                && (sc.cand_ts.is_none() || ts.as_deref() == sc.cand_ts);
            let prior = sc.seed_prior.is_some_and(|(_, root, data, stamp, _)| {
                vr.next_state.root_bytes == root && targets == data && ts.as_deref() == stamp
            });
            assert!(
                candidate || prior,
                "{}: consumer accepted a torn release",
                sc.name
            );
        }
    };

    let (r1, _) = mk_key();
    let (r2, _) = mk_key();
    let (r3, _) = mk_key();
    let (t1, t1_pub) = mk_key();
    let (t2, t2_pub) = mk_key();
    let (ts1, ts1_pub) = mk_key();
    let (ts2, ts2_pub) = mk_key();
    let now = 1_800_000_000u64;

    let root1 = init_root(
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
    let head1 = mk_head(1, now + 10);
    let (t_seq1, ts_seq1) =
        sign_targets_and_timestamp(&root1, &head1, 1024, None, 1, now + 10, &[&t1], &[&ts1])
            .unwrap();
    let cp1 = sign_origin_checkpoint(&root1, &t_seq1, ts_seq1.as_deref(), 0, 0, &[&t1]).unwrap();

    let head2 = mk_head(2, now + 20);
    let (t_seq2, ts_seq2) =
        sign_targets_and_timestamp(&root1, &head2, 1024, None, 2, now + 20, &[&t1], &[&ts1])
            .unwrap();
    let cp2 =
        sign_origin_checkpoint(&root1, &t_seq2, ts_seq2.as_deref(), 1, now + 10, &[&t1]).unwrap();

    // Monotonic root rotation: v1 (targets seq 2 / ts seq 2) -> v2 (Automated, targets seq 3 / ts seq 3).
    let root2_auto = rotate_root(
        &root1,
        now + 30,
        now + 400 * 86_400,
        FreshnessPolicy::Automated {
            max_age_secs: 86_400,
        },
        30 * 86_400,
        &[&r1],
        &[&r2],
        &[t2_pub],
        &[ts2_pub],
        1,
        1,
        1,
    )
    .unwrap();
    let head3 = mk_head(3, now + 40);
    let (t_seq3, ts_seq3) = sign_targets_and_timestamp(
        &root2_auto,
        &head3,
        1024,
        None,
        3,
        now + 40,
        &[&t2],
        &[&ts2],
    )
    .unwrap();
    let cp3 = sign_origin_checkpoint(
        &root2_auto,
        &t_seq3,
        ts_seq3.as_deref(),
        2,
        now + 20,
        &[&t2],
    )
    .unwrap();

    // Timestamp-removal root rotation: v1 (Automated, seq 2) -> v2 (SignedHead, seq 3, timestamp = None).
    let root2_signed_head = rotate_root(
        &root1,
        now + 30,
        now + 400 * 86_400,
        FreshnessPolicy::SignedHead {
            max_age_secs: 30 * 86_400,
        },
        30 * 86_400,
        &[&r1],
        &[&r3],
        &[t2_pub],
        &[ts1_pub],
        1,
        1,
        1,
    )
    .unwrap();
    let (t_seq3_sh, ts_seq3_sh) = sign_targets_and_timestamp(
        &root2_signed_head,
        &head3,
        1024,
        None,
        0,
        now + 40,
        &[&t2],
        &[],
    )
    .unwrap();
    assert!(ts_seq3_sh.is_none());
    let cp3_sh =
        sign_origin_checkpoint(&root2_signed_head, &t_seq3_sh, None, 2, now + 20, &[&t2]).unwrap();

    struct Scenario<'a> {
        name: &'static str,
        gate_cut: (InstallOp, &'static str),
        seed_prior: Option<(u64, &'a [u8], &'a [u8], Option<&'a [u8]>, &'a [u8])>,
        cand_v: u64,
        cand_root: &'a [u8],
        cand_targets: &'a [u8],
        cand_ts: Option<&'a [u8]>,
        cand_cp: &'a [u8],
        now_check: u64,
    }

    let scenarios = [
        Scenario {
            name: "fresh-v1",
            gate_cut: (InstallOp::StageAll, TRUST_SUBDIR),
            seed_prior: None,
            cand_v: 1,
            cand_root: &root1,
            cand_targets: &t_seq1,
            cand_ts: ts_seq1.as_deref(),
            cand_cp: &cp1,
            now_check: now + 15,
        },
        Scenario {
            name: "same-root-v1-seq1-to-seq2",
            gate_cut: (InstallOp::WitnessWrite, ".trust-active.1.txt"),
            seed_prior: Some((1, &root1, &t_seq1, ts_seq1.as_deref(), &cp1)),
            cand_v: 1,
            cand_root: &root1,
            cand_targets: &t_seq2,
            cand_ts: ts_seq2.as_deref(),
            cand_cp: &cp2,
            now_check: now + 25,
        },
        Scenario {
            name: "root-rotation-v1-to-v2-automated",
            gate_cut: (InstallOp::RootLink, "root.2.txt"),
            seed_prior: Some((1, &root1, &t_seq2, ts_seq2.as_deref(), &cp2)),
            cand_v: 2,
            cand_root: &root2_auto,
            cand_targets: &t_seq3,
            cand_ts: ts_seq3.as_deref(),
            cand_cp: &cp3,
            now_check: now + 45,
        },
        Scenario {
            name: "root-rotation-v1-to-v2-timestamp-removal",
            gate_cut: (InstallOp::TimestampUnlink, TIMESTAMP_FILE),
            seed_prior: Some((1, &root1, &t_seq2, ts_seq2.as_deref(), &cp2)),
            cand_v: 2,
            cand_root: &root2_signed_head,
            cand_targets: &t_seq3_sh,
            cand_ts: None,
            cand_cp: &cp3_sh,
            now_check: now + 45,
        },
    ];

    for sc in &scenarios {
        let tmp = tempfile::tempdir().unwrap();
        let origin = tmp.path().join("origin");
        fs::create_dir_all(&origin).unwrap();
        let origin_fd = directory(CWD, &origin).unwrap();
        origin_fd.lock().unwrap();
        let prior = tmp.path().join("prior");
        if let Some((pv, pr, pt, pts, pcp)) = sc.seed_prior {
            write_origin_trust_metadata_at(&origin_fd, pv, pr, pt, pts, pcp).unwrap();
            copy_dir(&origin.join(TRUST_SUBDIR), &prior);
        }
        let prepare = |fd: &File| {
            PreparedOriginTrust::prepare(
                fd,
                sc.cand_v,
                sc.cand_root.to_vec(),
                sc.cand_targets,
                sc.cand_ts,
                sc.cand_cp,
            )
            .unwrap()
        };
        let (_, cand_root_meta) = parse_root(sc.cand_root).unwrap();
        let signer_floor_cp = verify_origin_checkpoint(
            &cand_root_meta,
            exact_trust::sha256_bytes(sc.cand_root),
            sc.cand_cp,
        )
        .unwrap();

        // Copy before Drop can run. Keep the original index for error injection.
        let mut snapshots = Vec::new();
        let mut op_count = 0;
        prepare(&origin_fd)
            .install_with_observer(&origin_fd, |op, name| {
                let k = op_count;
                op_count += 1;
                // RootLink also fires after unlinking the stage. Select the first exposure.
                if every_cut || (snapshots.is_empty() && (op, name) == sc.gate_cut) {
                    let snap_dir = tmp.path().join(format!("snap-{k}"));
                    copy_dir(&origin.join(TRUST_SUBDIR), &snap_dir.join(TRUST_SUBDIR));
                    snapshots.push((k, op, name.to_owned(), snap_dir));
                }
                Ok(())
            })
            .unwrap();
        assert!(op_count >= 5, "{}: only {op_count} durable cuts", sc.name);
        let expected = if every_cut { op_count } else { 1 };
        assert_eq!(snapshots.len(), expected, "{}: missing cut", sc.name);

        let install = |fd: &File| {
            write_origin_trust_metadata_at(
                fd,
                sc.cand_v,
                sc.cand_root,
                sc.cand_targets,
                sc.cand_ts,
                sc.cand_cp,
            )
        };
        for (k, op, name, snap_origin) in snapshots {
            let snap_trust = snap_origin.join("trust");
            verify_consumer_snapshot(&snap_trust, &root1, sc);

            let snap_fd = directory(CWD, &snap_origin).unwrap();
            snap_fd.lock().unwrap();

            let check_rollback = |fd: &File, trust: &Path| {
                let Some((pv, pr, pt, pts, pcp)) = sc.seed_prior else {
                    return;
                };
                let advanced = if sc.cand_v > pv {
                    trust.join(format!("root.{}.txt", sc.cand_v)).is_file()
                } else {
                    fs::read(trust.join(active_marker_name(sc.cand_v))).unwrap() == sc.cand_cp
                };
                if advanced {
                    let err = write_origin_trust_metadata_at(fd, pv, pr, pt, pts, pcp)
                        .expect_err("accepted rollback after the floor advanced");
                    assert_eq!(
                        err.code, "toolchain.trust-refused",
                        "{} cut #{k} ({op:?} {name}): {err:?}",
                        sc.name
                    );
                }
            };
            check_rollback(&snap_fd, &snap_trust);

            // Fresh stages require the signer floor until the checkpoint is visible.
            let is_fresh_v1_pre_cp =
                sc.seed_prior.is_none() && !snap_trust.join(active_marker_name(1)).is_file();
            if is_fresh_v1_pre_cp {
                assert_eq!(
                    install(&snap_fd).unwrap_err().code,
                    "toolchain.trust-refused",
                    "{} cut #{k} ({op:?} {name}): fresh v1 unauthenticated stage must refuse without signer floor",
                    sc.name
                );
                write_origin_trust_metadata_with_signer(
                    &snap_fd,
                    sc.cand_v,
                    sc.cand_root,
                    sc.cand_targets,
                    sc.cand_ts,
                    sc.cand_cp,
                    Some(&signer_floor_cp),
                    true,
                )
                .unwrap();
            } else {
                install(&snap_fd).unwrap();
            }
            check_clean_trust_dir(&snap_trust, sc);

            // Retry the same cut after error handling, starting from the same prior bytes.
            let err_origin = tmp.path().join(format!("error-{k}"));
            fs::create_dir(&err_origin).unwrap();
            let err_fd = directory(CWD, &err_origin).unwrap();
            err_fd.lock().unwrap();
            let err_trust = err_origin.join(TRUST_SUBDIR);
            if sc.seed_prior.is_some() {
                copy_dir(&prior, &err_trust);
            }
            let mut idx = 0;
            let err = prepare(&err_fd)
                .install_with_observer(&err_fd, |actual, object| {
                    let cur = idx;
                    idx += 1;
                    if cur == k {
                        assert_eq!((actual, object), (op, name.as_str()));
                        return Err(refuse(
                            "toolchain.durability-uncertain",
                            format!("injected failure at cut {k} ({name})"),
                        ));
                    }
                    Ok(())
                })
                .unwrap_err();
            let expected_code = match op {
                InstallOp::StageAll => "toolchain.durability-uncertain",
                InstallOp::RootSync if sc.seed_prior.is_some() && sc.cand_v == 1 => {
                    "toolchain.durability-uncertain"
                }
                _ => "toolchain.io",
            };
            assert_eq!(
                err.code, expected_code,
                "{} cut #{k} ({op:?} {name}): {err:?}",
                sc.name
            );
            check_rollback(&err_fd, &err_trust);
            install(&err_fd).unwrap();
            check_clean_trust_dir(&err_trust, sc);
        }
    }
}
