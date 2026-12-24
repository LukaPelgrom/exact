#![allow(unexpected_cfgs)]
#![cfg(any(exact_delivery_refusals, exact_collide_delivery_refusals))]

use exact_game_collide::{self as collide, Collider, Contact, Contacts, Phase, Ray, Shape};
use exact_game_core::data::refusal::{Argument, Refusal};
use exact_game_core::math::{Pose, Vec3};
use exact_game_core::*;
use exact_game_spatial::Grid;
use std::panic::{catch_unwind, AssertUnwindSafe, UnwindSafe};

struct TestGrid;
impl Grid for TestGrid {
    const CELL: f32 = 4.0;
    const COARSE: u32 = 64;
}

struct TestGame;
impl Game for TestGame {
    type Args = ();
    fn registration() -> Registration {
        collide::register::<TestGrid>(Registration::new())
    }
    fn setup(_: &mut World, _: &()) {}
    fn tick(_: &mut World, _: &Input, _: &()) {}
}

fn encode(r: &Refusal) -> Vec<u8> {
    let mut out = Vec::new();
    r.write::<()>(|chunk| {
        out.extend_from_slice(chunk);
        Ok(())
    })
    .unwrap();
    out
}

fn check_receipt(
    payload: Result<(), Box<dyn std::any::Any + Send>>,
    expected: &Refusal,
) -> Result<(), String> {
    let err = payload.err().ok_or("missing refusal panic")?;
    let got = err
        .downcast_ref::<Refusal>()
        .ok_or("panic payload is not shared Refusal")?;
    if got != expected {
        return Err(format!(
            "refusal mismatch:\n  got:  {got:?}\n  want: {expected:?}"
        ));
    }
    let got_wire = encode(got);
    let want_wire = encode(expected);
    if got_wire != want_wire {
        return Err(format!(
            "wire bytes mismatch:\n  got:  {got_wire:?}\n  want: {want_wire:?}"
        ));
    }
    Ok(())
}

fn check_wire(got_wire: &[u8], expected: &Refusal) -> Result<(), String> {
    if got_wire.is_empty() {
        return Err("missing refusal receipt (empty bytes)".into());
    }
    let want_wire = encode(expected);
    if got_wire != want_wire.as_slice() {
        return Err(format!(
            "wire bytes differ from expected receipt (len {} vs {})",
            got_wire.len(),
            want_wire.len()
        ));
    }
    Ok(())
}

fn check(call: impl FnOnce() + UnwindSafe, expected: Refusal) {
    check_receipt(catch_unwind(call), &expected).unwrap();
}

/// Zeroes every argument value byte while keeping marker, code, tags and length intact.
fn zero_argument_bytes(wire: &[u8]) -> Vec<u8> {
    fn walk(src: &[u8], dst: &mut Vec<u8>, mut at: usize) -> usize {
        dst.extend_from_slice(&src[at..at + 5]);
        at += 5;
        while at < src.len() {
            let tag = src[at];
            dst.push(tag);
            at += 1;
            match tag {
                1 | 4 | 7 => {
                    dst.extend_from_slice(&[0u8; 8]);
                    at += 8;
                }
                2 => {
                    dst.extend_from_slice(&[0u8; 4]);
                    at += 4;
                }
                3 | 6 => {
                    let len = u32::from_le_bytes(src[at..at + 4].try_into().unwrap()) as usize;
                    dst.extend_from_slice(&src[at..at + 4]);
                    dst.resize(dst.len() + len, 0);
                    at += 4 + len;
                }
                5 => at = walk(src, dst, at),
                _ => unreachable!("unknown tag {tag}"),
            }
        }
        at
    }
    let mut dst = vec![wire[0]];
    walk(wire, &mut dst, 1);
    dst
}

