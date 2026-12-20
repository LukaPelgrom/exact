use super::*;

fn bounded(counts: &crate::work::Counts) -> bool {
    // C=1, eight changed bytes, U=2; fixed metadata operations do not depend on T.
    counts.file_content_reads <= 1 + 8
        && counts.bytes_hashed <= 8
        && counts.object_id_lookups <= 3
        && counts.git_subprocesses <= 40
        && counts.revision_check_file_visits <= 2
}

#[test]
fn receipt_lookup_work_is_bounded_by_change() {
    let mut readings = Vec::new();
    for size in [32, 512] {
        let repo = receipts::fixture(false);
        for n in 0..size {
            repo.write(&format!("leaf/retained/{n}.txt"), "retained\n");
        }
        repo.commit();
        receipts::all(&repo);
        repo.write("leaf/change.txt", "changed\n");
        receipts::all(&repo);
        let start = Instant::now();
        let verdict = receipts::all(&repo);
        assert_eq!(verdict.cost.units_run, 0);
        let counts = verdict.work_counts;
        println!(
            "retained={size} T={} {counts:?} wall={:?}",
            verdict.checks.as_ref().unwrap().files_checked,
            start.elapsed()
        );
        let legacy = legacy_inventory(repo.directory.path());
        println!("main inventory retained={size}: {legacy:?}");
        assert!(!bounded(&legacy));
        let work = {
            let mut work = crate::work::Work::default();
            work.seed_exhaustive_reads = true;
            std::rc::Rc::new(work)
        };
        let mut options = repo.options();
        options.all = true;
        let seeded =
            crate::gate::gate_with_work(&options, |_, _, _| panic!("a receipt is missing"), work);
        assert!(seeded.passed, "{seeded:?}");
        assert!(!bounded(&seeded.work_counts), "the full-input-read seed must be refused");
        readings.push(counts);
    }
    assert!(readings.iter().all(bounded), "{readings:?}");
    assert_eq!(readings[0], readings[1]);
}

#[test]
#[ignore = "reads the real repository for the comparison with the old inventory"]
fn real_repository_inventory_counts() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf();
    println!("main real inventory: {:?}", legacy_inventory(&root));
}

// The original inventory's read-and-hash path is retained only as the cost oracle.
fn legacy_inventory(root: &std::path::Path) -> crate::work::Counts {
    use std::os::unix::fs::PermissionsExt;
    let files = process::capture(
        root,
        &["git", "ls-files", "-z", "--cached", "--others", "--exclude-standard"],
        &[],
        None,
    )
    .unwrap();
    let mut counts = crate::work::Counts { git_subprocesses: 1, ..Default::default() };
    for name in files.split('\0').filter(|p| !p.is_empty()) {
        let path = root.join(name);
        let Ok(metadata) = fs::symlink_metadata(&path) else { continue };
        if !metadata.is_file() && !metadata.is_symlink() {
            continue;
        }
        let bytes = if metadata.is_symlink() {
            fs::read_link(&path).unwrap().to_str().unwrap().as_bytes().to_vec()
        } else {
            fs::read(&path).unwrap()
        };
        let executable = !metadata.is_symlink() && metadata.permissions().mode() & 0o111 != 0;
        let _fingerprint = crate::tree::digest([
            name.as_bytes(),
            &bytes,
            &[u8::from(executable), u8::from(metadata.is_symlink())],
        ]);
        counts.file_content_reads += 1;
        counts.bytes_hashed += bytes.len() as u64;
        counts.revision_check_file_visits += 1;
    }
    counts
}

#[test]
fn dirty_inputs_never_reuse_a_stale_object_id() {
    use std::os::unix::fs::{symlink, PermissionsExt};
    let repo = receipts::fixture(false);
    repo.write("data/other.txt", "other target\n");
    repo.write("target/source/input.txt", "ignored input\n");
    let table = repo.units_text();
    repo.write_units(&table.replace(
        "paths = [\"data/leaf.txt\"]",
        "paths = [\"data/leaf.txt\", \"target/source/input.txt\"]",
    ));
    symlink("../data/leaf.txt", repo.directory.path().join("leaf/link.txt")).unwrap();
    repo.commit();
    receipts::all(&repo);
    let reread = |label: &str| {
        let verdict = receipts::all(&repo);
        assert_eq!(verdict.cost.units_run, 1, "{label}: {verdict:?}");
        assert_eq!(receipts::all(&repo).cost.units_run, 0, "{label}");
    };
    repo.write("leaf/src/lib.rs", &format!("{PASSING}\n"));
    reread("unstaged bytes");
    repo.command(&["git", "add", "leaf/src/lib.rs"]);
    reread("staged bytes");
    repo.command(&["git", "config", "core.filemode", "false"]);
    fs::set_permissions(
        repo.directory.path().join("leaf/src/lib.rs"),
        fs::Permissions::from_mode(0o755),
    )
    .unwrap();
    reread("executable mode");
    fs::remove_file(repo.directory.path().join("leaf/link.txt")).unwrap();
    symlink("../data/other.txt", repo.directory.path().join("leaf/link.txt")).unwrap();
    reread("symlink target");
    repo.write("target/source/input.txt", "changed ignored input\n");
    reread("declared source under an ignored path");
}

