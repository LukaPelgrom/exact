use super::physics::*;
use super::{
    first_inertia, inverse_inertia, spin, spin_rate, Joint, Mass, RigidBody, Vector, Velocity,
    BALL_INERTIA_FACTOR, NO_TURN, TURN, UNIT_BALL_MASS,
};
use exact_game_core::{Game, Identity, Input, Sim, Transform, World};
use exact_game_math::{Pose, Vec3};

struct Scene;
impl Game for Scene {
    type Args = ();
    fn registration() -> Registration {
        register(Registration::new())
    }
    fn setup(w: &mut World, _: &()) {
        initialize(
            w,
            Some(Limits {
                max_bodies: 96,
                max_colliders: 96,
                max_entity_slots: 256,
                max_map_row_slots: 64,
                max_active_pairs: 64,
                max_manifolds: 64,
                max_touching_pairs: 64,
                max_constraint_rows: 256,
                max_joints: 4,
                max_scratch_bytes: 1 << 20,
                ..Limits::default()
            }),
        );
    }
    fn tick(w: &mut World, _: &Input, _: &()) {
        step(w).unwrap();
    }
}

fn sphere(radius: f32) -> BodyShape {
    BodyShape::new(Shape::Sphere { radius })
}

#[test]
fn authoring_refuses_a_bad_part_before_writing_a_root_or_a_child() {
    let mut sim = Sim::new::<Scene>((), 0, Identity::default()).unwrap();
    let before = sim.save();
    sim.edit(|w| {
        let parts = [sphere(0.5), sphere(-1.)];
        assert_eq!(
            spawn_body(w, BodyDef::new(Motion::Dynamic, Pose::IDENTITY), &parts),
            Err(StepError::Invalid("body shape"))
        );
    });
    assert_eq!(sim.save(), before);
}

#[test]
fn a_compound_shape_edit_retains_the_part_key_and_refuses_atomically() {
    let mut sim = Sim::new::<Scene>((), 0, Identity::default()).unwrap();
    let root = sim.edit(|w| {
        let mut part = sphere(0.5);
        part.pose.translation = Vec3::X;
        spawn_body(
            w,
            BodyDef::new(Motion::Dynamic, Pose::IDENTITY),
            &[sphere(0.5), part],
        )
        .unwrap()
    });
    sim.step(1);
    let part = sim.edit(|w| w.children(root).nth(1).unwrap());
    let before = sim.save();
    sim.edit(|w| {
        assert_eq!(
            replace_shape(w, root, 1, sphere(-1.), BodyMass::Density(1.)),
            Err(StepError::Invalid("body shape"))
        );
    });
    assert_eq!(sim.save(), before);
    sim.edit(|w| {
        replace_shape(w, root, 1, sphere(0.25), BodyMass::Density(2.)).unwrap();
        assert_eq!(w.children(root).nth(1), Some(part));
    });
    let mut loaded = Sim::load::<Scene>(&sim.save()).unwrap();
    sim.step(24);
    loaded.step(24);
    assert_eq!(sim.save(), loaded.save());
    sim.edit(|w| {
        assert!(w.require::<Transform>(root).0.translation.y < -0.3);
        remove_body(w, root).unwrap();
        assert!(!w.alive(part));
    });
}

#[test]
fn changing_motion_can_resume_dynamic_motion() {
    let mut sim = Sim::new::<Scene>((), 0, Identity::default()).unwrap();
    let root = sim.edit(|w| {
        spawn_body(
            w,
            BodyDef::new(Motion::Static, Pose::IDENTITY),
            &[sphere(0.5)],
        )
        .unwrap()
    });
    sim.step(30);
    sim.edit(|w| {
        assert_eq!(w.require::<Transform>(root).0.translation, Vec3::ZERO);
        set_motion(w, root, Motion::Dynamic).unwrap();
    });
    let mut load = Sim::load::<Scene>(&sim.save()).unwrap();
    load.step(30);
    sim.step(30);
    assert_eq!(load.save(), sim.save());
    sim.edit(|w| assert!(w.require::<Transform>(root).0.translation.y < -1.));
}

