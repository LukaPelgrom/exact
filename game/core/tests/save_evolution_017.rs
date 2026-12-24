//! Acceptance checks for LLP 1183.017: declarative retired fields, enum variant
//! evolution, eager chained migration routes, and nested/variant LoadReport.

use exact_game_core::data::{migrate, DecodeError, Reader, Str, Wire, Writer};
use exact_game_core::{
    components, Data, Game, Identity, Input, Registration, Sim, SimError, World,
};

// ---------------------------------------------------------------------------
// S1: Declarative retired field tags (ordinary == reported == Shape::convert)
// ---------------------------------------------------------------------------

mod s1_v1 {
    use super::*;

    #[derive(Clone, Copy, Debug, PartialEq, Data)]
    #[data(name = "llp1183_017.Plant")]
    pub struct Plant {
        #[data(tag = 0)]
        pub stage: u8,
        #[data(tag = 1)]
        pub obsolete_u64: u64,
        #[data(tag = 2)]
        pub obsolete_note: Str<32>,
        #[data(tag = 3)]
        pub hydration: u32,
    }

    components! { saved: [Plant] }

    pub struct V1;
    impl Game for V1 {
        type Args = ();
        fn registration() -> Registration {
            Registration::new().list(list())
        }
        fn setup(w: &mut World, _: &()) {
            w.spawn(Plant {
                stage: 2,
                obsolete_u64: 999_999,
                obsolete_note: Str::new("legacy-label").unwrap(),
                hydration: 75,
            });
            w.spawn(Plant {
                stage: 4,
                obsolete_u64: 42,
                obsolete_note: Str::new("second").unwrap(),
                hydration: 120,
            });
        }
        fn tick(_: &mut World, _: &Input, _: &()) {}
    }
}

mod s1_v2 {
    use super::*;

    #[derive(Clone, Copy, Debug, PartialEq, Data)]
    #[data(name = "llp1183_017.Plant", retired = [1, 2])]
    pub struct Plant {
        #[data(tag = 0)]
        pub stage: u8,
        #[data(tag = 3)]
        pub hydration: u32,
        #[data(tag = 4, default)]
        pub vitality: u32,
    }

    components! { saved: [Plant] }

    pub struct V2;
    impl Game for V2 {
        type Args = ();
        fn registration() -> Registration {
            Registration::new().list(list())
        }
        fn setup(_: &mut World, _: &()) {}
        fn tick(_: &mut World, _: &Input, _: &()) {}
    }
}

mod s1_unlisted_removal {
    use super::*;

    #[derive(Clone, Copy, Debug, PartialEq, Data)]
    #[data(name = "llp1183_017.Plant", retired = [1])]
    pub struct Plant {
        #[data(tag = 0)]
        pub stage: u8,
        #[data(tag = 3)]
        pub hydration: u32,
    }

    components! { saved: [Plant] }

    pub struct BadV2;
    impl Game for BadV2 {
        type Args = ();
        fn registration() -> Registration {
            Registration::new().list(list())
        }
        fn setup(_: &mut World, _: &()) {}
        fn tick(_: &mut World, _: &Input, _: &()) {}
    }
}

