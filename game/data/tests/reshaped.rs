//! `Shape::reshaped` names the innermost field whose shape a save no longer fits.

use exact_game_core::data::Shape;
use exact_game_core::*;

mod saved {
    use super::*;
    #[derive(Clone, Copy, Data)]
    pub struct Leaf(pub u8, pub u16);
    #[derive(Clone, Copy, Data)]
    pub enum Event {
        Rest,
        Hit { by: u32, hard: bool },
    }
    #[derive(Clone, Copy, Data)]
    pub struct Stats {
        pub a: u32,
    }
    #[derive(Clone, Copy, Data)]
    pub enum Phase {
        Rest(Stats),
        Hit(Stats),
    }
    #[derive(Clone, Copy, Data)]
    pub struct Log {
        pub leaves: [Option<Leaf>; 2],
        pub event: Event,
        pub marks: [u8; 3],
    }
}
mod now {
    use super::*;
    #[derive(Clone, Copy, Data)]
    pub struct Leaf(pub u8, pub i16);
    #[derive(Clone, Copy, Data)]
    #[data(name = "Log")]
    pub struct Leaves {
        pub leaves: [Option<Leaf>; 2],
        pub event: saved::Event,
        pub marks: [u8; 3],
    }
    #[derive(Clone, Copy, Data)]
    #[data(name = "Log")]
    pub struct Resized {
        pub leaves: [Option<Leaf>; 3],
        pub event: saved::Event,
        pub marks: [u8; 3],
    }
    #[derive(Clone, Copy, Data)]
    #[data(name = "Log")]
    pub struct Marks {
        pub leaves: [Option<saved::Leaf>; 2],
        pub event: saved::Event,
        pub marks: [u8; 4],
        #[data(default)]
        pub last: u8,
    }
    #[derive(Clone, Copy, Data)]
    pub struct Stats {
        pub n: bool,
        pub a: u32,
    }
    #[derive(Clone, Copy, Data)]
    pub enum Phase {
        Rest(Stats),
        Hit(Stats),
    }
    pub mod inserted {
        use super::*;
        #[derive(Clone, Copy, Data)]
        pub enum Phase {
            New(Stats),
            Rest(Stats),
            Hit(Stats),
        }
    }
    #[derive(Clone, Copy, Data)]
    #[data(name = "Event")]
    pub enum Longer {
        Rest,
        Hit { by: u32, hard: bool, at: u8 },
    }
    #[derive(Clone, Copy, Data)]
    #[data(name = "Event")]
    pub enum Swapped {
        Hit { by: u32, hard: bool },
        Rest,
    }
}

/// What a build names of a shape as a save's header holds it, without names.
fn at(saved: Shape, now: Shape) -> Option<(&'static str, String, u32, bool)> {
    let mut w = data::Writer::new();
    saved.encode(&mut w);
    let saved = Shape::decode(&mut data::Reader::new(w.as_bytes())).unwrap();
    let at = saved.reshaped(&now, None)?;
    Some((at.ty, at.field, at.tag, at.grew))
}
fn found(
    ty: &'static str,
    field: &str,
    tag: u32,
    grew: bool,
) -> Option<(&'static str, String, u32, bool)> {
    Some((ty, field.to_string(), tag, grew))
}

#[test]
fn the_innermost_field_of_a_record_is_named() {
    let log = saved::Log::shape;
    assert_eq!(
        at(log(), now::Leaves::shape()),
        found("Leaf", "1", 1, false)
    );
    assert_eq!(
        at(log(), now::Resized::shape()),
        found("Log", "leaves", 0, false)
    );
    assert_eq!(
        at(log(), now::Marks::shape()),
        found("Log", "marks", 2, true)
    );
    assert_eq!(at(log(), saved::Event::shape()), None);
}

/// A variant's fields can differ because the variant itself was added or moved, and
/// a default would then load the saved value as another variant.
#[test]
fn a_variant_added_or_moved_never_counts_as_a_grown_record() {
    let event = saved::Event::shape;
    let longer = found("Event", "Hit.at", 2, false);
    assert_eq!(at(event(), now::Longer::shape()), longer);
    let swapped = found("Event", "Hit.by", 0, false);
    assert_eq!(at(event(), now::Swapped::shape()), swapped);
    let phase = saved::Phase::shape;
    let grown = found("Stats", "n", 0, true);
    assert_eq!(at(phase(), now::Phase::shape()), grown);
    let inserted = found("Stats", "n", 0, false);
    assert_eq!(at(phase(), now::inserted::Phase::shape()), inserted);
}

/// A record has grown only where no enum above any place it is in gained a variant.
#[test]
fn a_decode_errors_field_is_named_and_its_record_grown_in_every_place() {
    #[derive(Clone, Copy, Data)]
    #[data(name = "Both")]
    struct Saved(saved::Stats, saved::Phase);
    #[derive(Clone, Copy, Data)]
    #[data(name = "Both")]
    struct Longer(now::Stats, now::Phase);
    #[derive(Clone, Copy, Data)]
    #[data(name = "Both")]
    struct Inserted(now::Stats, now::inserted::Phase);
    let at = |now: Shape, ty, tag| {
        let at = Saved::shape().reshaped(&now, Some((ty, tag)))?;
        Some((at.ty, at.field, at.tag, at.grew))
    };
    let stats = data::fnv1a(b"Stats");
    assert_eq!(at(Longer::shape(), stats, 1), found("Stats", "a", 1, true));
    assert_eq!(
        at(Inserted::shape(), stats, 1),
        found("Stats", "a", 1, false)
    );
    let hit = data::variant_id(data::fnv1a(b"Phase"), 1);
    assert_eq!(
        at(Longer::shape(), hit, 7),
        found("Phase", "Hit.7", 7, false)
    );
    assert_eq!(at(Longer::shape(), 0, 1), None);
}

/// Two types can share a name while they share a layout. A field with a default is
/// never the one that a save lacks.
#[test]
fn a_field_with_a_default_is_not_named_as_missing() {
    mod other {
        use super::*;
        #[derive(Clone, Copy, Data)]
        pub struct Stats {
            pub a: u32,
            #[data(default)]
            pub limit: u32,
        }
    }
    #[derive(Clone, Copy, Data)]
    pub struct Stats {
        pub a: u32,
        pub gems: u32,
    }
    #[derive(Clone, Copy, Data)]
    #[data(name = "Pair")]
    struct Saved(saved::Stats, saved::Stats);
    #[derive(Clone, Copy, Data)]
    #[data(name = "Pair")]
    struct Now(other::Stats, Stats);
    let stats = data::fnv1a(b"Stats");
    let at = Saved::shape().reshaped(&Now::shape(), Some((stats, 1)));
    assert_eq!(at.unwrap().field, "gems");
}

/// A published page gives these texts, without names.
#[test]
fn a_nameless_refusal_says_where_a_field_belongs() {
    let (ty, tag) = (0x1234, 2);
    assert_eq!(
        data::DecodeError::MissingField { ty, tag }.to_string(),
        "type 0x0000000000001234 was saved without field tag 2; put a new field or variant last \
         and mark the new field `#[data(default)]`; for any other change, register a migration"
    );
    assert_eq!(
        data::DecodeError::UnknownField { ty, tag }.to_string(),
        "type 0x0000000000001234 was saved with field tag 2, which it no longer declares; keep \
         each saved field and variant in its place, or register a migration"
    );
}
