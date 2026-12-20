#![cfg(not(target_arch = "wasm32"))]

use exact_game_core::{data, Identity, Player};
use exact_game_drift::{Args, Drift, SEED};
use exact_game_session::{Bindings, Origin, PlayerSettings, Session};

fn bindings(key: &str) -> Bindings {
    let mut bindings = Bindings::new();
    bindings.bind_action(Player(0), "right", key).unwrap();
    bindings
}

fn session() -> Session {
    let mut session = Session::new(1, 0);
    let args = data::encode(&Args::default());
    session
        .make(|| Ok(Origin::of::<Drift>(Identity::default(), args, SEED, |_| {})))
        .unwrap();
    session
}

#[test]
fn settings_round_trip_bindings_and_sorted_last_volumes() {
    let mut settings = PlayerSettings::new(Some(bindings("KeyD")));
    settings.set_volume(9, 250).unwrap();
    settings.set_volume(2, 700).unwrap();
    settings.set_volume(9, 600).unwrap();
    let decoded = PlayerSettings::decode(&settings.encode()).unwrap();
    assert_eq!(
        decoded.bindings().unwrap().to_text(),
        bindings("KeyD").to_text()
    );
    assert_eq!(
        decoded
            .volumes()
            .iter()
            .map(|v| (v.bus, v.level))
            .collect::<Vec<_>>(),
        [(2, 700), (9, 600)]
    );
}

#[test]
fn restored_settings_change_no_world_hash_or_save() {
    let mut plain = session();
    plain.devices(bindings("ArrowRight")).unwrap();
    let (hash, save) = (plain.hash().unwrap(), plain.save().unwrap());
    let mut restored = session();
    let mut settings = PlayerSettings::new(Some(bindings("KeyD")));
    settings.set_volume(0, 375).unwrap();
    restored.restore_settings(settings).unwrap();
    assert_eq!(restored.hash().unwrap(), hash);
    assert_eq!(restored.save().unwrap(), save);
}

#[test]
fn a_rebinding_is_in_the_settings_but_not_the_save() {
    let mut session = session();
    session.devices(bindings("ArrowRight")).unwrap();
    let before = session.save().unwrap();
    session.rebind(bindings("KeyD")).unwrap();
    assert_eq!(
        session.settings().bindings().unwrap().to_text(),
        bindings("KeyD").to_text()
    );
    assert_eq!(session.save().unwrap(), before);
}

#[test]
fn malformed_settings_and_an_out_of_range_volume_are_coded_refusals() {
    let error = PlayerSettings::decode(b"not settings").unwrap_err();
    assert_eq!(error.code(), "E0184");
    let mut settings = PlayerSettings::default();
    assert_eq!(settings.set_volume(7, 1001).unwrap_err().code(), "E0189");
}

fn table(rows: &[(&str, &str)]) -> Bindings {
    let mut table = Bindings::new();
    for (target, key) in rows {
        table.bind_action(Player(0), target, key).unwrap();
    }
    table
}

/// The version 1 layout with a bindings table and no volumes.
fn record(text: &str) -> Vec<u8> {
    let mut bytes = b"EXACT3PS\x01\x01".to_vec();
    bytes.extend((text.len() as u32).to_le_bytes());
    bytes.extend(text.as_bytes());
    bytes.extend(0u32.to_le_bytes());
    bytes
}

#[test]
fn settings_with_nothing_removed_keep_the_version_1_bytes() {
    const PINNED: &[u8] =
        b"EXACT3PS\x01\x01\x15\0\0\0p0 action right KeyD\n\x01\0\0\0\x07\0\0\0\0\0\0\0\xe5\x01";
    let mut settings = PlayerSettings::new(Some(bindings("KeyD")));
    settings.set_volume(7, 485).unwrap();
    assert_eq!(settings.encode(), PINNED);
    assert_eq!(PlayerSettings::decode(PINNED).unwrap(), settings);

    // A rebinding that keeps every target writes the same version.
    let mut session = session();
    session.devices(bindings("ArrowRight")).unwrap();
    session.rebind(bindings("KeyD")).unwrap();
    assert_eq!(
        session.settings().encode(),
        record("p0 action right KeyD\n")
    );
}

