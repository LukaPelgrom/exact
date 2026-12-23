//! Run-based pose sync preserves exact frames, two-generation rules and
//! producer notifications while keeping membership lookups per page and mirror
//! writes per run (LLP 1177.010 W1, W10).

use crate::common;

use common::*;
use exact_game_core::*;
use exact_game_render_core::*;

#[cfg(debug_assertions)]
mod counted {
    use super::*;
    use exact_game_core::math::{Pose, Vec3};
    use exact_gpu_device::encode;

    /// Dense variant of `Stage` whose tick updates every `Transform` via
    /// `Query::for_each_run`, publishing whole-page floors that parentless
    /// `WorldPose` reads directly through store fallback (LLP 1183.005 P1, P2).
    struct DenseStage;

    impl Game for DenseStage {
        type Args = u32;

        fn registration() -> Registration {
            Stage::registration()
        }

        fn setup(w: &mut World, actors: &u32) {
            Stage::setup(w, actors);
        }

        fn tick(w: &mut World, _: &Input, _: &u32) {
            w.query::<(&Actor, &mut Transform)>()
                .for_each_run(|_, (actors, transforms)| {
                    for (actor, transform) in actors.iter().zip(transforms.iter_mut()) {
                        transform.0.translation += actor.step;
                    }
                });
        }

        fn present(w: &Read, p: &mut Present, settings: &Settings) {
            Stage::present(w, p, settings);
        }

        fn view(w: &Read, v: &mut ViewTick) {
            Stage::view(w, v);
        }
    }

    fn all_moving(n: u32) -> Sim {
        let mut sim = stage(n);
        sim.edit(|w| {
            w.query::<&mut Actor>().for_each(|mut actor| {
                actor.step = Vec3::new(0.001, 0.0, 0.0);
                actor.until = u64::MAX;
            });
        });
        sim
    }

    fn dense_all_moving(n: u32) -> Sim {
        let mut sim = Sim::new::<DenseStage>(n, 1, Identity::default()).expect("dense stage");
        sim.edit(|w| {
            w.query::<&mut Actor>().for_each(|mut actor| {
                actor.step = Vec3::new(0.001, 0.0, 0.0);
                actor.until = u64::MAX;
            });
        });
        sim
    }

    fn page_cost(fault: Option<RenderFault>) -> Check {
        for n in [64_000u32, 512_000] {
            let mut sim = dense_all_moving(n);
            sim.edit(|w| {
                w.query::<&mut Transform>().for_each_run(|_, rows| {
                    for row in rows {
                        row.0.rotation = math::Quat {
                            x: 0.5,
                            y: 0.5,
                            z: 0.5,
                            w: 0.5,
                        };
                    }
                })
            });
            let mut r = renderer(fault);
            let mut v = view(256, 256);
            r.advance(&mut sim, &mut [&mut v], 2, &Settings::default());
            let mut shadow = independent::MirrorShadow::default();
            shadow.apply(&r.frame(&sim, &v, 1.0, target(0, 1)))?;
            sim.step(1);
            sim.present(&Settings::default());
            sim.view(&mut v, &Settings::default());
            sim.reset_counters();
            let before = r.counters();
            r.sync(&sim, &[&v]);
            let after = r.counters();
            let writes = after.pose_mirror_writes - before.pose_mirror_writes;
            ensure!(
                after.logical_pose_writes == before.logical_pose_writes,
                "unused logical writes"
            );
            ensure!(writes <= u64::from(n.div_ceil(512)), "copy a row: {writes}");
            ensure!(
                after.pose_rows_visited == before.pose_rows_visited,
                "row probes on a whole page"
            );
            ensure!(
                sim.counters().row_marks_probed() == 0,
                "floor probed row marks"
            );
            ensure!(
                sim.counters().allocator_probes() == 0,
                "allocator probe per row"
            );
            ensure!(
                sim.counters().presence_probes() == 0,
                "presence probe per row"
            );
            let frame = r.frame(&sim, &v, 1.0, target(0, 1));
            let (ranges, bytes) = shadow.uploads(&frame)?;
            ensure!(
                ranges <= u64::from(n.div_ceil(512)),
                "fragmented pose uploads: {ranges}"
            );
            ensure!(bytes == u64::from(n) * 40, "pose upload bytes: {bytes}");
            eprintln!("dense N={n}: mirror writes={writes}, upload ranges={ranges}, bytes={bytes}");
        }
        Ok(())
    }

