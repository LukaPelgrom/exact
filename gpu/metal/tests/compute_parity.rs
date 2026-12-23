#![cfg(any(target_os = "macos", target_env = "sim"))]
use exact_gpu_bake::rewrite_frames;
use exact_gpu_device::*;
use exact_gpu_manifest::MetalMathMode;
use exact_gpu_metal::MetalDevice;
use exact_gpu_wgpu::{WgpuDevice, WgpuShaderSource};
use std::time::{Duration, Instant};

struct FrameBuilder {
    commands: Vec<Command>,
    bytes: Vec<u8>,
}

impl FrameBuilder {
    fn new() -> Self {
        Self {
            commands: Vec::new(),
            bytes: Vec::new(),
        }
    }

    fn push_bytes(&mut self, data: &[u8]) -> ByteRange {
        let offset = self.bytes.len() as u32;
        self.bytes.extend_from_slice(data);
        ByteRange {
            offset,
            length: data.len() as u32,
        }
    }

    fn build(self) -> Frame {
        Frame {
            commands: self.commands,
            bytes: self.bytes,
        }
    }
}

fn replay_all(device: &mut impl Device, frames: &[Frame]) -> Vec<Reply> {
    let mut out = Vec::new();
    for (i, frame) in frames.iter().enumerate() {
        let id = SubmissionId(i as u64 + 1);
        let start = out.len();
        let tex_reads = frame
            .commands
            .iter()
            .filter(|c| matches!(c, Command::ReadTexture { .. }))
            .count();
        let buf_reads = frame
            .commands
            .iter()
            .filter(|c| matches!(c, Command::ReadBuffer { .. }))
            .count();
        let ts_passes = if device.capabilities().has(Capability::TimestampQueries) {
            frame
                .commands
                .iter()
                .filter(|c| {
                    matches!(
                        c,
                        Command::BeginRenderPass(_) | Command::BeginComputePass(_)
                    )
                })
                .count()
        } else {
            0
        };
        device.submit(id, frame);
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            for reply in device.poll() {
                assert_eq!(
                    (reply.submission, reply.generation),
                    (id, device.generation())
                );
                assert!(
                    !matches!(
                        reply.body,
                        ReplyBody::Refused(_)
                            | ReplyBody::Fault { .. }
                            | ReplyBody::DeviceLost { .. }
                    ),
                    "unexpected failure reply: {reply:?}"
                );
                out.push(reply);
            }
            let replies = &out[start..];
            let committed = replies
                .iter()
                .any(|r| matches!(r.body, ReplyBody::Committed));
            let got_tex = replies
                .iter()
                .filter(|r| matches!(r.body, ReplyBody::Readback { .. }))
                .count();
            let got_buf = replies
                .iter()
                .filter(|r| matches!(r.body, ReplyBody::BufferReadback { .. }))
                .count();
            let got_ts = replies
                .iter()
                .filter(|r| matches!(r.body, ReplyBody::PassTime { .. }))
                .count();
            if committed && got_tex == tex_reads && got_buf == buf_reads && got_ts >= ts_passes {
                break;
            }
            assert!(Instant::now() < deadline, "submission {id:?} timed out");
            std::thread::sleep(Duration::from_millis(1));
        }
    }
    out
}

fn run_metal_and_wgpu(frames: &[Frame], caps: Capabilities) -> (Vec<Reply>, Vec<Reply>) {
    let recording = rewrite_frames(
        frames,
        exact_gpu_metal::target(),
        MetalMathMode::DefaultFast,
    )
    .expect("rewrite compute frames");
    let mut metal = MetalDevice::new(caps).expect("metal device");
    metal
        .register_shaders(recording.metal_variants)
        .expect("register metal shaders");
    let mut wgpu =
        pollster::block_on(WgpuDevice::new_native_comparison(caps)).expect("wgpu device");
    wgpu.register_shaders(
        recording
            .sources
            .into_iter()
            .map(|s| WgpuShaderSource {
                wgsl: s.wgsl,
                reflection: s.reflection,
            })
            .collect(),
    )
    .expect("register wgpu shaders");
    let expected = replay_all(&mut wgpu, &recording.frames);
    let actual = replay_all(&mut metal, &recording.frames);
    (actual, expected)
}

