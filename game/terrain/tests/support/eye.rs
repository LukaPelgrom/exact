//! Check the terrain and wheat shaders against the camera pose (LLP 1228.003 D1 and D2).
use exact_game_core::math::{Pose, Quat, Vec2, Vec3};
use exact_game_core::{Camera, Lens};
use exact_game_render_core::ViewMath;
use exact_gpu_device::*;
use exact_gpu_wgpu::WgpuDevice;

pub fn check(shader: &str, prefix: &str, end: &str) {
    let at = Vec3::new(3.0, 4.0, 10.0);
    let pitched = Quat::from_axis_angle(Vec3::X, -0.35);
    let cameras = [
        (
            Vec3::new(0.0, 2.2, 6.0),
            Quat::IDENTITY,
            Lens::perspective(1.0, 0.2),
        ),
        (at, pitched, Lens::perspective(1.0, 0.1)),
        (at, pitched, Lens::orthographic(20.0)),
        (
            at,
            pitched,
            Lens::perspective(1.0, 0.1).with_shift(Vec2::new(0.2, -0.3)),
        ),
    ];
    let points = [
        Vec3::new(0.0, 0.0, -4.0),
        Vec3::new(-6.0, 0.6, 0.0),
        Vec3::new(8.0, 0.6, -60.0),
    ];
    let mut input = Vec::new();
    let mut cases = Vec::new();
    for (translation, rotation, lens) in cameras {
        let pose = Pose {
            translation,
            rotation,
            ..Pose::IDENTITY
        };
        let view = ViewMath::of(&Camera::new(pose, lens), [256, 256]);
        input.extend(view.matrix().iter().flat_map(|v| v.to_le_bytes()));
        for world in points {
            let expected = if matches!(lens, Lens::Orthographic { .. }) {
                rotation.rotate(Vec3::Z)
            } else {
                (translation - world).normalize_or_zero()
            };
            cases.push((lens, world, expected));
        }
    }
    for p in points {
        input.extend([p.x, p.y, p.z, 1.0].into_iter().flat_map(f32::to_le_bytes));
    }

    // Run the same helper the fragment shader uses with each camera and world point.
    let start = shader
        .find(&format!("fn {prefix}_det("))
        .expect("determinant helper");
    let (helpers, _) = shader[start..]
        .split_once(end)
        .expect("end of camera helpers");
    let src = format!(
        r#"
        struct G {{ view_proj: mat4x4f }}
        var<private> exact_globals: G;
        struct Samples {{
            views: array<mat4x4f, {views}>,
            points: array<vec4f, {points}>,
            result: array<vec4f>,
        }}
        @group(0) @binding(0) var<storage, read_write> io: Samples;
        {helpers}
        @compute @workgroup_size(1) fn main(@builtin(global_invocation_id) id: vec3u) {{
            exact_globals.view_proj = io.views[id.x];
            let v = {prefix}_toward_eye(io.points[id.y].xyz);
            io.result[id.x * {points}u + id.y] = vec4f(v, 0.0);
        }}
    "#,
        views = cameras.len(),
        points = points.len()
    );
    let bytes = run(&src, &input, cameras.len() as u32, points.len() as u32);
    assert_eq!(bytes.len(), cases.len() * 16);
    for ((lens, world, expected), sample) in cases.into_iter().zip(bytes.chunks_exact(16)) {
        let f = |i: usize| f32::from_le_bytes(sample[i..i + 4].try_into().unwrap());
        let v = Vec3::new(f(0), f(4), f(8));
        assert!(
            (v - expected).length() < 1e-4,
            "{lens:?}, point {world:?}: {v:?}, expected {expected:?}"
        );
    }
}

fn run(src: &str, input: &[u8], views: u32, points: u32) -> Vec<u8> {
    fn h<K>() -> Handle<K> {
        Handle::new(0, 1)
    }
    let offset = input.len() as u64;
    let size = u64::from(views * points) * 16;
    let mut frame = Frame {
        commands: vec![],
        bytes: vec![],
    };
    let mut push = |bytes: &[u8]| {
        let offset = frame.bytes.len() as u32;
        frame.bytes.extend_from_slice(bytes);
        ByteRange {
            offset,
            length: bytes.len() as u32,
        }
    };
    let (wgsl, entry, init) = (push(src.as_bytes()), push(b"main"), push(input));
    frame.commands = vec![
        Command::CreateBuffer(
            h(),
            BufferDesc {
                size: offset + size,
                usage: BufferUsage::STORAGE | BufferUsage::COPY_DST | BufferUsage::COPY_SRC,
            },
        ),
        Command::WriteBuffer {
            buffer: h(),
            offset: 0,
            bytes: init,
        },
        Command::CreateShaderModule(h(), wgsl, Capabilities::default()),
        Command::CreateBindGroupLayout(
            h(),
            vec![BindingLayout {
                binding: 0,
                visibility: Stages::Compute,
                kind: BindingKind::StorageReadWrite,
            }],
        ),
        Command::CreateBindGroup(
            h(),
            h(),
            vec![Binding {
                binding: 0,
                resource: BindingResource::Buffer(h(), 0, offset + size),
            }],
        ),
        Command::CreatePipelineLayout(h(), vec![h()]),
        Command::CreateComputePipeline(
            h(),
            ComputePipelineDesc {
                layout: h(),
                shader: h(),
                entry,
            },
        ),
        Command::BeginComputePass(ComputePassDesc {
            reads: vec![],
            writes: vec![],
            pass: 1,
        }),
        Command::SetComputePipeline(h()),
        Command::SetComputeBindGroup(0, h()),
        Command::DispatchWorkgroups(views, points, 1),
        Command::EndComputePass,
        Command::ReadBuffer {
            buffer: h(),
            offset,
            size,
            into: 7,
        },
    ];
    let mut dev = pollster::block_on(WgpuDevice::new(Capabilities::default())).expect("wgpu");
    dev.submit(SubmissionId(1), &frame);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    loop {
        for reply in dev.poll() {
            match reply.body {
                ReplyBody::BufferReadback { id: 7, bytes } => return bytes,
                ReplyBody::Refused(r) => panic!("refused {}: {}", r.command_index, r.reason),
                ReplyBody::Fault { reason, .. } => panic!("fault: {reason}"),
                ReplyBody::DeviceLost { .. } => panic!("GPU device lost"),
                _ => {}
            }
        }
        assert!(std::time::Instant::now() < deadline, "GPU watchdog");
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}