    #[test]
    fn changed_pages_copy_runs_without_row_probes() {
        page_cost(None).unwrap();
    }

    #[test]
    fn seeded_page_copy_a_row_is_refused() {
        refused(
            page_cost(Some(RenderFault::PoseRunSlotBySlot)),
            "copy a row",
        );
    }

    #[test]
    fn seeded_upload_and_probe_work_is_refused() {
        for (fault, why) in [
            (RenderFault::PoseUploadPerRow, "fragmented pose uploads"),
            (RenderFault::PosePresencePerRow, "presence probe per row"),
            (RenderFault::PoseAllocatorPerRow, "allocator probe per row"),
        ] {
            refused(page_cost(Some(fault)), why);
        }
    }

    fn page_script(fault: Option<RenderFault>, after_restore: bool) -> Check {
        let settings = Settings::default();
        let mut sim = stage(4_000);
        sim.hold_confirmation();
        let build = |fault| {
            let mut r = Renderer::new(exact_gpu_device::Capabilities::default(), 1, 1);
            r.add(
                exact_game_drift::sprites()
                    .pixel_art(exact_game_2d::PixelArt::new([256, 256]).snapping()),
            );
            inject(&mut r, fault);
            (r, independent::MirrorShadow::default())
        };
        let (mut a, mut mirror_a) = build(fault.filter(|_| !after_restore));
        let (mut b, mut mirror_b) = build(Some(RenderFault::PoseRunSlotBySlot));
        let mut views = [view_of(0, 256, 256), view_of(1, 128, 128)];
        let mut checkpoint = None;
        let mut random = 73u32;
        for tick in 0..16 {
            if tick == 8 {
                sim.restore(checkpoint.as_ref().unwrap()).unwrap();
                if after_restore {
                    inject(&mut a, fault);
                }
            } else {
                sim.edit(|w| {
                    let mut all = Vec::new();
                    w.query::<&Actor>().for_each_entity(|e, _| all.push(e));
                    if tick == 2 {
                        w.despawn(all[300]);
                    }
                    if tick == 3 {
                        let actor = *w.require::<Actor>(all[0]);
                        let e = w.spawn((actor, Transform(at(29.0, 7.0))));
                        assert_eq!(e.index, 300);
                    }
                    w.query::<&mut Transform>().for_each_run(|_, rows| {
                        for row in rows {
                            row.0.translation.x += 0.125;
                            row.0.rotation = math::Quat {
                                x: 0.5,
                                y: 0.5,
                                z: 0.5,
                                w: 0.5,
                            };
                        }
                    });
                    for _ in 0..16 {
                        random = random.wrapping_mul(1664525).wrapping_add(1013904223);
                        let e = all[512 + random as usize % (all.len() - 512)];
                        match random % 4 {
                            0 => w.teleport(e),
                            1 => {
                                w.set_parent(e, Some(all[0])).unwrap();
                            }
                            2 => {
                                w.set_parent(e, None).unwrap();
                            }
                            _ => {
                                w.require_mut::<Actor>(e).lit ^= 1;
                            }
                        }
                    }
                });
                if tick > 0 {
                    sim.step(1);
                }
            }
            sim.present(&settings);
            if tick == 2 {
                checkpoint = Some(sim.checkpoint());
            }
            for v in &mut views {
                sim.view(v, &settings);
            }
            a.sync(&sim, &[&views[0], &views[1]]);
            b.sync(&sim, &[&views[0], &views[1]]);
            if tick == 10 {
                a.rebuild(2);
                b.rebuild(2);
            }
            for (id, v) in views.iter().enumerate() {
                for phase in [0.0, 0.5, 1.0] {
                    let fa = a.frame(&sim, v, phase, target(id as u32, 1));
                    let fb = b.frame(&sim, v, phase, target(id as u32, 1));
                    ensure!(
                        encode(&fa) == encode(&fb),
                        "tick {tick}: encoded frames differ"
                    );
                    mirror_a.apply(&fa)?;
                    mirror_b.apply(&fb)?;
                    ensure!(mirror_a == mirror_b, "pose mirrors differ");
                    ensure!(
                        a.report(&sim, v, phase) == b.report(&sim, v, phase),
                        "look reports differ"
                    );
                    if tick == 2 || tick == 8 {
                        ensure!(
                            mirror_a.pair(300)? == (Pose::IDENTITY, Pose::IDENTITY),
                            "absent row keeps a pose"
                        );
                    }
                    if tick == 3 {
                        let pair = mirror_a.pair(300)?;
                        ensure!(
                            pair.0 == pair.1,
                            "reused index interpolates from its former owner"
                        );
                    }
                }
            }
        }
        Ok(())
    }

