#![cfg(not(target_arch = "wasm32"))]

use crate::lit_scene;
use exact_game_core::*;
use exact_game_derive::Data;
use exact_game_post::*;
use exact_game_render_core::*;
use exact_gpu_device::{Capabilities, Command, Device, Frame, Handle, ReplyBody, SubmissionId};
use exact_gpu_wgpu::WgpuDevice;
use std::{cell::RefCell, rc::Rc};

#[derive(Clone, Copy, Default, PartialEq, Debug, Data)]
struct Mode(u32);
/// Colours each pixel by its direction, which needs the camera and no depth.
#[derive(Clone, Copy, Default, PartialEq, Debug, Data)]
struct Haze;
components! { resources: [Mode], looks: [Haze], }
impl Effect for Haze {
    const NAME: &'static str = "haze";
    const GLOBALS: bool = true;
    const FIELDS: &'static [SnippetField] = &[];
    const WGSL: &'static str = r#"
fn effect(colour: vec4f, depth: vec4f, size: vec2f, point: vec2f, p: array<vec4f, 8>) -> vec4f {
    return vec4f(colour.rgb + abs(post_world_ray(point, depth.x).direction), 1.0);
}
"#;
    fn parameters(&self, _: &mut Parameters) {}
}
struct Scene;
impl Game for Scene {
    type Args = Mode;
    fn registration() -> Registration {
        Registration::new()
            .list(list())
            .list(grade_list())
            .list(outline_list())
    }
    fn setup(w: &mut World, mode: &Mode) {
        w.insert_resource(*mode);
    }
    fn tick(_: &mut World, _: &Input, _: &Mode) {}
    fn present(_: &Read, _: &mut Present, _: &Settings) {}
    fn view(w: &Read, v: &mut ViewTick) {
        v.camera(Camera::new(math::Pose::IDENTITY, Lens::orthographic(2.0)));
        match w.resource::<Mode>().0 {
            1 => v.post(Grade::default()),
            2 => v.post(Outline::default()),
            3 => v.post(Haze),
            _ => {}
        }
    }
}

struct Observed {
    post: Post,
    passes: Rc<RefCell<Vec<ScheduledPass>>>,
    clear: Option<[f32; 4]>,
}
impl Producer for Observed {
    fn register(&mut self, r: &mut Registrar<'_>) {
        self.post.register(r);
    }
    fn sync(&mut self, c: &Changes<'_>, r: &mut Records<'_>) {
        self.post.sync(c, r);
    }
    fn scene(&mut self, v: ViewId, linear: bool) {
        self.post.scene(v, linear);
    }
    fn view_moving(&self, v: ViewId) -> bool {
        self.post.view_moving(v)
    }
    fn forget_view(&mut self, v: ViewId) {
        self.post.forget_view(v);
    }
    fn schedule(
        &mut self,
        v: ViewId,
        size: [u32; 2],
        r: bool,
        s: bool,
        has_hud: bool,
    ) -> Option<Vec<ScheduledPass>> {
        let mut passes = self.post.schedule(v, size, r, s, has_hud)?;
        if let Some(clear) = self.clear {
            passes
                .iter_mut()
                .find(|p| p.role == Role::Color)
                .unwrap()
                .clear_color = Some(clear);
        }
        self.passes.replace(passes.clone());
        Some(passes)
    }
    fn draw(&self, role: Role, pass: &mut Pass<'_>) {
        self.post.draw(role, pass);
    }
    fn report(&self, v: &ViewMath, out: &mut Reported<'_>) {
        self.post.report(v, out);
    }
}
fn view(id: u32, lit: bool) -> View {
    let v = View::new(
        ViewId(id),
        Size {
            width: 32.0,
            height: 32.0,
        },
        1.0,
    );
    if lit {
        v.lit()
    } else {
        v
    }
}
fn renderer(post: Post) -> (Renderer, Rc<RefCell<Vec<ScheduledPass>>>) {
    let passes = Rc::new(RefCell::new(Vec::new()));
    let mut r = Renderer::new(Capabilities::default(), 1, 1);
    r.add(Observed {
        post,
        passes: passes.clone(),
        clear: None,
    });
    (r, passes)
}
fn pixels(gpu: &mut WgpuDevice, frame: &Frame) -> Vec<u8> {
    gpu.submit(SubmissionId(1), frame);
    let start = std::time::Instant::now();
    loop {
        for reply in gpu.poll() {
            match reply.body {
                ReplyBody::Readback { bytes, .. } => return bytes,
                ReplyBody::Fault { reason, .. } => panic!("{reason}"),
                ReplyBody::Refused(r) => panic!("{r:?}"),
                _ => {}
            }
        }
        assert!(start.elapsed().as_secs() < 60, "GPU watchdog");
        std::thread::yield_now();
    }
}
fn transitions(lit: bool, initial: u32, post: Post) {
    let mut sim = Sim::new::<Scene>(Mode(initial), 1, Identity::default()).unwrap();
    let mut view = view(0, lit);
    let (mut renderer, passes) = renderer(post);
    let mut gpu = pollster::block_on(WgpuDevice::new(Capabilities::default())).unwrap();
    for (n, mode) in [initial, 2, initial].into_iter().enumerate() {
        sim.edit(|w| w.insert_resource(Mode(mode)));
        renderer.advance(&mut sim, &mut [&mut view], 0, &Settings::default());
        let frame = lit_scene::draw(&sim, &view, &mut renderer, n == 0);
        assert_eq!(pixels(&mut gpu, &frame).len(), 32 * 32 * 4);
        assert_eq!(
            passes.borrow().iter().any(|p| p.name == "post.depth"),
            mode == 2 || (!lit && mode != 0)
        );
    }
}
#[test]
fn depth_demand_changes_without_a_resize() {
    for lit in [true, false] {
        for initial in [1, 0, 3] {
            transitions(lit, initial, Post::builtins().effect::<Haze>().lit());
        }
    }
}

