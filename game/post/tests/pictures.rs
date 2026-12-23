#![cfg(not(target_arch = "wasm32"))]

use exact_game_2d::{Atlas, PixelArt, Sprite, Sprites};
use exact_game_core::math::{Pose, Vec2};
use exact_game_core::*;
use exact_game_derive::Data;
use exact_game_post::*;
use exact_game_render_core::{
    Batch, Changes, Draw, GeometryId, Pass, Pipeline, PipelineId, Producer, Records, Registrar,
    RenderFault, Renderer, Reported, Role, VertexFormat, ViewMath, TARGET_FORMAT,
};
use exact_gpu_device::{
    Capabilities, Command, Device, Frame, Handle, PresentTarget, ReplyBody, Size as Extent,
    SubmissionId, SurfaceId, TextureDesc, TextureUsage,
};
use exact_gpu_wgpu::WgpuDevice;
#[cfg(debug_assertions)]
use std::alloc::{GlobalAlloc, Layout, System};
#[cfg(debug_assertions)]
use std::cell::Cell;

#[cfg(debug_assertions)]
struct CountingAllocator;
#[cfg(debug_assertions)]
thread_local! {
    static COUNT_ALLOCATIONS: Cell<bool> = const { Cell::new(false) };
    static ALLOCATIONS: Cell<usize> = const { Cell::new(0) };
}
#[cfg(debug_assertions)]
fn counted_allocation() {
    let _ = COUNT_ALLOCATIONS.try_with(|enabled| {
        if enabled.get() {
            let _ = ALLOCATIONS.try_with(|count| count.set(count.get() + 1));
        }
    });
}
#[cfg(debug_assertions)]
// SAFETY: every allocation and release is forwarded unchanged to System.
unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        counted_allocation();
        // SAFETY: the allocator's caller supplies a valid layout.
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        // SAFETY: the caller supplies the allocation and its original layout.
        unsafe { System.dealloc(pointer, layout) }
    }
    unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        counted_allocation();
        // SAFETY: the caller supplies the allocation, layout and valid new size.
        unsafe { System.realloc(pointer, layout, size) }
    }
}
#[cfg(debug_assertions)]
#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

#[cfg(debug_assertions)]
fn allocations(call: impl FnOnce()) -> usize {
    ALLOCATIONS.with(|count| count.set(0));
    COUNT_ALLOCATIONS.with(|enabled| enabled.set(true));
    call();
    COUNT_ALLOCATIONS.with(|enabled| enabled.set(false));
    ALLOCATIONS.with(Cell::get)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
struct Options {
    strength: f32,
    mode: u32,
    curve: u32,
    count: u32,
    input: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Data)]
struct Invert;

#[derive(Clone, Copy, Debug, PartialEq, Data)]
struct HelperA;

#[derive(Clone, Copy, Debug, PartialEq, Data)]
struct HelperB;

#[derive(Clone, Copy, Debug, PartialEq)]
struct DepthQuad;

impl Effect for Invert {
    const NAME: &'static str = "test-invert";
    const WGSL: &'static str = r#"fn effect(colour: vec4f, depth: vec4f, size: vec2f, point: vec2f, p: array<vec4f, 8>) -> vec4f {
    return vec4f(vec3f(1.0) - colour.rgb, colour.a);
}"#;
    const FIELDS: &'static [SnippetField] = &[];
    fn parameters(&self, _: &mut Parameters) {}
}

impl Effect for HelperA {
    const NAME: &'static str = "helper-a";
    const WGSL: &'static str = r#"fn curve(x: vec3f) -> vec3f { return x * vec3f(0.5); }
fn effect(colour: vec4f, depth: vec4f, size: vec2f, point: vec2f, p: array<vec4f, 8>) -> vec4f {
    return vec4f(curve(colour.rgb), colour.a);
}"#;
    const FIELDS: &'static [SnippetField] = &[];
    fn parameters(&self, _: &mut Parameters) {}
}

impl Effect for HelperB {
    const NAME: &'static str = "helper-b";
    const WGSL: &'static str = r#"fn curve(x: vec3f) -> vec3f { return x + vec3f(0.25); }
fn effect(colour: vec4f, depth: vec4f, size: vec2f, point: vec2f, p: array<vec4f, 8>) -> vec4f {
    return vec4f(curve(colour.rgb), colour.a);
}"#;
    const FIELDS: &'static [SnippetField] = &[];
    fn parameters(&self, _: &mut Parameters) {}
}

components! { resources: [Options], looks: [Invert, HelperA, HelperB, DepthQuad], }

#[derive(Default)]
struct DepthScene(Option<([PipelineId; 2], GeometryId)>);

impl Producer for DepthScene {
    fn register(&mut self, r: &mut Registrar<'_>) {
        r.name("depth-scene");
        r.look::<DepthQuad>();
        r.shader(
            r#"struct Out { @builtin(position) position: vec4f, @location(0) @interpolate(flat) colour: u32 }
@vertex fn vertex(@location(0) p: vec2f, @builtin(instance_index) i: u32) -> Out {
    let record = exact_record(i); var out: Out;
    out.position = exact_clip(exact_world(exact_pose(record.pose), vec3f(p, 0.0)));
    out.colour = record.word0; return out;
}
@fragment fn fragment(in: Out) -> @location(0) vec4f { return unpack4x8unorm(in.colour); }
"#,
        );
        let layout = [VertexFormat::Float32x2];
        let vertices = [-1.0f32, -1.0, 1.0, -1.0, -1.0, 1.0, 1.0, 1.0]
            .into_iter()
            .flat_map(f32::to_le_bytes)
            .collect();
        let geometry = r.geometry(&layout, vertices, Some(vec![0, 1, 2, 2, 1, 3]));
        let depth = r.pipeline(Pipeline::new(Role::DepthOnly, "vertex", &layout));
        let colour = r.pipeline(Pipeline::new(Role::Color, "vertex", &layout).fragment("fragment"));
        self.0 = Some(([depth, colour], geometry));
    }

