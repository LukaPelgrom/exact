use super::*;

#[test]
fn seeded_rich_declines_an_entire_invalid_collection() {
    let photos = super::super::tests::catalogue();
    let pair = "assets%2Fa.png\nassets%2Fb%20%26%20c.png\n";
    for name in [
        "",
        "%2Ehidden",
        "..%2Fout",
        "a%5Cb",
        "n%0A",
        "bad%00",
        "bad%3A",
        "%",
        "  ",
    ] {
        assert!(
            Collection::read(pair, &format!("Valid\n{name}\n"), &photos).is_none(),
            "{name}"
        );
    }
    assert!(Collection::read("assets%2Fa.png\nassets%2Fgone.png\n", "A\nB\n", &photos).is_none());
    assert!(Collection::read(pair, "Only\n", &photos).is_none());
    assert!(Collection::read(pair, "A\nB", &photos).is_none());
    assert!(Collection::read("", "", &photos).is_none());
    assert!(filename("a.png", &"e".repeat(252)).is_none());
    assert_eq!(filename("a.jpeg", "山.JPG").as_deref(), Some("山.JPG"));
}

#[test]
fn seeded_rich_stages_once_and_keeps_active_files_during_reclamation() {
    let root = tempfile::tempdir().unwrap();
    let cache = root.path().join("cache");
    let photos = super::super::tests::catalogue();
    let album = Collection::read(
        "assets%2Fa.png\nassets%2Fb%20%26%20c.png\n",
        "Trip\nTrip\n",
        &photos,
    )
    .unwrap();
    assert!(!cache.exists());
    let paths = std::thread::scope(|scope| {
        let second = scope.spawn(|| album.paths_in(&cache).unwrap());
        let first = album.paths_in(&cache).unwrap();
        assert_eq!(first, second.join().unwrap());
        first
    });
    assert_ne!(paths[0], paths[1]);
    assert_eq!(paths[0].file_name(), paths[1].file_name());
    assert_eq!(
        fs::read(&paths[0]).unwrap(),
        &*photos.get("assets/a.png").unwrap()
    );
    let dir = paths[0].parent().unwrap().parent().unwrap();
    File::open(dir)
        .unwrap()
        .set_modified(std::time::UNIX_EPOCH)
        .unwrap();
    assert!(room(&cache, 256 * MIB).is_err());
    assert!(dir.is_dir());
    drop(album);
    assert!(paths[1].is_file());
    assert!(room(&cache, 256 * MIB).is_ok());
    assert!(!dir.exists());
    let invalid = Collection {
        items: vec![
            Item {
                name: "ok.png".into(),
                bytes: Arc::from(&b"A"[..]),
            },
            Item {
                name: "missing/path".into(),
                bytes: Arc::from(&b"B"[..]),
            },
        ],
        total: 2,
        published: OnceLock::new(),
    };
    assert!(invalid.paths_in(&cache).is_err());
    assert_eq!(fs::read_dir(&cache).unwrap().count(), 0);
}
