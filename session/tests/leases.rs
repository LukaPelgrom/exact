//! Machine leases share one registry, and cleanup is limited to the claim's token.
use exact_session_host::lease::{Holder, Registry};
use std::{path::PathBuf, process::Command};

#[derive(Clone, Copy, PartialEq)]
enum Seed {
    Nameless,
    DeadBlocks,
    ForeignCleanup,
}

fn acceptance(seed: Option<Seed>) -> Vec<&'static str> {
    let root = PathBuf::from(format!(
        "/tmp/exact-leases-{}-{}",
        seed.map_or(0, |s| s as u8 + 1),
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&root);
    let registry = Registry::at(root.clone());
    let mut failures = vec![];
    let holder = Holder::current("first", std::path::Path::new("app-a")).unwrap();
    let mut lease = registry.claim("port:1234", holder.clone(), None).unwrap();
    let other = Holder::current("second", std::path::Path::new("app-b")).unwrap();
    let mut refusal = registry
        .claim("port:1234", other.clone(), None)
        .err()
        .unwrap();
    if seed == Some(Seed::Nameless) {
        refusal = "resource busy".into();
    }
    if !(refusal.contains("first")
        && refusal.contains("app-a")
        && refusal.contains("until released"))
    {
        failures.push("contention names holder and wait");
    }
    let mut second = registry
        .claim("simulator:other", other.clone(), None)
        .unwrap();
    lease.release().unwrap();
    if seed == Some(Seed::ForeignCleanup) {
        second.release().unwrap();
    }
    let listed = registry.list().unwrap();
    if listed.len() != 1 || listed[0].resource != "simulator:other" || !listed[0].alive {
        failures.push("cleanup keeps other resource");
    }
    drop(second);
    let mut child = Command::new("sleep").arg("30").spawn().unwrap();
    let mut dead = holder;
    dead.pid = child.id();
    dead.process = exact_session_host::lease::process_identity(dead.pid)
        .unwrap()
        .unwrap();
    let stale = registry.claim("simulator:dead", dead, Some(1000)).unwrap();
    child.kill().unwrap();
    child.wait().unwrap();
    assert!(!registry.list().unwrap()[0].alive);
    let reclaimed = if seed == Some(Seed::DeadBlocks) {
        Err("dead holder still blocks".into())
    } else {
        registry.claim("simulator:dead", other, None)
    };
    match reclaimed {
        Err(_) => failures.push("dead holder reclaimed"),
        Ok(reclaimed) => {
            drop(stale);
            assert_eq!(
                registry.list().unwrap().len(),
                1,
                "old guard removes a reclaimed lease"
            );
            drop(reclaimed);
            assert!(registry.list().unwrap().is_empty());
            println!("lease sample: {}", serde_json::to_string(&listed).unwrap());
            std::fs::remove_dir_all(root).unwrap();
            return failures;
        }
    }
    drop(stale);
    std::fs::remove_dir_all(root).unwrap();
    failures
}

#[test]
fn contention_reclaim_and_own_cleanup() {
    assert_eq!(acceptance(None), Vec::<&str>::new());
}

#[test]
fn seeded_lease_obligations_are_refused() {
    for (seed, expected) in [
        (Seed::Nameless, "contention names holder and wait"),
        (Seed::DeadBlocks, "dead holder reclaimed"),
        (Seed::ForeignCleanup, "cleanup keeps other resource"),
    ] {
        assert_eq!(acceptance(Some(seed)), [expected]);
    }
}

#[test]
fn a_live_holder_keeps_its_lease_from_a_reader_in_another_time_zone() {
    const ROOT: &str = "EXACT_LEASE_READER_ROOT";
    if let Some(root) = std::env::var_os(ROOT) {
        let reader = Holder::current("reader", std::path::Path::new("app-b")).unwrap();
        let registry = Registry::at(root.into());
        let refused = registry
            .claim("simulator:shared", reader, None)
            .err()
            .expect("the reader reclaimed a live holder's lease");
        assert!(refused.contains("held by session owner"), "{refused}");
        assert!(registry.list().unwrap()[0].alive);
        return;
    }
    let root = tempfile::tempdir().unwrap();
    let holder = Holder::current("owner", std::path::Path::new("app-a")).unwrap();
    let _held = Registry::at(root.path().into())
        .claim("simulator:shared", holder, None)
        .unwrap();
    // At least one of the two differs from this process's own time zone.
    for (zone, locale) in [("UTC0", "C"), ("JST-9", "fr_FR.UTF-8")] {
        let read = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "a_live_holder_keeps_its_lease_from_a_reader_in_another_time_zone",
            ])
            .env(ROOT, root.path())
            .env("LC_ALL", locale)
            .env("TZ", zone)
            .output()
            .unwrap();
        assert!(
            read.status.success(),
            "{}{}",
            String::from_utf8_lossy(&read.stdout),
            String::from_utf8_lossy(&read.stderr)
        );
    }
}

