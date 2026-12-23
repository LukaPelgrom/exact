use super::*;

#[test]
fn seeded_directory_in_place_of_image_preserves_previous_app() {
    let dir = tempfile::tempdir().unwrap();
    let stage = tempfile::tempdir_in(dir.path()).unwrap();
    let app = stage.path().join("Sample.app");
    let image = stage.path().join("Sample.dmg");
    fs::create_dir(&app).unwrap();
    fs::write(app.join("version"), b"new").unwrap();
    fs::write(&image, b"image").unwrap();
    let old = dir.path().join("Sample.app");
    fs::create_dir(&old).unwrap();
    fs::write(old.join("version"), b"previous").unwrap();
    fs::create_dir(dir.path().join("Sample.dmg")).unwrap();
    assert!(publish(stage, &[(&app, dir.path()), (&image, dir.path())]).is_err());
    assert_eq!(fs::read(old.join("version")).unwrap(), b"previous");
}

#[test]
fn seeded_unrelated_files_in_pack_directory_are_preserved() {
    let dir = tempfile::tempdir().unwrap();
    let stage = tempfile::tempdir_in(dir.path()).unwrap();
    let old = dir.path().join(super::super::prebuilt::DIRECTORY);
    let new = stage.path().join(super::super::prebuilt::DIRECTORY);
    fs::create_dir(&old).unwrap();
    fs::create_dir(&new).unwrap();
    fs::write(old.join("notes"), b"original").unwrap();
    assert!(publish(stage, &[(&new, dir.path())]).is_err());
    assert_eq!(fs::read(old.join("notes")).unwrap(), b"original");
}

#[cfg(target_os = "macos")]
#[test]
fn exchange_replaces_nonempty_previous_app() {
    let dir = tempfile::tempdir().unwrap();
    let stage = tempfile::tempdir_in(dir.path()).unwrap();
    let old = dir.path().join("Sample.app");
    let new = stage.path().join("Sample.app");
    for (path, version) in [(&old, "previous"), (&new, "new")] {
        fs::create_dir(path).unwrap();
        fs::write(path.join("version"), version).unwrap();
    }
    publish(stage, &[(&new, dir.path())]).unwrap();
    assert_eq!(fs::read(old.join("version")).unwrap(), b"new");
    assert!(!new.exists());
}

#[cfg(target_os = "macos")]
mod signing {
    use super::*;
    use std::os::unix::fs::{MetadataExt, PermissionsExt};

    fn replace(out: &Path, name: &str, external: bool) -> Result<(), BuildError> {
        let stage = tempfile::tempdir_in(out).unwrap();
        let app = stage.path().join(format!("{name}.app"));
        fs::create_dir(&app).unwrap();
        let inputs = signing_input(&app);
        let mut files = vec![(app.as_path(), out)];
        if external {
            let mut packages = exact_apple_tool::build::native_views::local::Packages::default();
            packages.apple_sign_in = true;
            fs::write(&inputs, crate::plist::module_entitlements(&packages))
                .map_err(|e| e.to_string())?;
            files.push((&inputs, out));
        }
        publish(stage, &files)
    }

    #[test]
    fn seeded_unrelated_signing_inputs_do_not_block_an_ordinary_build() {
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path();
        let sidecar = out.join("Hello.entitlements.plist");
        fs::write(&sidecar, "unrelated").unwrap();
        fs::set_permissions(&sidecar, fs::Permissions::from_mode(0)).unwrap();
        replace(out, "Hello", false).unwrap();
        fs::set_permissions(&sidecar, fs::Permissions::from_mode(0o600)).unwrap();
        assert!(
            matches!(replace(out, "Hello", true), Err(BuildError::EntitlementsConflict(path, _)) if path == sidecar)
        );
        assert_eq!(fs::read_to_string(sidecar).unwrap(), "unrelated");
    }