#[test]
fn integer_scaled_clear_matches_encoded_and_linear_scene_targets() {
    pixel_clear_check(None);
}
#[derive(Clone, Copy)]
#[cfg_attr(not(debug_assertions), allow(dead_code))]
enum ClearSeed {
    Format,
    Omit,
}
fn pixel_clear_check(_seed: Option<ClearSeed>) {
    use exact_game_2d::{PixelArt, Sprites};
    for lit in [false, true] {
        let mut sim = Sim::new::<Scene>(Mode(1), 1, Identity::default()).unwrap();
        let mut view = view(0, lit);
        let options = PixelArt::new([16, 12]).integer_scale([0, 255, 0, 255]);
        let mut renderer = Renderer::new(Capabilities::default(), 1, 1);
        renderer.add(Sprites::without_atlas().pixel_art(options.clone()));
        renderer.add(Observed {
            post: Post::builtins().lit(),
            passes: Default::default(),
            clear: Some([1.0, 0.0, 0.0, 1.0]),
        });
        options.attach(&mut renderer, view.id());
        renderer.advance(&mut sim, &mut [&mut view], 0, &Settings::default());
        let mut gpu = pollster::block_on(WgpuDevice::new(Capabilities::default())).unwrap();
        let frame = lit_scene::draw(&sim, &view, &mut renderer, true);
        #[cfg(debug_assertions)]
        let frame = {
            let mut frame = frame;
            let mut clears = Vec::new();
            for command in &mut frame.commands {
                if let Command::CreateRenderPipeline(handle, pipeline) = command {
                    let entry = pipeline.vertex_entry;
                    if &frame.bytes[entry.offset as usize..(entry.offset + entry.length) as usize]
                        == b"vertex"
                    {
                        clears.push(*handle);
                        if matches!(_seed, Some(ClearSeed::Format)) {
                            for target in &mut pipeline.targets {
                                target.format = exact_gpu_device::Format::Rgba8Unorm;
                            }
                        }
                    }
                }
            }
            if matches!(_seed, Some(ClearSeed::Omit)) {
                let mut clear = false;
                frame.commands.retain(|command| {
                    if let Command::SetPipeline(handle) = command {
                        clear = clears.contains(handle);
                    }
                    !(clear && matches!(command, Command::Draw(..)))
                });
            }
            frame
        };
        let read = pixels(&mut gpu, &frame);
        assert_eq!(read.len(), 32 * 32 * 4);
        let red = read
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[0] > 0 && p[1] == 0 && p[2] == 0 && p[3] == 255)
            .count();
        let green = read
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[0] == 0 && p[1] > 0 && p[2] == 0 && p[3] == 255)
            .count();
        assert_eq!(
            (red, green),
            (32 * 24, 32 * 8),
            "scene and bars each draw their own colour"
        );
    }
}

#[cfg(debug_assertions)]
#[test]
fn seeded_encoded_clear_in_linear_scene_is_refused() {
    assert!(std::panic::catch_unwind(|| pixel_clear_check(Some(ClearSeed::Format))).is_err());
}

