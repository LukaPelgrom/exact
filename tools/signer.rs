//! Offline reference signer for app delivery (LLP 1172.014 E5).
use exact_delivery::{host::SignedUpdateMetadata, verify_head, DeliveryBootstrap, Schema};
use exact_trust::*;
use ring::signature::{Ed25519KeyPair, KeyPair};
use std::fs;
use std::io::{Read, Write};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn main() -> Result<()> {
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

fn save(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut file = tempfile::NamedTempFile::new_in(path.parent().unwrap())?;
    file.write_all(bytes)?;
    file.as_file().sync_all()?;
    file.persist_noclobber(path)?;
    Ok(())
}

fn generate(path: &Path) -> Result<Ed25519KeyPair> {
    let bytes = Ed25519KeyPair::generate_pkcs8(&ring::rand::SystemRandom::new())
        .map_err(|_| "key generation failed")?;
    let pair = decode_key(bytes.as_ref())?;
    save(path, bytes.as_ref())?;
    Ok(pair)
}

fn decode_key(bytes: &[u8]) -> Result<Ed25519KeyPair> {
    Ed25519KeyPair::from_pkcs8(bytes).map_err(|_| "invalid Ed25519 PKCS#8 key".into())
}

fn public(key: &Ed25519KeyPair) -> PublicKeyEntry {
    let public_key = key.public_key().as_ref().try_into().unwrap();
    PublicKeyEntry {
        key_id: key_id(&public_key),
        public_key,
    }
}

fn envelope(key: &Ed25519KeyPair, payload: &str) -> String {
    encode_envelope(
        payload,
        &[SignatureEntry {
            key_id: public(key).key_id,
            signature: key.sign(payload.as_bytes()).as_ref().try_into().unwrap(),
        }],
    )
}

fn keys(dir: &Path, config: &Path, now: u64) -> Result<()> {
    let mut config: serde_json::Value = serde_json::from_slice(&fs::read(config)?)?;
    if !config.is_object()
        || config.get("root_text").is_some()
        || config.get("root_version").is_some()
    {
        return Err("supply a fresh bootstrap without root_text or root_version".into());
    }
    config["root_text"] = "".into();
    config["root_version"] = 1.into();
    let mut app: DeliveryBootstrap = serde_json::from_value(config)?;
    let mut directory = fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut directory, 0o700);
    directory.create(dir)?;
    let release = dir.join("release");
    directory.create(&release)?;
    let key = generate(&dir.join("root.pk8"))?;
    let role = |key| RoleKeys {
        threshold: 1,
        keys: vec![public(key)],
    };
    let root = RootMetadata {
        domain: app.domain.clone(),
        channel: app.channel.clone(),
        version: 1,
        issued_at: now,
        expires_at: now + MAX_SIGNED_HEAD_AGE,
        freshness: FreshnessPolicy::Automated {
            max_age_secs: DEFAULT_AUTOMATED_MAX_AGE,
        },
        max_targets_validity: DEFAULT_AUTOMATED_MAX_AGE,
        root: role(&key),
        targets: role(&generate(&release.join("targets.pk8"))?),
        timestamp: role(&generate(&release.join("timestamp.pk8"))?),
    };
    app.root_text = envelope(&key, &serialize_root(&root));
    let bytes = serde_json::to_vec_pretty(&app)?;
    DeliveryBootstrap::parse_and_validate_at(&bytes, now)?;
    save(
        &release.join("sequence"),
        app.targets_seq_floor.to_string().as_bytes(),
    )?;
    save(&dir.join("delivery.json"), &bytes)
}