    #[test]
    fn seeded_unused_provider_retires_only_its_previous_signing_inputs() {
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path();
        fs::create_dir(out.join("work")).unwrap();
        let sidecar = out.join("Sample.entitlements.plist");
        replace(out, "Sample", true).unwrap();
        let xml = fs::read_to_string(&sidecar).unwrap();
        replace(out, "Sample", false).unwrap();
        assert!(!sidecar.exists());
        replace(out, "Sample", true).unwrap();
        assert_eq!(fs::read_to_string(&sidecar).unwrap(), xml);

        let receipt = out.join("work/Sample.entitlements.sha");
        let backup = out.join("backup");
        fs::rename(&receipt, &backup).unwrap();
        std::os::unix::fs::symlink(&backup, &receipt).unwrap();
        replace(out, "Sample", false).unwrap();
        assert_eq!(fs::read_to_string(&sidecar).unwrap(), xml);
        fs::rename(&backup, &receipt).unwrap();

        let edited = xml.replace(
            "<key>com.apple.developer.applesignin</key><array><string>Default</string></array>",
            "<key>com.apple.security.app-sandbox</key><true/>",
        );
        assert_ne!(edited, xml);
        fs::write(&sidecar, &edited).unwrap();
        replace(out, "Sample", false).unwrap();
        assert_eq!(fs::read_to_string(&sidecar).unwrap(), edited);
    }

    fn signing_conflict(reason: &str, change: impl FnOnce(&Path, &Path)) {
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path();
        fs::create_dir(out.join("work")).unwrap();
        let plist = out.join("Sample.entitlements.plist");
        let receipt = out.join("work/Sample.entitlements.sha");
        let app = out.join("Sample.app/version");
        replace(out, "Sample", true).unwrap();
        fs::write(&app, "previous").unwrap();
        let generated = fs::read(&plist).unwrap();
        let digest = fs::read(&receipt).unwrap();
        change(&plist, &receipt);
        let saved = fs::read(&plist).unwrap();
        let target = fs::read_link(&receipt).ok();
        let record = || {
            let meta = receipt.symlink_metadata().ok()?;
            Some((
                meta.ino(),
                meta.is_file().then(|| fs::read(&receipt).unwrap()),
            ))
        };
        let before = record();
        let refuse = || {
            let error = replace(out, "Sample", true).unwrap_err();
            assert!(
                matches!(&error, BuildError::EntitlementsConflict(path, _) if path == &plist),
                "{error}"
            );
            assert_eq!(fs::read(&app).unwrap(), b"previous");
            assert_eq!(record(), before);
            let message = error.to_string();
            for detail in [
                "Sample.entitlements.plist",
                reason,
                "Move",
                "regenerate",
                "--out",
            ] {
                assert!(message.contains(detail), "{message}");
            }
        };
        refuse();
        assert_eq!(fs::read(&plist).unwrap(), saved);
        fs::rename(&plist, out.join("saved.plist")).unwrap();
        if let Some((_, None)) = before {
            // A blocked digest must still get a fix after the plist has been moved.
            refuse();
            assert!(!plist.exists());
            fs::rename(&receipt, out.join("saved-entry")).unwrap();
        }
        replace(out, "Sample", true).unwrap();
        assert_eq!(fs::read(plist).unwrap(), generated);
        assert_eq!(fs::read(receipt).unwrap(), digest);
        assert_eq!(fs::read(out.join("saved.plist")).unwrap(), saved);
        if let Some(target) = target {
            assert_eq!(fs::read_link(out.join("saved-entry")).unwrap(), target);
            assert_eq!(fs::read(target).unwrap(), digest);
        }
    }

    #[test]
    fn seeded_signing_conflict_edited_plist() {
        signing_conflict("does not match", |plist, _| {
            fs::write(plist, "edited").unwrap()
        });
    }

    #[test]
    fn seeded_signing_conflict_missing_receipt() {
        signing_conflict("digest record is missing.", |_, receipt| {
            fs::remove_file(receipt).unwrap()
        });
    }

    #[test]
    fn seeded_signing_conflict_corrupt_receipt() {
        signing_conflict("digest record is invalid", |_, receipt| {
            fs::write(receipt, "truncated").unwrap()
        });
    }

    #[test]
    fn seeded_signing_conflict_wrong_digest() {
        signing_conflict("does not match", |_, receipt| {
            fs::write(receipt, "0".repeat(64)).unwrap()
        });
    }

    #[test]
    fn seeded_signing_conflict_receipt_directory() {
        signing_conflict("work/Sample.entitlements.sha", |_, receipt| {
            fs::remove_file(receipt).unwrap();
            fs::create_dir(receipt).unwrap();
        });
    }

    #[test]
    fn seeded_signing_conflict_receipt_symlink() {
        signing_conflict("work/Sample.entitlements.sha", |plist, receipt| {
            let backup = plist.with_file_name("original.sha");
            fs::rename(receipt, &backup).unwrap();
            std::os::unix::fs::symlink(backup, receipt).unwrap();
        });
    }

