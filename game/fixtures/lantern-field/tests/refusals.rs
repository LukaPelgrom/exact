#![allow(unexpected_cfgs)]

use exact_game_camera::{
    look_rotation, Bounds, Director, Follow, Frame, Orbit, Rig, RigTick, Shake,
};
use exact_game_clips::{
    self as clips, Blending, Clip, ClipId, Key, Kind, Library, Mode, Playing, Space, SpaceId,
};
use exact_game_collide::{
    self as collide, Cast, Collider, Contact, Contacts, Filter, Phase, Probe, Ray, Shape,
};
use exact_game_core::math::{Pose, Quat, Vec2, Vec3};
use exact_game_core::*;
use exact_game_input::{Bindings, ConnectionId, Device, Hub, RawEvent};
use exact_game_lantern_field::{start, Args};
use exact_game_physics_kinematic::{self as kinematic, touching, Character};
use exact_game_spatial::{self as spatial, Grid};
use exact_game_steer::{
    arrive, blend_priority, blend_weighted, follow, school_each, seek, Limits as SteerLimits,
    Plane, SchoolRule, Steer,
};
use std::panic::{catch_unwind, AssertUnwindSafe};

#[derive(Clone, Copy, Debug, PartialEq, Data)]
struct Tag(f32);

components! {
    saved: [Tag],
}

struct TestGrid;
impl Grid for TestGrid {
    const CELL: f32 = 4.0;
    const COARSE: u32 = 64;
}

struct TinyLimits;
impl kinematic::Limits for TinyLimits {
    const PAIRS: usize = 1;
}

struct TestGame;
impl Game for TestGame {
    type Args = ();
    fn registration() -> Registration {
        let r = Registration::new().list(list()).list(clips::list());
        kinematic::register::<TinyLimits>(collide::register::<TestGrid>(r))
    }
    fn setup(w: &mut World, _: &()) {
        touching::begin(w);
    }
    fn tick(_: &mut World, _: &Input, _: &()) {}
}

fn sim() -> Sim {
    Sim::new::<TestGame>((), 1, Identity::default()).unwrap()
}

fn rig_tick() -> RigTick {
    let size = Size {
        width: 100.0,
        height: 100.0,
    };
    let safe = Rect {
        x: 0.0,
        y: 0.0,
        width: 100.0,
        height: 100.0,
    };
    RigTick::new(Tick(1), size, safe, Settings::default())
}

fn make_library() -> (Library, ClipId, ClipId, SpaceId) {
    let basic = Clip::build("walk", 10)
        .channel(
            "speed",
            Kind::Number,
            vec![Key::linear(0, 0.0f32), Key::linear(10, 1.0f32)],
        )
        .finish()
        .unwrap();
    let rooted = Clip::build("move", 10)
        .channel(
            "root",
            Kind::Vec3,
            vec![
                Key::linear(0, Vec3::ZERO),
                Key::linear(10, Vec3::new(1.0, 0.0, 0.0)),
            ],
        )
        .root("root")
        .finish()
        .unwrap();
    let (basic_id, rooted_id) = (basic.id(), rooted.id());
    let space = Space::line("loco", &[(0.0, basic_id), (1.0, rooted_id)]);
    let space_id = SpaceId::of("loco");
    let lib = Library::new(vec![basic, rooted], vec![space]).unwrap();
    (lib, basic_id, rooted_id, space_id)
}

fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('\\') => out.push('\\'),
                Some(o) => {
                    out.push('\\');
                    out.push(o);
                }
                None => out.push('\\'),
            }
        } else {
            out.push(c);
        }
    }
    out
}

#[cfg(not(exact_delivery_refusals))]
fn panic_text(f: impl FnOnce()) -> String {
    let err = catch_unwind(AssertUnwindSafe(f)).expect_err("expected refusal panic");
    if let Some(s) = err.downcast_ref::<String>() {
        s.clone()
    } else if let Some(s) = err.downcast_ref::<&str>() {
        (*s).to_string()
    } else {
        panic!("refusal did not panic with a string payload")
    }
}