    fn sync(&mut self, changes: &Changes<'_>, out: &mut Records<'_>) {
        for (owner, value) in changes.of::<DepthQuad>() {
            match value {
                Some(_) => out.set(owner, 0, Draw::new(0).words([0xff808080, 0])),
                None => drop(out.remove(owner, 0)),
            }
        }
    }

    fn draw(&self, role: Role, pass: &mut Pass<'_>) {
        let ([depth, colour], geometry) = self.0.unwrap();
        let pipeline = if role == Role::DepthOnly {
            depth
        } else {
            colour
        };
        pass.draw(Batch::new(pipeline, geometry));
    }

    fn report(&self, _: &ViewMath, _: &mut Reported<'_>) {}
}

struct Picture;

impl Game for Picture {
    type Args = Options;

    fn registration() -> Registration {
        Registration::new()
            .list(list())
            .list(exact_game_2d::list())
            .list(exact_game_post::list())
            .list(exact_game_post::grade_list())
            .list(exact_game_post::tone_map_list())
            .list(exact_game_post::outline_list())
            .list(exact_game_post::ao_list())
            .list(exact_game_render_core::list())
    }

    fn setup(w: &mut World, options: &Options) {
        w.insert_resource(*options);
        if options.mode == 7 {
            for (x, z) in [(-0.5, -1.0), (0.5, 1.0)] {
                w.spawn(Transform(Pose {
                    translation: math::Vec3::new(x, 0.0, z),
                    scale: math::Vec3::new(0.5, 1.0, 1.0),
                    ..Pose::IDENTITY
                }));
            }
        } else if options.mode == 19 {
            w.spawn(Transform(Pose {
                translation: math::Vec3::new(0.0, 1.0, 0.0),
                scale: math::Vec3::new(3.0, 1.0, 1.0),
                ..Pose::IDENTITY
            }));
            w.spawn(Transform(Pose {
                translation: math::Vec3::new(0.0, 0.0, 1.0),
                rotation: math::Quat::from_axis_angle(math::Vec3::X, -core::f32::consts::FRAC_PI_2),
                scale: math::Vec3::new(3.0, 1.0, 1.0),
            }));
        } else if options.mode == 20 {
            w.spawn(Transform(Pose {
                rotation: math::Quat::from_axis_angle(math::Vec3::Z, 0.52),
                scale: math::Vec3::new(0.6, 0.6, 1.0),
                ..Pose::IDENTITY
            }));
        } else {
            w.spawn(Transform(Pose::IDENTITY));
        }
    }

    fn tick(_: &mut World, _: &Input, _: &Options) {}

    fn present(w: &Read, p: &mut Present, _: &Settings) {
        let depth = matches!(w.resource::<Options>().mode, 7 | 19);
        p.each::<Transform>(w, |_, _, out| {
            if depth {
                out.look(DepthQuad);
            } else {
                out.look(Sprite::cell(0, Vec2::splat(2.0)));
            }
        });
    }

    fn view(w: &Read, v: &mut ViewTick) {
        let options = w.resource::<Options>();
        if options.mode == 19 {
            v.camera(Camera::new(
                Pose {
                    translation: math::Vec3::new(0.0, 1.2, 2.2),
                    rotation: math::Quat::from_axis_angle(math::Vec3::X, -0.5),
                    ..Pose::IDENTITY
                },
                Lens::perspective(0.9, 0.1),
            ));
        } else {
            v.camera(Camera::new(Pose::IDENTITY, Lens::orthographic(2.0)));
        }
        let mode = if v.anchor("none").is_some() {
            9
        } else if v.anchor("grade").is_some() {
            1
        } else {
            options.mode
        };
        let vignette = Vignette {
            strength: options.strength,
            ..Vignette::default()
        };
        let grade = Grade {
            lift: 0.25,
            ..Grade::default()
        };
        match mode {
            0 => v.post(vignette),
            1 => v.post(Grade::default()),
            2 => {
                v.post(vignette);
                v.post(grade);
            }
            3 => {
                v.post(grade);
                v.post(vignette);
            }
            5 => v.post(ToneMap {
                curve: match options.curve {
                    0 => ToneCurve::None,
                    1 => ToneCurve::Reinhard,
                    _ => ToneCurve::Filmic,
                },
            }),
            6 => v.post(Invert),
            7 => v.post(Outline {
                width: 1.0,
                colour: [255, 0, 0, 255],
                threshold: 0.0001,
            }),
            8 => v.post(Vignette {
                strength: 1.0,
                ..Vignette::default()
            }),
            10 => {
                for n in 0..options.count {
                    v.post(Vignette {
                        strength: if n == 0 { options.strength } else { 0.5 },
                        colour: if n == 0 {
                            [0, 0, 0, 255]
                        } else {
                            [255, 0, 0, 255]
                        },
                        ..Vignette::default()
                    });
                }
            }
            11 => {
                v.post(vignette);
                v.post(grade);
            }
            12 => {
                v.post(ToneMap {
                    curve: ToneCurve::Reinhard,
                });
                v.post(grade);
            }
            13 => v.post(Grade {
                exposure: options.strength,
                ..Grade::default()
            }),
            14 => v.post(ToneMap {
                curve: match options.curve {
                    1 => ToneCurve::Reinhard,
                    2 => ToneCurve::Filmic,
                    _ => ToneCurve::None,
                },
            }),
            15 => v.post(Outline::default()),
            16 => {
                v.post(HelperA);
                v.post(HelperB);
            }
            18 => v.post(Invert),
            19 => v.post(AmbientOcclusion {
                intensity: options.strength,
                ..AmbientOcclusion::high()
            }),
            _ => {}
        }
    }
}

fn target() -> PresentTarget {
    target_at(0)
}

fn target_at(n: u32) -> PresentTarget {
    PresentTarget::Surface {
        surface: SurfaceId(n),
        texture: Handle::new(n, 1),
    }
}

fn target_frame() -> Frame {
    Frame {
        commands: vec![Command::CreateTexture(
            Handle::new(0, 1),
            TextureDesc {
                size: Extent {
                    width: 64,
                    height: 64,
                },
                format: TARGET_FORMAT,
                usage: TextureUsage::RENDER_ATTACHMENT | TextureUsage::COPY_SRC,
                samples: exact_gpu_device::SampleCount::One,
                layers: 0,
            },
        )],
        bytes: Vec::new(),
    }
}

fn submit(device: &mut WgpuDevice, frame: &Frame) -> Result<Option<Vec<u8>>, String> {
    let reads = frame
        .commands
        .iter()
        .any(|command| matches!(command, Command::ReadTexture { .. }));
    device.submit(SubmissionId(1), frame);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    let mut committed = false;
    loop {
        for reply in device.poll() {
            match reply.body {
                ReplyBody::Readback { bytes, .. } => return Ok(Some(bytes)),
                ReplyBody::Refused(refusal) => {
                    return Err(format!(
                        "command {}: {}",
                        refusal.command_index, refusal.reason
                    ));
                }
                ReplyBody::Fault { reason, .. } => return Err(reason),
                ReplyBody::Committed => committed = true,
                _ => {}
            }
        }
        if committed && !reads && !device.pending() {
            return Ok(None);
        }
        if std::time::Instant::now() > deadline {
            return Err("GPU watchdog expired".into());
        }
        std::thread::yield_now();
    }
}

fn open_device(test: &str) -> Option<WgpuDevice> {
    let mut device = match pollster::block_on(WgpuDevice::new(Capabilities::default())) {
        Ok(device) => device,
        Err(error) => {
            eprintln!("NOT RUN: {test}: this machine has no usable adapter: {error}");
            return None;
        }
    };
    device
        .attach(
            SurfaceId(0),
            Handle::new(0, 1),
            Extent {
                width: 64,
                height: 64,
            },
        )
        .unwrap();
    submit(&mut device, &target_frame()).unwrap();
    Some(device)
}

fn read_picture(
    device: &mut WgpuDevice,
    renderer: &mut Renderer,
    sim: &Sim,
    view: &View,
    phase: f32,
) -> Vec<[u8; 4]> {
    let mut frame = renderer.frame(sim, view, phase, target());
    frame.commands.insert(
        frame.commands.len() - 1,
        Command::ReadTexture {
            texture: Handle::new(0, 1),
            into: 1,
        },
    );
    submit(device, &frame)
        .unwrap()
        .unwrap()
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| [p[0], p[1], p[2], p[3]])
        .collect()
}