    #[test]
    fn pages_match_rows_through_moves_removals_restores_views_and_rebuilds() {
        page_script(None, false).unwrap();
    }

    #[test]
    fn seeded_page_frames_refuse_repeated_rows_and_missing_removal_breaks() {
        for fault in [
            RenderFault::PoseRunRepeatsFirst,
            RenderFault::KeepsRemovedPose,
        ] {
            refused(page_script(Some(fault), false), "encoded frames differ");
        }
        refused(
            page_script(Some(RenderFault::KeepsRemovedPose), true),
            "encoded frames differ",
        );
    }

    #[test]
    fn y_ordered_all_moving_matches_slot_by_slot_reports_and_frames() {
        let settings = Settings::default();
        let build = |fault: Option<RenderFault>| {
            let mut sim = Sim::new::<motion::Motion>(1_024, 1, Identity::default()).unwrap();
            sim.edit(|w| {
                w.query::<&mut Actor>().for_each_entity(|e, mut actor| {
                    actor.step = Vec3::new(0.01, if e.index % 3 == 0 { 0.05 } else { 0.0 }, 0.0);
                    actor.until = 4;
                });
            });
            let mut r = renderer(fault);
            let mut v = view(256, 256);
            r.advance(&mut sim, &mut [&mut v], 2, &settings);
            let _ = r.frame(&sim, &v, 1.0, target(0, 1));
            (sim, r, v)
        };
        let (mut sa, mut ra, mut va) = build(None);
        let (mut sb, mut rb, mut vb) = build(Some(RenderFault::PoseRunSlotBySlot));
        for step in 0..3 {
            ra.advance(&mut sa, &mut [&mut va], 1, &settings);
            rb.advance(&mut sb, &mut [&mut vb], 1, &settings);
            assert_eq!(
                encode(&ra.frame(&sa, &va, 0.5, target(0, 1))),
                encode(&rb.frame(&sb, &vb, 0.5, target(0, 1))),
                "step {step}: y-ordered frames diverged"
            );
            assert_eq!(
                ra.report(&sa, &va, 0.5),
                rb.report(&sb, &vb, 0.5),
                "step {step}: y-ordered reports diverged"
            );
        }
    }