#[test]
fn mass_and_inertia_follow_density_and_explicit_lock() {
    let mut sim = Sim::new::<Scene>((), 0, Identity::default()).unwrap();
    sim.edit(|w| {
        let mut def = BodyDef::new(Motion::Dynamic, Pose::IDENTITY);
        def.mass = BodyMass::Density(2.);
        let mut part = sphere(0.5);
        part.pose.translation = Vec3::X;
        let body = spawn_body(w, def, &[part]).unwrap();
        let mass = *w.require::<Mass>(body);
        assert!((mass.inv_mass - (2. * UNIT_BALL_MASS).recip()).abs() < 1e-5);
        assert!(
            (inverse_inertia(mass) - (2. * UNIT_BALL_MASS * BALL_INERTIA_FACTOR).recip()).abs()
                < 1e-4
        );
        assert_eq!(mass.local_centre[0], 1.);

        let locked = Mass {
            inv_mass: 2.,
            ..Default::default()
        };
        replace_shape(w, body, 0, sphere(0.8), BodyMass::Explicit(locked)).unwrap();
        apply_impulse(w, body, Vector::X, Some(Vector::Y)).unwrap();
        let v = *w.require::<Velocity>(body);
        assert_eq!(v.linear[0], 2.);
        assert_eq!(spin(v), 0.);
    });
}

#[test]
fn every_nonzero_load_wakes_and_zero_loads_preserve_sleep() {
    type Edit = fn(&mut World, exact_game_core::Entity) -> Result<(), StepError>;
    let edits: [Edit; 5] = [
        |w, e| apply_force(w, e, Vector::X, None),
        |w, e| apply_force(w, e, Vector::X, Some(Vector::Y)),
        |w, e| apply_torque(w, e, TURN),
        |w, e| apply_impulse(w, e, Vector::X, None),
        |w, e| apply_impulse(w, e, Vector::X, Some(Vector::Y)),
    ];
    let mut sim = Sim::new::<Scene>((), 0, Identity::default()).unwrap();
    sim.hold_confirmation();
    let body = sim.edit(|w| {
        let mut def = BodyDef::new(Motion::Dynamic, Pose::IDENTITY);
        def.gravity_scale = 0.;
        spawn_body(w, def, &[sphere(0.5)]).unwrap()
    });
    sim.step(90);
    let checkpoint = sim.checkpoint();
    let before = sim.save();
    assert_eq!(sim.world().require::<Velocity>(body).flags, FLAG_ASLEEP);
    sim.edit(|w| {
        apply_force(w, body, Vector::ZERO, Some(Vector::Y)).unwrap();
        apply_torque(w, body, NO_TURN).unwrap();
        apply_impulse(w, body, Vector::ZERO, None).unwrap();
    });
    assert_eq!(sim.save(), before);
    for (index, edit) in edits.into_iter().enumerate() {
        sim.edit(|w| edit(w, body).unwrap());
        let v = *sim.world().require::<Velocity>(body);
        assert_eq!((v.flags, v.quiet_ticks), (0, 0), "edit {index} must wake");
        let mut load = Sim::load::<Scene>(&sim.save()).unwrap();
        sim.step(1);
        load.step(1);
        assert_eq!(sim.save(), load.save());
        let v = *sim.world().require::<Velocity>(body);
        match index {
            0 | 3 => assert!(v.linear[0] > 0. && spin(v) == 0.),
            1 | 4 => assert!(v.linear[0] > 0. && spin(v) < 0.),
            _ => assert!(v.linear[0] == 0. && spin(v) > 0.),
        }
        sim.restore(&checkpoint).unwrap();
        assert_eq!(sim.save(), before);
    }
}

#[test]
fn sleep_permission_survives_a_save() {
    let mut sim = Sim::new::<Scene>((), 0, Identity::default()).unwrap();
    let body = sim.edit(|w| {
        let mut def = BodyDef::new(Motion::Dynamic, Pose::IDENTITY);
        def.gravity_scale = 0.;
        def.sleep_allowed = false;
        spawn_body(w, def, &[sphere(0.5)]).unwrap()
    });
    sim.step(60);
    let mut load = Sim::load::<Scene>(&sim.save()).unwrap();
    sim.step(90);
    load.step(90);
    assert_eq!(sim.save(), load.save());
    let v = *sim.world().require::<Velocity>(body);
    assert_eq!((v.flags, v.quiet_ticks), (0, 0));
}