fn buffer_readbacks(replies: &[Reply]) -> Vec<(ReadbackId, Vec<u8>)> {
    let mut out: Vec<_> = replies
        .iter()
        .filter_map(|r| match &r.body {
            ReplyBody::BufferReadback { id, bytes } => Some((*id, bytes.clone())),
            _ => None,
        })
        .collect();
    out.sort_by_key(|(id, _)| *id);
    out
}

#[test]
fn metal_vs_wgpu_integer_compute_indirect_dispatch_and_read_buffer_parity() {
    let wgsl = "
@group(0) @binding(0) var<storage, read> input_words: array<u32>;
@group(0) @binding(1) var<storage, read_write> output_words: array<u32>;

@compute @workgroup_size(4, 1, 1)
fn step_one(@builtin(global_invocation_id) id: vec3u) {
    let i = id.x;
    if i < arrayLength(&output_words) {
        let v = input_words[i];
        output_words[i] = (v ^ 0xA5A51234u) + (i * 17u);
    }
}

@compute @workgroup_size(4, 1, 1)
fn step_two(@builtin(global_invocation_id) id: vec3u) {
    let i = id.x;
    if i < arrayLength(&output_words) {
        output_words[i] = output_words[i] * 3u + 7u;
    }
}
";
    let mut fb = FrameBuilder::new();
    let src_range = fb.push_bytes(wgsl.as_bytes());
    let entry1 = fb.push_bytes(b"step_one");
    let entry2 = fb.push_bytes(b"step_two");

    let input_vals: Vec<u32> = (0..16).map(|i| i * 101 + 5).collect();
    let input_bytes: Vec<u8> = input_vals.iter().flat_map(|v| v.to_le_bytes()).collect();
    let input_range = fb.push_bytes(&input_bytes);

    let indirect_bytes: Vec<u8> = [4u32, 1u32, 1u32]
        .iter()
        .flat_map(|v| v.to_le_bytes())
        .collect();
    let indirect_range = fb.push_bytes(&indirect_bytes);

    let in_buf = Handle::new(0, 1);
    let out_buf = Handle::new(1, 1);
    let ind_buf = Handle::new(2, 1);
    let shader = Handle::new(0, 1);
    let bgl = Handle::new(0, 1);
    let bg = Handle::new(0, 1);
    let pl = Handle::new(0, 1);
    let cp1 = Handle::new(0, 1);
    let cp2 = Handle::new(1, 1);

    fb.commands.extend([
        Command::CreateBuffer(
            in_buf,
            BufferDesc {
                size: 64,
                usage: BufferUsage::STORAGE | BufferUsage::COPY_DST,
            },
        ),
        Command::CreateBuffer(
            out_buf,
            BufferDesc {
                size: 64,
                usage: BufferUsage::STORAGE | BufferUsage::COPY_SRC,
            },
        ),
        Command::CreateBuffer(
            ind_buf,
            BufferDesc {
                size: 16,
                usage: BufferUsage::INDIRECT | BufferUsage::COPY_DST,
            },
        ),
        Command::WriteBuffer {
            buffer: in_buf,
            offset: 0,
            bytes: input_range,
        },
        Command::WriteBuffer {
            buffer: ind_buf,
            offset: 0,
            bytes: indirect_range,
        },
        Command::CreateShaderModule(shader, src_range, Capabilities(0)),
        Command::CreateBindGroupLayout(
            bgl,
            vec![
                BindingLayout {
                    binding: 0,
                    visibility: Stages::Compute,
                    kind: BindingKind::StorageRead,
                },
                BindingLayout {
                    binding: 1,
                    visibility: Stages::Compute,
                    kind: BindingKind::StorageReadWrite,
                },
            ],
        ),
        Command::CreateBindGroup(
            bg,
            bgl,
            vec![
                Binding {
                    binding: 0,
                    resource: BindingResource::Buffer(in_buf, 0, 64),
                },
                Binding {
                    binding: 1,
                    resource: BindingResource::Buffer(out_buf, 0, 64),
                },
            ],
        ),
        Command::CreatePipelineLayout(pl, vec![bgl]),
        Command::CreateComputePipeline(
            cp1,
            ComputePipelineDesc {
                layout: pl,
                shader,
                entry: entry1,
            },
        ),
        Command::CreateComputePipeline(
            cp2,
            ComputePipelineDesc {
                layout: pl,
                shader,
                entry: entry2,
            },
        ),
        Command::BeginComputePass(ComputePassDesc {
            reads: vec![],
            writes: vec![],
            pass: 10,
        }),
        Command::SetComputePipeline(cp1),
        Command::SetComputeBindGroup(0, bg),
        Command::DispatchWorkgroups(4, 1, 1),
        Command::SetComputePipeline(cp2),
        Command::DispatchWorkgroupsIndirect(ind_buf, 0),
        Command::EndComputePass,
        Command::ReadBuffer {
            buffer: out_buf,
            offset: 0,
            size: 64,
            into: 1,
        },
        Command::ReadBuffer {
            buffer: out_buf,
            offset: 16,
            size: 32,
            into: 2,
        },
    ]);

    let (metal_replies, wgpu_replies) = run_metal_and_wgpu(&[fb.build()], Capabilities::default());
    let actual = buffer_readbacks(&metal_replies);
    let expected = buffer_readbacks(&wgpu_replies);
    assert_eq!(actual, expected);

    // Also verify exact mathematical result independently.
    let expected_words: Vec<u32> = input_vals
        .iter()
        .enumerate()
        .map(|(i, &v)| {
            ((v ^ 0xA5A5_1234u32).wrapping_add((i as u32) * 17))
                .wrapping_mul(3)
                .wrapping_add(7)
        })
        .collect();
    let expected_full: Vec<u8> = expected_words
        .iter()
        .flat_map(|w| w.to_le_bytes())
        .collect();
    assert_eq!(actual[0], (1, expected_full.clone()));
    assert_eq!(actual[1], (2, expected_full[16..48].to_vec()));
}

