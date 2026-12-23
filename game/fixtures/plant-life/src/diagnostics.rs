//! Opt-in baked compute luminance histogram diagnostics for Plant Life (LLP 1232.002 D6).
//!
//! Strictly a render/diagnostics side-channel: never coupled to deterministic `Sim::tick`
//! or saved state, and omitted from `wasm32` deliveries (`P9`: 0 B when unconfigured).

use exact_game_render_core::Selection;
use exact_gpu_device::{
    Binding, BindingKind, BindingLayout, BindingResource, BufferDesc, BufferUsage, ByteRange,
    Capabilities, Command, ComputePassDesc, ComputePipelineDesc, Format, Frame, Handle, ReadbackId,
    Rect, SampleCount, ShaderKey, Size, Stages, TextureDesc, TextureUsage,
};

/// Number of luminance bins computed by [`HISTOGRAM_SHADER`].
pub const HISTOGRAM_BINS: usize = 16;

/// Baked-compatible luminance histogram compute shader (`@workgroup_size(8, 8, 1)`).
#[cfg(not(exact_baked_shaders))]
pub const HISTOGRAM_SHADER: &str = r#"
@group(0) @binding(0) var picture: texture_2d<f32>;
@group(0) @binding(1) var<storage, read_write> bins: array<atomic<u32>, 16>;

@compute @workgroup_size(8, 8, 1)
fn histogram_main(@builtin(global_invocation_id) gid: vec3u) {
    let dims = textureDimensions(picture, 0);
    if (gid.x >= dims.x || gid.y >= dims.y) {
        return;
    }
    let c = textureLoad(picture, vec2i(gid.xy), 0);
    let r = u32(round(c.r * 255.0));
    let g = u32(round(c.g * 255.0));
    let b = u32(round(c.b * 255.0));
    let luma8 = (r * 54u + g * 183u + b * 19u) >> 8u;
    let bin = min(luma8 >> 4u, 15u);
    atomicAdd(&bins[bin], 1u);
}
"#;

/// Canonical `EXGSKEY1` selection key for the opt-in compute histogram module.
pub fn histogram_selection() -> Selection {
    Selection {
        name: "plant-life.histogram".into(),
        words: vec![HISTOGRAM_BINS as u32],
    }
}

/// Builds a self-contained wire-v5 frame that uploads `rgba` (`width * height * 4` bytes),
/// creates a single-mip view, dispatches [`HISTOGRAM_SHADER`], and reads back the 16 `u32` bins.
///
/// When `baked_key` is `Some(key)`, emits `CreateBakedShaderModule` (for native baked executors);
/// otherwise emits `CreateShaderModule` with WGSL source (for reference `wgpu` execution).
pub fn histogram_frame(
    generation: u32,
    width: u32,
    height: u32,
    rgba: &[u8],
    baked_key: Option<ShaderKey>,
    pass_id: u32,
    readback_id: ReadbackId,
) -> Frame {
    assert_eq!(rgba.len(), (width * height * 4) as usize);
    let mut bytes = Vec::new();
    let mut push = |data: &[u8]| {
        let offset = bytes.len() as u32;
        bytes.extend_from_slice(data);
        ByteRange {
            offset,
            length: data.len() as u32,
        }
    };
    let pixels_range = push(rgba);
    let zeros_range = push(&[0u8; HISTOGRAM_BINS * 4]);
    let entry_range = push(b"histogram_main");

    let tex = Handle::new(1, generation);
    let view = Handle::new(2, generation);
    let buf = Handle::new(3, generation);
    let shader = Handle::new(4, generation);
    let bgl = Handle::new(5, generation);
    let bg = Handle::new(6, generation);
    let pl = Handle::new(7, generation);
    let pipe = Handle::new(8, generation);

    let shader_cmd = match baked_key {
        Some(key) => Command::CreateBakedShaderModule(shader, key, Capabilities::default()),
        None => {
            #[cfg(not(exact_baked_shaders))]
            {
                let src_range = push(HISTOGRAM_SHADER.as_bytes());
                Command::CreateShaderModule(shader, src_range, Capabilities::default())
            }
            #[cfg(exact_baked_shaders)]
            {
                panic!(
                    "plant-life diagnostics requires a baked ShaderKey under exact_baked_shaders"
                )
            }
        }
    };

    let commands = vec![
        Command::CreateTexture(
            tex,
            TextureDesc {
                size: Size { width, height },
                format: Format::Rgba8Unorm,
                usage: TextureUsage::COPY_DST | TextureUsage::TEXTURE_BINDING,
                samples: SampleCount::One,
                layers: 0,
            },
        ),
        Command::WriteTexture(
            tex,
            Rect {
                x: 0,
                y: 0,
                width,
                height,
            },
            pixels_range,
            width * 4,
            0,
        ),
        Command::CreateTextureViewMip {
            handle: view,
            texture: tex,
            base_mip: 0,
            mip_count: 1,
        },
        Command::CreateBuffer(
            buf,
            BufferDesc {
                size: (HISTOGRAM_BINS * 4) as u64,
                usage: BufferUsage::STORAGE | BufferUsage::COPY_SRC | BufferUsage::COPY_DST,
            },
        ),
        Command::WriteBuffer {
            buffer: buf,
            offset: 0,
            bytes: zeros_range,
        },
        shader_cmd,
        Command::CreateBindGroupLayout(
            bgl,
            vec![
                BindingLayout {
                    binding: 0,
                    visibility: Stages::Compute,
                    kind: BindingKind::TextureUnfilterable,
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
                    resource: BindingResource::Texture(view),
                },
                Binding {
                    binding: 1,
                    resource: BindingResource::Buffer(buf, 0, (HISTOGRAM_BINS * 4) as u64),
                },
            ],
        ),
        Command::CreatePipelineLayout(pl, vec![bgl]),
        Command::CreateComputePipeline(
            pipe,
            ComputePipelineDesc {
                layout: pl,
                shader,
                entry: entry_range,
            },
        ),
        Command::BeginComputePass(ComputePassDesc {
            reads: vec![view],
            writes: Vec::new(),
            pass: pass_id,
        }),
        Command::SetComputePipeline(pipe),
        Command::SetComputeBindGroup(0, bg),
        Command::DispatchWorkgroups(width.div_ceil(8), height.div_ceil(8), 1),
        Command::EndComputePass,
        Command::ReadBuffer {
            buffer: buf,
            offset: 0,
            size: (HISTOGRAM_BINS * 4) as u64,
            into: readback_id,
        },
    ];
    Frame { commands, bytes }
}

/// Decodes a 64-byte `ReplyBody::BufferReadback` payload into 16 luminance bin counts.
pub fn decode_histogram(bytes: &[u8]) -> Result<[u32; HISTOGRAM_BINS], String> {
    if bytes.len() != HISTOGRAM_BINS * 4 {
        return Err(format!(
            "histogram readback has {} bytes, expected {}",
            bytes.len(),
            HISTOGRAM_BINS * 4
        ));
    }
    let mut bins = [0u32; HISTOGRAM_BINS];
    for (dst, chunk) in bins.iter_mut().zip(bytes.as_chunks::<4>().0) {
        *dst = u32::from_le_bytes(*chunk);
    }
    Ok(bins)
}