fn scene(options: Options, _fault: Option<RenderFault>) -> (Sim, View, Renderer) {
    let mut sim = Sim::new::<Picture>(options, 1, Identity::default()).unwrap();
    let mut view = View::new(
        ViewId(0),
        Size {
            width: 64.0,
            height: 64.0,
        },
        1.0,
    );
    let mut renderer = Renderer::new(Capabilities::default(), 1, 1);
    let colour = match options.mode {
        13 | 14 => [
            options.input as u8,
            options.input as u8,
            options.input as u8,
            255,
        ],
        _ => [255; 4],
    };
    let mut sprites = Sprites::new(Atlas::flat(1, 1, &[colour]));
    if options.mode == 8 {
        sprites = sprites.pixel_art(PixelArt::new([16, 12]).integer_scale([0, 0, 0, 255]));
    }
    renderer.add(sprites);
    renderer.add(DepthScene::default());
    match options.mode {
        16 => renderer.add(Post::new().effect::<HelperA>().effect::<HelperB>()),
        18 => renderer.add(Post::builtins()),
        19 => renderer.add(Post::builtins().effect::<AmbientOcclusion>()),
        20 => {
            renderer.msaa(exact_game_render_core::SampleCount::Four);
            renderer.add(Post::builtins());
        }
        _ => renderer.add(Post::builtins().effect::<Invert>()),
    }
    if options.mode == 8 {
        PixelArt::new([16, 12])
            .integer_scale([0, 0, 0, 255])
            .attach(&mut renderer, ViewId(0));
    }
    #[cfg(debug_assertions)]
    if let Some(fault) = _fault {
        renderer.inject(fault);
    }
    renderer.advance(&mut sim, &mut [&mut view], 2, &Settings::default());
    (sim, view, renderer)
}

fn picture(options: Options, fault: Option<RenderFault>) -> Option<(Vec<[u8; 4]>, u64)> {
    let mut device = open_device("post pictures")?;
    let (sim, view, mut renderer) = scene(options, fault);
    let passes = renderer.report(&sim, &view, 1.0).totals.passes;
    let pixels = read_picture(&mut device, &mut renderer, &sim, &view, 1.0);
    Some((pixels, passes))
}

#[test]
fn parameters_blend_between_ticks_and_modes_step_at_the_tick() {
    let Some(mut device) = open_device("post interpolation") else {
        return;
    };
    let options = Options {
        mode: 0,
        ..Options::default()
    };
    let (mut sim, mut view, mut renderer) = scene(options, None);
    sim.edit(|w| w.resource_mut::<Options>().strength = 1.0);
    renderer.advance(&mut sim, &mut [&mut view], 1, &Settings::default());
    let reported: Vec<f32> = [0.0, 0.5, 1.0]
        .map(|phase| renderer.report(&sim, &view, phase).effects[0].parameters[0].value[0])
        .into_iter()
        .collect();
    assert_eq!(reported, vec![0.0, 0.5, 1.0]);
    let corners: Vec<u8> = [0.0, 0.5, 1.0]
        .map(|phase| read_picture(&mut device, &mut renderer, &sim, &view, phase)[0][0])
        .into_iter()
        .collect();
    // White is blended toward black in linear light by the strength times the
    // corner's edge weight, smoothstep(0.44, 0.72, 0.696) = 0.979, then encoded:
    // 255, 189 and 39.
    let encode = |x: f64| ((1.055 * x.powf(1.0 / 2.4) - 0.055) * 255.0).round() as u8;
    let t = ((0.5f64 - 0.5 / 64.0).hypot(0.5 - 0.5 / 64.0) - 0.44) / 0.28;
    let edge = t * t * (3.0 - 2.0 * t);
    for (corner, strength) in corners.iter().zip([0.0, 0.5, 1.0]) {
        let want = encode(1.0 - strength * edge);
        assert!(corner.abs_diff(want) <= 1, "{corners:?} for {want}");
    }

    let Some(mut device) = open_device("post stepped interpolation") else {
        return;
    };
    let options = Options {
        mode: 5,
        ..Options::default()
    };
    let (mut sim, mut view, mut renderer) = scene(options, None);
    sim.edit(|w| w.resource_mut::<Options>().curve = 2);
    renderer.advance(&mut sim, &mut [&mut view], 1, &Settings::default());
    let reported: Vec<f32> = [0.0, 0.5, 1.0]
        .map(|phase| renderer.report(&sim, &view, phase).effects[0].parameters[0].value[0])
        .into_iter()
        .collect();
    assert_eq!(reported, vec![0.0, 0.0, 2.0]);
    let centres: Vec<u8> = [0.0, 0.5, 1.0]
        .map(|phase| read_picture(&mut device, &mut renderer, &sim, &view, phase)[32 * 64 + 32][0])
        .into_iter()
        .collect();
    assert!(centres[0] >= 250 && centres[1] >= 250, "{centres:?}");
    // Filmic maps linear white to 0.804, which encodes to 232.
    let filmic = encode(ToneCurve::Filmic.map(1.0) as f64);
    assert!(centres[2].abs_diff(filmic) <= 1, "{centres:?} for {filmic}");
}