    fn all_moving_cost_law(fault: Option<RenderFault>) -> Check {
        let settings = Settings::default();
        for n in [8_000u32, 64_000] {
            let (mut sim, mut view) = (all_moving(n), view(256, 256));
            let mut r = renderer(fault);
            r.advance(&mut sim, &mut [&mut view], 2, &settings);
            let _ = r.frame(&sim, &view, 1.0, target(0, 1));

            // A copy per column page: two keyed updates each, plus one removal
            // and insertion per membership page.
            let before = r.counters();
            r.advance(&mut sim, &mut [&mut view], 1, &settings);
            let after = r.counters();
            let lookups = after.pose_set_lookups - before.pose_set_lookups;
            let writes = after.pose_mirror_writes - before.pose_mirror_writes;
            let pages = u64::from(n.div_ceil(4096));
            let lookup_bound = 2 * u64::from(n.div_ceil(512)) + 2 * pages;
            let write_bound = u64::from(n.div_ceil(512));
            eprintln!(
            "all-moving N={n} fault={fault:?}: map_ops={lookups} (bound {lookup_bound}), mirror_writes={writes} (bound {write_bound})"
        );
            ensure!(
            lookups >= lookup_bound,
            "all-moving N={n}: pose_set_lookups={lookups} under-counted expected {lookup_bound}"
        );
            ensure!(
                lookups <= lookup_bound,
                "all-moving N={n}: pose_set_lookups={lookups} exceeded bound {lookup_bound}"
            );
            ensure!(
                writes <= write_bound,
                "all-moving N={n}: pose_mirror_writes={writes} exceeded bound {write_bound}"
            );

            // All entities stop -> Poses::finish settles the run by page/run.
            // Each page does first_key_value + get_mut + remove = 3 * pages.
            sim.edit(|w| {
                w.query::<&mut Actor>()
                    .for_each(|mut actor| actor.until = 0);
            });
            let before = r.counters();
            r.advance(&mut sim, &mut [&mut view], 1, &settings);
            let after = r.counters();
            let finish_lookups = after.pose_set_lookups - before.pose_set_lookups;
            let finish_writes = after.pose_mirror_writes - before.pose_mirror_writes;
            let finish_lookup_bound = 3 * pages;
            let finish_write_bound = pages;
            eprintln!(
            "all-stop N={n} fault={fault:?}: map_ops={finish_lookups} (bound {finish_lookup_bound}), mirror_writes={finish_writes} (bound {finish_write_bound})"
        );
            ensure!(
            finish_lookups >= finish_lookup_bound,
            "all-stop N={n}: pose_set_lookups={finish_lookups} under-counted expected {finish_lookup_bound}"
        );
            ensure!(
            finish_lookups <= finish_lookup_bound,
            "all-stop N={n}: pose_set_lookups={finish_lookups} exceeded bound {finish_lookup_bound}"
        );
            ensure!(
            finish_writes <= finish_write_bound,
            "all-stop N={n}: pose_mirror_writes={finish_writes} exceeded bound {finish_write_bound}"
        );
        }
        Ok(())
    }

    fn scattered_cost_law(fault: Option<RenderFault>) -> Check {
        let settings = Settings::default();
        for n in [8_000u32, 64_000] {
            let (mut sim, mut view) = (motion::scene(n, false, false), view(256, 256));
            let mut r = renderer(fault);
            r.advance(&mut sim, &mut [&mut view], 2, &settings);
            let _ = r.frame(&sim, &view, 1.0, target(0, 1));

            let before = r.counters();
            r.advance(&mut sim, &mut [&mut view], 1, &settings);
            let after = r.counters();
            let movers = u64::from(n / 100);
            let pages = u64::from(n.div_ceil(4096));
            let lookups = after.pose_set_lookups - before.pose_set_lookups;
            let writes = after.pose_mirror_writes - before.pose_mirror_writes;
            // Each scattered mover does 2 get_mut ops (pending, unsettled), plus each
            // touched page does 1 remove on pending and 1 insert on unsettled.
            let lookup_bound = 2 * movers + 2 * pages;
            let write_bound = movers;
            eprintln!(
            "scattered-1% N={n} fault={fault:?}: map_ops={lookups} (bound {lookup_bound}), mirror_writes={writes} (bound {write_bound})"
        );
            ensure!(
            lookups >= lookup_bound,
            "scattered-1% N={n}: pose_set_lookups={lookups} under-counted expected {lookup_bound}"
        );
            ensure!(
                lookups <= lookup_bound,
                "scattered-1% N={n}: pose_set_lookups={lookups} exceeded bound {lookup_bound}"
            );
            ensure!(
                writes <= write_bound,
                "scattered-1% N={n}: pose_mirror_writes={writes} exceeded bound {write_bound}"
            );
        }
        Ok(())
    }

