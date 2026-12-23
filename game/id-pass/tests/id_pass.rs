use exact_game_2d::{Shape, ShapeKind, Sprites};
use exact_game_core::math::{Pose, Vec2, Vec3};
use exact_game_core::{
    components, Camera, Data, Entity, Game, Identity, Input, Lens, Owner, Present, Read,
    Registration, Settings, Sim, Size, Transform, View, ViewId, ViewTick, World,
};
use exact_game_id_pass::{
    audit_visibility, build_id_readback_frame, decode_id, encode_id, ExactVisibility, IdBuffer,
    IdError, IdTargetSpec, OwnerRef, ProducerIdTable, MAX_OBJECT_ID,
};
use exact_game_render_core::{LookReport, Renderer};
use exact_gpu_device::{
    ByteRange, Capabilities, Command, Device, Format, Handle, Rect, ReplyBody, SubmissionId,
};
use exact_gpu_wgpu::WgpuDevice;

fn entity(i: u32) -> Entity {
    Entity {
        index: i,
        generation: 1,
    }
}

fn at(x: f32, y: f32) -> Pose {
    Pose {
        translation: Vec3::new(x, y, 0.0),
        ..Pose::IDENTITY
    }
}

#[derive(Clone, Copy, PartialEq, Data)]
struct BoxItem {
    half: [f32; 2],
    use_instance: bool,
}

components! {
    saved: [BoxItem],
}

struct AuditGame;
impl Game for AuditGame {
    type Args = ();
    fn registration() -> Registration {
        Registration::new()
            .list(list())
            .list(exact_game_2d::list())
            .list(exact_game_render_core::list())
    }
    fn setup(w: &mut World, _: &()) {
        // 8x8 pixel viewport with orthographic height 8.0 => 1 world unit == 1 pixel,
        // world (0, 0) maps to pixel (4, 4), +x right, +y up (pixel y = 4 - world_y).
        // Entity 0 (hero): world (-2.0, 2.0), half (1.0, 1.0) => pixel rect [1..3, 1..3].
        w.spawn((
            BoxItem {
                half: [1.0, 1.0],
                use_instance: false,
            },
            Transform(at(-2.0, 2.0)),
        ));
        // Entity 1 (instance plot-3): world (2.5, -2.5), half (0.5, 0.5) => pixel rect [6..7, 6..7].
        w.spawn((
            BoxItem {
                half: [0.5, 0.5],
                use_instance: true,
            },
            Transform(at(2.5, -2.5)),
        ));
        // Entity 2 (offscreen): world (20.0, 20.0) => rejected as offscreen/zero-extent.
        w.spawn((
            BoxItem {
                half: [1.0, 1.0],
                use_instance: false,
            },
            Transform(at(20.0, 20.0)),
        ));
    }
    fn tick(_: &mut World, _: &Input, _: &()) {}
    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.each::<BoxItem>(w, |entity, item, out| {
            let shape = Shape::new(
                ShapeKind::Box {
                    half: Vec2::new(item.half[0], item.half[1]),
                    corner: 0.0,
                },
                [255, 255, 255, 255],
            );
            if item.use_instance {
                out.instance("plot-3").look(shape);
            } else {
                let _ = entity;
                out.look(shape);
            }
        });
    }
    fn view(_: &Read, v: &mut ViewTick) {
        v.camera(Camera::new(Pose::IDENTITY, Lens::orthographic(8.0)));
    }
}

