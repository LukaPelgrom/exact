//! A paged map's identity is its whole layout, its key's and value's with it (LLP
//! 1183 D4), so maps of different types register in one game. Every map is still
//! written under the one id it always had, so a save made before loads to the
//! same world and the same hash, its bytes as a save made now writes them.
//!
//! `fixtures/paged-map-before.save.hex` is a save of `One` after five ticks,
//! written before; its hash was `0xb6e64ed2e0b9385c`.

use exact_game_core::data::fnv1a;
use exact_game_core::*;

/// A value a map holds that is a record.
#[derive(Clone, Copy, Debug, PartialEq, Data)]
pub struct Mark {
    pub weight: u32,
}

#[derive(Clone, Data)]
struct Map {
    values: PagedMap<i32, u32>,
}

components! { resources: [Map], }

mod second {
    use super::*;

    #[derive(Clone, Data)]
    pub struct Marks {
        pub marks: PagedMap<[i32; 2], Mark>,
    }

    components! { resources: [Marks], }
}
use second::Marks;

impl PagedResource for Map {
    fn paged_difference(&self, other: &Self) -> Option<PagedDifference> {
        self.values.first_difference(&other.values, vec![0])
    }
    fn paged_hash(&self, cached: bool) -> u64 {
        self.values.digest(cached)
    }
}

impl PagedResource for Marks {
    fn paged_difference(&self, other: &Self) -> Option<PagedDifference> {
        self.marks.first_difference(&other.marks, vec![0])
    }
    fn paged_hash(&self, cached: bool) -> u64 {
        self.marks.digest(cached)
    }
}

/// The game the kept save was written by: one map.
struct One;

impl Game for One {
    type Args = ();
    fn registration() -> Registration {
        Registration::new().list(list()).paged::<Map>()
    }
    fn setup(w: &mut World, _: &()) {
        let mut values = PagedMap::new();
        for key in -300..900 {
            values.insert(key, (key * 7) as u32);
        }
        w.insert_resource(Map { values });
    }
    fn tick(w: &mut World, _: &Input, _: &()) {
        let at = w.tick().0 as i32;
        w.resource_mut::<Map>().values.insert(1000 + at, 1);
    }
}

/// Two maps of different types.
struct Two;

impl Game for Two {
    type Args = ();
    fn registration() -> Registration {
        One::registration().list(second::list()).paged::<Marks>()
    }
    fn setup(w: &mut World, _: &()) {
        One::setup(w, &());
        let mut marks = PagedMap::new();
        for i in 0..600 {
            marks.insert([i % 30, i / 30], Mark { weight: i as u32 });
        }
        w.insert_resource(Marks { marks });
    }
    fn tick(w: &mut World, input: &Input, _: &()) {
        One::tick(w, input, &());
    }
}

fn kept() -> Vec<u8> {
    let text = include_str!("fixtures/paged-map-before.save.hex");
    let digits: Vec<u8> = text.bytes().filter(u8::is_ascii_hexdigit).collect();
    let hex = |b: &[u8; 2]| u8::from_str_radix(std::str::from_utf8(b).unwrap(), 16).unwrap();
    digits.as_chunks::<2>().0.iter().map(hex).collect()
}

#[test]
fn two_paged_maps_of_different_types_register_save_and_load() {
    let mut sim = Sim::new::<Two>((), 1, Identity::default()).unwrap();
    sim.step(3);
    let loaded = Sim::load::<Two>(&sim.save()).unwrap();
    assert_eq!(loaded.hash(), sim.hash());
    assert_eq!(loaded.world().resource::<Marks>().marks.len(), 600);
}

#[test]
fn a_save_made_when_every_map_had_one_identity_loads_to_the_same_world_and_hash() {
    let loaded = Sim::load::<One>(&kept()).unwrap();
    assert_eq!(loaded.hash(), 0xb6e64ed2e0b9385c);
    let mut fresh = Sim::new::<One>((), 1, Identity::default()).unwrap();
    fresh.step(5);
    assert_eq!(loaded.hash(), fresh.hash());
    assert!(loaded.world().resource::<Map>().values == fresh.world().resource::<Map>().values);
    assert!(
        fresh.save() == kept(),
        "a save made now is the kept one's bytes"
    );
}

