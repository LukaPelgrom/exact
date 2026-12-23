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
}

fn load<Old: Kept, New: Kept>() -> Result<Sim, LoadError> {
    let old = Sim::new::<Release<Old>>((), 0, Identity::default()).unwrap();
    Sim::load::<Release<New>>(&old.save())
}

fn refusal<New: Kept>() -> String {
    let error = load::<first::Quest, New>().err().expect("a refused save");
    assert!(matches!(&error, LoadError::Content(f) if f.data.code == "E0147"));
    error.to_string()
}

const MOVED: &str = "`Quest` was saved in a shape it no longer has: field `lamp` (tag 1) is the \
                     first the save does not fit; put a new field last and mark it `#[data(default)]`; \
                     for any other change, register a migration";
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
