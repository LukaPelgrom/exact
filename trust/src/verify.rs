//! Pure zero-IO chained-root release trust verification state machine (LLP 1193 D1).
use crate::{
    parse_root, parse_targets, parse_timestamp, sha256_bytes, Ed25519Verifier, Envelope,
    FreshnessPolicy, RoleKeys, RootMetadata, TargetsMetadata, TrustError, TrustState,
    CLOCK_SKEW_SECS, DEFAULT_SIGNED_HEAD_MAX_AGE, MAX_ROOT_STEPS, MAX_SIGS_PER_ROLE,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct VerificationCounts {
    pub root_steps: usize,
    pub root_sig_checks: usize,
    pub total_sig_checks: usize,
}

/// Public verification work policy. Security checks are always enforced and
/// cannot be disabled by callers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VerifierPolicy {
    pub max_sig_checks_per_role: usize,
}

impl Default for VerifierPolicy {
    fn default() -> Self {
        Self {
            max_sig_checks_per_role: MAX_SIGS_PER_ROLE,
        }
    }
}

/// Authenticated root transition produced by [`verify_root_chain`].
/// Callers must persist `next_state` atomically BEFORE evaluating timestamp or
/// targets metadata so revoked keys cannot survive a later metadata refusal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VerifiedRoot {
    pub next_state: TrustState,
    pub root: RootMetadata,
    pub rotated: bool,
    pub counts: VerificationCounts,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VerifiedOutcome {
    pub next_state: TrustState,
    pub root: RootMetadata,
    pub targets: TargetsMetadata,
    pub targets_sha256: [u8; 32],
    pub counts: VerificationCounts,
    pub warnings: Vec<&'static str>,
}

/// Error returned by [`verify_update`], preserving any authenticated root
/// rotation in `rotated_root` so callers persist `(root.N, time_floor')` even
/// when timestamp or targets verification fails.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdateError {
    pub rotated_root: Option<Box<TrustState>>,
    pub error: TrustError,
}

impl std::fmt::Display for UpdateError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.error)
    }
}

impl std::error::Error for UpdateError {}

fn check_domain_channel(
    expected_domain: &str,
    expected_channel: &str,
    got_domain: &str,
    got_channel: &str,
) -> Result<(), TrustError> {
    if got_domain != expected_domain {
        return Err(TrustError::DomainMismatch {
            expected: expected_domain.to_string(),
            got: got_domain.to_string(),
        });
    }
    if got_channel != expected_channel {
        return Err(TrustError::ChannelMismatch {
            expected: expected_channel.to_string(),
            got: got_channel.to_string(),
        });
    }
    Ok(())
}

fn verify_threshold(
    role_name: &'static str,
    role: &RoleKeys,
    env: &Envelope<'_>,
    verifier: &dyn Ed25519Verifier,
    max_checks: usize,
    sig_counter: &mut usize,
) -> Result<(), TrustError> {
    let cap = max_checks.min(MAX_SIGS_PER_ROLE);
    let threshold = usize::from(role.threshold);
    // The parser caps the envelope at MAX_SIGS_PER_ROLE. Sort by attempt
    // number, then trusted key order, so each key gets a turn before a retry.
    let mut schedule = [(0, 0, 0); MAX_SIGS_PER_ROLE];
    let mut len = 0;
    for (index, sig) in env.signatures.iter().enumerate() {
        let Some(key) = role
            .keys
            .iter()
            .position(|entry| entry.key_id == sig.key_id)
        else {
            continue;
        };
        if env.signatures[..index].contains(sig) {
            continue;
        }
        let round = schedule[..len].iter().filter(|(_, k, _)| *k == key).count();
        schedule[len] = (round, key, index);
        len += 1;
    }
    schedule[..len].sort_unstable();
    let mut verified = [0; MAX_SIGS_PER_ROLE];
    let mut verified_count = 0;
    let mut role_checks = 0;
    for &(_, key, index) in &schedule[..len] {
        if verified[..verified_count].contains(&key) {
            continue;
        }
        if role_checks >= cap {
            return Err(TrustError::WorkBoundExceeded {
                checks: role_checks + 1,
                max: cap,
            });
        }
        role_checks += 1;
        *sig_counter += 1;
        let signature = &env.signatures[index].signature;
        if verifier.verify(
            &role.keys[key].public_key,
            env.payload.as_bytes(),
            signature,
        ) {
            verified[verified_count] = key;
            verified_count += 1;
            if verified_count >= threshold {
                return Ok(());
            }
        }
    }
    Err(TrustError::InsufficientSignatures {
        role: role_name,
        valid: verified_count,
        required: threshold,
    })
}