#[test]
fn metal_vs_wgpu_mip_views_storage_textures_uint_and_float_parity() {
    let wgsl = "
@group(0) @binding(0) var src_mip0: texture_2d<f32>;
@group(0) @binding(1) var mask_u32: texture_2d<u32>;
@group(0) @binding(2) var dst_mip1: texture_storage_2d<rgba8unorm, write>;
@group(0) @binding(3) var dst_f16: texture_storage_2d<rgba16float, write>;
@group(0) @binding(4) var dst_r32: texture_storage_2d<r32float, write>;

@compute @workgroup_size(2, 2, 1)
fn downsample(@builtin(global_invocation_id) id: vec3u) {
    let base = vec2i(id.xy) * 2;
    let c0 = textureLoad(src_mip0, base + vec2i(0, 0), 0);
    let c1 = textureLoad(src_mip0, base + vec2i(1, 0), 0);
    let c2 = textureLoad(src_mip0, base + vec2i(0, 1), 0);
    let c3 = textureLoad(src_mip0, base + vec2i(1, 1), 0);
    let m = textureLoad(mask_u32, vec2i(id.xy), 0).x;
    let avg = (c0 + c1 + c2 + c3) * 0.25;
    let scale = f32(m) * 0.5;
    let out_c = clamp(avg * scale, vec4f(0.0), vec4f(1.0));
    textureStore(dst_mip1, vec2i(id.xy), out_c);
    textureStore(dst_f16, vec2i(id.xy), out_c * 2.0);
    textureStore(dst_r32, vec2i(id.xy), vec4f(out_c.x + out_c.y, 0.0, 0.0, 1.0));
}

@group(0) @binding(0) var mip1_in: texture_2d<f32>;
@group(0) @binding(1) var f16_in: texture_2d<f32>;
@group(0) @binding(2) var r32_in: texture_2d<f32>;
@group(0) @binding(3) var<storage, read_write> out_floats: array<f32>;

@compute @workgroup_size(2, 2, 1)
fn gather_out(@builtin(global_invocation_id) id: vec3u) {
    let idx = (id.y * 2u + id.x) * 4u;
    let a = textureLoad(mip1_in, vec2i(id.xy), 0);
    let b = textureLoad(f16_in, vec2i(id.xy), 0);
    let r = textureLoad(r32_in, vec2i(id.xy), 0).x;
    out_floats[idx + 0u] = a.x;
    out_floats[idx + 1u] = b.y;
    out_floats[idx + 2u] = r;
    out_floats[idx + 3u] = a.w;
}
";
    let mut fb = FrameBuilder::new();
    let src_range = fb.push_bytes(wgsl.as_bytes());
    let entry_down = fb.push_bytes(b"downsample");
    let entry_gather = fb.push_bytes(b"gather_out");

    // 4x4 RGBA8 mip 0
    let mut mip0_bytes = Vec::with_capacity(4 * 4 * 4);
    for y in 0..4u8 {
        for x in 0..4u8 {
            mip0_bytes.extend_from_slice(&[x * 64, y * 64, 128, 255]);
        }
    }
    let mip0_range = fb.push_bytes(&mip0_bytes);

    // 2x2 R32Uint mask
    let mask_bytes: Vec<u8> = [1u32, 2u32, 2u32, 1u32]
        .iter()
        .flat_map(|v| v.to_le_bytes())
        .collect();
    let mask_range = fb.push_bytes(&mask_bytes);

    let tex_chain = Handle::new(0, 1);
    let tex_mask = Handle::new(1, 1);
    let tex_f16 = Handle::new(2, 1);
    let tex_r32 = Handle::new(3, 1);
    let v_mip0 = Handle::new(0, 1);
    let v_mip1 = Handle::new(1, 1);
    let v_mask = Handle::new(2, 1);
    let v_f16 = Handle::new(3, 1);
    let v_r32 = Handle::new(4, 1);
    let out_buf = Handle::new(0, 1);
    let shader = Handle::new(0, 1);
    let bgl0 = Handle::new(0, 1);
    let bgl1 = Handle::new(1, 1);
    let bg0 = Handle::new(0, 1);
    let bg1 = Handle::new(1, 1);
    let pl0 = Handle::new(0, 1);
    let pl1 = Handle::new(1, 1);
    let cp0 = Handle::new(0, 1);
    let cp1 = Handle::new(1, 1);

    fb.commands.extend([
        Command::CreateMipTexture(
            tex_chain,
            TextureDesc {
                size: Size {
                    width: 4,
                    height: 4,
                },
                format: Format::Rgba8Unorm,
                usage: TextureUsage::TEXTURE_BINDING
                    | TextureUsage::STORAGE_BINDING
                    | TextureUsage::COPY_DST,
                samples: SampleCount::One,
                layers: 0,
            },
            2,
        ),
        Command::CreateTexture(
            tex_mask,
            TextureDesc {
                size: Size {
                    width: 2,
                    height: 2,
                },
                format: Format::R32Uint,
                usage: TextureUsage::TEXTURE_BINDING | TextureUsage::COPY_DST,
                samples: SampleCount::One,
                layers: 0,
            },
        ),
        Command::CreateTexture(
            tex_f16,
            TextureDesc {
                size: Size {
                    width: 2,
                    height: 2,
                },
                format: Format::Rgba16Float,
                usage: TextureUsage::TEXTURE_BINDING | TextureUsage::STORAGE_BINDING,
                samples: SampleCount::One,
                layers: 0,
            },
        ),
        Command::CreateTexture(
            tex_r32,
            TextureDesc {
                size: Size {
                    width: 2,
                    height: 2,
                },
                format: Format::R32Float,
                usage: TextureUsage::TEXTURE_BINDING | TextureUsage::STORAGE_BINDING,
                samples: SampleCount::One,
                layers: 0,
            },
        ),
        Command::WriteTextureMip(
            tex_chain,
            Rect {
                x: 0,
                y: 0,
                width: 4,
                height: 4,
            },
            mip0_range,
            16,
            0,
            0,
        ),
        Command::WriteTexture(
            tex_mask,
            Rect {
                x: 0,
                y: 0,
                width: 2,
                height: 2,
            },
            mask_range,
            8,
            0,
        ),
        Command::CreateTextureViewMip {
            handle: v_mip0,
            texture: tex_chain,
            base_mip: 0,
            mip_count: 1,
        },
        Command::CreateTextureViewMip {
            handle: v_mip1,
            texture: tex_chain,
            base_mip: 1,
            mip_count: 1,
        },
        Command::CreateTextureView(v_mask, tex_mask),
        Command::CreateTextureViewMip {
            handle: v_f16,
            texture: tex_f16,
            base_mip: 0,
            mip_count: 1,
        },
        Command::CreateTextureViewMip {
            handle: v_r32,
            texture: tex_r32,
            base_mip: 0,
            mip_count: 1,
        },
        Command::CreateBuffer(
            out_buf,
            BufferDesc {
                size: 64,
                usage: BufferUsage::STORAGE | BufferUsage::COPY_SRC,
            },
        ),
        Command::CreateShaderModule(shader, src_range, Capabilities(0)),
        Command::CreateBindGroupLayout(
            bgl0,
            vec![
                BindingLayout {
                    binding: 0,
                    visibility: Stages::Compute,
                    kind: BindingKind::TextureUnfilterable,
                },
                BindingLayout {
                    binding: 1,
                    visibility: Stages::Compute,
                    kind: BindingKind::TextureUint,
                },
                BindingLayout {
                    binding: 2,
                    visibility: Stages::Compute,
                    kind: BindingKind::StorageTextureWriteRgba8Unorm,
                },
                BindingLayout {
                    binding: 3,
                    visibility: Stages::Compute,
                    kind: BindingKind::StorageTextureWriteRgba16Float,
                },
                BindingLayout {
                    binding: 4,
                    visibility: Stages::Compute,
                    kind: BindingKind::StorageTextureWriteR32Float,
                },
            ],
        ),
        Command::CreateBindGroup(
            bg0,
            bgl0,
            vec![
                Binding {
                    binding: 0,
                    resource: BindingResource::Texture(v_mip0),
                },
                Binding {
                    binding: 1,
                    resource: BindingResource::Texture(v_mask),
                },
                Binding {
                    binding: 2,
                    resource: BindingResource::Texture(v_mip1),
                },
                Binding {
                    binding: 3,
                    resource: BindingResource::Texture(v_f16),
                },
                Binding {
                    binding: 4,
                    resource: BindingResource::Texture(v_r32),
                },
            ],
        ),
        Command::CreatePipelineLayout(pl0, vec![bgl0]),
        Command::CreateComputePipeline(
            cp0,
            ComputePipelineDesc {
                layout: pl0,
                shader,
                entry: entry_down,
            },
        ),
        Command::CreateBindGroupLayout(
            bgl1,
            vec![
                BindingLayout {
                    binding: 0,
                    visibility: Stages::Compute,
                    kind: BindingKind::TextureUnfilterable,
                },
                BindingLayout {
                    binding: 1,
                    visibility: Stages::Compute,
                    kind: BindingKind::TextureUnfilterable,
                },
                BindingLayout {
                    binding: 2,
                    visibility: Stages::Compute,
                    kind: BindingKind::TextureUnfilterable,
                },
                BindingLayout {
                    binding: 3,
                    visibility: Stages::Compute,
                    kind: BindingKind::StorageReadWrite,
                },
            ],
        ),
        Command::CreateBindGroup(
            bg1,
            bgl1,
            vec![
                Binding {
                    binding: 0,
                    resource: BindingResource::Texture(v_mip1),
                },
                Binding {
                    binding: 1,
                    resource: BindingResource::Texture(v_f16),
                },
                Binding {
                    binding: 2,
                    resource: BindingResource::Texture(v_r32),
                },
                Binding {
                    binding: 3,
                    resource: BindingResource::Buffer(out_buf, 0, 64),
                },
            ],
        ),
        Command::CreatePipelineLayout(pl1, vec![bgl1]),
        Command::CreateComputePipeline(
            cp1,
            ComputePipelineDesc {
                layout: pl1,
                shader,
                entry: entry_gather,
            },
        ),
        Command::BeginComputePass(ComputePassDesc {
            reads: vec![v_mip0, v_mask],
            writes: vec![v_mip1, v_f16, v_r32],
            pass: 20,
        }),
        Command::SetComputePipeline(cp0),
        Command::SetComputeBindGroup(0, bg0),
        Command::DispatchWorkgroups(1, 1, 1),
        Command::EndComputePass,
        Command::BeginComputePass(ComputePassDesc {
            reads: vec![v_mip1, v_f16, v_r32],
            writes: vec![],
            pass: 21,
        }),
        Command::SetComputePipeline(cp1),
        Command::SetComputeBindGroup(0, bg1),
        Command::DispatchWorkgroups(1, 1, 1),
        Command::EndComputePass,
        Command::ReadBuffer {
            buffer: out_buf,
            offset: 0,
            size: 64,
            into: 99,
        },
    ]);

    let (metal_replies, wgpu_replies) = run_metal_and_wgpu(&[fb.build()], Capabilities::default());
    let actual = buffer_readbacks(&metal_replies);
    let expected = buffer_readbacks(&wgpu_replies);
    assert_eq!(actual.len(), 1);
    assert_eq!(expected.len(), 1);
    assert_eq!(actual[0].0, 99);
    let a_f32: Vec<f32> = actual[0]
        .1
        .as_chunks::<4>()
        .0
        .iter()
        .map(|c| f32::from_le_bytes(*c))
        .collect();
    let e_f32: Vec<f32> = expected[0]
        .1
        .as_chunks::<4>()
        .0
        .iter()
        .map(|c| f32::from_le_bytes(*c))
        .collect();
    assert_eq!(a_f32.len(), 16);
    for (i, (a, e)) in a_f32.iter().zip(&e_f32).enumerate() {
        assert!(
            (a - e).abs() <= 1e-4,
            "float mismatch at {i}: metal={a} wgpu={e}"
        );
    }
    assert!(
        a_f32.iter().any(|&v| v > 0.1),
        "non-zero compute output expected: {a_f32:?}"
    );
}

