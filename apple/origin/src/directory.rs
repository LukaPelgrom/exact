//! The native directory, optionally measured at the store boundary.
#[cfg(feature = "startup-probe")]
use crate::probe::MeasuredDirectory as Directory;
#[cfg(all(test, not(feature = "startup-probe")))]
use exact_store_api::Refusal;
#[cfg(test)]
use exact_store_api::StoreDirectory;
use exact_store_file_host::NativeDirectory;
#[cfg(not(feature = "startup-probe"))]
use exact_store_file_host::NativeDirectory as Directory;

pub(super) fn native(
    partition: u128,
    #[cfg(feature = "startup-probe")] probe: std::sync::Arc<crate::probe::Probe>,
) -> Directory {
    let native = NativeDirectory::new(partition, Default::default());
    #[cfg(feature = "startup-probe")]
    let native = Directory(native, probe);
    native
}

#[cfg(test)]
mod tests {
    use super::*;
    use exact_store_api::{Batch, Durability, OpenDecision, Operation, Range, Store, StoreRead};
    use std::panic::{catch_unwind, AssertUnwindSafe};

    fn partition(root: &std::path::Path, name: &str) -> (std::path::PathBuf, super::Directory) {
        let directory = native(
            1,
            #[cfg(feature = "startup-probe")]
            Default::default(),
        );
        (root.canonicalize().unwrap().join(name), directory)
    }

    #[test]
    fn refusing_a_missing_nested_path_creates_no_directories() {
        let temp = tempfile::tempdir().unwrap();
        let (path, directory) = partition(temp.path(), "missing/support/partition");
        let mut calls = 0;
        assert!(directory
            .open_next_when(&path, &mut |store| {
                assert_eq!(store.read(b"row").unwrap(), None);
                calls += 1;
                OpenDecision::Reject
            })
            .unwrap()
            .is_none());
        assert_eq!(calls, 1);
        assert_eq!(std::fs::read_dir(temp.path()).unwrap().count(), 0);
    }

    #[test]
    fn checked_open_forwards_admission_before_claiming_the_epoch() {
        let temp = tempfile::tempdir().unwrap();
        let (path, directory) = partition(temp.path(), "support/partition");

        let mut checked_empty = false;
        let (mut store, epoch) = directory
            .open_next_when(&path, &mut |committed| {
                assert_eq!(committed.read(b"row").unwrap(), None);
                checked_empty = true;
                OpenDecision::Accept
            })
            .unwrap()
            .expect("admit a store under a new parent");
        assert!(checked_empty);
        assert_eq!(epoch, 1);
        let saved = Some(b"saved".to_vec());
        let batch = Batch::new([Operation::Put(b"row".to_vec(), b"saved".to_vec())]).unwrap();
        store.commit(&batch, Durability::Strict).unwrap();
        directory.close(store).unwrap();

        let mut checks = 0;
        let mut check_saved = |committed: &dyn StoreRead| {
            #[cfg(feature = "startup-probe")]
            let calls = directory.1.byte_calls();
            assert_eq!(committed.read(b"row").unwrap(), saved);
            assert_eq!(committed.read_many(&[b"row"]).unwrap(), [saved.clone()]);
            let mut visited = Vec::new();
            committed
                .visit(
                    Range {
                        lo: std::ops::Bound::Unbounded,
                        hi: std::ops::Bound::Unbounded,
                        limit: 1,
                        reverse: false,
                    },
                    &mut |key, value| {
                        visited.push((key.to_vec(), value.to_vec()));
                        false
                    },
                )
                .unwrap();
            assert_eq!(visited, [(b"row".to_vec(), b"saved".to_vec())]);
            #[cfg(feature = "startup-probe")]
            assert_eq!(directory.1.byte_calls() - calls, 3);
            checks += 1;
        };
        assert!(directory
            .open_next_when(&path, &mut |committed| {
                check_saved(committed);
                OpenDecision::Reject
            })
            .unwrap()
            .is_none());

        let aborted = catch_unwind(AssertUnwindSafe(|| {
            let _ = directory.open_next_when(&path, &mut |_| panic!("abort checked open"));
        }))
        .expect_err("admission can unwind");
        assert_eq!(aborted.downcast_ref::<&str>(), Some(&"abort checked open"));

        let (store, epoch) = directory
            .open_next_when(&path, &mut |committed| {
                check_saved(committed);
                OpenDecision::Accept
            })
            .unwrap()
            .expect("admit the existing store");
        assert_eq!(checks, 2);
        assert_eq!(epoch, 2);
        assert_eq!(store.get(b"row").unwrap(), saved);
        directory.close(store).unwrap();
    }
}

#[cfg(all(test, not(feature = "startup-probe")))]
#[test]
fn the_carrier_leaves_ancestor_publication_to_the_store() {
    let root = tempfile::tempdir().unwrap();
    let support = root.path().join("Application Support");
    let path = support.join("Accounts/Origin");
    let directory = native(1);
    assert!(!support.exists());
    let (handle, _) = directory.open_next(&path).unwrap();
    directory.close(handle).unwrap();
    assert!(path.join("selector").is_file());

    let stage = support.join("account.stage");
    let result = directory.open_next(&stage.join("nested/Origin"));
    assert!(
        matches!(result, Err(Refusal::CannotRecover(reason)) if reason.contains("name ends in .stage"))
    );
    assert!(!stage.exists());
}
