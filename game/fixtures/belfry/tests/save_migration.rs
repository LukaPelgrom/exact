mod migration_support;
use exact_game_belfry::{BelfryArgs, Climber, PhaseState, RunState};
use exact_game_clips::{ClipId, Playing};
use exact_game_core::*;
use exact_game_save_check::{check, Fixture};
use exact_game_scenario::{drive_from_save, Drive};
use migration_support::Continued;
const SUMMIT: u64 = 0xcf3302d9358b7e23;
fn unhex(text: &str) -> Vec<u8> {
    let digits: Vec<_> = text.bytes().filter(u8::is_ascii_hexdigit).collect();
    digits
        .as_chunks::<2>()
        .0
        .iter()
        .map(|b| u8::from_str_radix(std::str::from_utf8(b).unwrap(), 16).unwrap())
        .collect()
}
fn save() -> Vec<u8> {
    unhex(include_str!("fixtures/second-bell.save.hex"))
}
fn drive() -> Vec<u8> {
    unhex(include_str!("fixtures/summit.drive.hex"))
}
fn summit(s: &mut Sim) {
    let drive: Drive = data::decode(&drive()).unwrap();
    for input in drive.inputs {
        s.step(input.enqueue.0 - s.tick().0);
        s.input(input.event).unwrap();
    }
    s.step(541 - s.tick().0);
    assert_eq!(s.world().resource::<RunState>().phase, PhaseState::Won);
}
fn expected() -> data::LoadReport {
    use data::{FieldChange, RecordChange};
    let mut records = vec![
        RecordChange {
            id: Climber::ID,
            migrated: 1,
            changed: 1,
            #[cfg(debug_assertions)]
            visited: 1,
            ..Default::default()
        },
        RecordChange {
            id: Playing::ID,
            migrated: 3,
            changed: 2,
            #[cfg(debug_assertions)]
            visited: 3,
            ..Default::default()
        },
    ];
    data::shared_sort_by_key(&mut records, |r| r.id);
    let tag = |shape: data::Shape, field: &str| {
        let data::Shape::Record(r) = shape else {
            unreachable!()
        };
        r.fields.iter().find(|f| f.name == field).unwrap().tag
    };
    let mut fields: Vec<_> = records
        .iter()
        .map(|r| {
            if r.id == Climber::ID {
                FieldChange {
                    id: r.id,
                    tag: tag(Climber::shape(), "invuln"),
                    changed: 1,
                    ..Default::default()
                }
            } else {
                FieldChange {
                    id: r.id,
                    tag: tag(Playing::shape(), "clip"),
                    changed: 2,
                    ..Default::default()
                }
            }
        })
        .collect();
    // Each migrated bell changes both Playing.clip and the nested ClipId.0.
    fields.push(FieldChange {
        id: data::record_id(&ClipId::shape()),
        tag: tag(ClipId::shape(), "0"),
        changed: 2,
        ..Default::default()
    });
    records.insert(
        0,
        RecordChange {
            id: data::record_id(&BelfryArgs::shape()),
            #[cfg(debug_assertions)]
            visited: 2,
            ..Default::default()
        },
    );
    data::LoadReport { records, fields }
}
#[test]
fn kept_second_bell_reaches_the_pinned_summit() {
    let bytes = save();
    let (s, report) = Sim::load_reported::<Continued>(&bytes).unwrap();
    eprintln!("report={report:?}");
    assert_eq!(s.tick(), Tick(264));
    assert_eq!(s.world().resource::<RunState>().bells_rung, 2);
    assert_eq!(report, expected());
    check::<Continued>(
        &[Fixture {
            save: &bytes,
            report: expected(),
            drive: summit,
            hash: SUMMIT,
        }],
        None,
    )
    .unwrap();
    let hashes = drive_from_save::<Continued>(&bytes, &drive(), &Content::default()).unwrap();
    assert_eq!(hashes.last().unwrap().world, SUMMIT);
}
#[test]
fn kept_release_requires_its_steps() {
    assert!(Sim::load::<exact_game_belfry::Belfry>(&save()).is_err());
}

#[test]
fn historical_writer_loads_without_reencoding_its_save() {
    let bytes = &unhex(include_str!("fixtures/historical-264.save.hex"))[..];
    let mut expected = data::LoadReport::default();
    expected.records.push(data::RecordChange {
        id: data::record_id(&BelfryArgs::shape()),
        #[cfg(debug_assertions)]
        visited: 2,
        ..Default::default()
    });
    let sim = Sim::load::<exact_game_belfry::Belfry>(bytes).unwrap();
    assert_eq!(sim.tick(), Tick(264));
    assert_eq!(sim.hash(), 0xa13f2d5544827d16);
    let drive = unhex(include_str!("fixtures/historical-324.drive.hex"));
    let decoded: Drive = data::decode(&drive).unwrap();
    assert_eq!(decoded.arguments, data::encode(&BelfryArgs::default()));
    assert_eq!(decoded.pins[0].tick, Tick(324));
    assert_eq!(
        drive_from_save::<exact_game_belfry::Belfry>(bytes, &drive, &Content::default()).unwrap()
            [0]
        .world,
        0x179cdd40c0c62163
    );
    check::<exact_game_belfry::Belfry>(
        &[Fixture {
            save: bytes,
            report: expected,
            drive: |s| s.step(60),
            hash: 0x179cdd40c0c62163,
        }],
        None,
    )
    .unwrap();
}