#[test]
fn a_rebinding_records_each_target_it_removes_until_it_is_bound_again() {
    let all = table(&[("right", "KeyD"), ("left", "KeyA"), ("gust", "Space")]);
    let mut session = session();
    session.devices(all.clone()).unwrap();
    session.rebind(bindings("KeyD")).unwrap();
    let removed = session.settings();
    let bytes = removed.encode();
    assert_eq!(
        bytes,
        record("p0 action right KeyD\n#unbound p0 gust\n#unbound p0 left\n")
    );
    assert_eq!(PlayerSettings::decode(&bytes).unwrap(), removed);

    // A target stays removed across a rebinding that does not name it.
    let two = table(&[("right", "KeyD"), ("left", "KeyA")]);
    session.rebind(two.clone()).unwrap();
    assert_eq!(
        session.settings().encode(),
        record("p0 action left KeyA\np0 action right KeyD\n#unbound p0 gust\n")
    );
    session.rebind(all.clone()).unwrap();
    assert_eq!(session.settings().encode(), record(&all.to_text()));

    // Stating the table anew forgets what was removed under the old one.
    session.rebind(bindings("KeyD")).unwrap();
    session.devices(two.clone()).unwrap();
    assert_eq!(session.settings().encode(), record(&two.to_text()));
}

/// A host may install the game's stated table before it restores the kept one.
/// The targets only the stated table has were not removed by the player.
#[test]
fn restoring_over_a_stated_table_marks_none_of_its_targets_removed() {
    let stated = table(&[("right", "KeyD"), ("left", "KeyA"), ("gear", "KeyI")]);
    for kept in [
        record("p0 action right KeyD\n"),
        record("p0 action right KeyD\n#unbound p0 left\n"),
    ] {
        let mut hosted = session();
        hosted.devices(stated.clone()).unwrap();
        let settings = PlayerSettings::decode(&kept).unwrap();
        hosted.restore_settings(settings).unwrap();
        assert_eq!(hosted.settings().encode(), kept);

        let mut bare = session();
        let settings = PlayerSettings::decode(&kept).unwrap();
        bare.restore_settings(settings).unwrap();
        assert_eq!(bare.settings().encode(), kept);
    }

    // A host that saved only volumes leaves the stated table in place.
    let mut hosted = session();
    hosted.devices(stated.clone()).unwrap();
    hosted.restore_settings(PlayerSettings::default()).unwrap();
    let bytes = hosted.settings().encode();
    assert_eq!(bytes, record(&stated.to_text()));
    PlayerSettings::decode(&bytes).unwrap();
}

#[test]
fn a_removal_keeps_the_save_readable_by_the_version_1_host() {
    let mut session = session();
    let both = parsed("p0 axis aim GamepadLeftStick\np1 axis aim GamepadLeftStick\n");
    let one = parsed("p1 axis aim GamepadLeftStick\n");
    session.devices(both.clone()).unwrap();
    session.rebind(one.clone()).unwrap();
    let bytes = session.settings().encode();

    // The old host drops the entire save if it cannot read this section.
    assert_eq!(&bytes[..10], b"EXACT3PS\x01\x01");
    let end = 14 + u32::from_le_bytes(bytes[10..14].try_into().unwrap()) as usize;
    let text = std::str::from_utf8(&bytes[14..end]).unwrap();
    assert_eq!(Bindings::parse(text).unwrap(), one);
    assert_eq!(&bytes[end..], &0u32.to_le_bytes());

    let mut settings = PlayerSettings::decode(&bytes).unwrap();
    assert!(settings.add_stated(&both).is_empty());
    assert_eq!(settings.bindings(), Some(&one));
}

#[test]
fn malformed_removals_are_refused() {
    let mut absent = record("#unbound p0 left\n");
    absent[9] = 0;
    let mut version = record("");
    version[8] = 2;
    let mut short = record("#unbound p0 left\n");
    short.pop();
    let mut trailing = record("#unbound p0 left\n");
    trailing.push(0);
    let mut utf8 = record("#unbound p0 x\n");
    let name = utf8.iter().position(|b| *b == b'x').unwrap();
    utf8[name] = 0xff;
    for bytes in [
        absent,
        version,
        short,
        trailing,
        utf8,
        record("#unbound"),
        record("#unbound p256 left\n"),
        record("#unbound p0 left\n#unbound p0 left\n"),
        record("#unbound p1 left\n#unbound p0 right\n"),
        record("p0 action right KeyD\n#unbound p0 right\n"),
        record("#unbound p0 a b\n"),
        record("#unbound p0 bad#name\n"),
        record("#unbound p0 \n"),
    ] {
        let error = PlayerSettings::decode(&bytes).unwrap_err();
        assert_eq!(error.code(), "E0184");
    }
}

fn parsed(text: &str) -> Bindings {
    Bindings::parse(text).unwrap()
}

/// The kept table after it takes what `stated` adds, and each line left out.
fn merged(kept: &str, stated: &str) -> (String, Vec<String>) {
    let mut settings = PlayerSettings::new(Some(parsed(kept)));
    let left = settings.add_stated(&parsed(stated));
    (settings.bindings().unwrap().to_text(), left)
}