// Resource handles are renderer-local identities. Keep their aliasing while
// comparing the encoded commands of a warmed view in two renderers.
#[cfg(debug_assertions)]
fn canonical(mut frame: Frame) -> Vec<u8> {
    fn handle<T>(h: &mut Handle<T>, ids: &mut Vec<u32>) {
        let at = ids.iter().position(|i| *i == h.index).unwrap_or_else(|| {
            ids.push(h.index);
            ids.len() - 1
        });
        h.index = at as u32;
    }
    let mut ids = Vec::new();
    for c in &mut frame.commands {
        match c {
            Command::WriteBuffer { buffer, .. }
            | Command::SetVertexBuffer(_, buffer, ..)
            | Command::SetIndexBuffer(buffer, ..) => handle(buffer, &mut ids),
            Command::SetPipeline(h) => handle(h, &mut ids),
            Command::SetBindGroup(_, h) => handle(h, &mut ids),
            Command::BeginRenderPass(p) => {
                for a in &mut p.colors {
                    handle(&mut a.view, &mut ids);
                    if let Some(h) = &mut a.resolve {
                        handle(h, &mut ids);
                    }
                }
                if let Some(a) = &mut p.depth {
                    handle(&mut a.view, &mut ids);
                }
                for h in &mut p.reads {
                    handle(h, &mut ids);
                }
            }
            Command::ReadTexture { texture, .. } => handle(texture, &mut ids),
            Command::Present {
                target: exact_gpu_device::PresentTarget::SharedTexture(h),
            } => handle(h, &mut ids),
            Command::SetViewport(_)
            | Command::SetScissor(_)
            | Command::Draw(..)
            | Command::DrawIndexed(..)
            | Command::EndRenderPass => {}
            other => panic!("unexpected steady command: {other:?}"),
        }
    }
    exact_gpu_device::encode(&frame)
}
#[cfg(debug_assertions)]
fn fragments(first: &Frame, drawn: &Frame) -> Vec<String> {
    let text = |range: exact_gpu_device::ByteRange| {
        std::str::from_utf8(
            &first.bytes[range.offset as usize..(range.offset + range.length) as usize],
        )
        .unwrap()
    };
    drawn
        .commands
        .iter()
        .filter_map(|command| {
            let Command::SetPipeline(handle) = command else {
                return None;
            };
            let desc = first
                .commands
                .iter()
                .find_map(|c| match c {
                    Command::CreateRenderPipeline(h, d) if h == handle => Some(d),
                    _ => None,
                })
                .unwrap();
            let entry = text(desc.fragment_entry?);
            let source = first
                .commands
                .iter()
                .find_map(|c| match c {
                    Command::CreateShaderModule(h, source, _) if *h == desc.shader => {
                        Some(text(*source))
                    }
                    _ => None,
                })
                .unwrap();
            let start = source.find(&format!("@fragment fn {entry}(")).unwrap();
            let mut depth = 0;
            let end = source[start..]
                .char_indices()
                .find_map(|(at, c)| {
                    if c == '{' {
                        depth += 1;
                    }
                    if c == '}' {
                        depth -= 1;
                        if depth == 0 {
                            return Some(start + at + 1);
                        }
                    }
                    None
                })
                .unwrap();
            Some(source[start..end].to_owned())
        })
        .collect()
}
#[cfg(debug_assertions)]
fn unlit(
    post: Post,
) -> (
    Vec<ScheduledPass>,
    Vec<u8>,
    Vec<exact_gpu_device::TextureDesc>,
    RenderCounters,
    Vec<String>,
) {
    let mut sim = Sim::new::<Scene>(Mode(1), 1, Identity::default()).unwrap();
    let mut view = view(0, false);
    let (mut renderer, passes) = renderer(post);
    renderer.advance(&mut sim, &mut [&mut view], 0, &Settings::default());
    let first = lit_scene::draw(&sim, &view, &mut renderer, true);
    let targets = first
        .commands
        .iter()
        .filter_map(|c| match c {
            Command::CreateTexture(_, d) => Some(d.clone()),
            _ => None,
        })
        .collect();
    let mut gpu = pollster::block_on(WgpuDevice::new(Capabilities::default())).unwrap();
    pixels(&mut gpu, &first);
    let frame = lit_scene::draw(&sim, &view, &mut renderer, false);
    pixels(&mut gpu, &frame);
    let scheduled = passes.borrow().clone();
    let shaders = fragments(&first, &frame);
    assert!(!shaders.is_empty(), "the chain draws an effect");
    (
        scheduled,
        canonical(frame),
        targets,
        renderer.counters(),
        shaders,
    )
}
#[cfg(debug_assertions)]
#[test]
fn unlit_view_keeps_passes_commands_targets_and_work() {
    compatible(Post::builtins().lit());
}
#[cfg(debug_assertions)]
fn compatible(post: Post) {
    let a = unlit(Post::builtins());
    let b = unlit(post);
    assert_eq!(a.0, b.0, "pass schedule");
    assert!(a.1 == b.1, "encoded view commands");
    assert_eq!(a.2, b.2, "target allocations");
    assert_eq!(a.3, b.3, "counted work");
    assert_eq!(a.4, b.4, "selected fragment shaders");
    eprintln!(
        "unlit: {} passes, {} target allocations, {} draws, {} frame bytes",
        b.0.len(),
        b.2.len(),
        b.3.draws,
        b.3.frame_bytes
    );
}
#[cfg(debug_assertions)]
fn forget(post: Post, count: u32) {
    let mut sim = Sim::new::<Scene>(Mode(0), 1, Identity::default()).unwrap();
    let (mut renderer, _) = renderer(post);
    let baseline = renderer.counters().payloads_live;
    let mut gpu = pollster::block_on(WgpuDevice::new(Capabilities::default())).unwrap();
    for id in 0..count {
        let mut view = view(id, true);
        renderer.advance(&mut sim, &mut [&mut view], 0, &Settings::default());
        pixels(
            &mut gpu,
            &lit_scene::draw(&sim, &view, &mut renderer, id == 0),
        );
        assert_eq!(renderer.counters().payloads_live, baseline + 1);
        renderer.forget(view.id());
        assert_eq!(
            renderer.counters().payloads_live,
            baseline,
            "view {id} retains a payload"
        );
    }
}
#[cfg(debug_assertions)]
#[test]
fn forgotten_lit_views_return_their_payloads() {
    for count in [8, 64] {
        forget(Post::builtins().lit(), count);
        eprintln!("views={count}, payload allocations retained=0");
    }
}