#[test]
fn a_local_start_time_from_an_older_lease_cannot_displace_a_live_holder() {
    let root = tempfile::tempdir().unwrap();
    let registry = Registry::at(root.path().into());
    let holder = Holder::current("owner", std::path::Path::new("app")).unwrap();
    let held = registry.claim("port:shared", holder.clone(), None).unwrap();
    let path = std::fs::read_dir(root.path())
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .find(|path| path.extension().is_some_and(|ext| ext == "json"))
        .unwrap();
    let mut legacy = serde_json::to_value(&registry.list().unwrap()[0]).unwrap();
    legacy["token"] = "old-claim".into();
    legacy["holder"]["process"] = "sam. 19 déc. 14:00:00 2026".into();
    std::fs::write(&path, legacy.to_string()).unwrap();
    drop(held);
    assert!(registry.list().unwrap()[0].alive);
    assert!(registry.claim("port:shared", holder.clone(), None).is_err());

    // A process that started after the claim has reused its pid.
    legacy["taken_at_ms"] = 0.into();
    std::fs::write(&path, legacy.to_string()).unwrap();
    assert!(!registry.list().unwrap()[0].alive);
    let next = registry.claim("port:shared", holder, None).unwrap();
    assert!(next.reclaimed);
}

#[test]
fn expiry_is_listed_and_contention_names_the_remaining_wait() {
    let root = PathBuf::from(format!("/tmp/exact-lease-expiry-{}", std::process::id()));
    let registry = Registry::at(root.clone());
    let holder = Holder::current("expiry", std::path::Path::new("app")).unwrap();
    let held = registry
        .claim("port:expiry", holder.clone(), Some(5000))
        .unwrap();
    let listed = registry.list().unwrap();
    assert_eq!(listed[0].expires_at_ms, Some(listed[0].taken_at_ms + 5000));
    let refused = registry.claim("port:expiry", holder, None).err().unwrap();
    assert!(refused.contains("expiry") && refused.contains("ms to expiry"));
    drop(held);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
#[ignore = "real browser lease through the resident binary"]
fn session_outside_the_app_records_its_explicit_app_and_refuses_the_seed() {
    use exact_session::{
        api::{Answer, Op},
        client::Client,
    };
    use std::io::BufRead;
    let root = PathBuf::from(format!("/tmp/ex-lease-app-{}", std::process::id()));
    let app = root.join("app");
    let dir = root.join("session");
    exact_session::copy_app(
        &PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../apps/notes"),
        &app,
    )
    .unwrap();
    let real_app = app.canonicalize().unwrap().display().to_string();
    let exe = std::env::current_exe().unwrap();
    let exe_dir = exe.parent().unwrap();
    let profile = if exe_dir.ends_with("out")
        && exe_dir
            .ancestors()
            .nth(3)
            .is_some_and(|p| p.ends_with("build"))
    {
        exe_dir.ancestors().nth(4).unwrap()
    } else {
        exe_dir.parent().unwrap()
    };
    let binary = profile.join("exact");
    let mut child = Command::new(binary)
        .arg("--session")
        .args([&app, &dir])
        .current_dir(&root)
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut ready = String::new();
    std::io::BufReader::new(child.stdout.take().unwrap())
        .read_line(&mut ready)
        .unwrap();
    assert_eq!(ready.trim(), "ready");
    let opened = Client::connect(&dir).unwrap().call(Op::Host {
        host: "web".into(),
        record: serde_json::json!({"open":"/"}),
    });
    let edited = Client::connect(&dir).unwrap().call(Op::Host {
        host: "web".into(),
        record: serde_json::json!({"set_token":{"name":"note.ink","value":"#B91C1C"}}),
    });
    let listed = Registry::machine().unwrap().list().unwrap();
    let own: Vec<_> = listed
        .into_iter()
        .filter(|l| l.holder.pid == child.id())
        .collect();
    let accepts = |leases: &[exact_session_host::lease::Lease]| {
        !leases.is_empty() && leases.iter().all(|l| l.holder.app == real_app && l.alive)
    };
    let mut seeded = own.clone();
    for lease in &mut seeded {
        lease.holder.app = ".".into();
    }
    let cleaned = exact_session::close(&dir);
    let exited = child.wait().unwrap();
    std::fs::remove_dir_all(root).unwrap();
    assert!(matches!(opened, Ok(Answer::Host(_))), "{opened:?}");
    assert!(matches!(edited, Ok(Answer::Edited { .. })), "{edited:?}");
    assert!(accepts(&own), "{own:?}");
    assert!(
        !accepts(&seeded),
        "the calling directory is refused as the app"
    );
    cleaned.unwrap();
    assert!(exited.success());
}