type Case = (&'static str, Box<dyn FnOnce()>);

fn all_cases() -> Vec<Case> {
    let e3v1 = Entity {
        index: 3,
        generation: 1,
    };
    let e1v0 = Entity {
        index: 1,
        generation: 0,
    };
    let e2v0 = Entity {
        index: 2,
        generation: 0,
    };
    let lim = SteerLimits::new(1.0, 1.0, 60);
    let mut cases: Vec<Case> = Vec::new();
    let mut add = |name: &'static str, f: Box<dyn FnOnce()>| cases.push((name, f));

    // --- collide ---
    add(
        "collide.shear_sphere",
        Box::new(|| {
            let mut s = sim();
            s.edit(|w| {
                let p = w.spawn(Transform(Pose {
                    translation: Vec3::ZERO,
                    rotation: Quat::IDENTITY,
                    scale: Vec3::new(2.0, 1.0, 1.0),
                }));
                let c = w.spawn((
                    Transform(Pose {
                        translation: Vec3::ZERO,
                        rotation: Quat::from_axis_angle(Vec3::Z, 0.5),
                        scale: Vec3::ONE,
                    }),
                    Collider::new(Shape::Sphere { radius: 1.0 }),
                ));
                w.set_parent(c, Some(p)).unwrap();
                w.propagate();
                collide::refresh(w);
            });
        }),
    );
    add(
        "collide.shear_box",
        Box::new(|| {
            let mut s = sim();
            s.edit(|w| {
                let p = w.spawn(Transform(Pose {
                    translation: Vec3::ZERO,
                    rotation: Quat::IDENTITY,
                    scale: Vec3::new(2.0, 1.0, 1.0),
                }));
                let c = w.spawn((
                    Transform(Pose {
                        translation: Vec3::ZERO,
                        rotation: Quat::from_axis_angle(Vec3::Z, 0.5),
                        scale: Vec3::ONE,
                    }),
                    {
                        let mut col = Collider::sensor(Shape::Box {
                            half: Vec3::new(1.0, 2.0, 3.0),
                        });
                        col.offset = Vec3::new(0.5, 0.0, 0.0);
                        col
                    },
                ));
                w.set_parent(c, Some(p)).unwrap();
                w.propagate();
                collide::refresh(w);
            });
        }),
    );
    add(
        "collide.collider_size_sphere",
        Box::new(|| {
            let mut s = sim();
            s.edit(|w| {
                w.spawn((
                    Transform(Pose::IDENTITY),
                    Collider::new(Shape::Sphere { radius: -1.0 }),
                ));
                w.propagate();
                collide::refresh(w);
            });
        }),
    );
    add(
        "collide.collider_size_capsule",
        Box::new(|| {
            let mut s = sim();
            s.edit(|w| {
                w.spawn((
                    Transform(Pose::IDENTITY),
                    Collider::new(Shape::Capsule {
                        radius: 1.0,
                        half_height: -0.5,
                    }),
                ));
                w.propagate();
                collide::refresh(w);
            });
        }),
    );
    add(
        "collide.collider_size_box",
        Box::new(|| {
            let mut s = sim();
            s.edit(|w| {
                w.spawn((
                    Transform(Pose::IDENTITY),
                    Collider::new(Shape::Box {
                        half: Vec3::new(1.0, -2.0, 3.0),
                    }),
                ));
                w.propagate();
                collide::refresh(w);
            });
        }),
    );
    add(
        "collide.collider_pose",
        Box::new(|| {
            let mut s = sim();
            s.edit(|w| {
                w.spawn((
                    Transform(Pose {
                        translation: Vec3::new(f32::NAN, 0.0, 0.0),
                        rotation: Quat::IDENTITY,
                        scale: Vec3::ONE,
                    }),
                    Collider::new(Shape::Sphere { radius: 1.0 }),
                ));
                w.propagate();
                collide::refresh(w);
            });
        }),
    );
    add(
        "collide.collider_stretched",
        Box::new(|| {
            let mut s = sim();
            s.edit(|w| {
                w.spawn((
                    Transform(Pose {
                        translation: Vec3::ZERO,
                        rotation: Quat::IDENTITY,
                        scale: Vec3::new(1.0, 2.0, 1.0),
                    }),
                    Collider::new(Shape::Sphere { radius: 1.0 }),
                ));
                w.propagate();
                collide::refresh(w);
            });
        }),
    );
    add(
        "collide.collider_offset",
        Box::new(|| {
            let mut s = sim();
            s.edit(|w| {
                w.spawn((Transform(Pose::IDENTITY), {
                    let mut col = Collider::new(Shape::Sphere { radius: 1.0 });
                    col.offset = Vec3::new(0.0, f32::INFINITY, 0.0);
                    col
                }));
                w.propagate();
                collide::refresh(w);
            });
        }),
    );
    add(
        "collide.query_unplaced_size",
        Box::new(|| {
            let mut s = sim();
            s.edit(|w| {
                collide::of(w).overlap(&Probe {
                    shape: Shape::Sphere { radius: -1.0 },
                    pose: Pose::IDENTITY,
                    filter: Filter::layers(u32::MAX),
                });
            });
        }),
    );
    add(
        "collide.query_unplaced_pose",
        Box::new(|| {
            let mut s = sim();
            s.edit(|w| {
                collide::of(w).overlap(&Probe {
                    shape: Shape::Sphere { radius: 1.0 },
                    pose: Pose {
                        translation: Vec3::ZERO,
                        rotation: Quat::IDENTITY,
                        scale: Vec3::new(0.0, 1.0, 1.0),
                    },
                    filter: Filter::layers(u32::MAX),
                });
            });
        }),
    );
    add(
        "collide.query_unplaced_stretched",
        Box::new(|| {
            let mut s = sim();
            s.edit(|w| {
                collide::of(w).overlap(&Probe {
                    shape: Shape::Capsule {
                        radius: 1.0,
                        half_height: 0.5,
                    },
                    pose: Pose {
                        translation: Vec3::ZERO,
                        rotation: Quat::IDENTITY,
                        scale: Vec3::new(1.0, 2.0, 1.0),
                    },
                    filter: Filter::layers(u32::MAX),
                });
            });
        }),
    );
    add(
        "collide.sweep_motion",
        Box::new(|| {
            let mut s = sim();
            s.edit(|w| {
                collide::of(w).sweep(&Cast {
                    shape: Shape::Sphere { radius: 1.0 },
                    pose: Pose::IDENTITY,
                    motion: Vec3::new(f32::NAN, 0.0, 0.0),
                    filter: Filter::layers(u32::MAX),
                });
            });
        }),
    );
    add(
        "collide.batch_mismatch",
        Box::new(|| {
            let mut s = sim();
            s.edit(|w| {
                let rays = [
                    Ray {
                        origin: Vec3::ZERO,
                        direction: Vec3::X,
                        max: 1.0,
                        filter: Filter::layers(u32::MAX),
                    },
                    Ray {
                        origin: Vec3::ZERO,
                        direction: Vec3::Y,
                        max: 1.0,
                        filter: Filter::layers(u32::MAX),
                    },
                ];
                let mut out = [None];
                collide::of(w).raycast_each(&rays, &mut out);
            });
        }),
    );
    add(
        "collide.ray_origin",
        Box::new(|| {
            let mut s = sim();
            s.edit(|w| {
                collide::of(w).raycast(&Ray {
                    origin: Vec3::new(f32::NAN, 0.0, 0.0),
                    direction: Vec3::X,
                    max: 1.0,
                    filter: Filter::layers(u32::MAX),
                });
            });
        }),
    );
    add(
        "collide.ray_max",
        Box::new(|| {
            let mut s = sim();
            s.edit(|w| {
                collide::of(w).raycast(&Ray {
                    origin: Vec3::ZERO,
                    direction: Vec3::X,
                    max: -1.0,
                    filter: Filter::layers(u32::MAX),
                });
            });
        }),
    );
    add(
        "collide.ray_direction",
        Box::new(|| {
            let mut s = sim();
            s.edit(|w| {
                collide::of(w).raycast(&Ray {
                    origin: Vec3::ZERO,
                    direction: Vec3::ZERO,
                    max: 1.0,
                    filter: Filter::layers(u32::MAX),
                });
            });
        }),
    );
    add(
        "collide.contact_self",
        Box::new(move || {
            let _ = Contact::new(e1v0, e1v0, Phase::Began);
        }),
    );
    add(
        "collide.contact_repeat",
        Box::new(move || {
            let _ = Contacts::new(vec![
                Contact::new(e1v0, e2v0, Phase::Began),
                Contact::new(e1v0, e2v0, Phase::Began),
            ]);
        }),
    );

    // --- kinematic ---
    add(
        "kinematic.character_invalid_plane",
        Box::new(|| {
            let mut s = sim();
            s.edit(|w| {
                let e = w.spawn((
                    Transform(Pose::IDENTITY),
                    Character::new(1.0, 2.0).in_plane(Vec3::ZERO),
                ));
                kinematic::walk(w, e, Vec3::ZERO);
            });
        }),
    );
    add(
        "kinematic.character_invalid_none",
        Box::new(|| {
            let mut s = sim();
            s.edit(|w| {
                let e = w.spawn((Transform(Pose::IDENTITY), Character::new(-1.0, 2.0)));
                kinematic::walk(w, e, Vec3::ZERO);
            });
        }),
    );
    add(
        "kinematic.missing_character",
        Box::new(|| {
            let mut s = sim();
            s.edit(|w| {
                let e = w.spawn(Transform(Pose::IDENTITY));
                kinematic::walk(w, e, Vec3::ZERO);
            });
        }),
    );
    add(
        "kinematic.non_finite_motion",
        Box::new(|| {
            let mut s = sim();
            s.edit(|w| {
                let e = w.spawn((Transform(Pose::IDENTITY), Character::new(1.0, 2.0)));
                kinematic::walk(w, e, Vec3::new(f32::NAN, 0.0, 0.0));
            });
        }),
    );
    add(
        "kinematic.character_has_parent",
        Box::new(|| {
            let mut s = sim();
            s.edit(|w| {
                let p = w.spawn(Transform(Pose::IDENTITY));
                let c = w.spawn((Transform(Pose::IDENTITY), Character::new(1.0, 2.0)));
                w.set_parent(c, Some(p)).unwrap();
                kinematic::walk(w, c, Vec3::ZERO);
            });
        }),
    );
    add(
        "kinematic.missing_transform",
        Box::new(|| {
            let mut s = sim();
            s.edit(|w| {
                let e = w.spawn(Character::new(1.0, 2.0));
                kinematic::walk(w, e, Vec3::ZERO);
            });
        }),
    );
    add(
        "kinematic.pairs_limit",
        Box::new(|| {
            let mut s = sim();
            s.edit(|w| {
                for _ in 0..3 {
                    w.spawn((
                        Transform(Pose::IDENTITY),
                        Collider::sensor(Shape::Sphere { radius: 2.0 }),
                    ));
                }
                w.propagate();
                let _ = touching::update(w);
            });
        }),
    );

    // --- steer ---
    add(
        "steer.hz_zero",
        Box::new(|| {
            let _ = SteerLimits::new(1.0, 1.0, 0);
        }),
    );
    add(
        "steer.non_finite_vec",
        Box::new(move || {
            let _ = seek(Pose::IDENTITY, Vec3::new(f32::NAN, 0.0, 0.0), 0.0, lim);
        }),
    );
    add(
        "steer.negative_scalar",
        Box::new(|| {
            let _ = SteerLimits::new(-1.0, 1.0, 60);
        }),
    );
    add(
        "steer.non_finite_translation",
        Box::new(move || {
            let bad = Pose {
                translation: Vec3::new(f32::INFINITY, 0.0, 0.0),
                ..Pose::IDENTITY
            };
            let _ = seek(bad, Vec3::X, 0.0, lim);
        }),
    );
    add(
        "steer.non_unit_rotation",
        Box::new(move || {
            let bad = Pose {
                rotation: Quat {
                    x: 0.0,
                    y: 0.0,
                    z: 0.0,
                    w: 2.0,
                },
                ..Pose::IDENTITY
            };
            let _ = seek(bad, Vec3::X, 0.0, lim);
        }),
    );
    add(
        "steer.arrive_slow_radius",
        Box::new(move || {
            let _ = arrive(Pose::IDENTITY, Vec3::X, 1.0, 2.0, lim);
        }),
    );
    add(
        "steer.follow_empty",
        Box::new(move || {
            let _ = follow(Pose::IDENTITY, &[], 0, 0.1, 0.1, lim);
        }),
    );
    add(
        "steer.follow_idx",
        Box::new(move || {
            let _ = follow(Pose::IDENTITY, &[Vec3::X], 2, 0.1, 0.1, lim);
        }),
    );
    add(
        "steer.follow_waypoint",
        Box::new(move || {
            let _ = follow(
                Pose::IDENTITY,
                &[Vec3::new(f32::NAN, 0.0, 0.0)],
                0,
                0.1,
                0.1,
                lim,
            );
        }),
    );
    add(
        "steer.cand_vel",
        Box::new(move || {
            let _ = blend_weighted(
                Pose::IDENTITY,
                &[(
                    Steer::new(Vec3::new(f32::NAN, 0.0, 0.0), Quat::IDENTITY),
                    1.0,
                )],
                lim,
            );
        }),
    );
    add(
        "steer.cand_facing",
        Box::new(move || {
            let _ = blend_weighted(
                Pose::IDENTITY,
                &[(
                    Steer::new(
                        Vec3::ZERO,
                        Quat {
                            x: 0.0,
                            y: 0.0,
                            z: 0.0,
                            w: 2.0,
                        },
                    ),
                    1.0,
                )],
                lim,
            );
        }),
    );
    add(
        "steer.blend_weight",
        Box::new(move || {
            let _ = blend_weighted(Pose::IDENTITY, &[(Steer::ZERO, -0.5)], lim);
        }),
    );
    add(
        "steer.priority_empty",
        Box::new(move || {
            let _ = blend_priority(Pose::IDENTITY, &[], 0.0, lim);
        }),
    );
    add(
        "steer.priority_speed_sqrt2",
        Box::new(move || {
            let _ = blend_priority(
                Pose::IDENTITY,
                &[Steer::new(Vec3::new(1.0, 1.0, 0.0), Quat::IDENTITY)],
                0.0,
                lim,
            );
        }),
    );
    add(
        "steer.priority_speed_f32_max",
        Box::new(|| {
            let big = SteerLimits::new(f32::MAX, 1.0, 60);
            let _ = blend_priority(
                Pose::IDENTITY,
                &[Steer::new(
                    Vec3::new(f32::MAX, f32::MAX, 0.0),
                    Quat::IDENTITY,
                )],
                0.0,
                big,
            );
        }),
    );
    add(
        "steer.priority_plane",
        Box::new(move || {
            let _ = blend_priority(
                Pose::IDENTITY,
                &[Steer::new(Vec3::new(0.0, 0.0, 0.5), Quat::IDENTITY)],
                0.0,
                lim.in_plane(Plane::Xy),
            );
        }),
    );
    add(
        "steer.priority_tilt",
        Box::new(move || {
            let _ = blend_priority(
                Pose::IDENTITY,
                &[Steer::new(Vec3::ZERO, Quat::from_axis_angle(Vec3::X, 0.5))],
                0.0,
                lim.in_plane(Plane::Xy),
            );
        }),
    );
    add(
        "steer.school_len",
        Box::new(move || {
            let mut s = sim();
            s.edit(|w| {
                let view = spatial::of(w);
                let rule = SchoolRule::new(2.0, 4, lim);
                let mut out = [];
                school_each(&view, &[e3v1], &rule, &mut out);
            });
        }),
    );
    add(
        "steer.school_missing_pose",
        Box::new(move || {
            let mut s = sim();
            s.edit(|w| {
                let view = spatial::of(w);
                let rule = SchoolRule::new(2.0, 4, lim);
                let mut out = [Steer::ZERO];
                school_each(&view, &[e3v1], &rule, &mut out);
            });
        }),
    );

    // --- camera ---
    add(
        "camera.not_finite",
        Box::new(move || {
            let _ =
                Follow::new(e3v1, Lens::orthographic(1.0)).offset(Vec3::new(f32::NAN, 0.0, 0.0));
        }),
    );
    add(
        "camera.not_ge0",
        Box::new(move || {
            let _ = Follow::new(e3v1, Lens::orthographic(1.0)).half_life(-1.0);
        }),
    );
    add(
        "camera.not_pos",
        Box::new(move || {
            let _ = Orbit::new::<Tag>(e3v1, Lens::orthographic(1.0), |_| (0.0, 0.0)).distance(-2.5);
        }),
    );
    add(
        "camera.zero_quat",
        Box::new(move || {
            let _ = Follow::new(e3v1, Lens::orthographic(1.0)).rotation(Quat {
                x: 0.0,
                y: 0.0,
                z: 0.0,
                w: 0.0,
            });
        }),
    );
    add(
        "camera.zero_dir",
        Box::new(|| {
            let _ = look_rotation(Vec3::ZERO, Vec3::Y);
        }),
    );
    add(
        "camera.parallel_up",
        Box::new(|| {
            let _ = look_rotation(Vec3::Y, Vec3::Y);
        }),
    );
    add(
        "camera.bounds_invalid",
        Box::new(|| {
            let _ = Bounds::new(Vec2::new(2.0, 0.0), Vec2::new(1.0, 1.0));
        }),
    );
    add(
        "camera.bounds_rot",
        Box::new(move || {
            let _ = Follow::new(e3v1, Lens::orthographic(1.0))
                .rotation(Quat::from_axis_angle(Vec3::X, 0.5))
                .bounds(Bounds::new(Vec2::ZERO, Vec2::ONE));
        }),
    );
    add(
        "camera.dead_zone",
        Box::new(move || {
            let _ = Follow::new(e3v1, Lens::orthographic(1.0)).dead_zone(Vec2::new(1.5, 0.0));
        }),
    );
    add(
        "camera.bounds_ortho",
        Box::new(move || {
            let _ = Follow::new(e3v1, Lens::perspective(1.0, 0.1))
                .bounds(Bounds::new(Vec2::ZERO, Vec2::ONE));
        }),
    );
    add(
        "camera.director_empty",
        Box::new(|| {
            let _ = Director::new(vec![], |_| 0);
        }),
    );
    add(
        "camera.director_choice",
        Box::new(move || {
            let s = sim();
            let mut d = Director::new(
                vec![Box::new(Follow::new(e3v1, Lens::orthographic(1.0)))],
                |_| 2,
            );
            let _ = d.step(&s.world(), &rig_tick());
        }),
    );
    add(
        "camera.frame_margin",
        Box::new(|| {
            let _ = Frame::new::<Tag>(Lens::orthographic(1.0)).margin(0.5);
        }),
    );
    add(
        "camera.frame_limits",
        Box::new(|| {
            let _ = Frame::new::<Tag>(Lens::orthographic(1.0)).limits(5.0, 2.0);
        }),
    );
    add(
        "camera.orbit_pitch",
        Box::new(move || {
            let _ = Orbit::new::<Tag>(e3v1, Lens::orthographic(1.0), |_| (0.0, 0.0))
                .pitch_limits(1.0, 0.5);
        }),
    );
    add(
        "camera.orbit_recover",
        Box::new(move || {
            let _ = Orbit::new::<Tag>(e3v1, Lens::orthographic(1.0), |_| (0.0, 0.0))
                .distance_half_lives(5.0, 2.0);
        }),
    );
    add(
        "camera.shake_freq",
        Box::new(move || {
            let _ = Shake::new::<Tag>(Follow::new(e3v1, Lens::orthographic(1.0)), e3v1, |t| t.0, 1)
                .frequency(70_000.0);
        }),
    );
    add(
        "camera.follow_nan_bounds",
        Box::new(move || {
            let mut s = sim();
            let target = s.edit(|w| {
                let e = w.spawn(Transform(Pose::IDENTITY));
                w.propagate();
                e
            });
            let mut rig = Follow::new(target, Lens::orthographic(1.0)).bounds(Bounds {
                min: Vec2::new(f32::NAN, 0.0),
                max: Vec2::new(1.0, 1.0),
            });
            let _ = rig.step(&s.world(), &rig_tick());
        }),
    );

    // --- clips ---
    add(
        "clips.no_clip",
        Box::new(|| {
            let lib = Library::new(vec![], vec![]).unwrap();
            let _ = lib.clip(ClipId(42));
        }),
    );
    add(
        "clips.no_space",
        Box::new(|| {
            let lib = Library::new(vec![], vec![]).unwrap();
            let _ = lib.space(SpaceId(42));
        }),
    );
    add(
        "clips.fade_missing",
        Box::new(move || {
            let (lib, basic, _, _) = make_library();
            let mut s = sim();
            s.edit(|w| {
                w.insert_resource(lib);
                clips::fade(w, e3v1, Playing::new(basic, Mode::Loop), 10, Curve::Linear);
            });
        }),
    );
    add(
        "clips.blend_fraction",
        Box::new(|| {
            let (lib, _, _, space_id) = make_library();
            let mut b = Blending::new(space_id, [0.5, 0.0]);
            b.seek((1u64 << 32) + 1);
            let _ = b.step(&lib, &mut Vec::new());
        }),
    );
    add(
        "clips.play_phase",
        Box::new(|| {
            let (lib, basic, _, _) = make_library();
            let mut p = Playing::new(basic, Mode::Loop);
            p.seek((10 << 16) + 0xc000);
            let _ = p.step(&lib, &mut Vec::new());
        }),
    );
    add(
        "clips.play_phase_just_past",
        Box::new(|| {
            let (lib, basic, _, _) = make_library();
            let mut p = Playing::new(basic, Mode::Loop);
            p.seek((10 << 16) + 1);
            let _ = p.sample(&lib, 0.0);
        }),
    );
    add(
        "clips.missing_transform",
        Box::new(|| {
            let (lib, _, rooted, _) = make_library();
            let mut s = sim();
            s.edit(|w| {
                w.insert_resource(lib);
                w.spawn(Playing::new(rooted, Mode::Loop));
                let _ = clips::advance(w);
            });
        }),
    );
    add(
        "clips.channel_kind",
        Box::new(|| {
            let (lib, basic, _, _) = make_library();
            let p = Playing::new(basic, Mode::Loop);
            let _ = p.sample(&lib, 0.0).get::<Vec3>("speed");
        }),
    );
    add(
        "clips.blend_param_step",
        Box::new(|| {
            let (lib, _, _, space_id) = make_library();
            let mut b = Blending::new(space_id, [f32::NAN, 0.0]);
            let _ = b.step(&lib, &mut Vec::new());
        }),
    );
    add(
        "clips.blend_param_sample",
        Box::new(|| {
            let (lib, _, _, space_id) = make_library();
            let b = Blending::new(space_id, [f32::NAN, 0.0]);
            let _ = b.sample(&lib, 0.0);
        }),
    );
    add(
        "clips.advance_blend_param",
        Box::new(|| {
            let (lib, _, _, space_id) = make_library();
            let mut s = sim();
            s.edit(|w| {
                w.insert_resource(lib);
                w.spawn(Blending::new(space_id, [f32::NAN, 0.0]));
                let _ = clips::advance(w);
            });
        }),
    );

    // --- input ---
    add(
        "input.raw_out_of_order",
        Box::new(|| {
            let mut hub = Hub::new(Bindings::new());
            let id = ConnectionId(1);
            hub.join(id, Device::keyboard("k"), Some(Player(0)), Tick(5))
                .unwrap();
            let _ = hub.raw(
                id,
                RawEvent::Key {
                    code: "Space".into(),
                    down: true,
                },
                Tick(2),
            );
        }),
    );
    add(
        "input.lost_out_of_order",
        Box::new(|| {
            let mut hub = Hub::new(Bindings::new());
            let id = ConnectionId(1);
            hub.join(id, Device::keyboard("k"), Some(Player(0)), Tick(5))
                .unwrap();
            let _ = hub.lost(id, Tick(2));
        }),
    );

    // --- lantern-field ---
    add(
        "lantern.moths_range",
        Box::new(|| {
            let _ = start(
                Args {
                    moths: 199,
                    ..Args::default()
                },
                1,
            );
        }),
    );
    add(
        "lantern.field_scale_zero",
        Box::new(|| {
            let _ = start(
                Args {
                    field_scale: 0,
                    ..Args::default()
                },
                1,
            );
        }),
    );

    cases
}

fn expected_fixture() -> std::collections::BTreeMap<&'static str, String> {
    include_str!("refusals_bb9d1e53.txt")
        .lines()
        .filter(|l| !l.is_empty())
        .map(|l| {
            let (k, v) = l.split_once('\t').expect("tab-separated fixture row");
            (k, unescape(v))
        })
        .collect()
}