#[cfg(debug_assertions)]
#[test]
fn a_force_changes_at_most_two_saved_rows_independent_of_retained_bodies() {
    use std::time::Instant;
    for bodies in [8, 64] {
        let mut sim = Sim::new::<Scene>((), 0, Identity::default()).unwrap();
        let roots: Vec<_> = sim.edit(|w| {
            (0..bodies)
                .map(|i| {
                    let pose = Pose {
                        translation: Vec3::X * i as f32 * 3.,
                        ..Pose::IDENTITY
                    };
                    let mut def = BodyDef::new(Motion::Dynamic, pose);
                    def.gravity_scale = 0.;
                    spawn_body(w, def, &[sphere(0.5)]).unwrap()
                })
                .collect()
        });
        sim.step(90);
        let passes = |seen| (1..=2).contains(&seen);
        sim.reset_counters();
        let start = Instant::now();
        sim.edit(|w| apply_force(w, roots[0], Vector::X, None).unwrap());
        let count = sim.counters().rows_written();
        println!(
            "force on one of {bodies} bodies: {count} rows, {} ns",
            start.elapsed().as_nanos()
        );
        assert!(passes(count), "one force has {count} row writes");
        sim.reset_counters();
        sim.edit(|w| {
            for root in roots {
                apply_force(w, root, Vector::X, None).unwrap();
            }
        });
        let seen = sim.counters().rows_written();
        assert!(
            !passes(seen),
            "the seed applying the same force to every root passes"
        );
    }
}

#[test]
fn representable_inverse_inertia_admits_a_small_solid() {
    let mut sim = Sim::new::<Scene>((), 0, Identity::default()).unwrap();
    sim.edit(|w| {
        let body = spawn_body(
            w,
            BodyDef::new(Motion::Dynamic, Pose::IDENTITY),
            &[sphere(0.00001)],
        )
        .unwrap();
        let mass = *w.require::<Mass>(body);
        assert!(mass.inv_mass.is_finite() && mass.inv_mass > 1e8);
        assert!(inverse_inertia(mass).is_finite() && inverse_inertia(mass) > 1e18);
    });
}

