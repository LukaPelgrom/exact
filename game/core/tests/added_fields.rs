//! A save of one release loaded by the next, whose saved type gained or changed a
//! field: what loads, and what the refusal names.

use exact_game_core::*;
use std::marker::PhantomData;

/// One release of a game that keeps one resource.
struct Release<Q>(PhantomData<Q>);
trait Kept: Resource + Default {
    fn list() -> &'static List;
}
impl<Q: Kept> Game for Release<Q> {
    type Args = ();
    fn registration() -> Registration {
        Registration::new().list(Q::list())
    }
    fn setup(w: &mut World, _: &()) {
        w.insert_resource(Q::default());
    }
    fn tick(_: &mut World, _: &Input, _: &()) {}
}

macro_rules! releases {
    ($($release:ident { $($body:tt)* })*) => {$(
        mod $release {
            use super::*;
            #[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
            pub struct Quest { $($body)* }
            components! { resources: [Quest] }
            impl Kept for Quest {
                fn list() -> &'static List { list() }
            }
        }
    )*};
}
releases! {
    first { pub stage: u8, pub gold: u32, pub done: bool }
    between { pub stage: u8, pub lamp: bool, pub gold: u32, pub done: bool }
    marked { pub stage: u8, #[data(default)] pub lamp: bool, pub gold: u32, pub done: bool }
    last { pub stage: u8, pub gold: u32, pub done: bool, #[data(default)] pub lamp: bool }
    wider { pub stage: u8, pub gold: u64, pub done: bool }
    pair { pub gold: u32, pub gems: u32 }
    shifted { pub gold: u32, #[data(default)] pub keys: u32, #[data(default)] pub gems: u32 }
    middle { pub gold: u32, #[data(default)] pub keys: u32, pub gems: u32 }
    only { pub gold: u32 }
    tail { pub gold: u32, pub gems: u32, #[data(default)] pub keys: u32 }
}

fn load<Old: Kept, New: Kept>() -> Result<Sim, LoadError> {
    let old = Sim::new::<Release<Old>>((), 0, Identity::default()).unwrap();
    Sim::load::<Release<New>>(&old.save())
}

fn code(error: &LoadError) -> &'static str {
    match error {
        LoadError::Content(f) => f.data.code,
        _ => "",
    }
}

fn refusal<New: Kept>() -> String {
    let error = load::<first::Quest, New>().err().expect("a refused save");
    assert_eq!(code(&error), "E0147");
    error.to_string()
}

const MOVED: &str = "`Quest` was saved in a shape it no longer has: field `lamp` (tag 1) is the \
                     first the save does not fit; put a new field last and mark the new field \
                     `#[data(default)]`; for any other change, register a migration";
const RETYPED: &str = "`Quest` was saved in a shape it no longer has: field `gold` (tag 1) is \
                       the first the save does not fit; register a migration";

#[test]
fn a_field_added_between_others_is_refused_by_name_with_the_rule() {
    assert_eq!(refusal::<between::Quest>(), MOVED);
    assert_eq!(refusal::<marked::Quest>(), MOVED);
    assert!(load::<first::Quest, last::Quest>().is_ok());
}

#[test]
fn a_field_of_another_type_asks_for_a_migration() {
    assert_eq!(refusal::<wider::Quest>(), RETYPED);
    let save = Sim::new::<Release<first::Quest>>((), 0, Identity::default()).unwrap();
    let reported = Sim::load_reported::<Release<wider::Quest>>(&save.save());
    assert_eq!(reported.err().unwrap().to_string(), RETYPED);
}

#[test]
fn a_migration_must_read_the_saved_field_type() {
    struct Upgrade;
    impl Game for Upgrade {
        type Args = ();
        fn registration() -> Registration {
            let old = Identity::default();
            Release::<wider::Quest>::registration().continues(
                Identity { logic: 1, ..old },
                old,
                vec![data::migrate::<wider::Quest, wider::Quest>(Some)],
            )
        }
        fn setup(_: &mut World, _: &()) {}
        fn tick(_: &mut World, _: &Input, _: &()) {}
    }
    let old = Sim::new::<Release<first::Quest>>((), 0, Identity::default()).unwrap();
    let error = Sim::load::<Upgrade>(&old.save()).err().unwrap();
    assert_eq!(error.to_string(), RETYPED);
}

/// The hazard the guide warns of: nothing refuses a moved tag whose types match.
#[test]
fn a_field_added_between_fields_of_its_type_takes_the_next_ones_value() {
    let mut old = Sim::new::<Release<pair::Quest>>((), 0, Identity::default()).unwrap();
    old.edit(|w| *w.resource_mut::<pair::Quest>() = pair::Quest { gold: 3, gems: 5 });
    let new = Sim::load::<Release<shifted::Quest>>(&old.save()).unwrap();
    let quest = *new.world().resource::<shifted::Quest>();
    assert_eq!((quest.gold, quest.keys, quest.gems), (3, 5, 0));
}

const MISSING: &str = "`Quest` was saved in a shape it no longer has: field `gems` (tag 2) is the \
                       first the save does not fit; put a new field last and mark the new field \
                       `#[data(default)]`; for any other change, register a migration";

#[test]
fn a_field_the_save_lacks_is_refused_by_name_with_the_rule() {
    let error = load::<pair::Quest, middle::Quest>().err().unwrap();
    assert_eq!((code(&error), error.to_string()), ("E0147", MISSING.into()));
    let old = Sim::new::<Release<pair::Quest>>((), 0, Identity::default()).unwrap();
    let reported = Sim::load_reported::<Release<middle::Quest>>(&old.save());
    assert_eq!(reported.err().unwrap().to_string(), MISSING);
    assert!(load::<pair::Quest, tail::Quest>().is_ok());
}

#[test]
fn a_type_whose_field_was_removed_is_refused_by_name() {
    let error = load::<pair::Quest, only::Quest>().err().unwrap();
    let text =
        "`Quest` has no field tag `1` in this build, but the save holds one; keep each saved \
                field and variant in its place, or register a migration";
    assert_eq!((code(&error), error.to_string()), ("E0148", text.into()));
}

/// Migrates a `Quest` of two fields to one of three.
struct Migrates;
impl Migrates {
    const OLD: Identity = Identity {
        logic: 1,
        content: 0,
    };
}
impl Game for Migrates {
    type Args = ();
    fn registration() -> Registration {
        let step = data::migrate::<pair::Quest, tail::Quest>(|q| {
            Some(tail::Quest {
                gold: q.gold,
                gems: q.gems,
                keys: 0,
            })
        });
        let now = Identity {
            logic: 2,
            content: 0,
        };
        Registration::new()
            .list(tail::Quest::list())
            .continues(now, Self::OLD, vec![step])
    }
    fn setup(_: &mut World, _: &()) {}
    fn tick(_: &mut World, _: &Input, _: &()) {}
}

/// The step's source type and the build's are both `Quest`, and only the first refuses.
#[test]
fn a_steps_refusal_is_not_given_the_builds_field_names() {
    let save = Sim::new::<Release<only::Quest>>((), 0, Migrates::OLD)
        .unwrap()
        .save();
    let expected = |error: LoadError| {
        matches!(
            error,
            LoadError::Decode(data::DecodeError::MissingField { tag: 1, .. })
        )
    };
    assert!(expected(Sim::load::<Migrates>(&save).err().unwrap()));
    let reported = Sim::load_reported::<Migrates>(&save);
    assert!(expected(reported.err().unwrap()));

    // The build has the field that the step's source type lacks.
    let longer = Sim::new::<Release<tail::Quest>>((), 0, Migrates::OLD).unwrap();
    assert!(matches!(
        Sim::load::<Migrates>(&longer.save()).err().unwrap(),
        LoadError::Decode(data::DecodeError::UnknownField { tag: 2, .. })
    ));
}

/// A rename reads no field, so only the build's shape refuses the row.
#[test]
fn a_renamed_type_is_refused_by_name_with_or_without_a_report() {
    #[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
    pub struct Task {
        pub gold: u32,
        pub gems: u32,
    }
    components! { resources: [Task] }
    struct Renames;
    impl Game for Renames {
        type Args = ();
        fn registration() -> Registration {
            let step = data::renamed(data::fnv1a(b"Quest"), data::fnv1a(b"Task"));
            let now = Identity {
                logic: 2,
                content: 0,
            };
            Registration::new()
                .list(list())
                .continues(now, Migrates::OLD, vec![step])
        }
        fn setup(_: &mut World, _: &()) {}
        fn tick(_: &mut World, _: &Input, _: &()) {}
    }
    let save = Sim::new::<Release<only::Quest>>((), 0, Migrates::OLD)
        .unwrap()
        .save();
    let text = MISSING
        .replace("`Quest`", "`Task`")
        .replace("tag 2", "tag 1");
    let loaded = Sim::load::<Renames>(&save).err().unwrap();
    assert_eq!(loaded.to_string(), text);
    let reported = Sim::load_reported::<Renames>(&save).err().unwrap();
    assert_eq!(reported.to_string(), text);
}

mod nested {
    use super::*;
    macro_rules! release {
        ($release:ident, $($variants:tt)*) => {
            pub mod $release {
                use super::*;
                #[derive(Clone, Copy, Debug, Default, Data)]
                pub enum Phase {
                    #[default]
                    Rest,
                    $($variants)*
                }
                #[derive(Clone, Copy, Debug, Data)]
                pub struct Mark(pub Option<[Phase; 2]>);
                components! { saved: [Mark] }
                #[derive(Clone, Copy, Debug, Default, Data)]
                pub struct Start {
                    pub phase: Phase,
                }
                pub struct Marks;
                impl Game for Marks {
                    type Args = Start;
                    fn registration() -> Registration {
                        Registration::new().list(list())
                    }
                    fn setup(_: &mut World, _: &Start) {}
                    fn tick(_: &mut World, _: &Input, _: &Start) {}
                }
            }
        };
    }
    release!(
        saved,
        Hit {
            #[data(default)]
            by: u32
        }
    );
    release!(
        longer,
        Hit {
            #[data(default)]
            by: u32,
            at: u32
        }
    );
    release!(
        inserted,
        New {
            #[data(default)]
            by: u32,
            at: u32
        },
        Hit {
            #[data(default)]
            by: u32
        }
    );
}

/// A default would load the saved `Hit` as `New`, so a variant's field asks for a
/// migration wherever the value is.
#[test]
fn a_variants_missing_field_is_named_and_asks_for_a_migration() {
    use nested::{inserted, longer, saved};
    let text = |field: &str| {
        format!(
            "`Phase` was saved in a shape it no longer has: field `{field}` (tag 1) is the first \
             the save does not fit; register a migration"
        )
    };
    let start =
        |phase| Sim::new::<saved::Marks>(saved::Start { phase }, 0, Identity::default()).unwrap();
    let load = |sim: &Sim| Sim::load::<longer::Marks>(&sim.save()).map_err(|e| e.to_string());
    let hit = saved::Phase::Hit { by: 4 };
    let arguments = start(hit);
    assert_eq!(load(&arguments).err().unwrap(), text("Hit.at"));
    let moved = Sim::load::<inserted::Marks>(&arguments.save());
    assert_eq!(moved.err().unwrap().to_string(), text("New.at"));

    let mut queued = start(saved::Phase::Rest);
    let kind = InputKind::Arguments(data::encode(&saved::Start { phase: hit }));
    let (at, player) = (Tick(1), Player(0));
    queued.input(InputEvent { at, player, kind }).unwrap();
    assert_eq!(load(&queued).err().unwrap(), text("Hit.at"));

    let mut row = start(saved::Phase::Rest);
    row.edit(|w| {
        w.spawn(saved::Mark(Some([saved::Phase::Rest; 2])));
    });
    assert!(load(&row).is_ok(), "no saved value lacks the field");
    row.edit(|w| {
        w.spawn(saved::Mark(Some([saved::Phase::Rest, hit])));
    });
    assert_eq!(load(&row).err().unwrap(), text("Hit.at"));
    let reported = Sim::load_reported::<longer::Marks>(&row.save());
    assert_eq!(reported.err().unwrap().to_string(), text("Hit.at"));
}