#[test]
fn vignette_and_identity_grade_draw_the_stated_pixels() {
    let Some((vignette, passes)) = picture(
        Options {
            strength: 1.0,
            mode: 0,
            ..Options::default()
        },
        None,
    ) else {
        return;
    };
    assert_eq!(passes, 3);
    let centre = vignette[32 * 64 + 32];
    let corner = vignette[0];
    assert_eq!(centre, [255; 4]);
    assert!(
        corner[0] <= 48 && corner[1] <= 48 && corner[2] <= 48,
        "{corner:?}"
    );

    let (identity, _) = picture(
        Options {
            strength: 0.0,
            mode: 1,
            ..Options::default()
        },
        None,
    )
    .unwrap();
    assert!(identity.iter().all(|pixel| *pixel == [255; 4]));
}

#[test]
fn a_game_owned_effect_draws_through_the_public_interface() {
    let Some((pixels, passes)) = picture(
        Options {
            mode: 6,
            ..Options::default()
        },
        None,
    ) else {
        return;
    };
    assert_eq!(passes, 3);
    assert!(pixels.iter().all(|pixel| *pixel == [0, 0, 0, 255]));
}

#[test]
fn outline_marks_a_depth_edge_and_no_flat_interior() {
    let Some((pixels, _)) = picture(
        Options {
            mode: 7,
            ..Options::default()
        },
        None,
    ) else {
        return;
    };
    let at = |x: usize, y: usize| pixels[y * 64 + x];
    assert_eq!(at(31, 32), [255, 0, 0, 255]);
    assert_eq!(at(32, 32), [255, 0, 0, 255]);
    assert_eq!(at(16, 32), [128, 128, 128, 255]);
    assert_eq!(at(48, 32), [128, 128, 128, 255]);
}

#[test]
fn pixel_art_is_upscaled_before_the_effect_runs() {
    let options = Options {
        mode: 8,
        ..Options::default()
    };
    let (sim, view, mut renderer) = scene(options, None);
    let frame = renderer.frame(&sim, &view, 1.0, target());
    let mut pass = None;
    let mut viewport_passes = Vec::new();
    for command in frame.commands {
        match command {
            Command::BeginRenderPass(desc) => pass = Some(desc.pass),
            Command::SetViewport(_) => viewport_passes.push(pass.unwrap()),
            _ => {}
        }
    }
    assert_eq!(viewport_passes, vec![0, 1]);
}

#[test]
fn two_orders_draw_two_predicted_pictures() {
    let Some((vignette_then_grade, passes)) = picture(
        Options {
            strength: 1.0,
            mode: 2,
            ..Options::default()
        },
        None,
    ) else {
        return;
    };
    let (grade_then_vignette, _) = picture(
        Options {
            strength: 1.0,
            mode: 3,
            ..Options::default()
        },
        None,
    )
    .unwrap();
    assert_eq!(passes, 4);
    assert!(vignette_then_grade[0][0] > grade_then_vignette[0][0]);

    let options = Options {
        strength: 1.0,
        mode: 2,
        ..Options::default()
    };
    let (mut sim, mut view, mut renderer) = scene(options, None);
    sim.edit(|w| w.resource_mut::<Options>().mode = 3);
    renderer.advance(&mut sim, &mut [&mut view], 1, &Settings::default());
    let report = renderer.report(&sim, &view, 1.0);
    assert_eq!(report.effects[0].name, "grade");
    assert_eq!(report.effects[1].name, "vignette");
}

#[test]
fn partial_replacement_keeps_declaration_order_on_the_gpu() {
    let Some(mut device) = open_device("post partial replacement order") else {
        return;
    };
    let options = Options {
        mode: 11,
        strength: 1.0,
        ..Options::default()
    };
    let (mut sim, mut view, mut renderer) = scene(options, None);
    sim.edit(|w| w.resource_mut::<Options>().mode = 12);
    renderer.advance(&mut sim, &mut [&mut view], 1, &Settings::default());
    let changed = read_picture(&mut device, &mut renderer, &sim, &view, 1.0);

    let (fresh, _) = picture(
        Options {
            mode: 12,
            strength: 1.0,
            ..Options::default()
        },
        None,
    )
    .unwrap();
    assert_eq!(changed, fresh, "retained Grade ran before the new ToneMap");
}

#[test]
fn a_half_drawn_parameter_transition_keeps_the_view_awake() {
    let options = Options {
        mode: 0,
        ..Options::default()
    };
    let (mut sim, mut view, mut renderer) = scene(options, None);
    renderer.frame(&sim, &view, 1.0, target());
    sim.edit(|w| w.resource_mut::<Options>().strength = 1.0);
    renderer.advance(&mut sim, &mut [&mut view], 1, &Settings::default());
    renderer.frame(&sim, &view, 0.5, target());
    assert!(renderer.wants_frame(&sim, &view));
    renderer.frame(&sim, &view, 1.0, target());
    assert!(!renderer.wants_frame(&sim, &view));
}