#[cfg(debug_assertions)]
#[test]
fn authoring_work_is_bounded_by_the_edited_assembly() {
    use exact_game_core::Entity;
    type Edit = fn(&mut World, Entity);
    // The boundary compares each marked row of an indexed entity with the
    // row its proxy was read from, so an unchanged write is owed nothing: a
    // replaced part's rows and a removed body's rows each cost their probes.
    // A marked pose with no proxy of its own is asked whether it is a body or
    // a collider before its descendants are compared.
    const CASES: [(&str, u64, u64, Edit); 9] = [
        ("spawn", 18, 241, |w, _| {
            spawn_body(
                w,
                BodyDef::new(Motion::Dynamic, Pose::IDENTITY),
                &[sphere(0.5)],
            )
            .unwrap();
        }),
        ("replace", 5, 145, |w, e| {
            replace_shape(w, e, 0, sphere(0.375), BodyMass::Density(1.)).unwrap();
        }),
        ("motion", 3, 96, |w, e| {
            set_motion(w, e, Motion::Static).unwrap()
        }),
        ("remove", 17, 110, |w, e| remove_body(w, e).unwrap()),
        ("force-centre", 2, 96, |w, e| {
            apply_force(w, e, Vector::X, None).unwrap()
        }),
        ("force-point", 2, 96, |w, e| {
            apply_force(w, e, Vector::X, Some(Vector::Y)).unwrap()
        }),
        ("torque", 2, 96, |w, e| apply_torque(w, e, TURN).unwrap()),
        ("impulse-centre", 1, 96, |w, e| {
            apply_impulse(w, e, Vector::X, None).unwrap()
        }),
        ("impulse-point", 1, 96, |w, e| {
            apply_impulse(w, e, Vector::X, Some(Vector::Y)).unwrap()
        }),
    ];
    let mut smallest = Vec::new();
    let mut failures = Vec::new();
    for count in [8, 64] {
        let mut sim = Sim::new::<Scene>((), 0, Identity::default()).unwrap();
        sim.hold_confirmation();
        let roots = sim.edit(|w| {
            (0..count)
                .map(|i| {
                    let pose = Pose {
                        translation: Vec3::X * i as f32 * 3.,
                        ..Pose::IDENTITY
                    };
                    let mut definition = BodyDef::new(Motion::Dynamic, pose);
                    definition.gravity_scale = 0.;
                    spawn_body(w, definition, &[sphere(0.5)]).unwrap()
                })
                .collect::<Vec<_>>()
        });
        sim.step(90);
        let checkpoint = sim.checkpoint();
        for (i, (name, writes, probes, edit)) in CASES.into_iter().enumerate() {
            let passes = |(written, probed)| written <= writes && probed <= probes;
            let run = |sim: &mut Sim, scan_world: bool| {
                sim.reset_counters();
                let start = std::time::Instant::now();
                sim.edit(|w| {
                    if scan_world {
                        for _ in 0..64 {
                            for &root in &roots {
                                std::hint::black_box(w.alive(root));
                            }
                        }
                    }
                    edit(w, roots[0]);
                });
                let work = sim.counters();
                (
                    (
                        work.rows_written(),
                        work.allocator_probes() + work.presence_probes(),
                    ),
                    start.elapsed().as_nanos(),
                )
            };
            let (work, elapsed) = run(&mut sim, false);
            println!("{count} retained {name}: writes/probes {work:?}, {elapsed} ns");
            if !passes(work) {
                failures.push(format!("{name} at {count} exceeds its count bound"));
            }
            if count == 8 {
                smallest.push(work);
            } else if work != smallest[i] {
                failures.push(format!("{name} depends on retained bodies"));
            }
            sim.restore(&checkpoint).unwrap();
            let (seeded, _) = run(&mut sim, true);
            if passes(seeded) {
                failures.push(format!(
                    "{name}: seed scanning retained roots meets the same bound"
                ));
            }
            sim.restore(&checkpoint).unwrap();
        }
    }
    assert!(failures.is_empty(), "{failures:?}");
}

/// Typed loads and motion changes read a compound root's mass as the step
/// does: a dynamic root without a mass row takes its parts' density mass.
#[test]
fn a_compound_root_without_a_mass_row_takes_loads() {
    let mut sim = Sim::new::<Scene>((), 0, Identity::default()).unwrap();
    sim.edit(|w| {
        let root = w.spawn((Transform(Pose::IDENTITY),));
        set(
            w,
            root,
            RigidBody {
                motion_kind: MotionKind::DYNAMIC,
                ..Default::default()
            },
        );
        let child = w.spawn((
            Transform(Pose::IDENTITY),
            exact_game_collide::Collider::new(Shape::Sphere { radius: 0.5 }),
        ));
        w.set_parent(child, Some(root)).unwrap();
        let impulse = Vector {
            x: 1.,
            ..Vector::default()
        };
        // Whether the step gives the root a mass decides the typed call.
        let massive = step(w).is_ok();
        assert_eq!(apply_impulse(w, root, impulse, None).is_ok(), massive);
        assert_eq!(apply_force(w, root, impulse, None).is_ok(), massive);
        println!("the step admits the compound: {massive}");
    });
}

/// A collider below an intermediate transform is validated by a motion change
/// as the step validates it; the refusal leaves every row as it was.
#[test]
fn a_motion_change_validates_every_collider_the_root_owns() {
    let mut sim = Sim::new::<Scene>((), 0, Identity::default()).unwrap();
    let root = sim.edit(|w| {
        let root = spawn_body(
            w,
            BodyDef::new(Motion::Static, Pose::IDENTITY),
            &[sphere(0.5)],
        )
        .unwrap();
        let middle = w.spawn((Transform(Pose::IDENTITY),));
        w.set_parent(middle, Some(root)).unwrap();
        let tables = 2;
        let terrain = w.spawn((
            Transform(Pose::IDENTITY),
            exact_game_collide::Collider::new(Shape::Sphere { radius: 1. }),
            ShapeRef {
                table_kind: tables,
                ordinal: 0,
            },
        ));
        w.set_parent(terrain, Some(middle)).unwrap();
        root
    });
    let saved = sim.save();
    let refused = sim.edit(|w| set_motion(w, root, Motion::Kinematic));
    assert!(
        refused.is_err(),
        "a nested terrain part refuses a moving body"
    );
    assert_eq!(sim.save(), saved, "the refused change leaves every row");
}