    #[test]
    fn all_moving_pose_runs_bound_lookups_per_page_and_writes_per_run() {
        all_moving_cost_law(None).unwrap();
    }

    #[test]
    fn scattered_one_percent_pose_moves_stay_under_single_slot_bounds() {
        scattered_cost_law(None).unwrap();
    }

    #[test]
    fn seeded_slot_by_slot_run_handling_is_refused() {
        refused(
            all_moving_cost_law(Some(RenderFault::PoseRunSlotBySlot)),
            "exceeded bound",
        );
    }

    #[test]
    fn seeded_omitting_map_write_lookups_is_refused() {
        refused(
            all_moving_cost_law(Some(RenderFault::OmitMapWriteLookups)),
            "under-counted",
        );
        refused(
            scattered_cost_law(Some(RenderFault::OmitMapWriteLookups)),
            "under-counted",
        );
    }

    #[test]
    fn seeded_extra_scattered_pose_lookup_is_refused() {
        refused(
            scattered_cost_law(Some(RenderFault::ExtraPoseLookup)),
            "exceeded bound",
        );
    }
}

mod independent {
    use super::*;
    use exact_game_2d::Sprite;
    use exact_game_core::math::{Pose, Quat, Vec2, Vec3};
    use exact_gpu_device::{arena, BindingResource, Command, Frame, Kind};
    use std::collections::BTreeMap;

    const INITIAL: u32 = 4_090;
    const SPAWNED: u32 = 40;
    const REUSED_ON_TICK_3: [u32; 3] = [505, 525, 4_080];

    #[derive(Clone, Copy, Debug, PartialEq, Data)]
    struct Tag(u32);

    components! {
        saved: [Tag],
    }

    fn pose_of(slot: u32, step: u32) -> Pose {
        let quats = [
            Quat::IDENTITY,
            Quat {
                x: 0.0,
                y: 0.0,
                z: 0.6,
                w: 0.8,
            },
            Quat {
                x: 0.6,
                y: 0.0,
                z: 0.0,
                w: 0.8,
            },
            Quat {
                x: 0.0,
                y: 0.6,
                z: 0.0,
                w: 0.8,
            },
        ];
        Pose {
            translation: Vec3::new(
                slot as f32 * 0.25 + step as f32 * 1.5,
                (slot % 37) as f32 + step as f32 * 0.5,
                (slot % 7) as f32 * 0.125,
            ),
            rotation: quats[(slot as usize + step as usize) % quats.len()],
            scale: Vec3::new(
                1.0 + (slot % 5) as f32 * 0.25,
                1.0 + (step % 3) as f32 * 0.5,
                0.75 + (slot % 4) as f32 * 0.25,
            ),
        }
    }

    fn pose_bits(p: Pose) -> [u32; 10] {
        [
            p.translation.x.to_bits(),
            p.translation.y.to_bits(),
            p.translation.z.to_bits(),
            p.rotation.x.to_bits(),
            p.rotation.y.to_bits(),
            p.rotation.z.to_bits(),
            p.rotation.w.to_bits(),
            p.scale.x.to_bits(),
            p.scale.y.to_bits(),
            p.scale.z.to_bits(),
        ]
    }

    fn decode_pose(bytes: &[u8]) -> Pose {
        let mut f = [0.0f32; 10];
        for (dst, src) in f.iter_mut().zip(bytes.as_chunks::<4>().0) {
            *dst = f32::from_le_bytes([src[0], src[1], src[2], src[3]]);
        }
        Pose {
            translation: Vec3::new(f[0], f[1], f[2]),
            rotation: Quat {
                x: f[3],
                y: f[4],
                z: f[5],
                w: f[6],
            },
            scale: Vec3::new(f[7], f[8], f[9]),
        }
    }