#[test]
fn pixel_art_effects_use_surface_points() {
    let Some((pixels, _)) = picture(
        Options {
            mode: 8,
            ..Options::default()
        },
        None,
    ) else {
        return;
    };
    let at = |x: usize, y: usize| pixels[y * 64 + x];
    assert!(at(32, 32)[0] >= 250, "centre was {:?}", at(32, 32));
    assert!(at(0, 0)[0] <= 24, "corner was {:?}", at(0, 0));
}

#[test]
fn restore_discards_future_effect_parameters() {
    let Some(mut device) = open_device("post restore") else {
        return;
    };
    let options = Options {
        mode: 0,
        ..Options::default()
    };
    let (mut sim, mut view, mut renderer) = scene(options, None);
    sim.hold_confirmation();
    let checkpoint = sim.checkpoint();
    sim.edit(|w| w.resource_mut::<Options>().strength = 1.0);
    renderer.advance(&mut sim, &mut [&mut view], 1, &Settings::default());
    sim.restore(&checkpoint).unwrap();
    renderer.advance(&mut sim, &mut [&mut view], 0, &Settings::default());
    let corner = read_picture(&mut device, &mut renderer, &sim, &view, 0.5)[0];
    assert!(
        corner[0] >= 250,
        "discarded strength survived restore: {corner:?}"
    );
}

#[test]
fn a_recreated_view_gets_a_schedule_and_retires_old_targets() {
    let options = Options {
        mode: 0,
        strength: 1.0,
        ..Options::default()
    };
    let (mut sim, view, mut renderer) = scene(options, None);
    renderer.frame(&sim, &view, 1.0, target());
    #[cfg(debug_assertions)]
    let before = renderer.counters();
    renderer.forget(ViewId(0));
    let mut recreated = View::new(
        ViewId(0),
        Size {
            width: 64.0,
            height: 64.0,
        },
        1.0,
    );
    renderer.advance(&mut sim, &mut [&mut recreated], 0, &Settings::default());
    assert_eq!(renderer.report(&sim, &recreated, 1.0).totals.passes, 3);
    renderer.frame(&sim, &recreated, 1.0, target());
    #[cfg(debug_assertions)]
    assert!(renderer.counters().named_targets_released >= before.named_targets_released + 2);
}

#[test]
fn effects_receive_linear_light_and_identity_round_trips_bytes() {
    for input in [1u8, 12, 64, 128, 191, 254] {
        let options = Options {
            mode: 13,
            strength: 0.0,
            input: input.into(),
            ..Options::default()
        };
        let Some(mut device) = open_device("post colour identity") else {
            return;
        };
        let (sim, view, mut renderer) = scene(options, None);
        let pixel = read_picture(&mut device, &mut renderer, &sim, &view, 1.0)[0];
        assert_eq!(pixel, [input, input, input, 255]);
    }
    let (grade, _) = picture(
        Options {
            mode: 13,
            strength: 1.0,
            input: 128,
            ..Options::default()
        },
        None,
    )
    .unwrap();
    assert!(
        (174..=177).contains(&grade[0][0]),
        "grade midtone was {:?}",
        grade[0]
    );
    for (curve, expected) in [(0, 128), (1, 117), (2, 154)] {
        let (tone, _) = picture(
            Options {
                mode: 14,
                curve,
                input: 128,
                ..Options::default()
            },
            None,
        )
        .unwrap();
        assert!(
            (expected - 2..=expected + 2).contains(&(tone[0][0] as i32)),
            "curve {curve}: {:?}",
            tone[0]
        );
    }
}

#[test]
fn helper_names_are_private_to_each_effect_module() {
    let Some((pixels, _)) = picture(
        Options {
            mode: 16,
            ..Options::default()
        },
        None,
    ) else {
        return;
    };
    assert!(
        (223..=227).contains(&pixels[0][0]),
        "unexpected helper composition: {:?}",
        pixels[0]
    );
}

#[test]
fn outline_leaves_a_sprite_only_view_unchanged() {
    let Some((pixels, _)) = picture(
        Options {
            mode: 15,
            ..Options::default()
        },
        None,
    ) else {
        return;
    };
    assert!(pixels.iter().all(|pixel| *pixel == [255; 4]));
}

#[test]
fn membership_uses_the_newer_tick_at_every_phase() {
    let Some(mut device) = open_device("post membership timing") else {
        return;
    };
    let options = Options {
        mode: 0,
        strength: 1.0,
        ..Options::default()
    };
    let (mut sim, mut view, mut renderer) = scene(options, None);
    sim.edit(|w| w.resource_mut::<Options>().mode = 1);
    renderer.advance(&mut sim, &mut [&mut view], 1, &Settings::default());
    for phase in [0.0, 0.5, 1.0] {
        let corner = read_picture(&mut device, &mut renderer, &sim, &view, phase)[0];
        assert_eq!(
            corner, [255; 4],
            "phase {phase} retained removed membership"
        );
    }
}

#[test]
fn promoted_parameters_are_the_newer_value_at_every_phase() {
    let options = Options {
        mode: 0,
        ..Options::default()
    };
    let (mut sim, mut view, mut renderer) = scene(options, None);
    sim.edit(|w| w.resource_mut::<Options>().strength = 1.0);
    renderer.advance(&mut sim, &mut [&mut view], 1, &Settings::default());
    renderer.advance(&mut sim, &mut [&mut view], 1, &Settings::default());
    let values: Vec<_> = [0.0, 0.5, 1.0]
        .map(|phase| renderer.report(&sim, &view, phase).effects[0].parameters[0].value[0])
        .into_iter()
        .collect();
    assert_eq!(values, [1.0, 1.0, 1.0]);
}