fn check_issued_at(role: &'static str, issued_at: u64, now: u64) -> Result<(), TrustError> {
    if issued_at > now.saturating_add(CLOCK_SKEW_SECS) {
        return Err(TrustError::FutureTimestamp {
            role,
            issued_at,
            now,
        });
    }
    Ok(())
}

/// Never advances `time_floor` using `expires_at` or an unverified OS clock.
fn advance_time_floor(floor: u64, verified_issued_at: u64, now: u64) -> u64 {
    floor.max(verified_issued_at.min(now))
}

/// Verifies that an initial bootstrap root envelope is well-formed, self-signed
/// to its declared `root.threshold`, not issued in the future, and unexpired at `now`.
pub fn verify_root_self_signature(
    root_bytes: &[u8],
    now_opt: Option<u64>,
    verifier: &dyn Ed25519Verifier,
    policy: VerifierPolicy,
) -> Result<RootMetadata, TrustError> {
    let now = now_opt.ok_or(TrustError::ClockUnavailable)?;
    verify_initial_root(root_bytes, Some(now), verifier, policy)
}

/// Verify the embedded root at its own issue time for offline launch.
/// Online checks still require a clock and enforce expiry.
pub fn verify_embedded_root(
    root_bytes: &[u8],
    verifier: &dyn Ed25519Verifier,
    policy: VerifierPolicy,
) -> Result<RootMetadata, TrustError> {
    verify_initial_root(root_bytes, None, verifier, policy)
}

fn verify_initial_root(
    root_bytes: &[u8],
    at: Option<u64>,
    verifier: &dyn Ed25519Verifier,
    policy: VerifierPolicy,
) -> Result<RootMetadata, TrustError> {
    let (env, meta) = parse_root(root_bytes)?;
    let now = at.unwrap_or(meta.issued_at);
    check_issued_at("root", meta.issued_at, now)?;
    let mut checks = 0usize;
    verify_threshold(
        "root-self",
        &meta.root,
        &env,
        verifier,
        policy.max_sig_checks_per_role,
        &mut checks,
    )?;
    if now >= meta.expires_at {
        return Err(TrustError::RootExpired {
            version: meta.version,
            expires_at: meta.expires_at,
            now,
        });
    }
    Ok(meta)
}