#[test]
fn id_encoding_picking_and_coverage() {
    for &id in &[1u32, 255, 256, 65_535, MAX_OBJECT_ID] {
        let px = encode_id(id).unwrap();
        assert_eq!(px[3], 255);
        assert_eq!(decode_id(px).unwrap(), Some(id));
    }
    assert_eq!(decode_id([0, 0, 0, 0]).unwrap(), None);
    assert_eq!(encode_id(0), Err(IdError::ZeroId));
    assert_eq!(
        encode_id(MAX_OBJECT_ID + 1),
        Err(IdError::IdOverflow(MAX_OBJECT_ID + 1))
    );
    assert_eq!(
        decode_id([0, 0, 0, 255]),
        Err(IdError::CorruptBackgroundAlpha)
    );
    assert_eq!(decode_id([255, 255, 255, 255]), Err(IdError::WhiteSentinel));
    assert!(matches!(
        decode_id([1, 0, 0, 128]),
        Err(IdError::CorruptAlpha { id: 1, alpha: 128 })
    ));

    let mut table = ProducerIdTable::new();
    table.reserve_producer("sprites", 1, 100).unwrap();
    let e1 = entity(1);
    let e2 = entity(2);
    let id1 = table.register("sprites", Owner::Entity(e1), true).unwrap();
    let id2 = table.register("sprites", Owner::Entity(e2), true).unwrap();

    // 4x4 buffer: 3 pixels of id1, 1 pixel of id2, rest background.
    let mut rgba = vec![0u8; 4 * 4 * 4];
    for &(x, y, id) in &[(0, 0, id1), (1, 0, id1), (1, 1, id1), (3, 3, id2)] {
        let off = (y * 4 + x) * 4;
        rgba[off..off + 4].copy_from_slice(&encode_id(id).unwrap());
    }
    let buf = IdBuffer::from_rgba8(4, 4, rgba).unwrap();
    assert_eq!(
        buf.pick(0, 0, &table).unwrap().unwrap().owner,
        Owner::Entity(e1)
    );
    assert_eq!(buf.pick(2, 2, &table).unwrap(), None);

    let region = buf.pick_region(0, 0, 4, 4, &table).unwrap();
    assert_eq!(region, vec![(Owner::Entity(e1), 3), (Owner::Entity(e2), 1)]);

    let cov = buf.coverage(&table).unwrap();
    assert_eq!(cov.len(), 2);
    assert_eq!(cov[0].1.visible_pixels, 3);
    assert_eq!(cov[0].1.bounds, [0, 0, 2, 2]);
}

fn audit_report() -> (LookReport, Entity) {
    let mut sim = Sim::new::<AuditGame>((), 1, Identity::default()).unwrap();
    let mut view = View::new(
        ViewId(0),
        Size {
            width: 8.0,
            height: 8.0,
        },
        1.0,
    );
    let mut renderer = Renderer::new(Capabilities::default(), 1, 1);
    renderer.add(Sprites::without_atlas().shapes());
    renderer.advance(&mut sim, &mut [&mut view], 1, &Settings::default());
    let report = renderer.report(&sim, &view, 1.0);

    // Find the actual owners emitted into the LookReport.
    assert!(
        report.seen.len() >= 2,
        "expected hero + instance in LookReport, got {:?}",
        report.seen
    );
    let hero = report
        .seen
        .iter()
        .find_map(|s| match s.owner {
            Owner::Entity(e) => Some(e),
            _ => None,
        })
        .expect("hero entity seen in report");
    (report, hero)
}