#[test]
fn an_unlisted_post_type_is_refused_with_the_registration_fix() {
    let panic = match std::panic::catch_unwind(|| {
        scene(
            Options {
                mode: 18,
                ..Options::default()
            },
            None,
        )
    }) {
        Ok(_) => panic!("unlisted Invert was silently dropped"),
        Err(panic) => panic,
    };
    let text = panic
        .downcast_ref::<String>()
        .map(String::as_str)
        .or_else(|| panic.downcast_ref::<&str>().copied())
        .unwrap();
    assert!(
        text.contains("effect::<") && text.contains("Invert"),
        "{text}"
    );
}

#[test]
fn the_same_effect_type_twice_draws_both_parameter_records() {
    let options = Options {
        mode: 10,
        strength: 0.25,
        count: 2,
        ..Options::default()
    };
    let (sim, view, renderer) = scene(options, None);
    let report = renderer.report(&sim, &view, 1.0);
    assert_eq!(report.effects.len(), 2);
    assert_eq!(report.effects[0].parameters[0].value[0], 0.25);
    assert_eq!(report.effects[1].parameters[0].value[0], 0.5);
    let Some((twice, passes)) = picture(options, None) else {
        return;
    };
    let (once, _) = picture(
        Options {
            count: 1,
            ..options
        },
        None,
    )
    .unwrap();
    assert_eq!(passes, 4);
    assert_ne!(twice, once);
    assert_eq!(once[0][0], once[0][1]);
    assert!(twice[0][0] > twice[0][1], "second red effect did not draw");
}

#[cfg(debug_assertions)]
#[test]
fn one_parameter_change_writes_one_payload_at_one_and_eight_effects() {
    for count in [1, 8] {
        let options = Options {
            mode: 10,
            strength: 0.25,
            count,
            ..Options::default()
        };
        let (mut sim, mut view, mut renderer) = scene(options, None);
        renderer.frame(&sim, &view, 1.0, target());
        let before = renderer.counters();
        sim.edit(|w| w.resource_mut::<Options>().strength = 0.75);
        renderer.advance(&mut sim, &mut [&mut view], 0, &Settings::default());
        let synced = renderer.counters();
        assert_eq!(synced.payloads_written - before.payloads_written, 1);
        renderer.frame(&sim, &view, 1.0, target());
        let framed = renderer.counters();
        assert_eq!(framed.passes - synced.passes, u64::from(count + 2));
        assert_eq!(framed.draws - synced.draws, u64::from(count + 1));
    }
}

#[cfg(debug_assertions)]
#[test]
fn steady_sampling_compares_bindings_before_allocating() {
    fn reading(count: u32, seeded: bool) -> usize {
        let options = Options {
            mode: 10,
            count,
            ..Options::default()
        };
        let (sim, view, mut renderer) = scene(options, None);
        if seeded {
            renderer.inject(RenderFault::PostInputsAllocateBeforeCompare);
        }
        for _ in 0..3 {
            std::hint::black_box(renderer.frame(&sim, &view, 1.0, target()));
        }
        allocations(|| {
            std::hint::black_box(renderer.frame(&sim, &view, 1.0, target()));
        })
    }

    for count in [1, 8] {
        let clean = reading(count, false);
        let seeded = reading(count, true);
        eprintln!("steady post frame effects={count}: clean={clean}, seeded={seeded}");
        assert!(
            seeded >= clean + count as usize,
            "effects={count}: {clean}, {seeded}"
        );
    }
}

#[cfg(debug_assertions)]
#[test]
fn seeded_skipped_effect_is_refused() {
    for options in [
        Options {
            strength: 1.0,
            mode: 0,
            ..Options::default()
        },
        Options {
            mode: 1,
            ..Options::default()
        },
        Options {
            mode: 5,
            curve: 2,
            ..Options::default()
        },
        Options {
            mode: 6,
            ..Options::default()
        },
        Options {
            mode: 7,
            ..Options::default()
        },
    ] {
        let Some((clean, passes)) = picture(options, None) else {
            return;
        };
        let (skipped, skipped_passes) = picture(options, Some(RenderFault::PostSkipped)).unwrap();
        assert_eq!(passes, 3);
        assert!(skipped_passes != passes || skipped != clean);
    }
}

#[cfg(debug_assertions)]
#[test]
fn seeded_reversed_order_is_refused() {
    let options = Options {
        strength: 1.0,
        mode: 2,
        ..Options::default()
    };
    let (expected, _) = picture(options, None).unwrap();
    let (reversed, _) = picture(options, Some(RenderFault::PostReversed)).unwrap();
    assert!(expected[0][0] > reversed[0][0]);
}

#[cfg(debug_assertions)]
#[test]
fn schedule_keeps_targets_and_rest_follows_parameter_change() {
    let options = Options {
        strength: 0.25,
        mode: 0,
        ..Options::default()
    };
    let (mut sim, mut view, mut renderer) = scene(options, None);
    assert!(renderer.wants_frame(&sim, &view));
    renderer.frame(&sim, &view, 1.0, target());
    assert!(!renderer.wants_frame(&sim, &view));
    renderer.advance(&mut sim, &mut [&mut view], 1, &Settings::default());
    assert!(!renderer.wants_frame(&sim, &view));
    let first = renderer.counters();
    assert_eq!(first.named_targets_made, 2);
    for _ in 0..100 {
        renderer.frame(&sim, &view, 1.0, target());
    }
    let steady = renderer.counters();
    assert_eq!(steady.named_targets_made, first.named_targets_made);
    assert_eq!(steady.arenas_grown, first.arenas_grown);

    view.resize(
        Size {
            width: 96.0,
            height: 80.0,
        },
        1.0,
    );
    renderer.advance(&mut sim, &mut [&mut view], 0, &Settings::default());
    renderer.frame(&sim, &view, 1.0, target());
    let resized = renderer.counters();
    assert_eq!(resized.named_targets_made - steady.named_targets_made, 2);
    assert_eq!(
        resized.named_targets_released - steady.named_targets_released,
        2
    );

    sim.edit(|w| w.resource_mut::<Options>().strength = 0.75);
    renderer.advance(&mut sim, &mut [&mut view], 0, &Settings::default());
    assert!(renderer.wants_frame(&sim, &view));
    let before = renderer.counters();
    renderer.frame(&sim, &view, 1.0, target());
    let changed = renderer.counters();
    assert_eq!(changed.passes - before.passes, 3);
    assert_eq!(changed.named_targets_made, before.named_targets_made);

    sim.edit(|w| w.resource_mut::<Options>().mode = 9);
    renderer.advance(&mut sim, &mut [&mut view], 0, &Settings::default());
    assert_eq!(renderer.report(&sim, &view, 1.0).totals.passes, 1);
    renderer.frame(&sim, &view, 1.0, target());
    let none = renderer.counters();
    assert_eq!(
        none.named_targets_released - changed.named_targets_released,
        2
    );
}