/// Stage 1 of LLP 1193 D1: verifies clock availability, anti-rollback against
/// `time_floor`, stepwise dual-threshold root rotation (allowing an expired
/// installed root to verify its successor chain), and final root
/// expiry. Callers must persist `VerifiedRoot.next_state` (or `UpdateError.rotated_root`
/// when a later root step fails after an authenticated prefix) atomically before
/// calling [`verify_release`].
pub fn verify_root_chain(
    state: &TrustState,
    now_opt: Option<u64>,
    root_chain: &[&[u8]],
    verifier: &dyn Ed25519Verifier,
    policy: VerifierPolicy,
) -> Result<VerifiedRoot, UpdateError> {
    let no_rot = |error| UpdateError {
        rotated_root: None,
        error,
    };
    let now = now_opt.ok_or_else(|| no_rot(TrustError::ClockUnavailable))?;
    if now.saturating_add(CLOCK_SKEW_SECS) < state.time_floor {
        return Err(no_rot(TrustError::ClockRollback {
            now,
            time_floor: state.time_floor,
        }));
    }
    if root_chain.len() > MAX_ROOT_STEPS {
        return Err(no_rot(TrustError::ChainTooLong {
            steps: root_chain.len(),
            max: MAX_ROOT_STEPS,
        }));
    }

    let (_, mut current_root) = parse_root(&state.root_bytes).map_err(no_rot)?;
    check_domain_channel(
        &state.domain,
        &state.channel,
        &current_root.domain,
        &current_root.channel,
    )
    .map_err(no_rot)?;
    if current_root.version != state.root_version {
        return Err(no_rot(TrustError::VersionJump {
            expected: state.root_version,
            got: current_root.version,
        }));
    }

    let mut counts = VerificationCounts::default();
    let mut time_floor = state.time_floor;
    let ts_seq_floor = state.timestamp_seq_floor;
    let ts_sha256 = state.timestamp_sha256;
    let mut ts_floor_keys = state.timestamp_floor_keys.clone();
    let mut persisted_root_bytes: &[u8] = &state.root_bytes;
    let mut rotated = false;

    let build_state =
        |version: u64, bytes: &[u8], tf: u64, ts_keys: Option<Vec<String>>| TrustState {
            domain: state.domain.clone(),
            channel: state.channel.clone(),
            root_version: version,
            root_bytes: bytes.to_vec(),
            timestamp_seq_floor: ts_seq_floor,
            timestamp_sha256: ts_sha256,
            timestamp_floor_keys: ts_keys,
            targets_seq_floor: state.targets_seq_floor,
            targets_sha256: state.targets_sha256,
            time_floor: tf,
        };
    macro_rules! fail {
        ($err:expr) => {
            return Err(UpdateError {
                rotated_root: rotated.then(|| {
                    Box::new(build_state(
                        current_root.version,
                        persisted_root_bytes,
                        time_floor,
                        ts_floor_keys,
                    ))
                }),
                error: $err,
            })
        };
    }

    for &next_bytes in root_chain {
        let (next_env, next_root) = match parse_root(next_bytes) {
            Ok(v) => v,
            Err(e) => fail!(e),
        };
        if let Err(e) = check_domain_channel(
            &state.domain,
            &state.channel,
            &next_root.domain,
            &next_root.channel,
        ) {
            fail!(e);
        }
        let Some(expected_version) = current_root.version.checked_add(1) else {
            fail!(TrustError::InvalidPolicy {
                detail: "root version overflow",
            });
        };
        if next_root.version != expected_version {
            fail!(TrustError::VersionJump {
                expected: expected_version,
                got: next_root.version,
            });
        }
        if let Err(e) = check_issued_at("root", next_root.issued_at, now) {
            fail!(e);
        }
        let mut step_checks = 0usize;
        if let Err(e) = verify_threshold(
            "root-prev",
            &current_root.root,
            &next_env,
            verifier,
            policy.max_sig_checks_per_role,
            &mut step_checks,
        ) {
            fail!(e);
        }
        if let Err(e) = verify_threshold(
            "root-next",
            &next_root.root,
            &next_env,
            verifier,
            policy.max_sig_checks_per_role,
            &mut step_checks,
        ) {
            fail!(e);
        }
        counts.root_steps += 1;
        counts.root_sig_checks += step_checks;
        counts.total_sig_checks += step_checks;
        let max_root_checks = 2 * MAX_SIGS_PER_ROLE * counts.root_steps;
        if counts.root_sig_checks > max_root_checks {
            fail!(TrustError::WorkBoundExceeded {
                checks: counts.root_sig_checks,
                max: max_root_checks,
            });
        }
        time_floor = advance_time_floor(time_floor, next_root.issued_at, now);
        // Track every timestamp key ID trusted in the current timestamp epoch
        // without clearing `ts_seq_floor` during `verify_root_chain` itself.
        // Non-disjoint transitions union `next_root.timestamp.keys` into
        // `ts_floor_keys` (overflowing past `4 * MAX_ROLE_KEYS` to fail-closed
        // `None`). Actual epoch reset happens in `verify_release` ONLY when the
        // final root's non-empty timestamp key set is strictly disjoint from
        // `ts_floor_keys` and a valid release verifies, so neither batched nor
        // multi-fetch `{K} -> {K'} -> {K}` chains can launder a burned key `K`.
        if ts_seq_floor > 0 && !next_root.timestamp.keys.is_empty() {
            if let Some(epoch_keys) = ts_floor_keys.as_mut() {
                let overlaps = !epoch_keys.is_empty()
                    && next_root
                        .timestamp
                        .keys
                        .iter()
                        .any(|k| epoch_keys.iter().any(|ek| ek == &k.key_id));
                if overlaps {
                    for k in &next_root.timestamp.keys {
                        if !epoch_keys.iter().any(|ek| ek == &k.key_id) {
                            epoch_keys.push(k.key_id.clone());
                        }
                    }
                    epoch_keys.sort();
                    if epoch_keys.len() > crate::MAX_ROLE_KEYS * 4 {
                        ts_floor_keys = None;
                    }
                }
            }
        }
        current_root = next_root;
        persisted_root_bytes = next_bytes;
        rotated = true;
    }

    if now >= current_root.expires_at {
        fail!(TrustError::RootExpired {
            version: current_root.version,
            expires_at: current_root.expires_at,
            now,
        });
    }

    let next_state = build_state(
        current_root.version,
        persisted_root_bytes,
        time_floor,
        ts_floor_keys,
    );

    Ok(VerifiedRoot {
        next_state,
        root: current_root,
        rotated,
        counts,
    })
}

