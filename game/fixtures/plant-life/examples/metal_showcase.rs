//! Renders Plant Life directly on `exact-gpu-metal` (`MetalDevice`) using the
//! baked `plant-life.shaders` bundle: saves 1024x640 PNG screenshots covering
//! every upgraded visual preset, lighting condition, weather particle system,
//! and interactive native HUD panel, and prints head-to-head Plant Life frame
//! timings on Direct Metal vs wgpu.
//!
//! Run: `cargo run --release --manifest-path game/Cargo.toml -p exact-game-plant-life --example metal_showcase -- <out-dir>`
#![forbid(unsafe_code)]

#[cfg(not(target_os = "macos"))]
fn main() {
    eprintln!("metal_showcase requires macOS with Apple Silicon Metal");
}

#[cfg(target_os = "macos")]
fn main() {
    use exact_game_core::{InputEvent, InputKind, Player, Settings, Sim, Size, View, ViewId};
    use exact_game_plant_life::drawn::{ViewStyle, VisualLook, STYLE};
    use exact_game_plant_life::window::{self, Windowed};
    use exact_game_plant_life::{
        Args, Command, GardenClock, Sky, Weather, COMMAND, IDENTITY, SEED,
    };
    use exact_game_render_core::{Renderer, ShaderKeys};
    use exact_gpu_device::{
        Capabilities, Command as GpuCmd, Device, Format, Frame, Handle, PresentTarget, ReplyBody,
        SampleCount, Size as GpuSize, SubmissionId, SurfaceId, TextureDesc, TextureUsage,
    };
    use exact_gpu_manifest::decode_metal_manifest;
    use exact_gpu_metal::MetalDevice;
    use exact_gpu_wgpu::WgpuDevice;
    use std::path::PathBuf;

    const W: u32 = 1024;
    const H: u32 = 640;
    const SURFACE: SurfaceId = SurfaceId(0);

    let out_dir = PathBuf::from(
        std::env::args()
            .nth(1)
            .unwrap_or_else(|| "target/screenshots".into()),
    );
    std::fs::create_dir_all(&out_dir).expect("create screenshot output dir");

    let art = exact_game_plant_life::art::baked(&window::baked())
        .expect("bake art first (`sh game/fixtures/plant-life/scripts/art`)");
    let bundle =
        window::baked_shaders().expect("bake shaders first (`cargo run --example bake_shaders`)");
    let (table, manifest) = ShaderKeys::decode(&bundle).expect("decode shader bundle");
    let metal_entries = decode_metal_manifest(manifest).expect("decode metal manifest");

    let mut metal = MetalDevice::new(Capabilities::BASE_INSTANCE).expect("MetalDevice");
    metal
        .register_shaders(metal_entries)
        .expect("register Metal shaders");
    let _ = metal.install_binary_archive(None);
    metal.attach_surface(SURFACE);
    eprintln!("Direct Metal adapter: {}", metal.name());

    let create_target = |dev: &mut dyn Device, sub: &mut u64| {
        let id = SubmissionId(*sub);
        *sub += 1;
        let frame = Frame {
            commands: vec![GpuCmd::CreateTexture(
                Handle::new(0, dev.generation()),
                TextureDesc {
                    size: GpuSize {
                        width: W,
                        height: H,
                    },
                    format: Format::Rgba8Unorm,
                    usage: TextureUsage::RENDER_ATTACHMENT | TextureUsage::COPY_SRC,
                    samples: SampleCount::One,
                    layers: 0,
                },
            )],
            bytes: Vec::new(),
        };
        dev.submit(id, &frame);
        for reply in dev.poll() {
            if let ReplyBody::Fault { reason, .. } = reply.body {
                panic!("create target fault: {reason}");
            }
            if let ReplyBody::Refused(r) = reply.body {
                panic!("create target refused: {r:?}");
            }
        }
    };

    let mut renderer = Renderer::for_post(metal.capabilities(), metal.generation(), 1);
    renderer
        .record_selections()
        .expect("record shader selections");
    window::producers(&art, &mut renderer);
    renderer
        .install_shader_keys(table)
        .expect("install shader keys");

    let look_rows = std::rc::Rc::new(load_look_rows());
    let mut sim = Sim::new::<Windowed>(Args::default(), SEED, IDENTITY).expect("Windowed sim");
    sim.lend_look_rows(look_rows.clone());

    let size = Size {
        width: W as f32,
        height: H as f32,
    };
    let mut view = View::new(ViewId(0), size, 1.0).lit();
    let mut sub = 1u64;
    create_target(&mut metal, &mut sub);

    fn send_cmd(sim: &mut Sim, cmd: Command) {
        sim.send(COMMAND, cmd).unwrap();
    }
    fn send_style(sim: &mut Sim, look: VisualLook) {
        let style = ViewStyle {
            look: look as u8,
            closeup: false,
        };
        sim.send(STYLE, style).unwrap();
    }
    fn input(sim: &mut Sim, kind: InputKind) {
        sim.input(InputEvent {
            at: sim.tick(),
            player: Player(0),
            kind,
        })
        .unwrap();
    }
    fn walk(sim: &mut Sim, direction: [f32; 2], steps: u64, rest: u64) {
        input(sim, InputKind::Axis("move".into(), direction));
        sim.step(steps);
        input(sim, InputKind::Axis("move".into(), [0.0, 0.0]));
        sim.step(rest);
    }

    fn set_time(sim: &mut Sim, seconds: u64) {
        sim.edit(|w| w.resource_mut::<GardenClock>().away = seconds * 30);
    }

    fn set_weather(sim: &mut Sim, sky: Sky, seconds: u64) {
        sim.edit(|w| {
            let mut weather = w.resource_mut::<Weather>();
            weather.sky = sky;
            w.resource_mut::<GardenClock>().away = seconds * 30;
        });
    }

    // Plant several plots around the starting garden so screenshots show rich multi-stage crops + fruit!
    fn plant_demo(sim: &mut Sim) {
        // Give player coins and buy several crop seeds, walk and plant a vibrant patch
        sim.edit(|w| {
            let mut farm = w.resource_mut::<exact_game_plant_life::Farm>();
            farm.coins = 50_000;
            farm.seeds[..8].fill(5);
            farm.held = Some(0);
        });
        let offsets = [
            ([0.0f32, 0.0], 0u8),
            ([1.0, 0.0], 1),
            ([0.0, 1.0], 2),
            ([-1.0, 0.0], 3),
            ([0.0, 1.0], 4),
            ([1.0, 0.0], 5),
            ([1.0, 0.0], 6),
            ([0.0, -1.0], 7),
        ];
        for (i, (dir, kind)) in offsets.into_iter().enumerate() {
            if i > 0 {
                walk(sim, dir, 14, 6);
            }
            send_cmd(sim, Command::Hold(kind));
            sim.step(1);
            send_cmd(sim, Command::Act);
            sim.step(1);
            if i % 2 == 0 {
                send_cmd(sim, Command::Water);
                sim.step(1);
            }
        }
        // Advance so crops grow and set colourful fruit, and mutate a couple for visual showcase
        send_cmd(sim, Command::Away(120 * 30));
        sim.step(2);
        sim.edit(|w| {
            let mut n = 0u32;
            w.query::<&mut exact_game_plant_life::Fruit>()
                .for_each(|mut f| {
                    if n % 4 == 1 {
                        f.muts = exact_game_plant_life::balance::GOLD;
                    } else if n % 4 == 2 {
                        f.muts = exact_game_plant_life::balance::RAINBOW;
                    } else if n % 4 == 3 {
                        f.muts = exact_game_plant_life::balance::SHOCKED;
                    }
                    n += 1;
                });
        });
        // Walk back near the middle of the planted plots and trigger a water droplet burst
        walk(sim, [-1.0, -0.4], 16, 4);
    }

    plant_demo(&mut sim);

    let mut capture = |name: &str, sim: &mut Sim| {
        // Warm 2 frames so textures/particles settle, then readback frame 3
        for step in 0..3 {
            renderer.advance(sim, &mut [&mut view], 1, &Settings::default());
            let texture = Handle::new(0, metal.generation());
            let mut frame = renderer.frame(
                sim,
                &view,
                1.0,
                PresentTarget::Surface {
                    surface: SURFACE,
                    texture,
                },
            );
            let read_id = sub;
            if step == 2 {
                frame.commands.push(GpuCmd::ReadTexture {
                    texture,
                    into: read_id,
                });
            }
            let id = SubmissionId(sub);
            sub += 1;
            metal.submit(id, &frame);
            let mut pixels: Option<Vec<u8>> = None;
            let mut committed = false;
            loop {
                for reply in metal.poll() {
                    match reply.body {
                        ReplyBody::Fault { reason, .. } => {
                            panic!("Metal fault on {name}: {reason}")
                        }
                        ReplyBody::Refused(r) => panic!("Metal refused on {name}: {r:?}"),
                        ReplyBody::Readback { id: got, bytes, .. } if got == read_id => {
                            pixels = Some(bytes);
                        }
                        ReplyBody::Committed if reply.submission == id => committed = true,
                        _ => {}
                    }
                }
                if let Some(rgba) = pixels {
                    let path = out_dir.join(name);
                    write_png(&path, W, H, &rgba);
                    eprintln!("saved {}", path.display());
                    return;
                }
                if step < 2 && committed {
                    break;
                }
                std::thread::yield_now();
            }
        }
    };

    // 1. Daytime Art Pass (garden + 2m soil grid + fence + Sam's Seeds stall + barrel + HUD bars)
    send_cmd(&mut sim, Command::Water);
    capture("01-daytime-art-pass.png", &mut sim);

    // 2. Deep Midnight (00:00) with real clustered lantern & stall point lights + glowing fireflies
    set_time(&mut sim, 440);
    sim.step(3);
    capture("02-night-lanterns-fireflies.png", &mut sim);

    // 3. Rain/Storm weather with 3D wind-angled rain streaks + mutated glowing crops
    // Bring back to overcast daytime for crisp storm visibility
    set_weather(&mut sim, Sky::Storm, 120);
    sim.step(4);
    capture("03-storm-rain-mutations.png", &mut sim);

    // 4. Golden Hour preset with warm low sun, dusk horizon glow, and drifting pollen
    set_weather(&mut sim, Sky::Clear, 285);
    send_style(&mut sim, VisualLook::GoldenHour);
    sim.step(2);
    capture("04-golden-hour-pollen.png", &mut sim);

    // 5. Storybook preset with painterly Fresnel rim & edge outline
    set_time(&mut sim, 120);
    send_style(&mut sim, VisualLook::Storybook);
    sim.step(2);
    capture("05-storybook-look.png", &mut sim);

    // 6. Native Metal HUD Shop overlay panel open (Art Pass)
    send_style(&mut sim, VisualLook::ArtPass);
    input(&mut sim, InputKind::Pressed("shop".into()));
    sim.step(2);
    capture("06-hud-shop-panel.png", &mut sim);

    // --- Head-to-Head Plant Life GPU Frame Timing: Direct Metal vs wgpu ---
    input(&mut sim, InputKind::Pressed("close".into()));
    sim.step(2);
    let metal_ms = bench_device(&mut metal, &mut renderer, &mut sim, &mut view, &mut sub);

    let mut wgpu_dev =
        pollster::block_on(WgpuDevice::new(Capabilities::default())).expect("WgpuDevice");
    let mut wgpu_sub = 1u64;
    create_target(&mut wgpu_dev, &mut wgpu_sub);
    wgpu_dev
        .attach(
            SURFACE,
            Handle::new(0, wgpu_dev.generation()),
            GpuSize {
                width: W,
                height: H,
            },
        )
        .expect("attach wgpu surface");
    let mut wgpu_renderer = Renderer::for_post(wgpu_dev.capabilities(), wgpu_dev.generation(), 1);
    window::producers(&art, &mut wgpu_renderer);
    let mut wgpu_view = View::new(ViewId(0), size, 1.0).lit();
    let wgpu_ms = bench_device(
        &mut wgpu_dev,
        &mut wgpu_renderer,
        &mut sim,
        &mut wgpu_view,
        &mut wgpu_sub,
    );

    println!(
        "PLANT LIFE 1024x640 4xMSAA+SSAO+Bloom+Particles+HUD | Direct Metal: whole={:.1} us, submit={:.1} us | wgpu: whole={:.1} us, submit={:.1} us | speedup: whole={:.2}x, submit={:.2}x",
        metal_ms.0,
        metal_ms.1,
        wgpu_ms.0,
        wgpu_ms.1,
        wgpu_ms.0 / metal_ms.0,
        wgpu_ms.1 / metal_ms.1,
    );
}