    #[test]
    fn seeded_long_bundle_names_keep_distinct_signing_inputs() {
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path();
        fs::create_dir(out.join("work")).unwrap();
        let name = "X".repeat(240);
        let other = format!("{name}Y");
        replace(out, &name, false).unwrap();
        replace(out, &name, true).unwrap();
        replace(out, &other, true).unwrap();
        let first = signing_input(&out.join(format!("{name}.app")));
        let second = signing_input(&out.join(format!("{other}.app")));
        assert!(first.is_file() && second.is_file());
        replace(out, &name, false).unwrap();
        assert!(!first.exists() && second.is_file());
        replace(out, &other, false).unwrap();
        assert!(!second.exists());
    }
}

#[cfg(unix)]
#[test]
fn native_layers_share_compilers_but_never_previous_imports() {
    let root = tempfile::tempdir().unwrap();
    let ws = root.path();
    fs::create_dir_all(ws.join("loop/tables")).unwrap();
    fs::write(ws.join("loop/tables/units.toml"), "").unwrap();
    let output = ws.join("first/.exact/dev-macos");
    assert!(native_workspace(ws, &ws.join("custom"), "links").is_none());
    let (core, swift, lock) = native_workspace(ws, &output, "links").unwrap();
    fs::write(core.join("core-links.rs"), "links").unwrap();
    fs::write(swift.join("swift-cache/job"), "object").unwrap();
    let data = ws.join("first/rust-mac-data");
    fs::create_dir_all(&data).unwrap();
    fs::write(data.join("library.rlib"), "first").unwrap();
    std::os::unix::fs::symlink(&data, swift.join("data")).unwrap();
    fs::write(swift.join("Removed.swiftmodule"), "stale").unwrap();
    let (other, imports, _other_guard) =
        native_workspace(ws, &ws.join("parallel/.exact/dev-macos"), "different").unwrap();
    assert_ne!(core, other);
    assert_ne!(swift, imports);
    assert!(swift.join("Removed.swiftmodule").exists());
    drop(lock);
    let (other, next, _guard) =
        native_workspace(ws, &ws.join("second/.exact/dev-macos"), "links").unwrap();
    assert_eq!((core, swift), (other.clone(), next.clone()));
    assert_eq!(fs::read(other.join("core-links.rs")).unwrap(), b"links");
    assert_eq!(fs::read(next.join("swift-cache/job")).unwrap(), b"object");
    assert!(!next.join("Removed.swiftmodule").exists());
    assert!(!next.join("data").is_symlink());
    assert_eq!(fs::read(data.join("library.rlib")).unwrap(), b"first");
}

#[cfg(unix)]
#[test]
fn native_cache_evicts_the_least_recently_used_recipe() {
    use super::super::reuse::core_slot;

    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let visit = |key: &str, slots| {
        let (path, _, guard) = core_slot(root, key, slots).unwrap();
        // A concurrent process launch can keep the lock alive after drop.
        guard.unlock().unwrap();
        path
    };
    let first = visit("first", 2);
    let second = visit("second", 2);
    fs::write(first.join("archive"), "kept").unwrap();
    fs::File::open(second.join(".used"))
        .unwrap()
        .set_modified(std::time::UNIX_EPOCH)
        .unwrap();
    assert_eq!(visit("first", 2), first);
    let third = visit("third", 2);
    assert!(third.is_dir());
    assert!(!second.exists());

    let (_, _, guard) = core_slot(root, "first", 2).unwrap();
    let _inherited = guard.try_clone().unwrap();
    visit("third", 1);
    assert_eq!(fs::read(first.join("archive")).unwrap(), b"kept");
    guard.unlock().unwrap();
    visit("third", 1);
    assert!(!first.exists());
}

#[test]
#[cfg(unix)]
fn different_registries_present_one_swift_cache_path() {
    let root = tempfile::tempdir().unwrap();
    let ws = root.path();
    let output = ws.join("target/dev-macos/apps/shop/host");
    let (_, left, _a) = native_workspace(ws, &output, "left").unwrap();
    let (_, right, _b) = native_workspace(ws, &output, "right").unwrap();
    assert_eq!(
        exact_apple_tool::swift_module_cache(&left),
        exact_apple_tool::swift_module_cache(&right)
    );
}