struct ReleaseParts {
    next_ts_floor: u64,
    next_ts_sha256: Option<[u8; 32]>,
    next_ts_floor_keys: Option<Option<Vec<String>>>,
    time_floor: u64,
    targets: TargetsMetadata,
    targets_sha256: [u8; 32],
    counts: VerificationCounts,
    warnings: Vec<&'static str>,
}

fn verify_release_parts(
    verified_root: &VerifiedRoot,
    now_opt: Option<u64>,
    timestamp_bytes: Option<&[u8]>,
    targets_bytes: &[u8],
    verifier: &dyn Ed25519Verifier,
    policy: VerifierPolicy,
) -> Result<ReleaseParts, TrustError> {
    let now = now_opt.ok_or(TrustError::ClockUnavailable)?;
    let state = &verified_root.next_state;
    let current_root = &verified_root.root;
    if now.saturating_add(CLOCK_SKEW_SECS) < state.time_floor {
        return Err(TrustError::ClockRollback {
            now,
            time_floor: state.time_floor,
        });
    }
    if now >= current_root.expires_at {
        return Err(TrustError::RootExpired {
            version: current_root.version,
            expires_at: current_root.expires_at,
            now,
        });
    }

    let mut counts = verified_root.counts;
    let mut time_floor = state.time_floor;
    let mut next_ts_floor = state.timestamp_seq_floor;
    let mut next_ts_sha256 = state.timestamp_sha256;
    let mut next_ts_floor_keys: Option<Option<Vec<String>>> = None;
    let verified_ts = match current_root.freshness {
        FreshnessPolicy::Automated { max_age_secs } => {
            let ts_bytes = timestamp_bytes.ok_or(TrustError::TimestampRequired)?;
            let (ts_env, ts_meta) = parse_timestamp(ts_bytes)?;
            check_domain_channel(
                &state.domain,
                &state.channel,
                &ts_meta.domain,
                &ts_meta.channel,
            )?;
            check_issued_at("timestamp", ts_meta.issued_at, now)?;
            let span = ts_meta.expires_at.saturating_sub(ts_meta.issued_at);
            if span > max_age_secs {
                return Err(TrustError::ValidityExceedsPolicy {
                    role: "timestamp",
                    span,
                    max: max_age_secs,
                });
            }
            verify_threshold(
                "timestamp",
                &current_root.timestamp,
                &ts_env,
                verifier,
                policy.max_sig_checks_per_role,
                &mut counts.total_sig_checks,
            )?;
            if now >= ts_meta.expires_at {
                return Err(TrustError::TimestampExpired {
                    expires_at: ts_meta.expires_at,
                    now,
                });
            }
            let disjoint_epoch = state.timestamp_seq_floor > 0
                && !current_root.timestamp.keys.is_empty()
                && state
                    .timestamp_floor_keys
                    .as_ref()
                    .is_some_and(|epoch_keys| {
                        !epoch_keys.is_empty()
                            && current_root
                                .timestamp
                                .keys
                                .iter()
                                .all(|k| !epoch_keys.iter().any(|ek| ek == &k.key_id))
                    });
            let effective_ts_floor = if disjoint_epoch {
                0
            } else {
                state.timestamp_seq_floor
            };
            let effective_ts_sha256 = if disjoint_epoch {
                None
            } else {
                state.timestamp_sha256
            };
            if ts_meta.timestamp_seq < effective_ts_floor {
                return Err(TrustError::TimestampRollback {
                    seq: ts_meta.timestamp_seq,
                    floor: effective_ts_floor,
                });
            }
            let ts_sha256 = sha256_bytes(ts_bytes);
            if ts_meta.timestamp_seq == effective_ts_floor {
                if let Some(pinned) = effective_ts_sha256 {
                    if pinned != ts_sha256 {
                        return Err(TrustError::ImmutableConflict {
                            seq: ts_meta.timestamp_seq,
                        });
                    }
                }
            }
            next_ts_floor = ts_meta.timestamp_seq;
            next_ts_sha256 = Some(ts_sha256);
            // Record the union of timestamp key IDs trusted during this epoch,
            // bounded at `4 * MAX_ROLE_KEYS` (overflowing to `None` fails closed
            // against future resets so no burned key can ever be evicted).
            let unknown_legacy_epoch = !disjoint_epoch
                && state.timestamp_seq_floor > 0
                && state.timestamp_floor_keys.is_none();
            if !unknown_legacy_epoch {
                let mut epoch_keys = if disjoint_epoch || state.timestamp_seq_floor == 0 {
                    Vec::with_capacity(current_root.timestamp.keys.len())
                } else {
                    state.timestamp_floor_keys.clone().unwrap_or_default()
                };
                for k in &current_root.timestamp.keys {
                    if !epoch_keys.iter().any(|ek| ek == &k.key_id) {
                        epoch_keys.push(k.key_id.clone());
                    }
                }
                epoch_keys.sort();
                next_ts_floor_keys =
                    Some((epoch_keys.len() <= crate::MAX_ROLE_KEYS * 4).then_some(epoch_keys));
            }
            time_floor = advance_time_floor(time_floor, ts_meta.issued_at, now);
            Some(ts_meta)
        }
        FreshnessPolicy::SignedHead { .. } => None,
    };

    let (targets_env, targets_meta) = parse_targets(targets_bytes)?;
    check_domain_channel(
        &state.domain,
        &state.channel,
        &targets_meta.domain,
        &targets_meta.channel,
    )?;
    check_issued_at("targets", targets_meta.issued_at, now)?;
    verify_threshold(
        "targets",
        &current_root.targets,
        &targets_env,
        verifier,
        policy.max_sig_checks_per_role,
        &mut counts.total_sig_checks,
    )?;

    let targets_span = targets_meta
        .expires_at
        .saturating_sub(targets_meta.issued_at);
    let max_targets_span = match current_root.freshness {
        FreshnessPolicy::Automated { .. } => current_root.max_targets_validity,
        FreshnessPolicy::SignedHead { max_age_secs } => {
            max_age_secs.min(current_root.max_targets_validity)
        }
    };
    if targets_span > max_targets_span {
        return Err(TrustError::ValidityExceedsPolicy {
            role: "targets",
            span: targets_span,
            max: max_targets_span,
        });
    }
    if now >= targets_meta.expires_at {
        return Err(TrustError::TargetsExpired {
            expires_at: targets_meta.expires_at,
            now,
        });
    }

    let targets_sha256 = sha256_bytes(targets_bytes);
    if let Some(ts) = &verified_ts {
        if targets_meta.sequence != ts.targets_sequence {
            return Err(TrustError::TimestampBindingMismatch {
                detail: "timestamp targets_sequence disagrees with targets.sequence",
            });
        }
        if targets_sha256 != ts.targets_sha256 {
            return Err(TrustError::TimestampBindingMismatch {
                detail: "timestamp targets_sha256 disagrees with targets envelope digest",
            });
        }
    }

    if targets_meta.sequence < state.targets_seq_floor {
        return Err(TrustError::TargetsRollback {
            seq: targets_meta.sequence,
            floor: state.targets_seq_floor,
        });
    }
    let initialized = state.targets_seq_floor > 0 || state.targets_sha256 != [0u8; 32];
    if initialized
        && targets_meta.sequence == state.targets_seq_floor
        && (state.targets_sha256 == [0u8; 32] || state.targets_sha256 != targets_sha256)
    {
        return Err(TrustError::ImmutableConflict {
            seq: targets_meta.sequence,
        });
    }

    time_floor = advance_time_floor(time_floor, targets_meta.issued_at, now);

    let mut warnings = Vec::new();
    if matches!(current_root.freshness, FreshnessPolicy::SignedHead { .. })
        && targets_span > DEFAULT_SIGNED_HEAD_MAX_AGE
    {
        warnings.push("signed-head validity exceeds 30-day default window");
    }

    Ok(ReleaseParts {
        next_ts_floor,
        next_ts_sha256,
        next_ts_floor_keys,
        time_floor,
        targets: targets_meta,
        targets_sha256,
        counts,
        warnings,
    })
}