    fn entity_at(w: &World, index: u32) -> Entity {
        let mut found = None;
        w.query::<&Tag>().for_each_entity(|e, _| {
            if e.index == index {
                found = Some(e);
            }
        });
        found.expect("live entity at scripted index")
    }

    struct ScriptGame;

    impl Game for ScriptGame {
        type Args = ();

        fn registration() -> Registration {
            Registration::new()
                .list(list())
                .list(exact_game_2d::list())
                .list(exact_game_render_core::list())
        }

        fn setup(w: &mut World, _: &()) {
            for i in 0..INITIAL {
                w.spawn((Tag(0), Transform(pose_of(i, 0))));
            }
        }

        fn tick(w: &mut World, _: &Input, _: &()) {
            let now = w.tick().0 + 1;
            match now {
                1 => {
                    let mut q = w.query::<&mut Transform>();
                    q.for_each_entity(|e, mut t| {
                        let i = e.index;
                        if (500..540).contains(&i)
                            || (4_070..INITIAL).contains(&i)
                            || matches!(i, 10 | 20 | 30)
                        {
                            t.0 = pose_of(i, 1);
                        }
                    });
                }
                2 => {
                    for dead in REUSED_ON_TICK_3 {
                        let e = entity_at(w, dead);
                        w.despawn(e);
                    }
                    let mut jumped = Vec::new();
                    let mut q = w.query::<&mut Transform>();
                    q.for_each_entity(|e, mut t| {
                        let i = e.index;
                        if matches!(i, 10 | 510) {
                            t.0 = pose_of(i, 20);
                            jumped.push(e);
                        } else if (500..520).contains(&i)
                            || (4_070..INITIAL).contains(&i)
                            || i == 20
                        {
                            t.0 = pose_of(i, 2);
                        }
                    });
                    drop(q);
                    for e in jumped {
                        w.teleport(e);
                    }
                }
                3 => {
                    // Reuse dead indices 505, 525, 4080, then grow past 4,096 into 4090..4127.
                    for _ in 0..SPAWNED {
                        let e = w.spawn((Tag(3), Transform(Pose::IDENTITY)));
                        w.require_mut::<Transform>(e).0 = pose_of(e.index, 30);
                    }
                }
                4 => {
                    // Die and reuse index 100 in the same tick.
                    let victim = entity_at(w, 100);
                    w.despawn(victim);
                    let reused = w.spawn((Tag(4), Transform(pose_of(100, 41))));
                    assert_eq!(reused.index, 100);

                    let mut jumped = Vec::new();
                    let mut q = w.query::<&mut Transform>();
                    q.for_each_entity(|e, mut t| {
                        let i = e.index;
                        if i == 4_096 {
                            t.0 = pose_of(i, 40);
                            jumped.push(e);
                        } else if (500..540).contains(&i)
                            || (4_070..INITIAL + SPAWNED - REUSED_ON_TICK_3.len() as u32)
                                .contains(&i)
                        {
                            t.0 = pose_of(i, 4);
                        }
                    });
                    drop(q);
                    for e in jumped {
                        w.teleport(e);
                    }
                }
                5 | 6 => {}
                _ => {}
            }
        }

        fn present(w: &Read, p: &mut Present, _: &Settings) {
            p.each::<Tag>(w, |_, _, out| {
                out.look(Sprite::cell(4, Vec2::splat(0.5)).tint(GREY));
            });
        }

        fn view(_: &Read, v: &mut ViewTick) {
            v.camera(Camera::new(Pose::IDENTITY, Lens::orthographic(64.0)));
        }
    }

