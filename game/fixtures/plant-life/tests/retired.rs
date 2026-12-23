use exact_game_core::*;
use exact_game_plant_life::*;

fn hex(text: &str) -> Vec<u8> {
    let text: String = text.split_whitespace().collect();
    text.as_bytes()
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
        .collect()
}

// Cues are saved and hashed too: give the reference only the one expected cue,
// so equality compares every other quantity without masking a second difference.
struct Expected;
impl Game for Expected {
    type Args = Args;
    fn registration() -> Registration {
        PlantLife::registration()
    }
    fn setup(world: &mut World, args: &Args) {
        PlantLife::setup(world, args);
    }
    fn tick(world: &mut World, input: &Input, args: &Args) {
        PlantLife::tick(world, input, args);
        if world.tick() == Tick(0) {
            world.cue(NOTE, None, Note::new(What::Unreadable));
        }
    }
}

#[test]
fn retired_command_tag_is_never_reassigned() {
    let data::Shape::Enum(command) = Command::shape() else {
        unreachable!()
    };
    assert!(
        command.variants.iter().all(|v| v.tag != 13),
        "tag 13 stays retired; choose an explicit new tag"
    );
}

#[test]
fn an_old_pending_stress_command_is_unreadable_once_and_changes_no_world_quantity() {
    let mut pending =
        Sim::load::<PlantLife>(&hex(include_str!("fixtures/retired-fill.save.hex"))).unwrap();
    let mut empty =
        Sim::load::<Expected>(&hex(include_str!("fixtures/retired-empty.save.hex"))).unwrap();
    pending.step(1);
    empty.step(1);
    assert_eq!(pending.hash(), empty.hash());
    assert_eq!(pending.save(), empty.save());
    let mut delivery = Delivery::new(pending.lifetime());
    let notes: Vec<_> = pending
        .deliver(&mut delivery, Policy::Live)
        .unwrap()
        .into_iter()
        .filter_map(|event| match event {
            Outbound::Cue(cue) if cue.key.kind == NOTE.id => {
                Some(cue.value::<Note>().unwrap().what)
            }
            _ => None,
        })
        .collect();
    assert_eq!(notes, vec![What::Unreadable]);
    pending.step(2);
    assert!(pending
        .deliver(&mut delivery, Policy::Live)
        .unwrap()
        .is_empty());
}

#[test]
fn a_game_without_a_stress_command_keeps_the_base_save_bytes() {
    let sim = Sim::new::<PlantLife>(Args::default(), SEED, IDENTITY).unwrap();
    assert_eq!(
        sim.save(),
        hex(include_str!("fixtures/retired-empty.save.hex"))
    );
}
