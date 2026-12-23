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
    let at = saved.reshaped(&now)?;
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