    /// Replays device buffer and bind-group commands from each `Frame` to hold the
    /// exact mirror bytes the renderer uploaded for both pose generations.
    #[derive(Default, PartialEq, Eq)]
    pub(super) struct MirrorShadow {
        buffers: BTreeMap<u32, Vec<u8>>,
        core_groups: BTreeMap<u32, (u32, u32)>,
        active: Option<(u32, u32)>,
        pose_buffer_bytes: Vec<usize>,
    }

    impl MirrorShadow {
        pub(super) fn apply(&mut self, frame: &Frame) -> Check {
            for cmd in &frame.commands {
                match cmd {
                    Command::CreateBuffer(h, desc) => {
                        self.buffers.insert(h.index, vec![0u8; desc.size as usize]);
                    }
                    Command::Destroy(Kind::Buffer, h) => {
                        self.buffers.remove(&h.index);
                    }
                    Command::CreateBindGroup(h, _, entries) if entries.len() == 5 => {
                        let mut b1 = None;
                        let mut b2 = None;
                        for e in entries {
                            if let BindingResource::Buffer(buf, 0, _) = e.resource {
                                if e.binding == 1 {
                                    b1 = Some(buf.index);
                                } else if e.binding == 2 {
                                    b2 = Some(buf.index);
                                }
                            }
                        }
                        if let (Some(before), Some(now)) = (b1, b2) {
                            self.core_groups.insert(h.index, (before, now));
                        }
                    }
                    Command::Destroy(Kind::BindGroup, h) => {
                        self.core_groups.remove(&h.index);
                    }
                    Command::WriteBuffer {
                        buffer,
                        offset,
                        bytes,
                    } => {
                        let data = arena(frame, *bytes).map_err(|e| format!("arena: {e:?}"))?;
                        let dst = self
                            .buffers
                            .get_mut(&buffer.index)
                            .ok_or_else(|| format!("missing buffer {}", buffer.index))?;
                        let at = *offset as usize;
                        dst[at..at + data.len()].copy_from_slice(data);
                    }
                    Command::SetBindGroup(0, h) => {
                        if let Some(&pair) = self.core_groups.get(&h.index) {
                            self.active = Some(pair);
                            let len = self.buffers[&pair.1].len();
                            if self.pose_buffer_bytes.last().copied() != Some(len) {
                                self.pose_buffer_bytes.push(len);
                            }
                        }
                    }
                    _ => {}
                }
            }
            Ok(())
        }

        #[cfg(debug_assertions)]
        pub(super) fn uploads(&self, frame: &Frame) -> Result<(u64, u64), String> {
            let (before, now) = self.active.ok_or("no active pose buffers")?;
            Ok(frame.commands.iter().fold((0, 0), |(ranges, total), cmd| {
                if let Command::WriteBuffer { buffer, bytes, .. } = cmd {
                    if buffer.index == before || buffer.index == now {
                        return (ranges + 1, total + u64::from(bytes.length));
                    }
                }
                (ranges, total)
            }))
        }

        pub(super) fn pair(&self, slot: u32) -> Result<(Pose, Pose), String> {
            let (before_id, now_id) = self.active.ok_or("no active pose bind group")?;
            let at = slot as usize * 40;
            let before = decode_pose(&self.buffers[&before_id][at..at + 40]);
            let now = decode_pose(&self.buffers[&now_id][at..at + 40]);
            Ok((before, now))
        }
    }