#[test]
fn seeded_a_kept_save_whose_entry_id_is_altered_is_refused() {
    let entry = fnv1a(b"exact.paged.entry").to_le_bytes();
    let mut bytes = kept();
    let at = bytes
        .windows(8)
        .position(|w| w == entry)
        .expect("the entry's id");
    bytes[at] ^= 1;
    assert!(Sim::load::<One>(&bytes).is_err());
}

/// Two maps of different types, identified as every map once was: by the one id
/// they are written under.
#[cfg(debug_assertions)]
struct Shared;

#[cfg(debug_assertions)]
impl Game for Shared {
    type Args = ();
    fn registration() -> Registration {
        Two::registration().seed_one_map_identity()
    }
    fn setup(w: &mut World, _: &()) {
        Two::setup(w, &());
    }
    fn tick(_: &mut World, _: &Input, _: &()) {}
}

#[cfg(debug_assertions)]
#[test]
fn seeded_two_maps_of_different_types_sharing_one_identity_are_refused() {
    let refused = Sim::new::<Shared>((), 1, Identity::default()).err();
    assert!(
        matches!(&refused, Some(SimError::InitialContent(f)) if f.data.code == "E0146"),
        "{refused:?}"
    );
}

fn structural_edit_paths(skip_replacement: bool) {
    use std::collections::BTreeMap;
    let mut unshared = PagedMap::<u32, u32>::new();
    let mut shared = PagedMap::<u32, u32>::new();
    let mut expected = BTreeMap::new();
    let phases: [Vec<(u32, Option<u32>)>; 6] = [
        (0..1024).map(|k| (k, Some(k))).collect(),
        (0..1024).step_by(7).map(|k| (k, Some(k ^ 0x55))).collect(),
        (0..1000).map(|k| (k, None)).collect(),
        (1024..1280).rev().map(|k| (k, Some(k))).collect(),
        (0..1280).map(|k| (k, None)).collect(),
        (0..128).rev().map(|k| (k, Some(k))).collect(),
    ];
    for (phase, edits) in phases.into_iter().enumerate() {
        let retained = shared.clone();
        let saved = data::encode(&retained);
        let retained_digest = retained.digest(true);
        for (key, value) in edits {
            // Retain each current root so splits also take the copying path.
            let _at_edit = shared.clone();
            let old = match value {
                Some(value) => expected.insert(key, value),
                None => expected.remove(&key),
            };
            let apply = |map: &mut PagedMap<u32, u32>| match value {
                Some(value) => map.insert(key, value),
                None => map.remove(&key),
            };
            assert_eq!(apply(&mut unshared), old);
            if !(skip_replacement && value.is_some() && old.is_some()) {
                assert_eq!(apply(&mut shared), old);
            }
        }
        let entries: Vec<_> = expected.iter().map(|(&k, &v)| (k, v)).collect();
        let mut bytes = data::Writer::new();
        bytes.len(entries.len());
        let mut digest = 0u64;
        for &(key, value) in &entries {
            key.encode(&mut bytes);
            value.encode(&mut bytes);
            let mut row = data::Writer::new();
            key.encode(&mut row);
            value.encode(&mut row);
            let mut hash = data::Hasher::new();
            hash.bytes(row.as_bytes());
            digest = digest.wrapping_add(hash.finish());
        }
        for map in [&unshared, &shared] {
            assert_eq!(
                map.iter().map(|(&k, &v)| (k, v)).collect::<Vec<_>>(),
                entries,
                "entry sequence"
            );
            assert_eq!(map.digest(true), digest, "cached digest");
            assert_eq!(map.digest(false), digest, "recomputed digest");
            assert_eq!(map.digest(true), digest, "filled digest cache");
            assert_eq!(data::encode(map), bytes.as_bytes(), "encoded entries");
        }
        assert_eq!(data::encode(&retained), saved);
        assert_eq!(retained.digest(true), retained_digest);
        assert_eq!(retained.digest(false), retained_digest);
        if phase == 0 {
            assert!(
                unshared.depth() >= 3,
                "insertion splits the root and leaves"
            );
        } else if phase == 4 {
            assert_eq!(unshared.depth(), 1, "removal prunes every branch");
        }
    }
}

#[test]
fn unshared_and_retained_structural_edits_have_identical_contents() {
    structural_edit_paths(false);
}

#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "entry sequence")]
fn seeded_retained_path_omitting_replacements_is_refused() {
    structural_edit_paths(true);
}
