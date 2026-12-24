#[cfg(debug_assertions)]
use exact_game_durable::Step;
use exact_game_durable::Store;
#[cfg(debug_assertions)]
use exact_game_native::DirectorySeed;
use exact_game_native::DirectoryStore;
use std::path::{Path, PathBuf};
#[cfg(debug_assertions)]
use std::sync::mpsc;

struct Directory(PathBuf);

impl Directory {
    fn new(label: &str) -> Self {
        let path =
            std::env::temp_dir().join(format!("exact-game-durable-{}-{label}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }

    #[cfg(debug_assertions)]
    fn temporaries(&self) -> usize {
        std::fs::read_dir(self.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .filter(|name| name.to_string_lossy().starts_with(".exact-tmp-"))
            .count()
    }
}

impl Drop for Directory {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_save_and_settings_survive_a_new_store_instance() {
    let dir = Directory::new("reopen");
    {
        let mut store = DirectoryStore::open(dir.path()).unwrap();
        store.put("save", b"whole save bytes").unwrap();
        store.put("settings", b"bindings\nvolume 700\n").unwrap();
    }
    let store = DirectoryStore::open(dir.path()).unwrap();
    assert_eq!(
        store.get("save").unwrap(),
        Some(b"whole save bytes".to_vec())
    );
    assert_eq!(
        store.get("settings").unwrap(),
        Some(b"bindings\nvolume 700\n".to_vec())
    );
    assert_eq!(store.names().unwrap(), ["save", "settings"]);
}

#[test]
fn opening_removes_a_leftover_temporary() {
    let dir = Directory::new("cleanup");
    let temporary = dir.path().join(".exact-tmp-1-9");
    std::fs::write(&temporary, b"unfinished").unwrap();
    let store = DirectoryStore::open(dir.path()).unwrap();
    assert!(!temporary.exists());
    assert!(store.names().unwrap().is_empty());
}

#[test]
fn logical_names_are_encoded_outside_the_temporary_namespace() {
    let dir = Directory::new("names");
    let mut store = DirectoryStore::open(dir.path()).unwrap();
    assert!(store.put(".exact-tmp-save", b"hidden").is_err());
    store.put("Slot", b"upper").unwrap();
    store.put("slot", b"lower").unwrap();
    assert_eq!(store.get("Slot").unwrap(), Some(b"upper".to_vec()));
    assert_eq!(store.get("slot").unwrap(), Some(b"lower".to_vec()));
    assert_eq!(store.names().unwrap(), ["Slot", "slot"]);
    let files: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    assert!(
        files
            .iter()
            .filter(|name| name.starts_with("blob-"))
            .count()
            == 2
    );
}

#[test]
fn two_open_stores_replace_with_whole_blobs_and_the_last_put_wins() {
    let dir = Directory::new("two");
    let (mut first, mut second) = (
        DirectoryStore::open(dir.path()).unwrap(),
        DirectoryStore::open(dir.path()).unwrap(),
    );
    first.put("save", &[1; 4096]).unwrap();
    second.put("save", &[2; 8192]).unwrap();
    assert_eq!(first.get("save").unwrap(), Some(vec![2; 8192]));
    first.put("save", &[3; 17]).unwrap();
    assert_eq!(second.get("save").unwrap(), Some(vec![3; 17]));
}

#[cfg(debug_assertions)]
#[test]
fn cleanup_and_put_are_serialized_by_the_directory_lock() {
    let dir = Directory::new("serialized");
    let path = dir.path().to_owned();
    let (at_temp, reached_temp) = mpsc::sync_channel(0);
    let (continue_first, continue_at) = mpsc::sync_channel(0);
    let first = std::thread::spawn(move || {
        let mut store = DirectoryStore::open(&path).unwrap();
        store
            .put_through("save", b"first", |step| {
                if step == Step::FileFlush {
                    at_temp.send(()).unwrap();
                    continue_at.recv().unwrap();
                }
            })
            .unwrap();
    });
    reached_temp.recv().unwrap();
    let path = dir.path().to_owned();
    let (at_lock, reached_lock) = mpsc::sync_channel(0);
    let (did_open, opened) = mpsc::sync_channel(0);
    let second = std::thread::spawn(move || {
        let mut store = DirectoryStore::open_through(&path, || at_lock.send(()).unwrap()).unwrap();
        did_open.send(()).unwrap();
        store.put("save", b"second").unwrap();
    });
    reached_lock.recv().unwrap();
    assert!(matches!(opened.try_recv(), Err(mpsc::TryRecvError::Empty)));
    continue_first.send(()).unwrap();
    first.join().unwrap();
    opened.recv().unwrap();
    second.join().unwrap();
    assert_eq!(
        DirectoryStore::open(dir.path())
            .unwrap()
            .get("save")
            .unwrap(),
        Some(b"second".to_vec())
    );
}

#[cfg(debug_assertions)]
#[test]
fn seeded_cleanup_without_the_lock_is_refused() {
    let dir = Directory::new("cleanup-seed");
    let temporary = dir
        .path()
        .join(format!(".exact-tmp-{}-0", std::process::id()));
    std::fs::write(&temporary, b"live").unwrap();
    let _store = DirectoryStore::open_seeded(dir.path(), DirectorySeed::CleanupUnlocked).unwrap();
    assert!(
        !temporary.exists(),
        "the seed did not remove a live put's temporary"
    );
}

#[cfg(debug_assertions)]
#[test]
fn real_directory_writes_stop_at_each_crash_point_and_refuse_both_seeds() {
    const OLD: &[u8] = b"old whole blob";
    const NEW: &[u8] = b"new replacement bytes";
    for (step, expected, temporaries) in [
        (Step::TemporaryWrite, OLD, 0),
        (Step::FileFlush, OLD, 1),
        (Step::Rename, OLD, 1),
        (Step::DirectoryFlush, NEW, 0),
    ] {
        let dir = Directory::new(&format!("crash-{step:?}"));
        DirectoryStore::open(dir.path())
            .unwrap()
            .put("save", OLD)
            .unwrap();
        let mut stopped = DirectoryStore::open(dir.path()).unwrap().stopping(step);
        assert_eq!(
            stopped.put("save", NEW),
            Err(exact_game_durable::Refusal::Fault),
            "{step:?}"
        );
        assert_eq!(dir.temporaries(), temporaries, "{step:?}");
        assert_eq!(
            DirectoryStore::open(dir.path())
                .unwrap()
                .get("save")
                .unwrap(),
            Some(expected.to_vec()),
            "{step:?}"
        );
    }
    for seed in [DirectorySeed::WriteInPlace, DirectorySeed::DoneAtWrite] {
        let dir = Directory::new(&format!("seed-{seed:?}"));
        DirectoryStore::open(dir.path())
            .unwrap()
            .put("save", OLD)
            .unwrap();
        let mut stopped = DirectoryStore::open(dir.path())
            .unwrap()
            .seeded(seed)
            .stopping(Step::FileFlush);
        let result = stopped.put("save", NEW);
        let read = DirectoryStore::open(dir.path())
            .unwrap()
            .get("save")
            .unwrap();
        let refused = match seed {
            DirectorySeed::WriteInPlace => {
                result.is_err() && read != Some(OLD.to_vec()) && read != Some(NEW.to_vec())
            }
            DirectorySeed::DoneAtWrite => result.is_ok() && read == Some(OLD.to_vec()),
            _ => unreachable!(),
        };
        assert!(
            refused,
            "the seed made no result for the check to refuse: {seed:?}: {result:?}, {read:?}"
        );
    }
}

#[cfg(debug_assertions)]
#[test]
fn a_full_disk_before_rename_reports_the_blob_size_and_after_rename_is_committed() {
    let dir = Directory::new("quota");
    for step in [Step::TemporaryWrite, Step::FileFlush, Step::Rename] {
        let mut store =
            DirectoryStore::open_seeded(dir.path(), DirectorySeed::FullAt(step)).unwrap();
        assert_eq!(
            store.put("save", &[0; 8193]),
            Err(exact_game_durable::Refusal::Quota { size: 8193 }),
            "{step:?}"
        );
        assert_eq!(dir.temporaries(), 0, "{step:?}");
    }
    let mut store =
        DirectoryStore::open_seeded(dir.path(), DirectorySeed::FullAt(Step::DirectoryFlush))
            .unwrap();
    store.put("save", &[0; 8193]).unwrap();
    assert_eq!(store.get("save").unwrap(), Some(vec![0; 8193]));
}

#[cfg(debug_assertions)]
#[test]
fn created_directory_and_absent_drop_cross_their_directory_barriers() {
    let root = Directory::new("barriers");
    let made = root.path().join("made");
    let mut store = DirectoryStore::open(&made).unwrap();
    assert!(store.steps().contains(&Step::ParentDirectoryFlush));
    store.take_steps();
    store.drop("already-gone").unwrap();
    assert!(store.steps().contains(&Step::DirectoryFlush));

    let skipped = root.path().join("skipped");
    let store = DirectoryStore::open_seeded(&skipped, DirectorySeed::SkipParentFlush).unwrap();
    assert!(
        !store.steps().contains(&Step::ParentDirectoryFlush),
        "the parent barrier seed did not skip its barrier"
    );
    let mut store =
        DirectoryStore::open_seeded(&made, DirectorySeed::SkipMissingDropFlush).unwrap();
    store.take_steps();
    store.drop("already-gone").unwrap();
    assert!(
        !store.steps().contains(&Step::DirectoryFlush),
        "the absent-drop barrier seed did not skip its barrier"
    );
}

#[cfg(debug_assertions)]
fn retry_after_parent_flush_failure(seed: Option<DirectorySeed>) -> Result<(), String> {
    let label = match seed {
        Some(_) => "retry-parent-flush-seeded",
        None => "retry-parent-flush",
    };
    let root = Directory::new(label);
    let made = root.path().join("a/b/saves");
    assert_eq!(
        DirectoryStore::open_seeded(&made, DirectorySeed::ParentFlushFailsOnce).err(),
        Some(exact_game_durable::Refusal::Fault)
    );
    let mut store = match seed {
        Some(seed) => DirectoryStore::open_seeded(&made, seed),
        None => DirectoryStore::open(&made),
    }
    .map_err(|e| e.to_string())?;
    let barriers = store
        .steps()
        .iter()
        .filter(|step| **step == Step::ParentDirectoryFlush)
        .count();
    if barriers < 3 {
        return Err(format!(
            "retry crossed {barriers} of 3 ancestor link barriers"
        ));
    }
    store.put("save", b"whole").map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(debug_assertions)]
#[test]
fn a_retry_crosses_created_directory_barriers_before_put_succeeds() {
    retry_after_parent_flush_failure(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_retry_that_skips_parent_flushes_is_refused() {
    let error = retry_after_parent_flush_failure(Some(DirectorySeed::SkipParentFlush))
        .expect_err("the seeded retry was not refused");
    assert!(error.contains("ancestor link barriers"), "{error}");
}

#[test]
fn drop_is_durable_and_invalid_names_touch_nothing() {
    let dir = Directory::new("drop");
    let mut store = DirectoryStore::open(dir.path()).unwrap();
    store.put("settings", b"kept").unwrap();
    assert!(store.put("../settings", b"lost").is_err());
    store.drop("settings").unwrap();
    let reopened = DirectoryStore::open(dir.path()).unwrap();
    assert_eq!(reopened.get("settings").unwrap(), None);
}