#[test]
fn audit_visibility_exact_occlusion_and_multi_record() {
    let (report, hero) = audit_report();
    let (inst_scope, inst_key, inst_owner) = report
        .seen
        .iter()
        .find_map(|s| match &s.owner {
            Owner::Instance { scope, key } => Some((*scope, key.clone(), s.owner.clone())),
            _ => None,
        })
        .expect("instance owner seen in report");
    let hero_rect = report
        .seen
        .iter()
        .find(|s| s.owner == Owner::Entity(hero))
        .unwrap()
        .placed
        .rect;
    let inst_rect = report
        .seen
        .iter()
        .find(|s| s.owner == inst_owner)
        .unwrap()
        .placed
        .rect;

    let wall = entity(99);
    let mut table = ProducerIdTable::new();
    table.reserve_producer("sprites", 10, 50).unwrap();
    let _hero_id = table
        .register("sprites", Owner::Entity(hero), true)
        .unwrap();
    let wall_id = table
        .register("sprites", Owner::Entity(wall), true)
        .unwrap();
    let inst_id = table.register("sprites", inst_owner.clone(), true).unwrap();

    // Paint the 8x8 ID buffer: wall covers hero's exact projected pixels, inst owns its own pixel.
    let mut rgba = vec![0u8; 8 * 8 * 4];
    let wall_px = encode_id(wall_id).unwrap();
    let hx0 = (hero_rect[0].floor() as i32).clamp(0, 8) as usize;
    let hy0 = (hero_rect[1].floor() as i32).clamp(0, 8) as usize;
    let hx1 = (hero_rect[2].ceil() as i32).clamp(0, 8) as usize;
    let hy1 = (hero_rect[3].ceil() as i32).clamp(0, 8) as usize;
    for y in hy0..hy1 {
        for x in hx0..hx1 {
            let off = (y * 8 + x) * 4;
            rgba[off..off + 4].copy_from_slice(&wall_px);
        }
    }
    let ix = (inst_rect[0].floor() as i32).clamp(0, 7) as usize;
    let iy = (inst_rect[1].floor() as i32).clamp(0, 7) as usize;
    let inst_off = (iy * 8 + ix) * 4;
    rgba[inst_off..inst_off + 4].copy_from_slice(&encode_id(inst_id).unwrap());
    let buf = IdBuffer::from_rgba8(8, 8, rgba).unwrap();

    let hero_v = audit_visibility(&report, &buf, &table, OwnerRef::Entity(hero)).unwrap();
    assert_eq!(
        hero_v,
        ExactVisibility::OccludedBy {
            occluders: vec![(Owner::Entity(wall), ((hx1 - hx0) * (hy1 - hy0)) as u64)],
        }
    );

    let inst_v = audit_visibility(
        &report,
        &buf,
        &table,
        OwnerRef::Instance {
            scope: inst_scope,
            key: &inst_key,
        },
    )
    .unwrap();
    assert!(matches!(
        inst_v,
        ExactVisibility::Visible {
            visible_pixels: 1,
            ..
        }
    ));

    // Offscreen / rejected entity is reported as Rejected.
    let missing = entity(200);
    let missing_v = audit_visibility(&report, &buf, &table, OwnerRef::Entity(missing)).unwrap();
    assert_eq!(missing_v, ExactVisibility::AbsentFromReport);
}

#[test]
fn seeded_overlapping_translucent_unregistered_and_wrong_format_refused() {
    // 1. Overlapping producer base refused.
    let mut table = ProducerIdTable::new();
    table.reserve_producer("a", 1, 10).unwrap();
    assert!(matches!(
        table.reserve_producer("b", 5, 10),
        Err(IdError::OverlappingBase { .. })
    ));

    // 2. Translucent pixel attribution refused.
    let glass = entity(7);
    let glass_id = table.register("a", Owner::Entity(glass), false).unwrap();
    let buf = IdBuffer::from_rgba8(1, 1, encode_id(glass_id).unwrap().to_vec()).unwrap();
    assert_eq!(
        buf.pick(0, 0, &table),
        Err(IdError::TranslucentAttributed { id: glass_id })
    );

    // 3. Unregistered non-zero ID refused.
    let unreg_buf = IdBuffer::from_rgba8(1, 1, encode_id(999).unwrap().to_vec()).unwrap();
    assert_eq!(
        unreg_buf.pick(0, 0, &table),
        Err(IdError::UnregisteredId(999))
    );

    // 4. Non-Rgba8Unorm readback format refused.
    let wrong_fmt = ReplyBody::Readback {
        id: 1,
        width: 1,
        height: 1,
        format: Format::Bgra8Unorm,
        bytes: vec![0, 0, 0, 0],
    };
    assert!(matches!(
        IdBuffer::from_readback(&wrong_fmt),
        Err(IdError::WrongFormat(Format::Bgra8Unorm))
    ));
}