#[cfg(debug_assertions)]
#[test]
fn two_views_keep_distinct_effect_sets_and_targets() {
    let options = Options {
        strength: 0.5,
        mode: 0,
        ..Options::default()
    };
    let mut sim = Sim::new::<Picture>(options, 1, Identity::default()).unwrap();
    let mut a = View::new(
        ViewId(0),
        Size {
            width: 64.0,
            height: 64.0,
        },
        1.0,
    );
    let mut b = View::new(
        ViewId(1),
        Size {
            width: 80.0,
            height: 48.0,
        },
        1.0,
    )
    .with_anchor("grade", Rect::default());
    let mut renderer = Renderer::new(Capabilities::default(), 1, 1);
    renderer.add(Sprites::new(Atlas::flat(1, 1, &[[255; 4]])));
    renderer.add(DepthScene::default());
    renderer.add(Post::builtins().effect::<Invert>());
    renderer.advance(&mut sim, &mut [&mut a, &mut b], 2, &Settings::default());
    assert_eq!(renderer.report(&sim, &a, 1.0).effects[0].name, "vignette");
    assert_eq!(renderer.report(&sim, &b, 1.0).effects[0].name, "grade");
    renderer.frame(&sim, &a, 1.0, target_at(0));
    renderer.frame(&sim, &b, 1.0, target_at(1));
    let made = renderer.counters().named_targets_made;
    let grown = renderer.counters().arenas_grown;
    assert_eq!(made, 4);
    for _ in 0..100 {
        renderer.frame(&sim, &a, 1.0, target_at(0));
        renderer.frame(&sim, &b, 1.0, target_at(1));
    }
    assert_eq!(renderer.counters().named_targets_made, made);
    assert_eq!(renderer.counters().arenas_grown, grown);
}

#[cfg(debug_assertions)]
#[test]
fn an_effect_free_view_does_constant_post_work_with_other_effect_views() {
    fn reading(others: u32, seeded: bool) -> u64 {
        let options = Options {
            mode: 0,
            strength: 0.5,
            ..Options::default()
        };
        let mut sim = Sim::new::<Picture>(options, 1, Identity::default()).unwrap();
        let mut plain = View::new(
            ViewId(0),
            Size {
                width: 64.0,
                height: 64.0,
            },
            1.0,
        )
        .with_anchor("none", Rect::default());
        let mut effected: Vec<_> = (1..=others)
            .map(|id| {
                View::new(
                    ViewId(id),
                    Size {
                        width: 64.0,
                        height: 64.0,
                    },
                    1.0,
                )
            })
            .collect();
        let mut renderer = Renderer::new(Capabilities::default(), 1, 1);
        renderer.add(Sprites::new(Atlas::flat(1, 1, &[[255; 4]])));
        renderer.add(Post::new().effect::<Vignette>());
        if seeded {
            renderer.inject(RenderFault::PostSweepEveryFrame);
        }
        let mut views: Vec<&mut View> = std::iter::once(&mut plain)
            .chain(effected.iter_mut())
            .collect();
        renderer.advance(&mut sim, &mut views, 2, &Settings::default());
        for view in effected.iter() {
            renderer.frame(&sim, view, 1.0, target_at(view.id().0));
        }
        let before = renderer.counters().named_targets_visited;
        renderer.frame(&sim, &plain, 1.0, target_at(0));
        renderer.counters().named_targets_visited - before
    }

    for others in [1, 8, 64] {
        assert_eq!(reading(others, false), 0, "N={others}");
    }
    let seeded = [1, 8, 64].map(|others| reading(others, true));
    assert!(seeded[0] > 0 && seeded[2] >= seeded[1] * 8, "{seeded:?}");
}

#[cfg(debug_assertions)]
#[test]
fn seeded_targets_each_frame_and_perpetual_wake_are_refused() {
    let options = Options {
        strength: 0.25,
        mode: 0,
        ..Options::default()
    };
    let (sim, view, mut renderer) = scene(options, Some(RenderFault::PostTargetsEveryFrame));
    renderer.frame(&sim, &view, 1.0, target());
    let first = renderer.counters().named_targets_made;
    renderer.frame(&sim, &view, 1.0, target());
    assert!(renderer.counters().named_targets_made > first);

    let (sim, view, mut renderer) = scene(options, Some(RenderFault::PostAlwaysWantsFrame));
    renderer.frame(&sim, &view, 1.0, target());
    assert!(renderer.wants_frame(&sim, &view));
}

#[test]
fn forgetting_a_view_frees_post_payloads_and_reuses_slot_zero() {
    let options = Options {
        mode: 0,
        strength: 1.0,
        ..Options::default()
    };
    let mut sim = Sim::new::<Picture>(options, 1, Identity::default()).unwrap();
    let mut renderer = Renderer::new(Capabilities::default(), 1, 1);
    renderer.add(Sprites::new(Atlas::flat(1, 1, &[[255; 4]])));
    renderer.add(Post::builtins());
    let size = Size {
        width: 64.0,
        height: 64.0,
    };
    for id in 0..10u32 {
        let mut view = View::new(ViewId(id), size, 1.0);
        renderer.advance(
            &mut sim,
            &mut [&mut view],
            if id == 0 { 2 } else { 0 },
            &Settings::default(),
        );
        let frame = renderer.frame(&sim, &view, 1.0, target_at(id));
        let payload_offsets: Vec<u64> = frame
            .commands
            .iter()
            .filter_map(|cmd| match cmd {
                Command::WriteBuffer { offset, bytes, .. } if bytes.length == 272 => Some(*offset),
                _ => None,
            })
            .collect();
        assert!(
            !payload_offsets.is_empty(),
            "view {id} wrote no post payload"
        );
        assert!(
            payload_offsets.iter().all(|&offset| offset == 0),
            "view {id} leaked post payload slots: offsets {payload_offsets:?}"
        );
        let before = renderer.counters().records_removed;
        renderer.forget(ViewId(id));
        assert_eq!(
            renderer.counters().records_removed,
            before + 1,
            "forgetting view {id} did not remove its post record"
        );
    }
}

