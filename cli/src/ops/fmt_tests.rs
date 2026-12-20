use super::write_atomic_source;

#[test]
fn write_atomic_source_replaces_file_and_leaves_no_temp_files() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("app.contract");
    std::fs::write(&target, "old\n").unwrap();
    write_atomic_source(&target, b"new\n").unwrap();
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "new\n");
    let entries: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .flatten()
        .map(|e| e.file_name())
        .collect();
    assert_eq!(entries.len(), 1);
}

#[cfg(unix)]
#[test]
fn write_atomic_source_follows_a_symlink() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("shared.contract");
    let link = dir.path().join("app.contract");
    std::fs::write(&target, "old\n").unwrap();
    std::os::unix::fs::symlink("shared.contract", &link).unwrap();
    write_atomic_source(&link, b"new\n").unwrap();
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "new\n");
    assert_eq!(
        std::fs::read_link(&link).unwrap(),
        std::path::Path::new("shared.contract")
    );
}