fn check_sentence(name: &str, got: &str, want: &str) -> Result<(), String> {
    if got != want {
        return Err(format!("{name}:\n  got:  {got:?}\n  want: {want:?}"));
    }
    Ok(())
}

#[cfg(not(exact_delivery_refusals))]
#[test]
fn development_refusals_match_bb9d1e53_word_for_word() {
    let expected = expected_fixture();
    let mut mismatches = Vec::new();
    let cases = all_cases();
    assert_eq!(cases.len(), expected.len(), "case count matches fixture");
    for (name, call) in cases {
        let got = panic_text(call);
        let want = expected
            .get(name)
            .unwrap_or_else(|| panic!("missing fixture {name}"));
        if let Err(diff) = check_sentence(name, &got, want) {
            mismatches.push(diff);
        }
    }
    assert!(
        mismatches.is_empty(),
        "{} refusal sentence(s) differed from bb9d1e53:\n{}",
        mismatches.len(),
        mismatches.join("\n")
    );
}

#[cfg(not(exact_delivery_refusals))]
#[test]
fn seeded_altered_sentence_is_refused() {
    let expected = expected_fixture();
    let want = &expected["lantern.moths_range"];
    let altered = "moths (199) must be in 200..=400; fix: choose a supported swarm size";
    assert!(check_sentence("lantern.moths_range", altered, want).is_err());
}