#[test]
fn wgpu_end_to_end_rgba8_id_readback_roundtrip() {
    let Ok(mut dev) = pollster::block_on(WgpuDevice::new(Capabilities::default())) else {
        // Headless CI without GPU adapter skips cleanly; macOS/GPU runners execute it.
        return;
    };
    let mut table = ProducerIdTable::new();
    table.reserve_producer("gpu", 1, 16).unwrap();
    let e = entity(42);
    let id = table.register("gpu", Owner::Entity(e), true).unwrap();
    let px = encode_id(id).unwrap();

    let tex = Handle::new(0, 1);
    let view = Handle::new(0, 1);
    let mut frame = build_id_readback_frame(
        IdTargetSpec {
            width: 4,
            height: 4,
            texture: tex,
            view,
            readback_id: 77,
        },
        Vec::new(),
        px.to_vec(),
    );
    // Write one object-ID pixel at (2, 1) after the clear pass, right before ReadTexture.
    let read_cmd = frame.commands.pop().unwrap();
    frame.commands.push(Command::WriteTexture(
        tex,
        Rect {
            x: 2,
            y: 1,
            width: 1,
            height: 1,
        },
        ByteRange {
            offset: 0,
            length: 4,
        },
        4,
        0,
    ));
    frame.commands.push(read_cmd);

    dev.submit(SubmissionId(1), &frame);
    let mut readback = None;
    for _ in 0..10_000 {
        for reply in dev.poll() {
            if matches!(reply.body, ReplyBody::Readback { id: 77, .. }) {
                readback = Some(reply.body);
            }
        }
        if readback.is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    let body = readback.expect("wgpu ReadTexture reply");
    let buf = IdBuffer::from_readback(&body).expect("Rgba8Unorm IdBuffer");
    assert_eq!(buf.pick(0, 0, &table).unwrap(), None);
    assert_eq!(
        buf.pick(2, 1, &table).unwrap().unwrap().owner,
        Owner::Entity(e)
    );
}

#[test]
fn seeded_audit_visibility_counts_overlapping_pixels_once() {
    let (mut report, hero) = audit_report();
    let first = report
        .seen
        .iter_mut()
        .find(|s| s.owner == Owner::Entity(hero))
        .unwrap();
    // The right record comes first in draw order. Columns 4 and 5 belong to both.
    first.placed.rect = [4.0, 2.0, 8.0, 6.0];
    let mut part = first.clone();
    part.placed.rect = [2.0, 2.0, 6.0, 6.0];
    report.seen.push(part.clone());

    let wall = entity(99);
    let mut table = ProducerIdTable::new();
    table.reserve_producer("sprites", 10, 50).unwrap();
    let hero_id = table
        .register("sprites", Owner::Entity(hero), true)
        .unwrap();
    let wall_id = table
        .register("sprites", Owner::Entity(wall), true)
        .unwrap();
    let audit = |report: &LookReport, buf: &IdBuffer| {
        audit_visibility(report, buf, &table, OwnerRef::Entity(hero)).unwrap()
    };

    // The wall hides one shared pixel and fills the space outside the records.
    let wall_px = encode_id(wall_id).unwrap();
    let hero_px = encode_id(hero_id).unwrap();
    let mut pixels = [wall_px; 64];
    for y in 2..6 {
        pixels[y * 8 + 2..y * 8 + 8].fill(hero_px);
    }
    pixels[3 * 8 + 5] = wall_px;
    let buf = IdBuffer::from_rgba8(8, 8, pixels.as_flattened().to_vec()).unwrap();
    let covered = buf.coverage(&table).unwrap();
    let hero_pixels = covered
        .iter()
        .find(|(owner, _)| *owner == Owner::Entity(hero))
        .map(|(_, c)| c.visible_pixels);
    assert_eq!(hero_pixels, Some(23));
    assert_eq!(
        audit(&report, &buf),
        ExactVisibility::Visible {
            visible_pixels: 23,
            total_pixels: 64,
            bounds: [2, 2, 8, 6],
            has_translucent_parts: false,
        }
    );

    let hidden = IdBuffer::from_rgba8(8, 8, wall_px.repeat(64)).unwrap();
    assert_eq!(
        audit(&report, &hidden),
        ExactVisibility::OccludedBy {
            occluders: vec![(Owner::Entity(wall), 24)],
        }
    );

    // A nested record adds nothing. The clipped strip adds three pixels
    // in column 0, leaving a gap in column 1.
    part.placed.rect = [3.0, 3.0, 4.0, 4.0];
    report.seen.push(part.clone());
    part.placed.rect = [-1.0, 0.5, 1.5, 3.5];
    report.seen.push(part);
    assert_eq!(
        audit(&report, &hidden),
        ExactVisibility::OccludedBy {
            occluders: vec![(Owner::Entity(wall), 27)],
        }
    );
}