#[test]
fn a_new_stated_target_takes_each_control_the_kept_table_leaves_free() {
    let kept = "p0 action walk KeyB\np0 action right KeyD\np1 action right KeyD\n";
    // `walk` moved to KeyW in the stated table; the kept `walk` stays on KeyB.
    let stated = "p0 action walk KeyW\np0 action right KeyD\np1 action right KeyD\n\
        p0 action gear KeyI\np0 action gear KeyG\n\
        p0 action journal KeyB\np0 action journal Tab\n\
        p1 action journal KeyB\np2 action right KeyD\np2 action gear KeyI\n";
    let adds = "p0 action gear KeyI\np0 action gear KeyG\np0 action journal Tab\n\
        p1 action journal KeyB\np2 action right KeyD\np2 action gear KeyI\n";
    let (table, left) = merged(kept, stated);
    assert_eq!(table, parsed(&format!("{kept}{adds}")).to_text());
    assert_eq!(
        left,
        ["p0 `journal` is not bound to `KeyB`: the kept bindings give `KeyB` to `walk`; fix: rebind `walk` to free `KeyB`, or state `journal` on another control"]
    );

    // The merged table has every stated target, so a second merge changes nothing.
    assert_eq!(merged(&table, stated), (table.clone(), vec![]));

    // With no kept table every stated row is new.
    let mut settings = PlayerSettings::default();
    assert!(settings.add_stated(&parsed(stated)).is_empty());
    assert_eq!(settings.bindings(), Some(&parsed(stated)));
}

#[test]
fn an_axis_is_added_whole_or_left_out_and_a_changed_kind_adds_nothing() {
    let kept = "p0 action jump KeyW\np0 action aim KeyQ\np0 axis look PointerMotion\n";
    let stated = "p0 composite move KeyW KeyS KeyA KeyD\n\
        p0 axis move GamepadLeftStick dead_zone=0.2\n\
        p0 composite pan ArrowUp ArrowDown ArrowLeft ArrowRight scale=2\n\
        p0 axis zoom WheelTravel scale=0.5\n\
        p0 axis aim GamepadRightStick\n\
        p0 action look KeyL\np0 action look KeyK\n";
    let adds = "p0 axis move GamepadLeftStick dead_zone=0.2\n\
        p0 composite pan ArrowUp ArrowDown ArrowLeft ArrowRight scale=2\n\
        p0 axis zoom WheelTravel scale=0.5\n";
    let (table, left) = merged(kept, stated);
    assert_eq!(table, parsed(&format!("{kept}{adds}")).to_text());
    assert_eq!(
        left,
        [
            "p0 `look` is stated as an action and kept as an axis, so it is not added; fix: state it under a new name",
            "p0 `aim` is stated as an axis and kept as an action, so it is not added; fix: state it under a new name",
            "p0 `move` is not bound to `KeyW/KeyS/KeyA/KeyD`: the kept bindings give `KeyW` to `jump`; fix: rebind `jump` to free `KeyW`, or state `move` on another control",
        ]
    );
}

#[test]
fn a_removed_target_stays_out_and_a_target_left_out_whole_is_tried_again() {
    let stated = "p0 action right KeyD\np0 action gust Space\np0 action gear KeyI\n";
    let removed = record("p0 action right KeyD\n#unbound p0 gust\n");
    let mut settings = PlayerSettings::decode(&removed).unwrap();
    assert!(settings.add_stated(&parsed(stated)).is_empty());
    assert_eq!(
        settings.encode(),
        record("p0 action right KeyD\np0 action gear KeyI\n#unbound p0 gust\n")
    );

    // `map` got no control, so it is new again once the player frees KeyB.
    // `journal` got Tab, so it is a kept target and its rows stay as they are.
    let stated = "p0 action map KeyB\np0 action journal KeyN\np0 action journal Tab\n";
    let (table, left) = merged("p0 action walk KeyB\np0 action run KeyN\n", stated);
    let journal = "p0 action journal Tab\n";
    assert_eq!(
        table,
        parsed(&format!(
            "p0 action walk KeyB\np0 action run KeyN\n{journal}"
        ))
        .to_text()
    );
    assert_eq!(
        left,
        [
            "p0 `map` is not bound to `KeyB`: the kept bindings give `KeyB` to `walk`; fix: rebind `walk` to free `KeyB`, or state `map` on another control",
            "p0 `journal` is not bound to `KeyN`: the kept bindings give `KeyN` to `run`; fix: rebind `run` to free `KeyN`, or state `journal` on another control",
        ]
    );
    let freed = format!("p0 action walk KeyW\np0 action run KeyR\n{journal}");
    let (table, left) = merged(&freed, stated);
    assert_eq!(
        table,
        parsed(&format!("{freed}p0 action map KeyB\n")).to_text()
    );
    assert!(left.is_empty(), "{left:?}");
}
