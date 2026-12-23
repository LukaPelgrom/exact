use exact_game_physics_3d as physics;
#[path = "../../core/tests/shared/authoring.rs"]
mod authoring;
mod common;

type Vector = exact_game_math::Vec3;
type Velocity = physics::Velocity3D;
type Mass = physics::MassProps3D;
const TURN: Vector = Vector::Z;
const NO_TURN: Vector = Vector::ZERO;
const UNIT_BALL_MASS: f32 = std::f32::consts::PI / 6.;

fn inverse_inertia(mass: Mass) -> f32 {
    mass.inv_inertia[0]
}

const BALL_INERTIA_FACTOR: f32 = 0.1;

fn spin(v: Velocity) -> f32 {
    v.angular[2]
}

type RigidBody = physics::RigidBody3D;
type Joint = physics::Joint3D;

fn spin_rate(rate: f32) -> exact_game_math::Vec3 {
    exact_game_math::Vec3::new(rate, 0., 0.)
}

/// Density mass for a tiny sphere: unit-density inertia would underflow
/// before the density applied, though both inverses are representable.
#[test]
fn density_mass_of_a_tiny_dense_sphere_is_representable() {
    use exact_game_core::{Game, Identity, Input, Sim, World};
    use physics::*;
    struct Tiny;
    impl Game for Tiny {
        type Args = ();
        fn registration() -> Registration {
            register(Registration::new())
        }
        fn setup(w: &mut World, _: &()) {
            initialize(w, None);
        }
        fn tick(_: &mut World, _: &Input, _: &()) {}
    }
    let mut sim = Sim::new::<Tiny>((), 0, Identity::default()).unwrap();
    sim.edit(|w| {
        let mut def = BodyDef::new(Motion::Dynamic, exact_game_math::Pose::IDENTITY);
        def.mass = BodyMass::Density(1e20);
        let shape = BodyShape::new(Shape::Sphere { radius: 1e-10 });
        let root = spawn_body(w, def, &[shape]).expect("representable mass properties");
        let mass = *w.get::<MassProps3D>(root).unwrap();
        let expected_mass = 1e20 * 4. / 3. * std::f64::consts::PI * 1e-30;
        let expected_inertia = 0.4 * expected_mass * 1e-20;
        let close = |a: f32, b: f64| ((f64::from(a) - b) / b).abs() < 1e-5;
        assert!(close(mass.inv_mass, 1. / expected_mass), "{mass:?}");
        assert!(
            close(mass.inv_inertia[0], 1. / expected_inertia),
            "{mass:?}"
        );
        // An ordinary sphere keeps the bits it had.
        let unit = spawn_body(
            w,
            BodyDef::new(Motion::Dynamic, exact_game_math::Pose::IDENTITY),
            &[BodyShape::new(Shape::Sphere { radius: 0.5 })],
        )
        .unwrap();
        let unit = *w.get::<MassProps3D>(unit).unwrap();
        let volume = 4. / 3. * std::f32::consts::PI * 0.125;
        assert_eq!(unit.inv_mass, volume.recip());
    });
}

/// At unit scale the dense sphere and cube would overflow binary32. The
/// large cube would lose precision at subnormal density (LLP 1188 D1).
#[test]
fn density_mass_that_binary32_holds_is_representable() {
    use common::*;
    scene().edit(|w| {
        let close = |a: f32, b: f64| ((f64::from(a) - b) / b).abs() < 1e-5;
        let ball = 2f64.powi(127) * 4. / 3. * std::f64::consts::PI / 512.;
        let tiny = 3. * 2f64.powi(-149);
        for (shape, density, mass, inertia) in [
            (
                Shape::Sphere { radius: 0.125 },
                2f32.powi(127),
                ball,
                0.4 * ball / 64.,
            ),
            (
                Shape::Box {
                    half: Vec3::splat(0.25),
                },
                1e38,
                1e38 / 8.,
                1e38 / 8. * 0.5 / 12.,
            ),
            (
                Shape::Box {
                    half: Vec3::splat(1000.),
                },
                f32::from_bits(3),
                tiny * 8e9,
                tiny * 8e9 * 8e6 / 12.,
            ),
        ] {
            let mut def = BodyDef::new(Motion::Dynamic, Pose::IDENTITY);
            def.mass = BodyMass::Density(density);
            let body = spawn_body(w, def, &[BodyShape::new(shape)]);
            let body = body.unwrap_or_else(|e| panic!("{shape:?} at {density:e}: {e:?}"));
            let got = *w.require::<MassProps3D>(body);
            assert!(close(got.inv_mass, 1. / mass), "{shape:?} {got:?}");
            for axis in 0..3 {
                assert!(
                    close(got.inv_inertia[axis], 1. / inertia),
                    "{shape:?} {got:?}"
                );
            }
        }
    });
}

