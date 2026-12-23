use super::*;
use std::fs;

#[test]
fn seeded_signing_inventory_allows_only_sibling_frameworks() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let framework = root.join("Frameworks/Kit.framework");
    fs::create_dir_all(&framework).unwrap();
    let app = root.join("App");
    fs::write(&app, "binary").unwrap();
    let check = || {
        unsigned_bundle(root, "App", &nested_code(root).unwrap(), |path, code| {
            (fs::read(path).unwrap() == b"binary") == code
        })
        .is_ok()
    };
    assert!(!check());
    fs::write(framework.join("Kit"), "binary").unwrap();
    fs::write(framework.join("Info.plist"), "metadata").unwrap();
    assert!(check());
    for name in [
        "_CodeSignature",
        "Embedded.mobileprovision",
        "Other.app",
        "Widget.appex",
        "Service.xpc",
        "Other.dylib",
        "Kit.framework",
    ] {
        let seed = framework.join(name);
        fs::create_dir(&seed).unwrap();
        assert!(!check(), "{name}");
        fs::remove_dir(seed).unwrap();
    }
    let disguised = root.join("image.png");
    fs::copy(&app, &disguised).unwrap();
    assert!(!check());
    #[cfg(unix)]
    {
        fs::remove_file(&disguised).unwrap();
        std::os::unix::fs::symlink(framework.join("Info.plist"), disguised).unwrap();
        assert!(!check());
    }
}

#[test]
fn seeded_device_template_has_no_framework_inventory() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    fs::write(root.join("Hello"), "binary").unwrap();
    let check = || unsigned_bundle(root, "Hello", &[], |_, _| true);
    let dir = root.join("Frameworks");
    fs::create_dir(&dir).unwrap();
    check().unwrap();
    for file in [
        "note.txt",
        ".DS_Store",
        "Kit",
        "Art.bundle/icon.png",
        "Kit.framework/Kit",
    ] {
        let path = dir.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "").unwrap();
        let entry = dir.join(file.split('/').next().unwrap());
        let relative = entry.strip_prefix(root).unwrap().display().to_string();
        assert!(
            check().unwrap_err().to_string().contains(&relative),
            "{file}"
        );
        fs::remove_dir_all(&dir).unwrap();
    }
    fs::create_dir_all(dir.join("Art.bundle")).unwrap();
    assert!(check().unwrap_err().to_string().contains("Art.bundle"));
    fs::remove_dir_all(&dir).unwrap();
    fs::write(dir, "").unwrap();
    assert!(check().unwrap_err().to_string().contains("Frameworks"));
}