    /// Independently computes `(before, now)` for every slot at every tick of `ScriptGame`.
    fn advance_expected(expected: &mut Vec<(Pose, Pose)>, step: u64) {
        const TOTAL_AFTER_SPAWN: u32 = INITIAL + SPAWNED - REUSED_ON_TICK_3.len() as u32;
        if step == 0 {
            expected.clear();
            for i in 0..INITIAL {
                let p = pose_of(i, 0);
                expected.push((p, p));
            }
            return;
        }
        // New tick: previous `now` becomes `before`; unsettled slots settle if untouched.
        for pair in expected.iter_mut() {
            pair.0 = pair.1;
        }
        match step {
            1 => {
                for i in 0..INITIAL {
                    if (500..540).contains(&i)
                        || (4_070..INITIAL).contains(&i)
                        || matches!(i, 10 | 20 | 30)
                    {
                        expected[i as usize].1 = pose_of(i, 1);
                    }
                }
            }
            2 => {
                for &dead in &REUSED_ON_TICK_3 {
                    expected[dead as usize] = (Pose::IDENTITY, Pose::IDENTITY);
                }
                for i in 0..INITIAL {
                    if REUSED_ON_TICK_3.contains(&i) {
                        continue;
                    }
                    if matches!(i, 10 | 510) {
                        let p = pose_of(i, 20);
                        expected[i as usize] = (p, p);
                    } else if (500..520).contains(&i) || (4_070..INITIAL).contains(&i) || i == 20 {
                        expected[i as usize].1 = pose_of(i, 2);
                    }
                }
            }
            3 => {
                for &i in &REUSED_ON_TICK_3 {
                    let p = pose_of(i, 30);
                    expected[i as usize] = (p, p);
                }
                for i in INITIAL..TOTAL_AFTER_SPAWN {
                    let p = pose_of(i, 30);
                    expected.push((p, p));
                }
            }
            4 => {
                let p100 = pose_of(100, 41);
                expected[100] = (p100, p100);
                for i in 0..TOTAL_AFTER_SPAWN {
                    if i == 4_096 {
                        let p = pose_of(i, 40);
                        expected[i as usize] = (p, p);
                    } else if (500..540).contains(&i) || (4_070..TOTAL_AFTER_SPAWN).contains(&i) {
                        expected[i as usize].1 = pose_of(i, 4);
                    }
                }
            }
            5 | 6 => {}
            _ => unreachable!(),
        }
    }

    pub fn run(fault: Option<RenderFault>) -> Check {
        let settings = Settings::default();
        let mut sim = Sim::new::<ScriptGame>((), 1, Identity::default()).unwrap();
        let mut r = renderer(fault);
        let mut v = view(256, 256);
        let mut host = Host::new(&[[256, 256]]);
        let mut shadow = MirrorShadow::default();
        let mut expected = Vec::new();

        for step in 0..=6u64 {
            let before_bytes = r.counters().bytes_uploaded;
            r.advance(&mut sim, &mut [&mut v], u64::from(step > 0), &settings);
            let uploaded = r.counters().bytes_uploaded - before_bytes;
            if step == 6 {
                ensure!(
                    uploaded == 0,
                    "step 6 rest tick marked {uploaded} bytes instead of 0"
                );
            }
            let frame = r.frame(&sim, &v, 0.5, target(0, 1));
            host.submit(&frame)?;
            shadow.apply(&frame)?;
            advance_expected(&mut expected, step);

            for (slot, &(want_before, want_now)) in expected.iter().enumerate() {
                let (got_before, got_now) = shadow.pair(slot as u32)?;
                ensure!(
                    pose_bits(got_before) == pose_bits(want_before),
                    "step {step} slot {slot}: before generation mismatch: got {got_before:?}, want {want_before:?}"
                );
                ensure!(
                    pose_bits(got_now) == pose_bits(want_now),
                    "step {step} slot {slot}: now generation mismatch: got {got_now:?}, want {want_now:?}"
                );
            }
        }
        ensure!(
            shadow.pose_buffer_bytes.len() >= 2
                && shadow.pose_buffer_bytes[0] < *shadow.pose_buffer_bytes.last().unwrap(),
            "pose buffer did not grow during script: sizes {:?}",
            shadow.pose_buffer_bytes
        );
        Ok(())
    }
}

#[test]
fn pose_generations_match_independent_script() {
    independent::run(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_run_repeating_first_pose_is_refused() {
    refused(
        independent::run(Some(RenderFault::PoseRunRepeatsFirst)),
        "generation mismatch",
    );
}