/// A large rate over a small tick is a small turn, admitted; a typed hold
/// writes the saved command a raw write of the same pose writes.
#[test]
fn a_one_radian_tick_is_admitted_and_a_typed_hold_is_the_raw_row() {
    let mut sim = Sim::new::<Scene>((), 0, Identity::default()).unwrap();
    sim.edit(|w| {
        let mut c = *w.resource::<PhysicsConfig>();
        c.dt = 1e-20;
        w.insert_resource(c);
        let root = spawn_body(
            w,
            BodyDef::new(Motion::Kinematic, Pose::IDENTITY),
            &[sphere(0.5)],
        )
        .unwrap();
        let fast = KinematicMotion::Velocity {
            linear: Vector::default(),
            angular: spin_rate(1e20),
        };
        assert_eq!(move_kinematic(w, root, fast), Ok(()));
        let half = KinematicMotion::Velocity {
            linear: Vector::default(),
            angular: spin_rate(4e20),
        };
        assert!(
            move_kinematic(w, root, half).is_err(),
            "four radians is refused"
        );
        assert_eq!(
            move_kinematic(w, root, KinematicMotion::Pose(Pose::IDENTITY)),
            Ok(())
        );
        let typed = *w.get::<KinematicTarget>(root).unwrap();
        assert_eq!(typed.active, 1);
        assert_eq!(typed.pose, Pose::IDENTITY);
    });
}

/// What a game reads and sets without touching inverse rows: mass and
/// inertia, sleep, damping after spawn, and a collider's body.
#[test]
fn a_game_reads_mass_sleep_and_bodies_and_sets_damping() {
    let mut sim = Sim::new::<Scene>((), 0, Identity::default()).unwrap();
    let (root, part) = sim.edit(|w| {
        let mut def = BodyDef::new(Motion::Dynamic, Pose::IDENTITY);
        def.gravity_scale = 0.;
        let mut offset = sphere(0.5);
        offset.pose.translation = Vec3::X;
        let root = spawn_body(w, def, &[sphere(0.5), offset]).unwrap();
        (root, body_parts(w, root).nth(1).unwrap())
    });
    let (props, mass) = sim.edit(|w| {
        (
            mass_properties_of(w, root).unwrap(),
            *w.require::<Mass>(root),
        )
    });
    assert_eq!(props.mass, mass.inv_mass.recip());
    assert_eq!(props.mass, 2. * UNIT_BALL_MASS);
    assert_eq!(inverse_inertia(mass).recip(), first_inertia(props.inertia));
    sim.edit(|w| {
        assert_eq!(body_of(w, part), Some(root));
        assert_eq!(body_of(w, root), Some(root));
        let _: Option<exact_game_core::Ref<'_, Collider>> = w.get::<Collider>(part);
        assert!(!is_asleep(w, root).unwrap());
        assert_eq!(
            set_damping(w, root, -1., 0.),
            Err(StepError::Invalid("body coefficients"))
        );
        set_damping(w, root, 0.5, 0.25).unwrap();
        let rigid = *w.require::<RigidBody>(root);
        assert_eq!((rigid.linear_damping, rigid.angular_damping), (0.5, 0.25));
    });
    sim.step(120);
    sim.edit(|w| assert!(is_asleep(w, root).unwrap()));
    sim.edit(|w| set_damping(w, root, 0.5, 0.25).unwrap());
    sim.step(1);
    sim.edit(|w| {
        assert!(
            is_asleep(w, root).unwrap(),
            "the same damping wakes nothing"
        )
    });
}

/// A world that registers the rolling resistance column.
struct RollingScene;
impl Game for RollingScene {
    type Args = ();
    fn registration() -> Registration {
        register_rolling(Registration::new())
    }
    fn setup(w: &mut World, _: &()) {
        initialize(w, Some(Limits::sized(16, 64, 4)));
    }
    fn tick(w: &mut World, _: &Input, _: &()) {
        step(w).unwrap();
    }
}