#[test]
fn metal_compute_pass_emits_timestamp_queries_when_granted() {
    let supported = MetalDevice::supported_capabilities().expect("supported caps");
    if !supported.has(Capability::TimestampQueries) {
        return;
    }
    let wgsl = "
@group(0) @binding(0) var<storage, read_write> data: array<u32>;
@compute @workgroup_size(4, 1, 1)
fn main(@builtin(global_invocation_id) id: vec3u) {
    data[id.x] = id.x + 1u;
}";
    let mut fb = FrameBuilder::new();
    let src = fb.push_bytes(wgsl.as_bytes());
    let entry = fb.push_bytes(b"main");
    let buf = Handle::new(0, 1);
    let sh = Handle::new(0, 1);
    let bgl = Handle::new(0, 1);
    let bg = Handle::new(0, 1);
    let pl = Handle::new(0, 1);
    let cp = Handle::new(0, 1);
    fb.commands.extend([
        Command::CreateBuffer(
            buf,
            BufferDesc {
                size: 16,
                usage: BufferUsage::STORAGE | BufferUsage::COPY_SRC,
            },
        ),
        Command::CreateShaderModule(sh, src, Capabilities(0)),
        Command::CreateBindGroupLayout(
            bgl,
            vec![BindingLayout {
                binding: 0,
                visibility: Stages::Compute,
                kind: BindingKind::StorageReadWrite,
            }],
        ),
        Command::CreateBindGroup(
            bg,
            bgl,
            vec![Binding {
                binding: 0,
                resource: BindingResource::Buffer(buf, 0, 16),
            }],
        ),
        Command::CreatePipelineLayout(pl, vec![bgl]),
        Command::CreateComputePipeline(
            cp,
            ComputePipelineDesc {
                layout: pl,
                shader: sh,
                entry,
            },
        ),
        Command::BeginComputePass(ComputePassDesc {
            reads: vec![],
            writes: vec![],
            pass: 77,
        }),
        Command::SetComputePipeline(cp),
        Command::SetComputeBindGroup(0, bg),
        Command::DispatchWorkgroups(1, 1, 1),
        Command::EndComputePass,
    ]);
    let rec = rewrite_frames(
        &[fb.build()],
        exact_gpu_metal::target(),
        MetalMathMode::DefaultFast,
    )
    .unwrap();
    let mut metal = MetalDevice::new(Capabilities::TIMESTAMP_QUERIES).unwrap();
    metal.register_shaders(rec.metal_variants).unwrap();
    let replies = replay_all(&mut metal, &rec.frames);
    let pass_time = replies
        .iter()
        .find_map(|r| match r.body {
            ReplyBody::PassTime { pass: 77, nanos } => Some(nanos),
            _ => None,
        })
        .expect("compute PassTime reply");
    assert!(pass_time.is_some(), "expected measured compute nanos");
}