#[test]
fn retired_field_load_and_report_parity() {
    let sim_v1 = Sim::new::<s1_v1::V1>((), 1, Identity::default()).unwrap();
    let save_v1 = sim_v1.save();

    // Ordinary load succeeds and skips retired tags 1 & 2 while defaulting tag 4.
    let ordinary = Sim::load::<s1_v2::V2>(&save_v1).unwrap();
    // Reported load succeeds via Shape::convert and matches ordinary load identically.
    let (reported, report) = Sim::load_reported::<s1_v2::V2>(&save_v1).unwrap();
    assert_eq!(ordinary.hash(), reported.hash());

    let plants: Vec<s1_v2::Plant> = ordinary
        .world()
        .query::<&s1_v2::Plant>()
        .iter()
        .map(|(_, p)| *p)
        .collect();
    assert_eq!(
        plants,
        vec![
            s1_v2::Plant {
                stage: 2,
                hydration: 75,
                vitality: 0
            },
            s1_v2::Plant {
                stage: 4,
                hydration: 120,
                vitality: 0
            },
        ]
    );

    // Report counts tags 1 and 2 as removed (2 rows each) and tag 4 as defaulted (2 rows).
    let plant_id = exact_game_core::data::fnv1a(b"llp1183_017.Plant");
    let removed_1 = report
        .fields
        .iter()
        .find(|f| f.id == plant_id && f.tag == 1)
        .expect("retired tag 1 reported");
    let removed_2 = report
        .fields
        .iter()
        .find(|f| f.id == plant_id && f.tag == 2)
        .expect("retired tag 2 reported");
    let defaulted_4 = report
        .fields
        .iter()
        .find(|f| f.id == plant_id && f.tag == 4)
        .expect("defaulted tag 4 reported");
    assert_eq!(removed_1.removed, 2);
    assert_eq!(removed_2.removed, 2);
    assert_eq!(defaulted_4.defaulted, 2);

    // Resaved bytes reload cleanly with zero changes.
    let resaved = ordinary.save();
    let (reloaded, clean_report) = Sim::load_reported::<s1_v2::V2>(&resaved).unwrap();
    assert_eq!(reloaded.hash(), ordinary.hash());
    assert!(clean_report.fields.is_empty());

    // Fail-closed: an unlisted removed tag (tag 2) is refused.
    let err = Sim::load::<s1_unlisted_removal::BadV2>(&save_v1)
        .err()
        .unwrap();
    assert_eq!(
        err.to_string(),
        "`llp1183_017.Plant` has no field tag `2` in this build, but the save holds one; keep \
         each saved field and variant in its place, or register a migration"
    );

    // Bounded-work check: truncated Vec/Str inside a retired field is refused without OOM.
    #[derive(Clone, Debug, Data)]
    #[data(name = "llp1183_017.Hostile")]
    struct HostileV1 {
        #[data(tag = 0)]
        keep: u32,
        #[data(tag = 1, owned)]
        payload: Vec<u8>,
    }
    #[derive(Clone, Copy, Debug, PartialEq, Data)]
    #[data(name = "llp1183_017.Hostile", retired = [1])]
    struct HostileV2 {
        #[data(tag = 0)]
        keep: u32,
    }
    let mut wire = Wire::default();
    HostileV1::shape()
        .evolved(&HostileV2::shape(), 0, &mut wire)
        .unwrap();
    let mut w = Writer::new();
    w.u32(7);
    w.u32(u32::MAX); // hostile count claiming 4 GiB with 0 bytes left
    let mut r = Reader::evolving(w.as_bytes(), &wire);
    assert!(HostileV2::decode(&mut r).is_err());
}

// ---------------------------------------------------------------------------
// S2: Opt-in enum variant field evolution & non-planned refusal
// ---------------------------------------------------------------------------

mod s2_v1 {
    use super::*;

    #[derive(Clone, Copy, Debug, PartialEq, Data)]
    #[data(name = "llp1183_017.Action")]
    pub enum Action {
        #[data(tag = 0)]
        Idle,
        #[data(tag = 1)]
        Cast {
            #[data(tag = 0)]
            power: u32,
            #[data(tag = 1)]
            old_cost: u16,
        },
        #[data(tag = 2)]
        Plain { a: u32, b: u32 },
    }

    components! { saved: [Action] }

    pub struct V1;
    impl Game for V1 {
        type Args = ();
        fn registration() -> Registration {
            Registration::new().list(list())
        }
        fn setup(w: &mut World, _: &()) {
            w.spawn(Action::Cast {
                power: 50,
                old_cost: 9,
            });
            w.spawn(Action::Idle);
        }
        fn tick(_: &mut World, _: &Input, _: &()) {}
    }
}

mod s2_v2 {
    use super::*;

    #[derive(Clone, Copy, Debug, PartialEq, Data)]
    #[data(name = "llp1183_017.Action")]
    pub enum Action {
        #[data(tag = 0)]
        Idle,
        #[data(tag = 1, retired = [1])]
        Cast {
            #[data(tag = 2, default)]
            bonus: i32,
            #[data(tag = 0)]
            power: u32,
        },
        #[data(tag = 2)]
        Plain { a: u32, b: u32 },
    }

    components! { saved: [Action] }

