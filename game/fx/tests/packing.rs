use exact_game_core::math::Pose;
use exact_game_fx::*;

fn bytes(records: Vec<[u8; 48]>) -> Vec<u8> {
    records.into_iter().flatten().collect()
}
fn word(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap())
}
fn check_packing(raw: &[u8], logical: &[[u8; 64]]) {
    assert_eq!(
        raw.len(),
        (logical.len() * 64).div_ceil(48) * 48,
        "packed record length"
    );
    for (actual, expected) in raw.as_chunks::<64>().0.iter().zip(logical) {
        assert_eq!(actual, expected);
    }
    assert!(
        raw[logical.len() * 64..].iter().all(|b| *b == 0),
        "zero tail padding"
    );
}
#[test]
fn ring_payload_has_one_base_and_tick_tagged_valid_slots() {
    let mut ring = Ring::new(36);
    assert_eq!(ring.capacity(), 64);
    check_packing(&bytes(ring.payload()), &[[0; 64]; 65]);
    for t in 0..=140 {
        ring.sample(
            Tick(t),
            Tick(t.saturating_sub(1)),
            Pose::IDENTITY,
            t as u32,
            false,
        );
        if t == 0 {
            assert_eq!(
                word(&bytes(ring.payload()), 60) & 4,
                4,
                "tick zero is a valid base"
            );
        }
    }
    let raw = bytes(ring.payload());
    let mut expected = vec![[0; 64]; 65];
    for t in 77..=140 {
        expected[1 + t as usize % 64] = ring.entry(Tick(t)).unwrap().payload();
    }
    check_packing(&raw, &expected);
    assert_eq!(raw.len(), 4176);
    assert_eq!(word(&raw, 60) & 4, 0, "expired base is invalid");
    ring.restore(Some(Tick(130)));
    for entry in bytes(ring.payload())
        .as_chunks::<64>()
        .0
        .iter()
        .skip(1)
        .take(64)
    {
        if word(entry, 60) & 4 != 0 {
            assert!(word(entry, 0) <= 130);
        }
    }
}
#[test]
fn entry_changes_preserve_the_neighbours_in_shared_records() {
    let mut ring = Ring::new(6);
    for t in 0..3 {
        ring.sample(Tick(t), Tick(t), Pose::IDENTITY, t as u32, false);
    }
    let before = bytes(ring.payload());
    ring.sample(Tick(1), Tick(1), Pose::IDENTITY, 123, false);
    let after = bytes(ring.payload());
    assert_eq!(&before[..128], &after[..128]);
    assert_ne!(&before[128..192], &after[128..192]);
    assert_eq!(&before[192..], &after[192..]);
}
#[test]
fn trail_declaration_and_points_use_the_same_record_packing() {
    let declaration = Trail::of(Id(7)).payload();
    assert_eq!(declaration.len(), 48);
    assert_eq!(word(&declaration, 0), 7);
    assert!(declaration[12..].iter().all(|b| *b == 0));
    let mut trail = TrailPoints::new(TrailEffect::points(3).life(6));
    for t in 0..=4 {
        trail.sample(Tick(t), Pose::IDENTITY, true);
    }
    let expected: Vec<_> = trail
        .base()
        .into_iter()
        .chain(trail.points())
        .map(Entry::payload)
        .collect();
    check_packing(&bytes(trail.payload()), &expected);
}
#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "packed record length")]
fn seeded_unpacked_entries_are_refused() {
    check_packing(&[0; 64], &[[0; 64]]);
}
#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "zero tail padding")]
fn seeded_nonzero_tail_is_refused() {
    let mut raw = [0; 96];
    raw[95] = 1;
    check_packing(&raw, &[[0; 64]]);
}