#[test]
fn seeded_metal_compute_preflight_refusals_and_zero_partial_mutation() {
    // 1. Oversized workgroup_size (64 * 32 * 1 = 2048 > 1024) refused in preflight.
    let huge_wgsl = "
@group(0) @binding(0) var<storage, read_write> data: array<u32>;
@compute @workgroup_size(64, 32, 1)
fn huge(@builtin(global_invocation_id) id: vec3u) {
    data[id.x] = 1u;
}";
    let ok_wgsl = "
@group(0) @binding(0) var<storage, read_write> data: array<u32>;
@compute @workgroup_size(4, 1, 1)
fn ok_main(@builtin(global_invocation_id) id: vec3u) {
    data[id.x] = 42u;
}";
    let huge_variant = exact_gpu_bake::bake_metal(
        huge_wgsl,
        &[],
        exact_gpu_metal::target(),
        MetalMathMode::DefaultFast,
    )
    .unwrap();
    let ok_variant = exact_gpu_bake::bake_metal(
        ok_wgsl,
        &[],
        exact_gpu_metal::target(),
        MetalMathMode::DefaultFast,
    )
    .unwrap();
    let huge_key = huge_variant.key;
    let ok_key = ok_variant.key;

    let mut metal = MetalDevice::new(Capabilities::default()).unwrap();
    metal
        .register_shaders(vec![huge_variant, ok_variant])
        .unwrap();

    // Frame 0: create a baseline buffer with known sentinel bytes [9, 8, 7, 6].
    let mut f0 = FrameBuilder::new();
    let sentinel = f0.push_bytes(&[9, 8, 7, 6]);
    let live_buf = Handle::new(0, 1);
    f0.commands.extend([
        Command::CreateBuffer(
            live_buf,
            BufferDesc {
                size: 16,
                usage: BufferUsage::STORAGE | BufferUsage::COPY_SRC | BufferUsage::COPY_DST,
            },
        ),
        Command::WriteBuffer {
            buffer: live_buf,
            offset: 0,
            bytes: sentinel,
        },
    ]);
    let _ = replay_all(&mut metal, &[f0.build()]);

    // Frame 1 (valid commands followed by oversized workgroup_size CreateComputePipeline):
    // must be refused with ZERO partial mutation (live_buf untouched, handle 1 not allocated).
    let mut f1 = FrameBuilder::new();
    let overwrite = f1.push_bytes(&[1, 1, 1, 1]);
    let huge_entry = f1.push_bytes(b"huge");
    let scratch_buf = Handle::new(1, 1);
    let bgl = Handle::new(0, 1);
    let pl = Handle::new(0, 1);
    let sh = Handle::new(0, 1);
    let cp = Handle::new(0, 1);
    f1.commands.extend([
        Command::CreateBuffer(
            scratch_buf,
            BufferDesc {
                size: 16,
                usage: BufferUsage::STORAGE,
            },
        ),
        Command::WriteBuffer {
            buffer: live_buf,
            offset: 0,
            bytes: overwrite,
        },
        Command::CreateBindGroupLayout(
            bgl,
            vec![BindingLayout {
                binding: 0,
                visibility: Stages::Compute,
                kind: BindingKind::StorageReadWrite,
            }],
        ),
        Command::CreatePipelineLayout(pl, vec![bgl]),
        Command::CreateBakedShaderModule(sh, huge_key, Capabilities(0)),
        Command::CreateComputePipeline(
            cp,
            ComputePipelineDesc {
                layout: pl,
                shader: sh,
                entry: huge_entry,
            },
        ),
    ]);
    metal.submit(SubmissionId(2), &f1.build());
    let replies = metal.poll();
    assert!(
        replies.iter().any(|r| matches!(
            &r.body,
            ReplyBody::Refused(refusal)
                if refusal.command_index == 5 && refusal.reason.contains("workgroup_size")
        )),
        "expected workgroup_size refusal at cmd 5, got {replies:?}"
    );

    // Frame 2: verify zero partial mutation — handle 1 (scratch_buf) can still be freshly created,
    // and live_buf still holds [9, 8, 7, 6] (overwrite in refused frame 1 never ran!).
    let mut f2 = FrameBuilder::new();
    let ok_entry = f2.push_bytes(b"ok_main");
    f2.commands.extend([
        Command::CreateBuffer(
            scratch_buf,
            BufferDesc {
                size: 16,
                usage: BufferUsage::STORAGE,
            },
        ),
        Command::CreateBakedShaderModule(sh, ok_key, Capabilities(0)),
        Command::CreateBindGroupLayout(
            bgl,
            vec![BindingLayout {
                binding: 0,
                visibility: Stages::Compute,
                kind: BindingKind::StorageReadWrite,
            }],
        ),
        Command::CreatePipelineLayout(pl, vec![bgl]),
        Command::CreateComputePipeline(
            cp,
            ComputePipelineDesc {
                layout: pl,
                shader: sh,
                entry: ok_entry,
            },
        ),
        Command::ReadBuffer {
            buffer: live_buf,
            offset: 0,
            size: 4,
            into: 55,
        },
    ]);
    let replies = replay_all(&mut metal, &[f2.build()]);
    let readbacks = buffer_readbacks(&replies);
    assert_eq!(readbacks, vec![(55, vec![9, 8, 7, 6])]);

    // Frame 3: ReadBuffer with unaligned offset refused cleanly.
    let f3 = Frame {
        commands: vec![Command::ReadBuffer {
            buffer: live_buf,
            offset: 2,
            size: 4,
            into: 56,
        }],
        bytes: vec![],
    };
    metal.submit(SubmissionId(4), &f3);
    let replies = metal.poll();
    assert!(
        replies
            .iter()
            .any(|r| matches!(&r.body, ReplyBody::Refused(refusal) if refusal.reason.contains("alignment"))),
        "expected ReadBuffer alignment refusal, got {replies:?}"
    );
}