    pub struct V2;
    impl Game for V2 {
        type Args = ();
        fn registration() -> Registration {
            Registration::new().list(list())
        }
        fn setup(_: &mut World, _: &()) {}
        fn tick(_: &mut World, _: &Input, _: &()) {}
    }
}

#[test]
fn enum_variant_evolution_round_trip() {
    let sim_v1 = Sim::new::<s2_v1::V1>((), 1, Identity::default()).unwrap();
    let save_v1 = sim_v1.save();

    let ordinary = Sim::load::<s2_v2::V2>(&save_v1).unwrap();
    let (reported, report) = Sim::load_reported::<s2_v2::V2>(&save_v1).unwrap();
    assert_eq!(ordinary.hash(), reported.hash());

    let actions: Vec<s2_v2::Action> = ordinary
        .world()
        .query::<&s2_v2::Action>()
        .iter()
        .map(|(_, a)| *a)
        .collect();
    assert_eq!(
        actions,
        vec![
            s2_v2::Action::Cast {
                bonus: 0,
                power: 50
            },
            s2_v2::Action::Idle
        ]
    );

    // Verify Data::skip over evolved variant advances to exact end of value.
    let mut wire = Wire::default();
    s2_v1::Action::shape()
        .evolved(&s2_v2::Action::shape(), 0, &mut wire)
        .unwrap();
    let mut w = Writer::new();
    s2_v1::Action::Cast {
        power: 77,
        old_cost: 3,
    }
    .encode(&mut w);
    let mut r = Reader::evolving(w.as_bytes(), &wire);
    s2_v2::Action::skip(&mut r).unwrap();
    r.finish().unwrap();

    // Variant field changes are reported under variant_id(enum_id, 1).
    let vid =
        exact_game_core::data::variant_id(exact_game_core::data::fnv1a(b"llp1183_017.Action"), 1);
    assert!(report
        .fields
        .iter()
        .any(|f| f.id == vid && f.tag == 1 && f.removed == 1));
    assert!(report
        .fields
        .iter()
        .any(|f| f.id == vid && f.tag == 2 && f.defaulted == 1));

    // Direct-decoded variant (no default/retired/explicit tag) must refuse reordered saved tags.
    #[derive(Clone, Copy, Data)]
    #[data(name = "llp1183_017.Unplanned")]
    enum UnplannedSaved {
        Pair {
            #[data(tag = 1)]
            b: u32,
            #[data(tag = 0)]
            a: u32,
        },
    }
    #[derive(Clone, Copy, Data)]
    #[data(name = "llp1183_017.Unplanned")]
    enum UnplannedNow {
        Pair { a: u32, b: u32 },
    }
    let err = UnplannedSaved::shape()
        .evolved(&UnplannedNow::shape(), 0, &mut Wire::default())
        .unwrap_err();
    assert!(matches!(err, DecodeError::Reshaped { .. }));
}

// ---------------------------------------------------------------------------
// S3: Eager acyclic multi-hop routes (`Registration::continues_chain`)
// ---------------------------------------------------------------------------

mod s3_chain {
    use super::*;

    pub const ID_V1: Identity = Identity {
        logic: 101,
        content: 1,
    };
    pub const ID_V2: Identity = Identity {
        logic: 102,
        content: 1,
    };
    pub const ID_V3: Identity = Identity {
        logic: 103,
        content: 1,
    };