#[cfg(target_os = "macos")]
fn bench_device<D: exact_gpu_device::Device>(
    device: &mut D,
    renderer: &mut exact_game_render_core::Renderer,
    sim: &mut exact_game_core::Sim,
    view: &mut exact_game_core::View,
    sub: &mut u64,
) -> (f64, f64) {
    use exact_game_core::Settings;
    use exact_gpu_device::{Handle, PresentTarget, ReplyBody, SubmissionId, SurfaceId};
    use std::time::Instant;

    const WARM: usize = 40;
    const MEASURED: usize = 120;
    let mut wholes = Vec::with_capacity(MEASURED);
    let mut submits = Vec::with_capacity(MEASURED);
    for i in 0..WARM + MEASURED {
        let t0 = Instant::now();
        renderer.advance(sim, &mut [view], 1, &Settings::default());
        let frame = renderer.frame(
            sim,
            view,
            1.0,
            PresentTarget::Surface {
                surface: SurfaceId(0),
                texture: Handle::new(0, device.generation()),
            },
        );
        let t1 = Instant::now();
        let id = SubmissionId(*sub);
        *sub += 1;
        device.submit(id, &frame);
        loop {
            let mut committed = false;
            for reply in device.poll() {
                match reply.body {
                    ReplyBody::Committed if reply.submission == id => committed = true,
                    ReplyBody::Fault { reason, .. } => panic!("fault: {reason}"),
                    ReplyBody::Refused(r) => panic!("refused: {r:?}"),
                    _ => {}
                }
            }
            if committed {
                break;
            }
            std::thread::yield_now();
        }
        let t2 = Instant::now();
        if i >= WARM {
            wholes.push((t2 - t0).as_nanos() as u64);
            submits.push((t2 - t1).as_nanos() as u64);
        }
    }
    wholes.sort_unstable();
    submits.sort_unstable();
    (
        wholes[wholes.len() / 2] as f64 / 1e3,
        submits[submits.len() / 2] as f64 / 1e3,
    )
}