#[test]
fn density_keeps_the_inertia_of_an_offset_sphere() {
    use common::*;
    scene().edit(|w| {
        let mut def = BodyDef::new(Motion::Dynamic, Pose::IDENTITY);
        def.mass = BodyMass::Density(1.3);
        let shape = BodyShape::new(Shape::Sphere { radius: 0.5 });
        let root = spawn_body(w, def, &[shape]).unwrap();
        // Skipping binary32 rounding here changes the last place of the inverse.
        let expected = (UNIT_BALL_MASS * BALL_INERTIA_FACTOR * 1.3).recip();
        assert_eq!(w.require::<Mass>(root).inv_inertia[..3], [expected; 3]);

        // The offset sets the length scale to one. Inverting the sphere's
        // unit-density moment in binary32 would overflow.
        let radius = 2f32.powi(-26);
        let density = 2f32.powi(100);
        let mut part = BodyShape::new(Shape::Sphere { radius });
        part.pose.translation = Vec3::X;
        replace_shape(w, root, 0, part, BodyMass::Density(density)).unwrap();
        let got = w.require::<Mass>(root);
        let r = f64::from(radius);
        let mass = f64::from(density) * 4. / 3. * std::f64::consts::PI * r.powi(3);
        let inertia = 0.4 * mass * r * r;
        for &x in &got.inv_inertia[..3] {
            assert!((f64::from(x) * inertia - 1.).abs() < 1e-5, "{got:?}");
        }
    });
}

/// A compound child moves with its root alone (LLP 1188 D1), as the planar
/// tier's `a_child_motion_command_is_refused` pins: an active target on a
/// part is refused by name, on the first step or a later one; an inactive
/// one is not.
#[test]
fn a_target_on_a_compound_part_is_refused() {
    use exact_game_core::{Game, Identity, Input, Sim, Transform, World};
    use exact_game_math::{Pose, Vec3};
    use physics::*;
    struct Parts;
    impl Game for Parts {
        type Args = ();
        fn registration() -> Registration {
            register(Registration::new())
        }
        fn setup(w: &mut World, _: &()) {
            let limits = Limits {
                max_bodies: 8,
                max_colliders: 8,
                max_entity_slots: 64,
                max_map_row_slots: 16,
                max_active_pairs: 16,
                max_manifolds: 16,
                max_touching_pairs: 16,
                max_constraint_rows: 64,
                max_joints: 1,
                max_scratch_bytes: 1 << 20,
                ..Limits::default()
            };
            initialize(w, Some(limits));
        }
        fn tick(_: &mut World, _: &Input, _: &()) {}
    }
    for (motion, stepped, active) in [
        (Motion::Dynamic, true, 0),
        (Motion::Dynamic, true, 1),
        (Motion::Dynamic, false, 2),
        (Motion::Kinematic, true, 1),
    ] {
        let mut sim = Sim::new::<Parts>((), 0, Identity::default()).unwrap();
        let part = sim.edit(|w| {
            let shapes = [-1., 1.].map(|x| {
                let mut shape = BodyShape::new(Shape::Box {
                    half: Vec3::splat(0.5),
                });
                shape.pose.translation.x = x;
                shape
            });
            let root = spawn_body(w, BodyDef::new(motion, Pose::IDENTITY), &shapes).unwrap();
            body_parts(w, root).next().unwrap()
        });
        if stepped {
            sim.edit(|w| step(w).map(drop)).unwrap();
        }
        let result = sim.edit(|w| {
            let pose = w.require::<Transform>(part).0;
            w.insert(part, KinematicTarget { active, pose });
            step(w).map(drop)
        });
        let expected = match active {
            0 => Ok(()),
            _ => Err(StepError::Invalid("compound child motion")),
        };
        assert_eq!(
            result, expected,
            "{motion:?}, stepped {stepped}, active {active}"
        );
    }
}

fn first_inertia(i: [f32; 6]) -> f32 {
    i[0]
}

/// A coordinate-axis lock with an invertible block of the other two: the
/// locked axis reads infinite and the block inverts. A lock off the
/// coordinate axes is refused by name.
#[test]
fn the_mass_getter_inverts_the_block_a_coordinate_lock_leaves() {
    use exact_game_collide::Shape;
    use exact_game_core::{Game, Identity, Input, Registration, Sim, World};
    use physics::*;
    struct Scene;
    impl Game for Scene {
        type Args = ();
        fn registration() -> Registration {
            register(Registration::new())
        }
        fn setup(w: &mut World, _: &()) {
            initialize(w, None);
        }
        fn tick(_: &mut World, _: &Input, _: &()) {}
    }
    let mut sim = Sim::new::<Scene>((), 0, Identity::default()).unwrap();
    let read = |sim: &mut Sim, inv_inertia: [f32; 6]| {
        sim.edit(|w| {
            let def = BodyDef::new(Motion::Dynamic, exact_game_math::Pose::IDENTITY);
            let shape = BodyShape::new(Shape::Sphere { radius: 0.5 });
            let root = spawn_body(w, def, &[shape]).unwrap();
            let mass = Mass {
                inv_mass: 1.,
                inv_inertia,
                ..*w.require::<Mass>(root)
            };
            set(w, root, mass);
            mass_properties_of(w, root).map(|p| p.inertia)
        })
    };
    let third = 1. / 3.;
    assert_eq!(
        read(&mut sim, [2., 2., 0., 1., 0., 0.]),
        Ok([
            2. * third as f32,
            2. * third as f32,
            f32::INFINITY,
            -third as f32,
            0.,
            0.
        ])
    );
    assert_eq!(
        read(&mut sim, [2., 0., 0., 0., 0., 0.]),
        Ok([0.5, f32::INFINITY, f32::INFINITY, 0., 0., 0.])
    );
    assert_eq!(
        read(&mut sim, [1., 1., 1., 1., 0., 0.]),
        Err(StepError::Invalid("inertia of a locked oblique axis"))
    );
}