#[test]
fn post_frame_and_prepare_validate_before_mutating() {
    use exact_game_render_core::ScheduledPass;
    use std::panic::{catch_unwind, AssertUnwindSafe};

    fn panic_text(f: impl FnOnce()) -> String {
        let panic = catch_unwind(AssertUnwindSafe(f)).expect_err("expected refusal");
        panic
            .downcast_ref::<String>()
            .cloned()
            .or_else(|| panic.downcast_ref::<&str>().map(|s| (*s).to_string()))
            .unwrap_or_default()
    }

    let options = Options {
        mode: 0,
        strength: 1.0,
        ..Options::default()
    };
    let mut sim = Sim::new::<Picture>(options, 1, Identity::default()).unwrap();
    let mut renderer = Renderer::new(Capabilities::default(), 1, 1);
    renderer.add(Sprites::new(Atlas::flat(1, 1, &[[255; 4]])));
    renderer.add(Post::builtins());
    let size = Size {
        width: 64.0,
        height: 64.0,
    };
    let mut v0 = View::new(ViewId(0), size, 1.0);
    let mut v1 = View::new(ViewId(1), size, 1.0);
    let unsynced = View::new(ViewId(99), size, 1.0);
    renderer.advance(&mut sim, &mut [&mut v0, &mut v1], 2, &Settings::default());

    // (a) Unsynced view raises typed E0256 rather than raw Option::unwrap().
    let msg = panic_text(|| {
        renderer.frame(&sim, &unsynced, 1.0, target_at(99));
    });
    assert!(
        msg.contains("the renderer has not read view 99"),
        "expected typed E0256 refusal for unsynced view, got: {msg}"
    );

    // (b) A refused frame preserves seat.schedule across subsequent frames and ticks.
    let msg = panic_text(|| {
        renderer.frame(&sim, &v0, 1.5, target_at(0));
    });
    assert!(msg.contains("1.5"), "unexpected phase refusal: {msg}");
    assert_eq!(renderer.report(&sim, &v0, 1.0).totals.passes, 3);
    let frame = renderer.frame(&sim, &v0, 1.0, target_at(0));
    let passes = frame
        .commands
        .iter()
        .filter(|c| matches!(c, Command::BeginRenderPass(_)))
        .count();
    assert_eq!(passes, 3, "post schedule was dropped after refused frame");
    renderer.advance(&mut sim, &mut [&mut v0, &mut v1], 1, &Settings::default());
    assert_eq!(renderer.report(&sim, &v0, 1.0).totals.passes, 3);

    // (c) Forgotten view raises E0256, and a refused frame_scheduled does not
    //     drain retired_post_views or release named GPU targets prematurely.
    renderer.frame(&sim, &v0, 1.0, target_at(0));
    renderer.frame(&sim, &v1, 1.0, target_at(1));
    renderer.forget(ViewId(0));
    let msg = panic_text(|| {
        renderer.frame(&sim, &v0, 1.0, target_at(0));
    });
    assert!(
        msg.contains("the renderer has not read view 0"),
        "expected typed E0256 refusal for forgotten view, got: {msg}"
    );
    let before = renderer.counters();
    let bad_schedule = [ScheduledPass::color().named("bad").reads(&["missing"])];
    let msg = panic_text(|| {
        renderer.frame_scheduled(&sim, &v1, 1.0, target_at(1), &bad_schedule);
    });
    assert!(
        msg.contains("missing"),
        "unexpected schedule refusal: {msg}"
    );
    assert_eq!(
        renderer.counters(),
        before,
        "refused frame_scheduled mutated renderer counters before plan"
    );
    let next = renderer.frame(&sim, &v1, 1.0, target_at(1));
    let destroys = next
        .commands
        .iter()
        .filter(|c| matches!(c, Command::Destroy(_, _)))
        .count();
    assert!(
        destroys > 0,
        "retired post targets lost their Destroy commands after refused frame_scheduled"
    );
    #[cfg(debug_assertions)]
    assert!(renderer.counters().named_targets_released >= before.named_targets_released + 2);
}

#[test]
fn ambient_occlusion_darkens_concave_corner_and_leaves_zero_intensity_unchanged() {
    let Some((off, _)) = picture(
        Options {
            mode: 19,
            strength: 0.0,
            ..Options::default()
        },
        None,
    ) else {
        return;
    };
    let (on, _) = picture(
        Options {
            mode: 19,
            strength: 1.5,
            ..Options::default()
        },
        None,
    )
    .unwrap();
    let px = |buf: &[[u8; 4]], x: usize, y: usize| buf[y * 64 + x][0];
    let crease_off = px(&off, 32, 32);
    let crease_on = px(&on, 32, 32);
    let open_wall_on = px(&on, 32, 6);
    assert_eq!(crease_off, 0x80, "zero-intensity AO changed pixel");
    assert!(
        crease_on + 12 < crease_off,
        "AO failed to darken concave corner: off={crease_off} on={crease_on}"
    );
    assert!(
        open_wall_on > crease_on + 8,
        "AO darkened open wall as much as crease: open={open_wall_on} crease={crease_on}"
    );
}

#[test]
fn msaa_four_smooths_diagonal_edges_through_post() {
    let Some((msaa, _)) = picture(
        Options {
            mode: 20,
            ..Options::default()
        },
        None,
    ) else {
        return;
    };
    let intermediate = msaa.iter().filter(|p| p[0] > 10 && p[0] < 245).count();
    assert!(
        intermediate >= 16,
        "4x MSAA produced too few antialiased edge pixels: {intermediate}"
    );
}