#[test]
fn delivery_refusals_encode_complete_code_and_argument_values() {
    let a = Entity {
        index: 3,
        generation: 1,
    };
    let b = Entity {
        index: 7,
        generation: 2,
    };
    check(
        || {
            let _ = Contact::new(a, a, Phase::Began);
        },
        Refusal {
            code: "E0311",
            arguments: vec![Argument::Unsigned(3), Argument::Unsigned(1)],
        },
    );
    check(
        || {
            let _ = Contacts::new(vec![
                Contact::new(a, b, Phase::Began),
                Contact::new(a, b, Phase::Began),
            ]);
        },
        Refusal {
            code: "E0312",
            arguments: vec![
                Argument::Unsigned(3),
                Argument::Unsigned(1),
                Argument::Unsigned(7),
                Argument::Unsigned(2),
                Argument::Text("Began"),
            ],
        },
    );
    let mut sim = Sim::new::<TestGame>((), 1, Identity::default()).unwrap();
    check_receipt(
        catch_unwind(AssertUnwindSafe(|| {
            sim.edit(|w| {
                w.spawn((
                    Transform(Pose::IDENTITY),
                    Collider::new(Shape::Sphere { radius: -1.0 }),
                ));
                w.propagate();
                collide::refresh(w);
            });
        })),
        &Refusal {
            code: "E0301",
            arguments: vec![
                Argument::Unsigned(0),
                Argument::Unsigned(0),
                Argument::Nested(Box::new(Refusal {
                    code: "E0313",
                    arguments: vec![Argument::Nested(Box::new(Refusal {
                        code: "E0302",
                        arguments: vec![Argument::Float((-1.0f32).to_bits())],
                    }))],
                })),
            ],
        },
    )
    .unwrap();
    let mut sim2 = Sim::new::<TestGame>((), 1, Identity::default()).unwrap();
    check_receipt(
        catch_unwind(AssertUnwindSafe(|| {
            sim2.edit(|w| {
                collide::of(w).raycast(&Ray {
                    origin: Vec3::ZERO,
                    direction: Vec3::X,
                    max: -2.5,
                    filter: collide::Filter::layers(u32::MAX),
                });
            });
        })),
        &Refusal {
            code: "E0309",
            arguments: vec![Argument::Float((-2.5f32).to_bits())],
        },
    )
    .unwrap();
    check(
        || {
            let sphere = Shape::Sphere { radius: 1.0 };
            let ball = collide::Placed::new(&sphere, Vec3::ZERO, &Pose::IDENTITY).unwrap();
            let _ = collide::sweep(&ball, Vec3::new(f32::NAN, 1.0, 0.0), &ball);
        },
        Refusal {
            code: "E0306",
            arguments: vec![
                Argument::Float(f32::NAN.to_bits()),
                Argument::Float(1.0f32.to_bits()),
                Argument::Float(0.0f32.to_bits()),
            ],
        },
    );
}

/// A development build's audit refuses a heightfield whose heights changed
/// under its version with E0319, its owner and its version.
#[cfg(debug_assertions)]
fn changed_under_its_version(seeds: &[collide::Seed]) -> Result<(), String> {
    use collide::{Changes, Heightfield};
    let raised = std::cell::Cell::new(0.0);
    let owner = Entity {
        index: 7,
        generation: 3,
    };
    let field = Heightfield::new(owner, 1, Vec3::ZERO, 1.0, [0, 0], [2, 2], |_| raised.get());
    let field = field.versioned(5).seeded(seeds);
    let mut seen = None;
    for _ in 0..2 {
        field.changes(&mut seen, &mut |_, _, _| {});
    }
    raised.set(1.0);
    let shown = catch_unwind(AssertUnwindSafe(|| {
        field.changes(&mut seen, &mut |_, _, _| {});
    }));
    let arguments = [7, 3, 5].map(Argument::Unsigned).to_vec();
    check_receipt(
        shown,
        &Refusal {
            code: "E0319",
            arguments,
        },
    )
}

#[cfg(debug_assertions)]
#[test]
fn a_heightfield_changed_under_its_version_is_refused_with_its_owner_and_version() {
    changed_under_its_version(&[]).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_heightfield_left_unaudited_has_no_receipt() {
    let why = changed_under_its_version(&[collide::Seed::Unaudited]).unwrap_err();
    assert!(why.contains("missing refusal panic"), "{why}");
}

#[test]
fn seeded_zeroed_arguments_are_refused() {
    let expected = Refusal {
        code: "E0311",
        arguments: vec![Argument::Unsigned(3), Argument::Unsigned(1)],
    };
    let good = encode(&expected);
    let zeroed = zero_argument_bytes(&good);
    assert_eq!(zeroed.len(), good.len());
    assert_eq!(&zeroed[..6], &good[..6]);
    assert!(check_wire(&zeroed, &expected)
        .unwrap_err()
        .contains("wire bytes differ"));
}

#[test]
fn seeded_missing_receipt_is_refused() {
    let expected = Refusal {
        code: "E0311",
        arguments: vec![Argument::Unsigned(3), Argument::Unsigned(1)],
    };
    assert!(check_wire(&[], &expected)
        .unwrap_err()
        .contains("missing refusal receipt"));
    let wrong_payload = catch_unwind(|| std::panic::panic_any(encode(&expected)));
    assert!(check_receipt(wrong_payload, &expected)
        .unwrap_err()
        .contains("not shared Refusal"));
}