/// `spawn_joint` holds a pinned body at its pivot against gravity, and refuses
/// a joint the step would refuse before it spawns anything.
#[test]
fn a_spawned_pin_holds_its_body_and_a_bad_joint_writes_nothing() {
    let mut sim = Sim::new::<Scene>((), 0, Identity::default()).unwrap();
    let (pivot, bob) = sim.edit(|w| {
        let mut ghost = sphere(0.1);
        ghost.layers = 0;
        ghost.touches = 0;
        let pivot = spawn_body(w, BodyDef::new(Motion::Static, Pose::IDENTITY), &[ghost]).unwrap();
        let bob = spawn_body(
            w,
            BodyDef::new(Motion::Dynamic, Pose::IDENTITY),
            &[sphere(0.5)],
        );
        (pivot, bob.unwrap())
    });
    let before = sim.save();
    sim.edit(|w| {
        let refused = |w: &mut World, def| spawn_joint(w, def).unwrap_err();
        let pair = StepError::Invalid("pair endpoints");
        assert_eq!(refused(w, JointDef::pin(bob, bob)), pair);
        let joint = StepError::Invalid("joint");
        assert_eq!(refused(w, JointDef::distance(pivot, bob, -0.5)), joint);
        let mut stiff = JointDef::pin(pivot, bob);
        stiff.hertz = 1_000.;
        assert_eq!(refused(w, stiff), joint);
        let mut negative = JointDef::pin(pivot, bob);
        negative.damping_ratio = -1.;
        assert_eq!(refused(w, negative), joint);
    });
    assert_eq!(sim.save(), before, "a refused joint writes nothing");
    sim.edit(|w| {
        let loose = w.spawn(());
        let root = StepError::Invalid("body root");
        assert_eq!(spawn_joint(w, JointDef::pin(pivot, loose)), Err(root));
    });
    let free = |sim: &mut Sim| sim.world().require::<Transform>(bob).0.translation;
    let mut unpinned = Sim::load::<Scene>(&before).unwrap();
    unpinned.step(30);
    sim.edit(|w| spawn_joint(w, JointDef::pin(pivot, bob)).unwrap());
    sim.step(30);
    let held = free(&mut sim);
    assert!(held.length() < 0.01, "the pinned body moved to {held:?}");
    let fell = free(&mut unpinned);
    assert!(fell.y < -1., "without the pin the body falls: {fell:?}");
}

/// `set_rolling_resistance` writes the arm on every part of a root, refuses a
/// world without the column, a bad arm and an entity that is not a root, and
/// a second write of the same arm wakes nothing.
#[test]
fn rolling_resistance_is_set_on_every_part_and_refused_by_name() {
    let mut plain = Sim::new::<Scene>((), 0, Identity::default()).unwrap();
    plain.edit(|w| {
        let def = BodyDef::new(Motion::Dynamic, Pose::IDENTITY);
        let ball = spawn_body(w, def, &[sphere(0.25)]).unwrap();
        let unregistered = StepError::Invalid("rolling resistance requires register_rolling");
        assert_eq!(set_rolling_resistance(w, ball, 0.05), Err(unregistered));
    });
    let mut sim = Sim::new::<RollingScene>((), 0, Identity::default()).unwrap();
    let (root, parts) = sim.edit(|w| {
        let mut def = BodyDef::new(Motion::Dynamic, Pose::IDENTITY);
        def.gravity_scale = 0.;
        let mut offset = sphere(0.25);
        offset.pose.translation = Vec3::X;
        let root = spawn_body(w, def, &[sphere(0.25), offset]).unwrap();
        let bad = StepError::Invalid("rolling resistance");
        assert_eq!(set_rolling_resistance(w, root, -0.1), Err(bad));
        let nan = StepError::Invalid("nonfinite scalar");
        assert_eq!(set_rolling_resistance(w, root, f32::NAN), Err(nan));
        let loose = w.spawn(());
        let not_root = StepError::Invalid("body root");
        assert_eq!(set_rolling_resistance(w, loose, 0.05), Err(not_root));
        set_rolling_resistance(w, root, 0.08).unwrap();
        (root, body_parts(w, root).collect::<Vec<_>>())
    });
    sim.edit(|w| {
        assert_eq!(parts.len(), 2);
        for &part in &parts {
            assert_eq!(w.require::<RollingResistance>(part).arm, 0.08);
        }
        assert!(w.get::<RollingResistance>(root).is_none());
    });
    sim.step(120);
    sim.edit(|w| assert!(is_asleep(w, root).unwrap()));
    sim.edit(|w| set_rolling_resistance(w, root, 0.08).unwrap());
    sim.step(1);
    sim.edit(|w| assert!(is_asleep(w, root).unwrap(), "the same arm wakes nothing"));
}