#[test]
fn renaming_the_pass_after_effects_keeps_its_pixels() {
    renamed(true);
}

fn renamed(flag: bool) {
    let (sim, view, mut renderer) = lit_scene::prepare::<true>(true);
    let scene = PassTarget::Linear("post.scene", [32, 32]);
    let mut schedule = [
        ScheduledPass::color().named("post.scene").target(scene),
        ScheduledPass::color()
            .named("post")
            .reads(&["post.scene"])
            .effect(0),
        ScheduledPass::color()
            .named("after-effects")
            .clear(None, false)
            .depth_from(scene),
    ];
    schedule[2].encoded_only = flag;
    let mut expected_gpu = pollster::block_on(WgpuDevice::new(Capabilities::default())).unwrap();
    let expected = pixels(
        &mut expected_gpu,
        &lit_scene::draw(&sim, &view, &mut renderer, true),
    );
    let (sim, view, mut renderer) = lit_scene::prepare::<true>(true);
    let mut frame = renderer.frame_scheduled(
        &sim,
        &view,
        1.0,
        exact_gpu_device::PresentTarget::SharedTexture(Handle::new(0, 1)),
        &schedule,
    );
    let target = lit_scene::draw(&sim, &view, &mut renderer, true)
        .commands
        .remove(0);
    frame.commands.insert(0, target);
    frame.commands.push(Command::ReadTexture {
        texture: Handle::new(0, 1),
        into: 1,
    });
    let mut gpu = pollster::block_on(WgpuDevice::new(Capabilities::default())).unwrap();
    assert!(
        pixels(&mut gpu, &frame) == expected,
        "renaming changes pixels"
    );
}

#[cfg(debug_assertions)]
#[test]
fn seeded_depth_requirement_ignored_is_refused() {
    for initial in [0, 1] {
        assert!(std::panic::catch_unwind(|| transitions(
            true,
            initial,
            Post::builtins()
                .lit()
                .seeded(PostSeed::DepthRequirementIgnored)
        ))
        .is_err());
    }
}
#[cfg(debug_assertions)]
#[test]
fn seeded_producer_depth_choice_is_refused() {
    assert!(std::panic::catch_unwind(|| compatible(
        Post::builtins()
            .lit()
            .seeded(PostSeed::ProducerChoosesDepth)
    ))
    .is_err());
}
#[cfg(debug_assertions)]
#[test]
fn seeded_payload_free_skipped_is_refused() {
    assert!(std::panic::catch_unwind(|| forget(
        Post::builtins().lit().seeded(PostSeed::PayloadFreeSkipped),
        64,
    ))
    .is_err());
}
#[cfg(debug_assertions)]
#[test]
fn seeded_missing_encoded_flag_is_refused() {
    assert!(std::panic::catch_unwind(|| renamed(false)).is_err());
}

#[cfg(debug_assertions)]
#[test]
fn seeded_omitted_scene_clear_is_refused() {
    assert!(std::panic::catch_unwind(|| pixel_clear_check(Some(ClearSeed::Omit))).is_err());
}