#[cfg(exact_delivery_refusals)]
#[test]
fn delivery_refusals_render_identically_to_bb9d1e53_via_sidecar() {
    use exact_game_core::data::refusal::Refusal;
    use std::io::Write;
    use std::process::{Command, Stdio};

    let expected = expected_fixture();
    let cases = all_cases();
    assert_eq!(cases.len(), expected.len(), "case count matches fixture");

    let mut payload_json = String::from("[");
    let mut encoded_list: Vec<(&'static str, Vec<u8>)> = Vec::with_capacity(cases.len());
    for (idx, (name, call)) in cases.into_iter().enumerate() {
        let err = catch_unwind(AssertUnwindSafe(call)).expect_err("expected refusal panic");
        let refusal = err
            .downcast_ref::<Refusal>()
            .unwrap_or_else(|| panic!("{name}: did not raise shared Refusal"));
        let mut wire = Vec::new();
        refusal
            .write::<()>(|chunk| {
                wire.extend_from_slice(chunk);
                Ok(())
            })
            .unwrap();
        assert_eq!(wire[0], 0, "{name}: missing typed marker");
        if idx > 0 {
            payload_json.push(',');
        }
        payload_json.push_str(&format!("{{\"name\":{name:?},\"bytes\":{wire:?}}}"));
        encoded_list.push((name, wire));
    }
    payload_json.push(']');

    let repo = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../..")
        .canonicalize()
        .unwrap();
    let script = r#"
import { readFile } from 'node:fs/promises';
import { refusalSources, refusalTable } from './game/web/build.mjs';
import { decodeRefusal } from './game/web/refusal.mjs';
const tables = await Promise.all(refusalSources.map(async ([p, n]) => refusalTable(await readFile(p, 'utf8'), n)));
const table = Object.assign({}, ...tables);
const items = JSON.parse(await Bun.stdin.text());
for (const { name, bytes } of items) {
  const rendered = decodeRefusal(Uint8Array.from(bytes), table);
  console.log(name + '\t' + rendered.replaceAll('\\', '\\\\').replaceAll('\n', '\\n'));
}
"#;
    let mut child = Command::new("bun")
        .arg("-e")
        .arg(script)
        .current_dir(&repo)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .expect("spawn bun");
    child
        .stdin
        .take()
        .unwrap()
        .write_all(payload_json.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "bun sidecar decode failed");
    let stdout = String::from_utf8(out.stdout).unwrap();
    let mut mismatches = Vec::new();
    let mut count = 0usize;
    for line in stdout.lines().filter(|l| !l.is_empty()) {
        let (name, rendered_esc) = line.split_once('\t').unwrap();
        let rendered = unescape(rendered_esc);
        let want = expected
            .get(name)
            .unwrap_or_else(|| panic!("missing fixture {name}"));
        if let Err(diff) = check_sentence(name, &rendered, want) {
            mismatches.push(diff);
        }
        count += 1;
    }
    assert_eq!(count, encoded_list.len());
    assert!(
        mismatches.is_empty(),
        "{} delivery refusal rendering(s) differed from bb9d1e53:\n{}",
        mismatches.len(),
        mismatches.join("\n")
    );
}