/// A spring whose derived coefficients are not finite (a damping ratio that
/// overflows when doubled) is refused by `spawn_joint` before it spawns, and
/// by the step when the same row is written raw: one check serves both.
#[test]
fn a_spring_with_coefficients_out_of_range_is_refused_by_both_paths() {
    let mut sim = Sim::new::<Scene>((), 0, Identity::default()).unwrap();
    let (pivot, bob) = sim.edit(|w| {
        let def = |motion| BodyDef::new(motion, Pose::IDENTITY);
        let pivot = spawn_body(w, def(Motion::Static), &[sphere(0.1)]).unwrap();
        let bob = spawn_body(w, def(Motion::Dynamic), &[sphere(0.5)]).unwrap();
        (pivot, bob)
    });
    let mut spring = JointDef::pin(pivot, bob);
    spring.hertz = 1.;
    spring.damping_ratio = f32::MAX;
    let before = sim.save();
    let coefficients = StepError::Invalid("joint coefficients");
    sim.edit(|w| assert_eq!(spawn_joint(w, spring), Err(coefficients)));
    assert_eq!(sim.save(), before, "a refused joint writes nothing");
    let refused = sim.edit(|w| {
        let raw = w.spawn(());
        set(
            w,
            raw,
            Joint {
                endpoints: spring.endpoints.map(EntityKey::from_entity),
                hertz: spring.hertz,
                damping_ratio: spring.damping_ratio,
                ..Default::default()
            },
        );
        step(w)
    });
    assert_eq!(refused.unwrap_err(), coefficients);
}

/// Rolling resistance reaches every collider a root owns: the root's own
/// collider, a direct part and a part below an intermediate transform.
#[test]
fn rolling_resistance_reaches_every_collider_the_root_owns() {
    let mut sim = Sim::new::<RollingScene>((), 0, Identity::default()).unwrap();
    sim.edit(|w| {
        let collider = |radius| exact_game_collide::Collider::new(Shape::Sphere { radius });
        let root = w.spawn((Transform(Pose::IDENTITY), collider(0.5)));
        set(
            w,
            root,
            RigidBody {
                motion_kind: MotionKind::DYNAMIC,
                ..Default::default()
            },
        );
        let direct = w.spawn((Transform(Pose::IDENTITY), collider(0.25)));
        w.set_parent(direct, Some(root)).unwrap();
        let middle = w.spawn((Transform(Pose::IDENTITY),));
        w.set_parent(middle, Some(root)).unwrap();
        let deep = w.spawn((Transform(Pose::IDENTITY), collider(0.25)));
        w.set_parent(deep, Some(middle)).unwrap();
        set_rolling_resistance(w, root, 0.05).unwrap();
        for part in [root, direct, deep] {
            let arm = w.get::<RollingResistance>(part).map(|r| r.arm);
            assert_eq!(arm, Some(0.05), "part {part:?}");
        }
        assert!(w.get::<RollingResistance>(middle).is_none());
        let bare = spawn_body(
            w,
            BodyDef::new(Motion::Dynamic, Pose::IDENTITY),
            &[sphere(0.5), sphere(0.25)],
        )
        .unwrap();
        for part in body_parts(w, bare).collect::<Vec<_>>() {
            w.despawn(part);
        }
        let none = StepError::Invalid("body parts");
        assert_eq!(set_rolling_resistance(w, bare, 0.05), Err(none));
    });
}