    #[derive(Clone, Copy, Debug, PartialEq, Data)]
    #[data(name = "llp1183_017.Speed")]
    pub struct SpeedV1 {
        pub seconds: u32,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Data)]
    #[data(name = "llp1183_017.Speed")]
    pub struct SpeedV2 {
        pub ticks: u64,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Data)]
    #[data(name = "llp1183_017.Speed")]
    pub struct SpeedV3 {
        pub millis: i64,
    }

    pub mod v1 {
        use super::*;
        components! { saved: [SpeedV1] }
        pub struct G;
        impl Game for G {
            type Args = ();
            fn registration() -> Registration {
                Registration::new().list(list())
            }
            fn setup(w: &mut World, _: &()) {
                w.spawn(SpeedV1 { seconds: 2 });
            }
            fn tick(_: &mut World, _: &Input, _: &()) {}
        }
    }

    pub mod v2 {
        use super::*;
        components! { saved: [SpeedV2] }
        pub struct G;
        impl Game for G {
            type Args = ();
            fn registration() -> Registration {
                Registration::new().list(list())
            }
            fn setup(w: &mut World, _: &()) {
                w.spawn(SpeedV2 { ticks: 120 });
            }
            fn tick(_: &mut World, _: &Input, _: &()) {}
        }
    }

    pub mod v3 {
        use super::*;
        components! { saved: [SpeedV3] }
        pub struct G;
        impl Game for G {
            type Args = ();
            fn registration() -> Registration {
                Registration::new().list(list()).continues_chain(
                    ID_V3,
                    vec![
                        (
                            ID_V1,
                            ID_V2,
                            vec![migrate::<SpeedV1, SpeedV2>(|s| {
                                Some(SpeedV2 {
                                    ticks: u64::from(s.seconds) * 60,
                                })
                            })],
                        ),
                        (
                            ID_V2,
                            ID_V3,
                            vec![migrate::<SpeedV2, SpeedV3>(|s| {
                                Some(SpeedV3 {
                                    millis: (s.ticks as i64) * 1000 / 60,
                                })
                            })],
                        ),
                    ],
                )
            }
            fn setup(w: &mut World, _: &()) {
                w.spawn(SpeedV3 { millis: 2000 });
            }
            fn tick(_: &mut World, _: &Input, _: &()) {}
        }
    }
}

#[test]
fn chained_migration_routes() {
    use s3_chain::*;

    // Eager visibility on bare Registration (before Schema::new).
    let reg = v3::G::registration();
    assert!(reg.accepts_identity(ID_V1, ID_V3));
    assert!(reg.accepts_identity(ID_V2, ID_V3));
    assert_eq!(reg.continuation_target(ID_V1), Some(ID_V3));
    assert_eq!(reg.continuation_target(ID_V2), Some(ID_V3));
    let listed: Vec<Identity> = reg.continued_identities().collect();
    assert!(listed.contains(&ID_V1) && listed.contains(&ID_V2));

    let save_v1 = Sim::new::<v1::G>((), 1, ID_V1).unwrap().save();
    let save_v2 = Sim::new::<v2::G>((), 1, ID_V2).unwrap().save();
    let expected = Sim::new::<v3::G>((), 1, ID_V3).unwrap();

    let from_v1 = Sim::load::<v3::G>(&save_v1).unwrap();
    let from_v2 = Sim::load::<v3::G>(&save_v2).unwrap();
    assert_eq!(from_v1.hash(), expected.hash());
    assert_eq!(from_v2.hash(), expected.hash());
    assert_eq!(Sim::identity_of(&from_v1.save()).unwrap(), ID_V3);

    // Cycle is refused at Sim::new with E0139.
    struct CycleGame;
    impl Game for CycleGame {
        type Args = ();
        fn registration() -> Registration {
            Registration::new()
                .continues_chain(ID_V3, vec![(ID_V1, ID_V2, vec![]), (ID_V2, ID_V1, vec![])])
        }
        fn setup(_: &mut World, _: &()) {}
        fn tick(_: &mut World, _: &Input, _: &()) {}
    }
    let err = Sim::new::<CycleGame>((), 1, ID_V3).err().unwrap();
    assert!(matches!(err, SimError::InitialContent(ref f) if f.data.code == "E0139"));

    // Fork (duplicate outgoing source) is refused with E0139.
    struct ForkGame;
    impl Game for ForkGame {
        type Args = ();
        fn registration() -> Registration {
            Registration::new()
                .continues_chain(ID_V3, vec![(ID_V1, ID_V2, vec![]), (ID_V1, ID_V3, vec![])])
        }
        fn setup(_: &mut World, _: &()) {}
        fn tick(_: &mut World, _: &Input, _: &()) {}
    }
    let err = Sim::new::<ForkGame>((), 1, ID_V3).err().unwrap();
    assert!(matches!(err, SimError::InitialContent(ref f) if f.data.code == "E0139"));

    // Incompatible consecutive typed hops are refused with E0139.
    struct BrokenHopGame;
    impl Game for BrokenHopGame {
        type Args = ();
        fn registration() -> Registration {
            Registration::new().continues_chain(
                ID_V3,
                vec![
                    (
                        ID_V1,
                        ID_V2,
                        vec![migrate::<SpeedV1, SpeedV3>(|s| {
                            Some(SpeedV3 {
                                millis: i64::from(s.seconds),
                            })
                        })],
                    ),
                    (
                        ID_V2,
                        ID_V3,
                        vec![migrate::<SpeedV2, SpeedV3>(|s| {
                            Some(SpeedV3 {
                                millis: s.ticks as i64,
                            })
                        })],
                    ),
                ],
            )
        }
        fn setup(_: &mut World, _: &()) {}
        fn tick(_: &mut World, _: &Input, _: &()) {}
    }
    let err = Sim::new::<BrokenHopGame>((), 1, ID_V3).err().unwrap();
    assert!(matches!(err, SimError::InitialContent(ref f) if f.data.code == "E0139"));
}

