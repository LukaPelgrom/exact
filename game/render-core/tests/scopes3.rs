//! Allocation references determine which settled views wake.
use crate::common;
use common::*;
use exact_game_2d::{Atlas, Sprite, Sprites};
use exact_game_core::math::{Pose, Vec2};
use exact_game_core::*;
use exact_game_render_core::*;
use exact_gpu_device::Capabilities;

#[derive(Clone, Debug, PartialEq)]
struct Link(u32);
components! { looks: [Link], }
struct Views;
impl Game for Views {
    type Args = bool;
    fn registration() -> Registration {
        Registration::new().list(list()).list(exact_game_2d::list())
    }
    fn setup(_: &mut World, _: &bool) {}
    fn tick(_: &mut World, _: &Input, _: &bool) {}
    fn present(_: &Read, p: &mut Present, _: &Settings) {
        p.global(|out| {
            out.instance("world").look(Link(0));
        });
    }
    fn view(_: &Read, v: &mut ViewTick) {
        v.camera(Camera::new(Pose::IDENTITY, Lens::orthographic(16.0)));
        if let Some(a) = v.anchor("change").or_else(|| v.anchor("tint")) {
            v.instance("sprite")
                .look(Sprite::cell(0, Vec2::splat(1.0)).tint([a.x as u8, 0, 0, 255]));
            v.instance("shared").look(Link(a.x as u32));
        }
    }
}
fn tint(v: View, x: f32) -> View {
    v.with_anchor(
        if x == 1.0 { "tint" } else { "change" },
        Rect {
            x,
            y: 0.0,
            width: 1.0,
            height: 1.0,
        },
    )
}
struct Shared {
    kind: u32,
    world: bool,
    geometry: Option<(PipelineId, GeometryId)>,
    payload: Option<PayloadId>,
    poses: Option<PoseRange>,
    /// The one pass it takes part in.
    pass: &'static str,
}
impl Producer for Shared {
    fn register(&mut self, r: &mut Registrar<'_>) {
        r.name("shared");
        r.look::<Link>();
        r.passes(&[self.pass]);
        r.payload(4);
        let g = r.geometry(&[VertexFormat::Float32x2], quad(1.0), None);
        let p = r.pipeline(
            Pipeline::new(Role::Color, "vertex", &[VertexFormat::Float32x2]).fragment("fragment"),
        );
        self.geometry = Some((p, g));
    }
    fn sync(&mut self, c: &Changes<'_>, out: &mut Records<'_>) {
        for (owner, value) in c.of::<Link>() {
            let Some(Link(n)) = value else {
                out.remove(owner, 0);
                continue;
            };
            let p = *self.payload.get_or_insert_with(|| out.payload(&[0; 4]));
            let poses = *self.poses.get_or_insert_with(|| out.poses(1));
            if *n != 0 {
                match self.kind {
                    0 => out.update_payload(p, &n.to_le_bytes()),
                    1 => out.pose(poses, 0, &at(*n as f32, 0.0)),
                    _ => out.vertices(
                        self.geometry.unwrap().1,
                        0,
                        &(*n as f32).to_le_bytes().repeat(2),
                    ),
                }
            }
            if *n != 0 || self.world {
                out.set(owner, 0, Draw::new(0).payload(p).poses(poses));
            }
        }
    }
    fn draw(&self, _: Role, pass: &mut Pass<'_>) {
        let (p, g) = self.geometry.unwrap();
        pass.draw(Batch::new(p, g));
    }
    fn report(&self, _: &ViewMath, _: &mut Reported<'_>) {}
}
/// Link records, the world's and each overlay's, drawn in the blended phase.
#[derive(Default)]
#[cfg(debug_assertions)]
struct Panes(Option<(PipelineId, GeometryId)>);
#[cfg(debug_assertions)]
impl Producer for Panes {
    fn register(&mut self, r: &mut Registrar<'_>) {
        r.name("panes");
        r.look::<Link>();
        r.back_to_front();
        r.pose_order(|sort, _| sort);
        let g = r.geometry(&[VertexFormat::Float32x2], quad(1.0), None);
        let p = r.pipeline(
            Pipeline::new(Role::Color, "vertex", &[VertexFormat::Float32x2])
                .fragment("fragment")
                .back_to_front(),
        );
        self.0 = Some((p, g));
    }
    fn sync(&mut self, c: &Changes<'_>, out: &mut Records<'_>) {
        for (owner, value) in c.of::<Link>() {
            if value.is_some() {
                out.set(owner, 0, Draw::new(0).ordered_by_pose(true));
            } else {
                out.remove(owner, 0);
            }
        }
    }
    fn draw(&self, _: Role, pass: &mut Pass<'_>) {
        let (p, g) = self.0.unwrap();
        pass.draw(Batch::new(p, g));
    }
    fn report(&self, _: &ViewMath, _: &mut Reported<'_>) {}
}

/// Records and blended orders visited forgetting the first, a middle and the
/// last of `n` drawn views, each with one overlay record and one order.
#[cfg(debug_assertions)]
fn forget_visits(n: u32, fault: Option<RenderFault>) -> (Vec<u64>, [u64; 7]) {
    let mut sim = Sim::new::<Views>(true, 1, Identity::default()).unwrap();
    let mut views: Vec<View> = (0..n).map(|id| tint(view_of(id, 64, 64), 1.0)).collect();
    let mut r = Renderer::new(Capabilities::default(), 1, 1);
    r.add(Panes::default());
    inject(&mut r, fault);
    let mut refs: Vec<&mut View> = views.iter_mut().collect();
    advance(&mut r, &mut sim, &mut refs, 0);
    for v in &views {
        r.frame_scheduled(&sim, v, 1.0, target(v.id().0, 1), &[ScheduledPass::color()]);
    }
    let made = r.blended_work();
    let mut visits = Vec::new();
    for at in [0, n / 2, n - 1] {
        let before = r.counters().forget_visits;
        r.forget(ViewId(at));
        visits.push(r.counters().forget_visits - before);
    }
    (visits, made)
}

/// Forgetting a view visits what is left of its overlay records after its last
/// sync, the next key and its own orders, whatever the number of views.
#[cfg(debug_assertions)]
fn forget_law(fault: Option<RenderFault>) -> Check {
    for n in [8, 64] {
        let start = std::time::Instant::now();
        let (visits, made) = forget_visits(n, fault);
        eprintln!(
            "{n} views: forgetting the first, middle and last visits {visits:?}, {:?}",
            start.elapsed()
        );
        ensure!(made[2] == n as u64, "{n} views kept {} orders", made[2]);
        ensure!(
            visits.iter().all(|&v| v <= 3),
            "forgetting one of {n} views visited {visits:?} records and orders"
        );
    }
    Ok(())
}

#[cfg(debug_assertions)]
#[test]
fn forgetting_a_view_visits_only_its_records_and_orders() {
    forget_law(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_forgetting_a_view_by_walking_its_peers_is_refused() {
    refused(forget_law(Some(RenderFault::ForgetWalksPeers)), "visited");
}

fn wakes(fault: Option<RenderFault>, kind: Option<u32>, world: bool) -> Check {
    let mut sim = Sim::new::<Views>(world, 1, Identity::default()).unwrap();
    let mut views = [
        tint(view_of(0, 256, 256), 1.0),
        tint(view_of(1, 256, 256), 1.0),
        view_of(2, 256, 256),
    ];
    let mut r = Renderer::new(Capabilities::default(), 1, 1);
    if let Some(kind) = kind {
        r.add(Shared {
            kind,
            world,
            geometry: None,
            payload: None,
            poses: None,
            pass: "color",
        });
    } else {
        r.add(Sprites::new(Atlas::flat(1, 1, &[WHITE])));
    }
    inject(&mut r, fault);
    let [a, b, c] = &mut views;
    advance(&mut r, &mut sim, &mut [a, b, c], 2);
    for v in &views {
        r.frame(&sim, v, 1.0, target(v.id().0, 1));
    }
    for changed in [0, 1] {
        ensure!(
            views.iter().all(|v| !r.wants_frame(&sim, v)),
            "views not settled"
        );
        views[changed] = tint(std::mem::take(&mut views[changed]), 2.0 + changed as f32);
        sim.view(&mut views[changed], &Settings::default());
        r.sync(&sim, &[&views[changed]]);
        for (i, v) in views.iter().enumerate() {
            let expected = i == changed || kind.is_some() && (i < 2 || world);
            ensure!(r.wants_frame(&sim, v) == expected,
                "wake mismatch: writer {changed}, view {i}, kind {kind:?}, world {world}, expected {expected}");
        }
        for v in &views {
            r.frame(&sim, v, 1.0, target(v.id().0, 1));
        }
    }
    Ok(())
}
#[test]
fn private_overlay_payloads_wake_only_their_view_in_both_directions() {
    wakes(None, None, false).unwrap();
}
#[test]
fn shared_payload_pose_and_geometry_wake_their_referencing_views() {
    for kind in 0..3 {
        for world in [false, true] {
            wakes(None, Some(kind), world).unwrap();
        }
    }
}

#[test]
fn a_view_omitting_world_geometry_keeps_the_other_views_reference() {
    for a_draws_world in [true, false] {
        world_geometry_users(a_draws_world, true, None).unwrap();
    }
}

/// A host that draws schedules through the renderer alone, never asking for
/// tracking, wakes only the views that drew a rewritten geometry.
#[test]
fn two_views_drawing_schedules_track_their_world_geometry_unasked() {
    for a_draws_world in [true, false] {
        world_geometry_users(a_draws_world, false, None).unwrap();
    }
}

#[cfg(debug_assertions)]
#[test]
fn seeded_tracking_left_to_the_host_is_refused() {
    refused(
        world_geometry_users(true, false, Some(RenderFault::TrackingLeftToHost)),
        "C never drew",
    );
}

/// Three views of one world: A draws its geometry when `a_draws_world`, B and C
/// draw schedules that omit it; then B's rewrite of the geometry wakes A alone,
/// when it drew it. With `asked`, the host asks for tracking, as the session
/// does, and draws A's first frame plain; without, only schedules are drawn.
fn world_geometry_users(a_draws_world: bool, asked: bool, fault: Option<RenderFault>) -> Check {
    use exact_gpu_device::Command;

    let mut sim = Sim::new::<Views>(true, 1, Identity::default()).unwrap();
    let mut a = view_of(0, 64, 64);
    let mut b = view_of(1, 64, 64);
    let mut c = view_of(2, 64, 64);
    let mut r = Renderer::new(Capabilities::default(), 1, 1);
    r.add(Shared {
        kind: 2,
        world: true,
        geometry: None,
        payload: None,
        poses: None,
        pass: "color",
    });
    inject(&mut r, fault);
    advance(&mut r, &mut sim, &mut [&mut a, &mut b, &mut c], 0);
    let target_a = target(0, 1);
    let target_b = target(1, 1);
    let omitted = [ScheduledPass::color().named("omit geometry")];
    if asked {
        r.track_view_geometry();
        r.frame(&sim, &a, 1.0, target_a.clone());
    } else {
        r.frame_scheduled(&sim, &a, 1.0, target_a.clone(), &[ScheduledPass::color()]);
    }
    if !a_draws_world {
        r.frame_scheduled(&sim, &a, 1.0, target_a.clone(), &omitted);
    }
    // C has only ever drawn schedules that omit the geometry.
    r.frame_scheduled(&sim, &c, 1.0, target(2, 1), &omitted);
    let frame = r.frame_scheduled(&sim, &b, 1.0, target_b, &omitted);
    ensure!(
        !frame
            .commands
            .iter()
            .any(|cmd| matches!(cmd, Command::Draw(..))),
        "B's schedule omits the geometry"
    );
    ensure!(
        !r.wants_frame(&sim, &a) && !r.wants_frame(&sim, &c),
        "views not settled"
    );

    b = tint(b, 2.0);
    sim.view(&mut b, &Settings::default());
    r.sync(&sim, &[&b]);
    ensure!(
        r.wants_frame(&sim, &a) == a_draws_world,
        "A's reference follows its last schedule, a_draws_world={a_draws_world}, asked={asked}"
    );
    ensure!(
        !r.wants_frame(&sim, &c),
        "C never drew the rewritten geometry, a_draws_world={a_draws_world}, asked={asked}"
    );
    if !a_draws_world {
        return Ok(());
    }
    let frame = if asked {
        r.frame(&sim, &a, 1.0, target_a)
    } else {
        r.frame_scheduled(&sim, &a, 1.0, target_a, &[ScheduledPass::color()])
    };
    let vertex = frame
        .commands
        .iter()
        .find_map(|cmd| match cmd {
            Command::SetVertexBuffer(0, buffer, _, _) => Some(*buffer),
            _ => None,
        })
        .unwrap();
    ensure!(
        frame.commands.iter().any(|cmd| matches!(cmd,
        Command::WriteBuffer { buffer, bytes, .. } if *buffer == vertex
        && exact_gpu_device::arena(&frame, *bytes).unwrap().starts_with(&2f32.to_le_bytes().repeat(2)))),
        "A draws the rewritten vertices"
    );
    ensure!(!r.wants_frame(&sim, &a), "A settles after its frame");
    Ok(())
}

/// C, alone, draws a schedule that omits the world geometry; A and B are seated
/// after, while C stays settled. A draws the geometry, B omits it, and B's
/// rewrite of it wakes A, not C.
fn staggered_geometry_users(fault: Option<RenderFault>) -> Check {
    let mut sim = Sim::new::<Views>(true, 1, Identity::default()).unwrap();
    let mut a = view_of(0, 64, 64);
    let mut b = view_of(1, 64, 64);
    let mut c = view_of(2, 64, 64);
    let mut r = Renderer::new(Capabilities::default(), 1, 1);
    r.add(Shared {
        kind: 2,
        world: true,
        geometry: None,
        payload: None,
        poses: None,
        pass: "color",
    });
    inject(&mut r, fault);
    let omitted = [ScheduledPass::color().named("omit geometry")];
    advance(&mut r, &mut sim, &mut [&mut c], 0);
    r.frame_scheduled(&sim, &c, 1.0, target(2, 1), &omitted);
    ensure!(!r.wants_frame(&sim, &c), "C settles alone");
    advance(&mut r, &mut sim, &mut [&mut a, &mut b, &mut c], 0);
    ensure!(
        !r.wants_frame(&sim, &c),
        "C stays settled as A and B are seated"
    );
    r.frame_scheduled(&sim, &a, 1.0, target(0, 1), &[ScheduledPass::color()]);
    r.frame_scheduled(&sim, &b, 1.0, target(1, 1), &omitted);
    ensure!(
        !r.wants_frame(&sim, &a) && !r.wants_frame(&sim, &c),
        "views not settled"
    );
    b = tint(b, 2.0);
    sim.view(&mut b, &Settings::default());
    r.sync(&sim, &[&b]);
    ensure!(r.wants_frame(&sim, &a), "A drew the rewritten geometry");
    ensure!(
        !r.wants_frame(&sim, &c),
        "C, settled before tracking began, never drew the rewritten geometry"
    );
    Ok(())
}

#[test]
fn a_view_settled_before_tracking_begins_wakes_only_for_geometry_it_drew() {
    staggered_geometry_users(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_tracking_that_counts_a_settled_view_for_every_geometry_is_refused() {
    refused(
        staggered_geometry_users(Some(RenderFault::TrackingFromEveryGeometry)),
        "C, settled before tracking began",
    );
}

/// C, alone, draws a plain frame of a renderer `Renderer::new` made, and the
/// world geometry takes part only in a pass named `glow`. A and B are seated
/// after; A's schedule draws `glow`, B draws a plain frame, and B's rewrite of
/// the geometry wakes A, not C.
fn plain_then_scheduled_geometry_users(fault: Option<RenderFault>) -> Check {
    let mut sim = Sim::new::<Views>(true, 1, Identity::default()).unwrap();
    let mut a = view_of(0, 64, 64);
    let mut b = view_of(1, 64, 64);
    let mut c = view_of(2, 64, 64);
    let mut r = Renderer::new(Capabilities::default(), 1, 1);
    r.add(Shared {
        kind: 2,
        world: true,
        geometry: None,
        payload: None,
        poses: None,
        pass: "glow",
    });
    inject(&mut r, fault);
    advance(&mut r, &mut sim, &mut [&mut c], 0);
    r.frame(&sim, &c, 1.0, target(2, 1));
    ensure!(!r.wants_frame(&sim, &c), "C settles alone");
    advance(&mut r, &mut sim, &mut [&mut a, &mut b, &mut c], 0);
    let glow = [ScheduledPass::color().named("glow")];
    r.frame_scheduled(&sim, &a, 1.0, target(0, 1), &glow);
    r.frame(&sim, &b, 1.0, target(1, 1));
    ensure!(
        !r.wants_frame(&sim, &a) && !r.wants_frame(&sim, &b) && !r.wants_frame(&sim, &c),
        "views not settled"
    );
    b = tint(b, 2.0);
    sim.view(&mut b, &Settings::default());
    r.sync(&sim, &[&b]);
    ensure!(r.wants_frame(&sim, &a), "A drew the rewritten geometry");
    ensure!(
        !r.wants_frame(&sim, &c),
        "C, whose plain frame preceded tracking, never drew the rewritten geometry"
    );
    Ok(())
}

#[test]
fn a_view_settled_by_a_plain_frame_wakes_only_for_geometry_it_drew() {
    plain_then_scheduled_geometry_users(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_tracking_that_ignores_a_plain_frames_record_is_refused() {
    refused(
        plain_then_scheduled_geometry_users(Some(RenderFault::TrackingFromEveryGeometry)),
        "C, whose plain frame preceded tracking",
    );
}

/// Geometry-user work, as (set operations, membership visits): over `frames`
/// frames of one view; over the same frames of two views drawing the geometry in
/// two passes each; and over the second's detach and the first's frames after it.
/// Last, the sets still live.
#[cfg(debug_assertions)]
fn geometry_user_work(seed: fn(&mut Renderer), frames: u64) -> ([(u64, u64); 3], u64) {
    let mut sim = Sim::new::<Views>(true, 1, Identity::default()).unwrap();
    let (mut a, mut b) = (view_of(0, 64, 64), view_of(1, 64, 64));
    let mut r = Renderer::new(Capabilities::default(), 1, 1);
    r.add(Shared {
        kind: 2,
        world: true,
        geometry: None,
        payload: None,
        poses: None,
        pass: "color",
    });
    let work = |r: &Renderer| {
        let counters = r.counters();
        (
            counters.geometry_user_set_ops,
            counters.geometry_user_visits,
        )
    };
    let since = |r: &Renderer, (ops, visits): (u64, u64)| {
        let (now_ops, now_visits) = work(r);
        (now_ops - ops, now_visits - visits)
    };
    advance(&mut r, &mut sim, &mut [&mut a], 0);
    let start = work(&r);
    seed(&mut r);
    for _ in 0..frames {
        r.frame(&sim, &a, 1.0, target(0, 1));
    }
    let one = since(&r, start);
    advance(&mut r, &mut sim, &mut [&mut a, &mut b], 0);
    let passes = [
        ScheduledPass::color(),
        ScheduledPass::color().clear(None, false),
    ];
    let start = work(&r);
    // The first scheduled frame of two seated views installs tracking.
    for _ in 0..frames {
        r.frame_scheduled(&sim, &a, 1.0, target(0, 1), &passes);
        r.frame_scheduled(&sim, &b, 1.0, target(1, 1), &passes);
    }
    let two = since(&r, start);
    let start = work(&r);
    r.forget(b.id());
    for _ in 0..frames {
        r.frame_scheduled(&sim, &a, 1.0, target(0, 1), &passes);
    }
    let after = since(&r, start);
    let [made, freed] = r.counters().geometry_user_sets;
    ([one, two, after], made - freed)
}

/// One view tracks no geometry users. Two views make a constant number of set
/// operations, whatever the frames, and compare at most one membership per
/// distinct geometry per frame, old and new. A detach leaves no set behind.
#[cfg(debug_assertions)]
fn geometry_user_law(seed: fn(&mut Renderer)) -> Check {
    for frames in [8, 64] {
        let start = std::time::Instant::now();
        let ([one, two, after], sets) = geometry_user_work(seed, frames);
        eprintln!(
            "{frames} frames: one view {one:?}, two views {two:?}, after a detach {after:?} \
             (set operations, visits), {sets} sets live, {:?}",
            start.elapsed()
        );
        ensure!(
            one == (0, 0),
            "one view made {one:?} set operations and visits in {frames} frames"
        );
        ensure!(
            two.0 <= 2 && after.0 <= 1,
            "two views made {} set operations and the detach {} in {frames} frames",
            two.0,
            after.0
        );
        ensure!(
            two.1 <= 2 * 2 * frames && after.1 <= 2 * frames,
            "two views visited {} memberships and one {} in {frames} frames",
            two.1,
            after.1
        );
        ensure!(sets == 0, "{sets} user sets outlived the detach");
    }
    Ok(())
}

#[cfg(debug_assertions)]
#[test]
fn a_geometry_one_view_draws_keeps_no_users_and_two_views_keep_them_once() {
    geometry_user_law(|_| {}).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_single_view_tracking_geometry_users_is_refused() {
    refused(
        geometry_user_law(Renderer::track_view_geometry),
        "one view made",
    );
}

#[cfg(debug_assertions)]
#[test]
fn seeded_geometry_users_rebuilt_each_frame_are_refused() {
    refused(
        geometry_user_law(|r| r.inject(RenderFault::GeometryUsersRebuilt)),
        "two views made",
    );
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_set_left_with_one_user_is_refused() {
    refused(
        geometry_user_law(|r| r.inject(RenderFault::GeometryUserSetKept)),
        "outlived the detach",
    );
}

#[cfg(debug_assertions)]
#[test]
fn seeded_private_payload_global_wake_is_refused() {
    refused(
        wakes(Some(RenderFault::OverlayWakesAll), None, false),
        "wake mismatch",
    );
}
#[cfg(debug_assertions)]
#[test]
fn seeded_shared_payload_pose_and_geometry_sleep_is_refused() {
    for kind in 0..3 {
        for world in [false, true] {
            refused(
                wakes(Some(RenderFault::SharedAsleep), Some(kind), world),
                "wake mismatch",
            );
        }
    }
}