/// Writing the arm a part already rolls with, the zero of a part with no row
/// included, writes no row: the save is byte for byte the same.
#[test]
fn writing_the_effective_rolling_arm_changes_nothing_saved() {
    let mut sim = Sim::new::<RollingScene>((), 0, Identity::default()).unwrap();
    let root = sim.edit(|w| {
        let mut def = BodyDef::new(Motion::Dynamic, Pose::IDENTITY);
        def.gravity_scale = 0.;
        spawn_body(w, def, &[sphere(0.25), sphere(0.25)]).unwrap()
    });
    let before = sim.save();
    sim.edit(|w| set_rolling_resistance(w, root, 0.).unwrap());
    assert_eq!(sim.save(), before, "the default arm wrote a row");
}

/// A rolling arm on a body root that is no collider would govern no contact:
/// the step refuses it by name and writes nothing; a zero arm there is none.
#[test]
fn a_rolling_arm_on_a_root_with_no_collider_is_refused_by_the_step() {
    let mut sim = Sim::new::<RollingScene>((), 0, Identity::default()).unwrap();
    let root = sim.edit(|w| {
        let def = BodyDef::new(Motion::Dynamic, Pose::IDENTITY);
        spawn_body(w, def, &[sphere(0.25), sphere(0.25)]).unwrap()
    });
    sim.step(1);
    sim.edit(|w| w.insert(root, RollingResistance { arm: 0. }));
    sim.step(1);
    sim.edit(|w| w.insert(root, RollingResistance { arm: 0.05 }));
    let before = sim.save();
    let named = StepError::Invalid("rolling resistance on a root with no collider");
    assert_eq!(sim.edit(step).unwrap_err(), named);
    assert_eq!(sim.save(), before, "the refused step wrote saved state");
    let mut cold = Sim::load::<RollingScene>(&before).unwrap();
    assert_eq!(cold.edit(step).unwrap_err(), named, "a load refuses it too");
    sim.edit(|w| w.insert(root, RollingResistance { arm: 0. }));
    let mut loaded = Sim::load::<RollingScene>(&sim.save()).unwrap();
    sim.step(2);
    loaded.step(2);
    assert_eq!(sim.save(), loaded.save());
}

/// A collider under an entity that is no body has no root and no rigid frame
/// (LLP 1188 D1): its pose is the collide crate's, which may scale a box, and
/// the step leaves it alone, on a fresh world and after an edit, wherever the
/// scale is on its path. Under a rigid root the same pose is refused by name.
#[test]
fn a_scaled_collider_no_root_owns_does_not_stop_the_step() {
    let scaled = Pose {
        scale: Vec3::splat(2.),
        ..Pose::IDENTITY
    };
    let collider = || exact_game_collide::Collider::new(Shape::Sphere { radius: 0.5 });
    for (parent, child, later) in [
        (Pose::IDENTITY, scaled, false),
        (scaled, Pose::IDENTITY, false),
        (Pose::IDENTITY, Pose::IDENTITY, true),
    ] {
        let mut sim = Sim::new::<Scene>((), 0, Identity::default()).unwrap();
        let part = sim.edit(|w| {
            spawn_body(
                w,
                BodyDef::new(Motion::Dynamic, Pose::IDENTITY),
                &[sphere(0.5)],
            )
            .unwrap();
            let top = w.spawn(Transform(Pose::IDENTITY));
            let parent = w.spawn(Transform(parent));
            w.set_parent(parent, Some(top)).unwrap();
            let part = w.spawn((Transform(child), collider()));
            w.set_parent(part, Some(parent)).unwrap();
            part
        });
        if later {
            sim.edit(|w| step(w).map(drop)).unwrap();
            sim.edit(|w| w.insert(part, Transform(scaled)));
        }
        let result = sim.edit(|w| step(w).map(drop));
        assert_eq!(
            result,
            Ok(()),
            "parent {parent:?}, child {child:?}, later {later}"
        );
    }
    let mut sim = Sim::new::<Scene>((), 0, Identity::default()).unwrap();
    let result = sim.edit(|w| {
        let root = w.spawn((Transform(Pose::IDENTITY),));
        let body = RigidBody {
            motion_kind: MotionKind::DYNAMIC,
            ..Default::default()
        };
        set(w, root, body);
        let part = w.spawn((Transform(scaled), collider()));
        w.set_parent(part, Some(root)).unwrap();
        step(w).map(drop)
    });
    assert_eq!(result, Err(StepError::Invalid("rigid pose")));
}