#[test]
fn directory_links_need_a_tracked_descendant_below_the_root() {
    let repo = receipts::fixture(false);
    let root = repo.directory.path().canonicalize().unwrap();
    std::os::unix::fs::symlink("../data", root.join("leaf/inputs")).unwrap();
    crate::tree::inventory(&root, None).unwrap();
    std::os::unix::fs::symlink("..", root.join("leaf/root")).unwrap();
    assert!(crate::tree::inventory(&root, None)
        .is_err_and(|message| message.contains("leaf/root: link target is not a source input")));
}

#[test]
fn lazy_reads_use_immutable_objects_and_duplicate_binary_requests_read_once() {
    let repo = receipts::fixture(false);
    let bytes = b"binary\0\xff\n";
    fs::write(repo.directory.path().join("leaf/input.bin"), bytes).unwrap();
    repo.commit();
    let work = std::rc::Rc::new(crate::work::Work::default());
    let trees = crate::gate::tree_id(repo.directory.path(), None).unwrap();
    let inputs =
        crate::tree::inventory_with(repo.directory.path(), &trees.0, None, work.clone()).unwrap();
    let input = &inputs["leaf/input.bin"];
    repo.write("leaf/input.bin", "replacement bytes\n");
    crate::tree::prefetch([input, input]).unwrap();
    assert_eq!(input.bytes().unwrap(), bytes);
    assert_eq!(work.counts().file_content_reads, 1);
}

#[test]
fn unrelated_control_data_does_not_rescan_retained_rust_inputs() {
    let mut readings = Vec::new();
    for size in [32, 512] {
        let repo = receipts::fixture(false);
        for n in 0..size {
            repo.write(&format!("leaf/retained/{n}.rs"), "// held\n");
        }
        repo.commit();
        receipts::all(&repo);
        repo.write("pieces.toml", "piece=[]");
        let verdict = receipts::all(&repo);
        assert_eq!(verdict.cost.units_run, 0);
        println!("control T={size} {:?}", verdict.work_counts);
        readings.push(verdict.work_counts);
    }
    assert!(readings.iter().all(bounded), "{readings:?}");
    assert_eq!(readings[0], readings[1]);
}

#[test]
fn discovery_cannot_hide_a_lockfile_write_before_the_snapshot() {
    let repo = receipts::fixture(false);
    let manifest = fs::read_to_string(repo.directory.path().join("leaf/Cargo.toml")).unwrap();
    repo.write("leaf/Cargo.toml", &manifest.replace("0.1.0", "0.1.1"));
    let verdict = repo.gate();
    assert!(!verdict.passed, "{verdict:?}");
    assert!(
        verdict
            .failures
            .iter()
            .any(|f| f.reason.contains("Cargo.lock") && f.reason.contains("commit")),
        "{verdict:?}"
    );
    assert_eq!(repo.receipts(), 0);
}

#[test]
fn concurrent_discoveries_leave_the_real_index_and_its_lock_untouched() {
    let repo = Repo::new();
    let root = repo.directory.path();
    repo.write("leaf/edit.txt", "staged\n");
    repo.command(&["git", "add", "leaf/edit.txt"]);
    repo.write("leaf/edit.txt", "working\n");
    let index = root.join(".git/index");
    let before = fs::read(&index).unwrap();
    let lock = index.with_extension("lock");
    fs::write(&lock, "held by another Git operation\n").unwrap();

    let results = std::thread::scope(|scope| {
        let (arrived, ready) = std::sync::mpsc::channel();
        let mut workers = Vec::new();
        for _ in 0..2 {
            let (start, go) = std::sync::mpsc::channel();
            let arrived = arrived.clone();
            let worker = scope.spawn(move || {
                arrived.send(()).unwrap();
                go.recv_timeout(FIXTURE_WAIT).expect("discovery start was not published");
                crate::gate::tree_id(root, Some(Instant::now() + FIXTURE_WAIT))
            });
            workers.push((start, worker));
        }
        for _ in &workers {
            ready.recv_timeout(FIXTURE_WAIT).expect("a discovery worker did not become ready");
        }
        for (start, _) in &workers {
            start.send(()).unwrap();
        }
        workers.into_iter().map(|(_, worker)| worker.join().unwrap()).collect::<Vec<_>>()
    });
    assert!(results.iter().all(Result::is_ok), "{results:?}");
    let (working, staged) = results[0].as_ref().unwrap();
    assert_ne!(working, staged);
    assert_eq!(results[0], results[1]);
    assert_eq!(fs::read(&index).unwrap(), before);
    assert_eq!(fs::read_to_string(&lock).unwrap(), "held by another Git operation\n");
}