fn sign(
    dir: &Path,
    bootstrap: &Path,
    path: &Path,
    digest: &str,
    seq: u64,
    commit: &str,
    now: u64,
) -> Result<()> {
    let (app, root) = DeliveryBootstrap::parse_and_validate_at(&fs::read(bootstrap)?, now)?;
    let mut manifest = String::new();
    let limit = exact_delivery::host::METADATA_JSON_LIMIT;
    fs::File::open(path)?
        .take(limit as u64 + 1)
        .read_to_string(&mut manifest)?;
    if manifest.len() > limit || sha256_hex(manifest.as_bytes()) != digest {
        return Err(
            "manifest exceeds the metadata bound or differs from the approved digest".into(),
        );
    }
    let lock = fs::File::open(dir.join("targets.pk8"))?;
    lock.try_lock()?;
    let sequence = dir.join("sequence");
    if seq <= fs::read_to_string(&sequence)?.parse::<u64>()? {
        return Err("choose a sequence above the last signed release".into());
    }
    let expires_at = (now + DEFAULT_AUTOMATED_MAX_AGE).min(root.expires_at);
    let targets = envelope(
        &decode_key(&fs::read(dir.join("targets.pk8"))?)?,
        &serialize_targets(&TargetsMetadata {
            domain: app.domain.clone(),
            channel: app.channel.clone(),
            sequence: seq,
            issued_at: now,
            expires_at,
            target: app.target.clone(),
            commit: commit.into(),
            manifest_sha256: sha256_bytes(manifest.as_bytes()),
            manifest_bytes: manifest.len() as u64,
            core_sha256: None,
            qualification_sha256: None,
        }),
    );
    let timestamp = envelope(
        &decode_key(&fs::read(dir.join("timestamp.pk8"))?)?,
        &serialize_timestamp(&TimestampMetadata {
            domain: app.domain.clone(),
            channel: app.channel.clone(),
            timestamp_seq: seq,
            issued_at: now,
            expires_at,
            targets_sequence: seq,
            targets_sha256: sha256_bytes(targets.as_bytes()),
        }),
    );
    let v = app.schema_version;
    let config = app.into_host_config(
        Default::default(),
        Default::default(),
        Schema {
            min_read: v,
            max_read: v,
            writes: v,
        },
        Default::default(),
    );
    let verified = verify_update(
        &config.bootstrap.into_trust_state(),
        Some(now),
        &[],
        Some(timestamp.as_bytes()),
        targets.as_bytes(),
        &RingEd25519Verifier,
        Default::default(),
    )
    .map_err(|e| e.error)?;
    verify_head(&verified, manifest.as_bytes(), &config.envelope)?;
    let update = serde_json::to_vec(&SignedUpdateMetadata {
        root_chain: vec![],
        timestamp: Some(timestamp),
        targets,
        manifest,
    })?;
    if update.len() > limit {
        return Err("signed metadata exceeds the host limit".into());
    }
    // Reserve the sequence before exposing its signature, even if publication fails.
    let mut next = tempfile::NamedTempFile::new_in(dir)?;
    write!(next, "{seq}")?;
    next.as_file().sync_all()?;
    next.persist(sequence)?;
    save(&path.with_file_name("update.json"), &update)
}

#[cfg(test)]
mod tests {
    use super::*;
    use exact_delivery::host::HostSession;
    use exact_delivery::{encode_hex, PriorTermination};

    #[test]
    fn a_signed_head_stages_in_the_host_and_rejects_mismatched_inputs() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let dir = temp.path().join("private");
        let config = temp.path().join("input.json");
        fs::write(
            &config,
            r#"{"domain":"example.app","channel":"stable","origin":"https://example.com","target":"ios-arm64","runtime_abi":1,"plan_format":7,"schema_version":1}"#,
        )?;
        let now = 10000;
        keys(&dir, &config, now)?;
        assert!(keys(&dir, &config, now).is_err());
        let bootstrap = dir.join("delivery.json");
        let release = dir.join("release");
        let path = temp.path().join("manifest.json");
        let manifest = r#"{"target":"ios-arm64","runtime_abi":1,"plan_format":7,"grants":[],"linked_capabilities":[],"schema":{"min_read":1,"max_read":1,"writes":1},"assets":{}}"#;
        fs::write(&path, manifest)?;
        let digest = encode_hex(sha256_bytes(manifest.as_bytes()));
        let issue = |sha: &str| sign(&release, &bootstrap, &path, sha, 1, "release-1", now);
        assert!(issue("unapproved").is_err());
        let other = temp.path().join("other");
        keys(&other, &config, now)?;
        assert!(sign(
            &release,
            &other.join("delivery.json"),
            &path,
            &digest,
            1,
            "release-1",
            now
        )
        .is_err());
        assert!(!path.with_file_name("update.json").exists());
        fs::remove_file(dir.join("root.pk8"))?;
        issue(&digest)?;
        let update = fs::read(path.with_file_name("update.json"))?;
        let (app, _) = DeliveryBootstrap::parse_and_validate_at(&fs::read(&bootstrap)?, now)?;
        let config = app.into_host_config(
            temp.path().join("store"),
            temp.path().to_owned(),
            Schema {
                min_read: 1,
                max_read: 1,
                writes: 1,
            },
            Default::default(),
        );
        let mut host = HostSession::launch(config, PriorTermination::Unknown)?;
        assert_eq!(host.stage_metadata_json(&update, now)?.0.sequence, 1);
        fs::remove_file(path.with_file_name("update.json"))?;
        assert!(issue(&digest).is_err());
        Ok(())
    }
}