#[cfg(target_os = "macos")]
fn load_look_rows() -> exact_game_core::LookRows {
    let look_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("looks/picture.scene");
    let look_text = std::fs::read_to_string(&look_path).expect("looks/picture.scene");
    let description = exact_game_core::authoring::describe::<
        exact_game_plant_life::Drawn,
        exact_game_plant_life::tuning::Tuning,
    >()
    .expect("description");
    let digest = description.digest();
    let desc = exact_game_scene_text::Desc::read(&description.export()).expect("desc");
    let verdict = exact_game_scene_text::check(&desc, &[("picture.scene".into(), look_text)]);
    assert!(verdict.diagnostics.is_empty(), "{:?}", verdict.diagnostics);
    let part = exact_game_scene_text::look_part(&desc, &verdict).expect("look part");
    exact_game_core::LookPart::decode(&exact_game_core::data::encode(&part))
        .unwrap()
        .read::<exact_game_plant_life::tuning::Tuning>(digest)
        .expect("look rows")
}

/// Minimal valid RGBA8 PNG encoder (stored zlib blocks; zero external crates).
#[cfg(target_os = "macos")]
fn write_png(path: &std::path::Path, w: u32, h: u32, rgba: &[u8]) {
    let stride = (w as usize) * 4;
    let mut raw = Vec::with_capacity((stride + 1) * h as usize);
    for y in 0..h as usize {
        raw.push(0); // filter: None
        raw.extend_from_slice(&rgba[y * stride..(y + 1) * stride]);
    }
    let mut zlib = Vec::with_capacity(raw.len() + 64);
    zlib.extend_from_slice(&[0x78, 0x01]); // zlib header (deflate, fast)
    let mut pos = 0;
    while pos < raw.len() {
        let end = (pos + 65535).min(raw.len());
        let last = u8::from(end == raw.len());
        let len = (end - pos) as u16;
        zlib.push(last);
        zlib.extend_from_slice(&len.to_le_bytes());
        zlib.extend_from_slice(&(!len).to_le_bytes());
        zlib.extend_from_slice(&raw[pos..end]);
        pos = end;
    }
    // Adler-32
    let (mut s1, mut s2) = (1u32, 0u32);
    for &b in &raw {
        s1 = (s1 + u32::from(b)) % 65521;
        s2 = (s2 + s1) % 65521;
    }
    zlib.extend_from_slice(&((s2 << 16) | s1).to_be_bytes());

    let mut png = Vec::with_capacity(zlib.len() + 128);
    png.extend_from_slice(&[137, 80, 78, 71, 13, 10, 26, 10]);
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&w.to_be_bytes());
    ihdr.extend_from_slice(&h.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]); // 8-bit RGBA
    push_chunk(&mut png, b"IHDR", &ihdr);
    push_chunk(&mut png, b"IDAT", &zlib);
    push_chunk(&mut png, b"IEND", &[]);
    std::fs::write(path, png).expect("write png");
}

#[cfg(target_os = "macos")]
fn push_chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let mut crc = 0xffff_ffffu32;
    for &b in kind.iter().chain(data.iter()) {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xedb8_8320
            } else {
                crc >> 1
            };
        }
    }
    out.extend_from_slice(&(!crc).to_be_bytes());
}