fn finish_release(
    mut next_state: TrustState,
    root: RootMetadata,
    parts: ReleaseParts,
) -> VerifiedOutcome {
    next_state.root_version = root.version;
    next_state.timestamp_seq_floor = parts.next_ts_floor;
    next_state.timestamp_sha256 = parts.next_ts_sha256;
    if let Some(keys) = parts.next_ts_floor_keys {
        next_state.timestamp_floor_keys = keys;
    }
    next_state.targets_seq_floor = parts.targets.sequence;
    next_state.targets_sha256 = parts.targets_sha256;
    next_state.time_floor = parts.time_floor;
    VerifiedOutcome {
        next_state,
        root,
        targets: parts.targets,
        targets_sha256: parts.targets_sha256,
        counts: parts.counts,
        warnings: parts.warnings,
    }
}

/// Stage 2 of LLP 1193 D1: evaluates root-owned freshness (`timestamp` for
/// `Automated`, bounded lifetime for `SignedHead`), targets signatures,
/// timestamp binding, anti-rollback, and equal-sequence conflict detection
/// against an already-verified (and persisted) [`VerifiedRoot`].
pub fn verify_release(
    verified_root: &VerifiedRoot,
    now_opt: Option<u64>,
    timestamp_bytes: Option<&[u8]>,
    targets_bytes: &[u8],
    verifier: &dyn Ed25519Verifier,
    policy: VerifierPolicy,
) -> Result<VerifiedOutcome, TrustError> {
    let parts = verify_release_parts(
        verified_root,
        now_opt,
        timestamp_bytes,
        targets_bytes,
        verifier,
        policy,
    )?;
    Ok(finish_release(
        verified_root.next_state.clone(),
        verified_root.root.clone(),
        parts,
    ))
}

/// Convenience wrapper combining [`verify_root_chain`] and [`verify_release`].
/// If root rotation succeeds and timestamp/targets fail, [`UpdateError::rotated_root`]
/// carries `Some(next_root_state)` so the caller persists the rotated root first.
pub fn verify_update(
    state: &TrustState,
    now_opt: Option<u64>,
    root_chain: &[&[u8]],
    timestamp_bytes: Option<&[u8]>,
    targets_bytes: &[u8],
    verifier: &dyn Ed25519Verifier,
    policy: VerifierPolicy,
) -> Result<VerifiedOutcome, UpdateError> {
    let verified_root = verify_root_chain(state, now_opt, root_chain, verifier, policy)?;
    let parts = match verify_release_parts(
        &verified_root,
        now_opt,
        timestamp_bytes,
        targets_bytes,
        verifier,
        policy,
    ) {
        Ok(parts) => parts,
        Err(error) => {
            return Err(UpdateError {
                rotated_root: verified_root
                    .rotated
                    .then(|| Box::new(verified_root.next_state)),
                error,
            });
        }
    };
    Ok(finish_release(
        verified_root.next_state,
        verified_root.root,
        parts,
    ))
}