// ---------------------------------------------------------------------------
// S4: Nested Record and Option<Record> field reporting in LoadReport
// ---------------------------------------------------------------------------

mod s4_nested {
    use super::*;

    pub mod v1 {
        use super::*;

        #[derive(Clone, Copy, Debug, PartialEq, Data)]
        #[data(name = "llp1183_017.Inner")]
        pub struct Inner {
            #[data(tag = 0)]
            pub a: u32,
            #[data(tag = 1)]
            pub old: u16,
        }

        #[derive(Clone, Copy, Debug, PartialEq, Data)]
        #[data(name = "llp1183_017.Outer")]
        pub struct Outer {
            #[data(tag = 0)]
            pub inner: Inner,
            #[data(tag = 1)]
            pub maybe: Option<Inner>,
        }

        components! { saved: [Outer] }
        pub struct G;
        impl Game for G {
            type Args = ();
            fn registration() -> Registration {
                Registration::new().list(list())
            }
            fn setup(w: &mut World, _: &()) {
                w.spawn(Outer {
                    inner: Inner { a: 10, old: 5 },
                    maybe: Some(Inner { a: 20, old: 6 }),
                });
            }
            fn tick(_: &mut World, _: &Input, _: &()) {}
        }
    }

    pub mod v2 {
        use super::*;

        #[derive(Clone, Copy, Debug, PartialEq, Data)]
        #[data(name = "llp1183_017.Inner", retired = [1])]
        pub struct Inner {
            #[data(tag = 0)]
            pub a: u32,
            #[data(tag = 2, default)]
            pub added: u32,
        }

        #[derive(Clone, Copy, Debug, PartialEq, Data)]
        #[data(name = "llp1183_017.Outer")]
        pub struct Outer {
            #[data(tag = 0)]
            pub inner: Inner,
            #[data(tag = 1)]
            pub maybe: Option<Inner>,
        }

        components! { saved: [Outer] }
        pub struct G;
        impl Game for G {
            type Args = ();
            fn registration() -> Registration {
                Registration::new().list(list())
            }
            fn setup(_: &mut World, _: &()) {}
            fn tick(_: &mut World, _: &Input, _: &()) {}
        }
    }
}

#[test]
fn nested_record_load_report() {
    let save_v1 = Sim::new::<s4_nested::v1::G>((), 1, Identity::default())
        .unwrap()
        .save();
    let (sim_v2, report) = Sim::load_reported::<s4_nested::v2::G>(&save_v1).unwrap();
    let ordinary = Sim::load::<s4_nested::v2::G>(&save_v1).unwrap();
    assert_eq!(sim_v2.hash(), ordinary.hash());

    let inner_id = exact_game_core::data::fnv1a(b"llp1183_017.Inner");
    // Both `inner` and `maybe: Some(inner)` retired tag 1 and defaulted tag 2 -> count 2 each.
    let nested_removed = report
        .fields
        .iter()
        .find(|f| f.id == inner_id && f.tag == 1)
        .expect("nested retired tag 1 reported");
    let nested_defaulted = report
        .fields
        .iter()
        .find(|f| f.id == inner_id && f.tag == 2)
        .expect("nested defaulted tag 2 reported");
    assert_eq!(nested_removed.removed, 2);
    assert_eq!(nested_defaulted.defaulted, 2);
}
