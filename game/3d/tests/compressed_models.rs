//! Block-compressed model texture pools (ASTC 4x4 / ASTC 8x8 / BC7) across
//! catalogue admission, bounded multi-step arrival, device rebuilds, and GPU validation.

use exact_game_3d::{ModelAssets, Solids};
use exact_game_asset::catalogue::{self, Entry};
use exact_game_asset::model::{self, Material, Part, NONE};
use exact_game_asset::model_picture::{self, Encoding};
use exact_game_asset::{Cells, Kind, Place, Refused, Sampling, Shelf};
use exact_game_core::data::{fnv1a, Hasher};
use exact_game_render_core::Renderer;
use exact_gpu_device::{validate, Capabilities, Command, Format, ResourceTable};

/// ASTC 2D LDR void-extent block decoding to solid opaque white.
const ASTC_WHITE_BLOCK: [u8; 16] = [
    0xFC, 0xFD, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF,
];

/// BC7 mode 6 solid opaque white (ep0 = ep1 = 255 RGBA, P0 = P1 = 1, zero indices).
const BC7_WHITE_BLOCK: [u8; 16] = [
    0xC0, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
];

fn encoded_picture(size: u32, srgb: bool, encoding: Encoding) -> Vec<u8> {
    let bytes = encoding.chain_bytes(size);
    let block = match encoding {
        Encoding::Bc7 => &BC7_WHITE_BLOCK,
        _ => &ASTC_WHITE_BLOCK,
    };
    let mut payload = Vec::with_capacity(bytes);
    for _ in 0..(bytes / 16) {
        payload.extend_from_slice(block);
    }
    model_picture::write_encoded(size, srgb, encoding, &payload).unwrap()
}

fn digest_of(bytes: &[u8]) -> u64 {
    let mut h = Hasher::new();
    h.bytes(bytes);
    h.finish()
}

fn unit_model(pic_handle: u64) -> Vec<u8> {
    let mut vertices = Vec::with_capacity(3 * model::VERTEX);
    for [x, y, z, u, v] in [
        [0.0f32, 0.0, 0.0, 0.0, 0.0],
        [1.0, 0.0, 0.0, 1.0, 0.0],
        [0.0, 1.0, 0.0, 0.0, 1.0],
    ] {
        for f in [x, y, z, 0.0, 0.0, 1.0] {
            vertices.extend_from_slice(&f.to_le_bytes());
        }
        // Packed tangent word at bytes 24..28, UV at bytes 28..36.
        vertices.extend_from_slice(&u32::MAX.to_le_bytes());
        vertices.extend_from_slice(&u.to_le_bytes());
        vertices.extend_from_slice(&v.to_le_bytes());
    }
    let part = Part {
        vertices: [0, 3],
        indices: [0, 3],
        material: 0,
        bounds: [[0.0, 0.0, 0.0], [1.0, 1.0, 0.0]],
    };
    let material = Material {
        base: [1.0, 1.0, 1.0, 1.0],
        emissive: [0.0; 3],
        metallic: 0.0,
        roughness: 0.5,
        cutoff: 0.0,
        flags: 0,
        normal_scale: 1.0,
        occlusion_strength: 1.0,
        pictures: [[0, 0], [NONE, 0], [NONE, 0], [NONE, 0], [NONE, 0]],
    };
    let node = model::Node {
        name: 0,
        parent: NONE,
        mesh: 0,
        matrix: [
            1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
        ],
    };
    model::write(
        &vertices,
        &[0, 1, 2],
        &[part],
        &[material],
        &[node],
        &[pic_handle],
    )
    .unwrap()
}

fn model_entry(handle: u64, group: u64, bytes: &[u8]) -> Entry {
    Entry {
        handle,
        digest: digest_of(bytes),
        group,
        bytes: bytes.len() as u32,
        kind: Kind::Model,
        place: Place::Unplaced,
        sampling: Sampling::Nearest,
        border: 0,
        keepers: 0,
        layer: 0,
        origin: [0, 0],
        size: [3, 3],
        cells: Cells::Grid([1, 1]),
    }
}

fn picture_entry(
    handle: u64,
    group: u64,
    bytes: &[u8],
    size: u32,
    srgb: bool,
    encoding: Encoding,
    layer: u32,
) -> Entry {
    Entry {
        handle,
        digest: digest_of(bytes),
        group,
        bytes: bytes.len() as u32,
        kind: Kind::ModelPicture,
        place: Place::Unplaced,
        sampling: Sampling::Linear,
        border: u32::from(srgb),
        keepers: encoding as u32,
        layer,
        origin: [0, 0],
        size: [size, size],
        cells: Cells::Grid([u32::BITS - size.leading_zeros(), 1]),
    }
}

#[test]
fn compressed_model_pools_arrive_split_and_rebuild_through_gpu_validator() {
    for (encoding, caps, expected_fmt, bound) in [
        (
            Encoding::Astc4x4,
            Capabilities::TEXTURE_COMPRESSION_ASTC,
            Format::Astc4x4UnormSrgb,
            1 << 20,
        ),
        (
            Encoding::Astc8x8,
            Capabilities::TEXTURE_COMPRESSION_ASTC,
            Format::Astc8x8UnormSrgb,
            48,
        ),
        (
            Encoding::Bc7,
            Capabilities::TEXTURE_COMPRESSION_BC,
            Format::Bc7RgbaUnormSrgb,
            48,
        ),
    ] {
        let group_id = fnv1a(b"g");
        let pic_handle = 1u64;
        let model_handle = 2u64;
        let pic = encoded_picture(256, true, encoding);
        let mdl = unit_model(pic_handle);
        let pic_entry = picture_entry(pic_handle, group_id, &pic, 256, true, encoding, 0);
        let mdl_entry = model_entry(model_handle, group_id, &mdl);
        let cat = catalogue::write(0, [0, 0], &[pic_entry, mdl_entry], &[]);

        let shelf = Shelf::default();
        let assets = ModelAssets::with_capabilities(shelf, &cat, caps)
            .expect("compressed catalogue admitted");

        let mut solids = Solids::new();
        solids.models(assets.clone());
        let mut renderer = Renderer::new(caps, 1, 1);
        renderer.add(solids);
        renderer.layer_bound(256);

        // Model arrival bound <= renderer.layer_bound (256 B) splits 512..1024 B compressed rows.
        let mut arrival = assets.group("g", 256).expect("group started");
        arrival.record(mdl_entry.digest, mdl).expect("model queued");
        arrival
            .record(pic_entry.digest, pic)
            .expect("compressed picture queued");

        let mut table = ResourceTable::new(1, caps);
        let mut saw_compressed_pool = false;
        let mut saw_rgba_unused = false;
        let mut seen_mips = 0u32;

        loop {
            let done = arrival.step(&mut renderer).expect("arrival step");
            let frame = renderer.upload();
            if !frame.commands.is_empty() {
                for cmd in &frame.commands {
                    match cmd {
                        Command::CreateMipTexture(_, desc, levels) => {
                            if desc.format == expected_fmt && desc.size.width == 256 && *levels == 9
                            {
                                saw_compressed_pool = true;
                            }
                        }
                        Command::CreateTexture(_, desc)
                            if desc.layers == 1
                                && desc.size.width == 1
                                && matches!(
                                    desc.format,
                                    Format::Rgba8Unorm | Format::Rgba8UnormSrgb
                                ) =>
                        {
                            saw_rgba_unused = true;
                        }
                        Command::WriteTexture(_, region, _, _, _) if region.width >= 4 => {
                            seen_mips |= 1 << 0;
                        }
                        Command::WriteTextureMip(_, _, _, _, _, mip) => {
                            seen_mips |= 1 << *mip;
                        }
                        _ => {}
                    }
                }
                let changes = validate(&frame, &table)
                    .expect("compressed upload frame must pass gpu/device validator");
                table.commit(changes);
            }
            if done && !renderer.writing() {
                break;
            }
        }

        assert!(
            saw_compressed_pool,
            "expected 256x256 {expected_fmt:?} mip pool"
        );
        assert!(
            saw_rgba_unused,
            "unused model pools should remain 1x1 uncompressed RGBA8"
        );
        assert_eq!(
            seen_mips,
            (1 << 9) - 1,
            "expected writes across all 9 mip levels (0..=8) for {encoding:?}, saw mask {seen_mips:#x}"
        );

        // Device rebuild with small layer_bound must emit valid block-aligned rewrite slices.
        renderer.layer_bound(bound);
        renderer.rebuild(2);
        let mut rebuilt = ResourceTable::new(2, caps);
        let mut rebuilt_mips = 0u32;
        while renderer.writing() {
            let frame = renderer.upload();
            if !frame.commands.is_empty() {
                for cmd in &frame.commands {
                    match cmd {
                        Command::WriteTexture(_, region, _, _, _) if region.width >= 4 => {
                            rebuilt_mips |= 1 << 0;
                        }
                        Command::WriteTextureMip(_, _, _, _, _, mip) => {
                            rebuilt_mips |= 1 << *mip;
                        }
                        _ => {}
                    }
                }
                let changes = validate(&frame, &rebuilt)
                    .expect("rebuilt compressed upload frame must pass gpu/device validator");
                rebuilt.commit(changes);
            }
        }
        assert_eq!(
            rebuilt_mips,
            (1 << 9) - 1,
            "expected rebuilt writes across all 9 mip levels for {encoding:?}, saw mask {rebuilt_mips:#x}"
        );
    }
}

/// A compressed picture's whole block rows go in one rectangle: with room for
/// the chain, one write a mip, and with room for two and a half rows of the
/// largest mip, rectangles of several whole rows and of part of a row, which
/// the validator admits.
#[test]
fn compressed_block_rows_are_written_together_through_gpu_validator() {
    for (encoding, caps) in [
        (Encoding::Astc4x4, Capabilities::TEXTURE_COMPRESSION_ASTC),
        (Encoding::Astc8x8, Capabilities::TEXTURE_COMPRESSION_ASTC),
        (Encoding::Bc7, Capabilities::TEXTURE_COMPRESSION_BC),
    ] {
        let bs = encoding.block_size();
        for bound in [1 << 20, 256 / bs * 16 * 5 / 2] {
            let group = fnv1a(b"g");
            let pic = encoded_picture(256, true, encoding);
            let mdl = unit_model(1);
            let pic_entry = picture_entry(1, group, &pic, 256, true, encoding, 0);
            let mdl_entry = model_entry(2, group, &mdl);
            let cat = catalogue::write(0, [0, 0], &[pic_entry, mdl_entry], &[]);
            let assets = ModelAssets::with_capabilities(Shelf::default(), &cat, caps).unwrap();
            let mut solids = Solids::new();
            solids.models(assets.clone());
            let mut renderer = Renderer::new(caps, 1, 1);
            renderer.add(solids);
            renderer.layer_bound(1 << 20);
            let mut arrival = assets.group("g", bound).unwrap();
            arrival.record(mdl_entry.digest, mdl).unwrap();
            arrival.record(pic_entry.digest, pic).unwrap();
            let mut table = ResourceTable::new(1, caps);
            let (mut pool, mut writes, mut rows, mut part) = (None, 0, false, false);
            loop {
                let done = arrival.step(&mut renderer).unwrap();
                let frame = renderer.upload();
                for cmd in &frame.commands {
                    match cmd {
                        Command::CreateMipTexture(t, desc, _) if desc.size.width == 256 => {
                            pool = Some(*t);
                        }
                        Command::WriteTexture(t, region, ..) if Some(*t) == pool => {
                            writes += 1;
                            rows |= region.height > bs;
                            part |= region.width < 256;
                        }
                        Command::WriteTextureMip(t, ..) if Some(*t) == pool => writes += 1,
                        _ => {}
                    }
                }
                if !frame.commands.is_empty() {
                    table.commit(validate(&frame, &table).expect("frame admitted"));
                }
                if done && !renderer.writing() {
                    break;
                }
            }
            let shapes = if bound == 1 << 20 {
                writes == 9
            } else {
                rows && part
            };
            assert!(
                shapes,
                "{encoding:?} at {bound}: {writes} writes, {rows} {part}"
            );
        }
    }
}

#[test]
fn seeded_mixed_pool_encodings_and_mismatched_arrival_are_refused() {
    let group_id = fnv1a(b"g");
    let astc = encoded_picture(256, true, Encoding::Astc4x4);
    let rgba =
        model_picture::write(256, true, &vec![255u8; Encoding::Rgba8.chain_bytes(256)]).unwrap();

    let e0 = picture_entry(1, group_id, &astc, 256, true, Encoding::Astc4x4, 0);
    let e1 = picture_entry(2, group_id, &rgba, 256, true, Encoding::Rgba8, 1);
    let mixed = catalogue::write(0, [0, 0], &[e0, e1], &[]);
    assert_eq!(
        ModelAssets::new(Shelf::default(), &mixed).err(),
        Some(Refused::Field)
    );

    let mdl = unit_model(1);
    let mdl_entry = model_entry(2, group_id, &mdl);
    let fake_entry = Entry {
        digest: digest_of(&rgba),
        ..e0
    };
    let cat = catalogue::write(0, [0, 0], &[fake_entry, mdl_entry], &[]);
    let assets = ModelAssets::with_capabilities(
        Shelf::default(),
        &cat,
        Capabilities::TEXTURE_COMPRESSION_ASTC,
    )
    .unwrap();
    let mut renderer = Renderer::new(Capabilities::TEXTURE_COMPRESSION_ASTC, 1, 1);
    let mut solids = Solids::new();
    solids.models(assets.clone());
    renderer.add(solids);
    let mut arrival = assets.group("g", 1024).unwrap();
    arrival.record(mdl_entry.digest, mdl).unwrap();
    assert_eq!(
        arrival.record(fake_entry.digest, rgba).err(),
        Some((Refused::Unlike, 1))
    );
}

#[test]
fn seeded_missing_capability_refusal_in_model_assets() {
    for (encoding, required, wrong) in [
        (
            Encoding::Astc4x4,
            Capabilities::TEXTURE_COMPRESSION_ASTC,
            Capabilities::TEXTURE_COMPRESSION_BC,
        ),
        (
            Encoding::Astc8x8,
            Capabilities::TEXTURE_COMPRESSION_ASTC,
            Capabilities::TEXTURE_COMPRESSION_BC,
        ),
        (
            Encoding::Bc7,
            Capabilities::TEXTURE_COMPRESSION_BC,
            Capabilities::TEXTURE_COMPRESSION_ASTC,
        ),
    ] {
        let group_id = fnv1a(b"g");
        let pic = encoded_picture(256, true, encoding);
        let entry = picture_entry(1, group_id, &pic, 256, true, encoding, 0);
        let cat = catalogue::write(0, [0, 0], &[entry], &[]);

        assert_eq!(
            ModelAssets::new(Shelf::default(), &cat).err(),
            Some(Refused::UnsupportedEncoding),
            "{encoding:?} must be refused under default capabilities"
        );
        assert_eq!(
            ModelAssets::with_capabilities(Shelf::default(), &cat, wrong).err(),
            Some(Refused::UnsupportedEncoding),
            "{encoding:?} must be refused under wrong compression capability"
        );
        assert!(
            ModelAssets::with_capabilities(Shelf::default(), &cat, required).is_ok(),
            "{encoding:?} must be admitted when required capability is granted"
        );

        // W1 seeded mutation: skipping capability verification breaks the refusal check.
        #[cfg(debug_assertions)]
        {
            let shelf = Shelf::default();
            shelf.seed(exact_game_asset::record::ReadSeed::CapabilitiesUnchecked);
            assert!(
                ModelAssets::with_capabilities(shelf, &cat, Capabilities::default()).is_ok(),
                "seeded CapabilitiesUnchecked must bypass capability refusal"
            );
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn primary_collision_fallback_admitted_by_model_assets_without_m_layer_panic() {
    use exact_game_asset::catalogue::Catalogue;
    use exact_game_asset::model_picture::EncodingSet;
    use exact_game_asset_bake::{bake, Inputs, Memo, Named, Seeds};

    let make_img = |a: u8, b: u8| {
        let mut px = vec![0u8; 256 * 256 * 4];
        for y in 0..256 {
            for x in 0..256 {
                let at = (y * 256 + x) * 4;
                let v = if x == 1 && y == 0 {
                    a
                } else if x == 1 && y == 1 {
                    b
                } else if (x % 4) < 2 {
                    0
                } else {
                    255
                };
                px[at..at + 4].copy_from_slice(&[v, v, v, 255]);
            }
        }
        crate::model_scene::encode::rgba_png(256, 256, &px)
    };
    let input = Inputs {
        root: "assets".into(),
        files: vec![
            (
                "a.glb".into(),
                crate::model_scene::files::textured("a.png", true),
            ),
            (
                "b.glb".into(),
                crate::model_scene::files::textured("b.png", true),
            ),
            ("a.png".into(), make_img(84, 85)),
            ("b.png".into(), make_img(85, 84)),
            (
                "manifest".into(),
                b"pictures astc4x4 astc8x8 rgba8\n".to_vec(),
            ),
        ],
        declared: vec![],
        named: vec![
            Named {
                path: "a.glb".into(),
                kind: Kind::Model,
                file: "scene".into(),
                line: 1,
            },
            Named {
                path: "b.glb".into(),
                kind: Kind::Model,
                file: "scene".into(),
                line: 2,
            },
        ],
        hz: 60,
    };
    let baked = bake(&input, &Memo::default(), Seeds::default()).unwrap();

    // Priority tie-breaking: Astc4x4 beats Astc8x8 when ASTC is granted.
    let astc_set = EncodingSet::RGBA8
        .with(Encoding::Astc4x4)
        .with(Encoding::Astc8x8);
    let proj_astc = Catalogue::select_encoding(&baked.catalogue, astc_set).unwrap();
    let cat_astc = Catalogue::read(&proj_astc).unwrap();
    for i in 0..cat_astc.len() {
        let e = cat_astc.entry(i).unwrap();
        if e.kind == Kind::ModelPicture {
            assert_eq!(e.keepers, Encoding::Astc4x4 as u32);
        }
    }
    assert!(ModelAssets::with_capabilities(
        Shelf::default(),
        &proj_astc,
        Capabilities::TEXTURE_COMPRESSION_ASTC
    )
    .is_ok());

    // Fallback projection to RGBA8 must NOT panic with M-layer despite colliding ASTC bytes.
    let proj_rgba = Catalogue::select_encoding(&baked.catalogue, EncodingSet::RGBA8).unwrap();
    assert!(
        ModelAssets::with_capabilities(Shelf::default(), &proj_rgba, Capabilities::default())
            .is_ok()
    );
}

#[cfg(not(target_arch = "wasm32"))]
mod live_gpu_sampling {
    use exact_game_asset::model_picture::{Encoding, Mips};
    use exact_game_asset_bake::{model_picture, Seeds};
    use exact_gpu_device::{
        AddressMode, Binding, BindingKind, BindingLayout, BindingResource, ByteRange, Capabilities,
        ColorAttachment, ColorLoad, ColorTarget, Command, Cull, Device, Filter, Format, Frame,
        FrontFace, Handle, PassDesc, PipelineDesc, PipelineLayout, Rect, ReplyBody, SampleCount,
        SamplerDesc, Scalar, ShaderKey, Size, Span, Stages, Store, SubmissionId, TextureDesc,
        TextureUsage, Topology,
    };
    use exact_gpu_wgpu::WgpuDevice;

    const SAMPLE_WGSL: &str = r#"
@group(0) @binding(0) var tex: texture_2d_array<f32>;
@group(0) @binding(1) var samp: sampler;

struct VsOut {
    @builtin(position) pos: vec4f,
    @location(0) uv: vec2f,
}

@vertex fn vs(@builtin(vertex_index) idx: u32) -> VsOut {
    var pos = array<vec2f, 3>(
        vec2f(-1.0, -1.0),
        vec2f(3.0, -1.0),
        vec2f(-1.0, 3.0),
    );
    var uv = array<vec2f, 3>(
        vec2f(0.0, 1.0),
        vec2f(2.0, 1.0),
        vec2f(0.0, -1.0),
    );
    return VsOut(vec4f(pos[idx], 0.0, 1.0), uv[idx]);
}

@fragment fn fs_mip0(in: VsOut) -> @location(0) vec4f {
    return textureSampleLevel(tex, samp, in.uv, 0, 0.0);
}

@fragment fn fs_mip8(in: VsOut) -> @location(0) vec4f {
    return textureSampleLevel(tex, samp, in.uv, 0, 8.0);
}
"#;

    fn texture_format(enc: Encoding, srgb: bool) -> Format {
        match (enc, srgb) {
            (Encoding::Rgba8, true) => Format::Rgba8UnormSrgb,
            (Encoding::Rgba8, false) => Format::Rgba8Unorm,
            (Encoding::Astc4x4, true) => Format::Astc4x4UnormSrgb,
            (Encoding::Astc4x4, false) => Format::Astc4x4Unorm,
            (Encoding::Astc8x8, true) => Format::Astc8x8UnormSrgb,
            (Encoding::Astc8x8, false) => Format::Astc8x8Unorm,
            (Encoding::Bc7, true) => Format::Bc7RgbaUnormSrgb,
            (Encoding::Bc7, false) => Format::Bc7RgbaUnorm,
        }
    }

    fn run_sample(
        dev: &mut dyn Device,
        baked_key: Option<ShaderKey>,
        record: &[u8],
        target_format: Format,
        mip8: bool,
    ) -> Vec<u8> {
        let gen = dev.generation();
        let mips = Mips::read(record).unwrap();
        let fmt = texture_format(mips.encoding, mips.srgb);
        let target_side = if mip8 { 4 } else { mips.size };
        let bs = mips.encoding.block_size();
        let bpb = mips.encoding.bytes_per_block();

        let mut bytes = Vec::new();
        let mut push_bytes = |slice: &[u8]| -> ByteRange {
            let offset = bytes.len() as u32;
            bytes.extend_from_slice(slice);
            ByteRange {
                offset,
                length: slice.len() as u32,
            }
        };

        let mut cmds = Vec::new();
        let h_tex = Handle::new(1, gen);
        let h_view = Handle::new(2, gen);
        let h_samp = Handle::new(3, gen);
        let h_bgl = Handle::new(4, gen);
        let h_bg = Handle::new(5, gen);
        let h_pl: Handle<PipelineLayout> = Handle::new(6, gen);
        let h_sh = Handle::new(7, gen);
        let h_pipe = Handle::new(8, gen);
        let h_rt = Handle::new(9, gen);
        let h_rt_view = Handle::new(10, gen);

        cmds.push(Command::CreateMipTexture(
            h_tex,
            TextureDesc {
                size: Size {
                    width: mips.size,
                    height: mips.size,
                },
                format: fmt,
                usage: TextureUsage::COPY_DST | TextureUsage::TEXTURE_BINDING,
                samples: SampleCount::One,
                layers: 1,
            },
            mips.levels(),
        ));
        for l in 0..mips.levels() {
            let (side, data) = mips.level(l).unwrap();
            let pitch = side.div_ceil(bs) * bpb;
            let range = push_bytes(data);
            let region = Rect {
                x: 0,
                y: 0,
                width: side,
                height: side,
            };
            if l == 0 {
                cmds.push(Command::WriteTexture(h_tex, region, range, pitch, 0));
            } else {
                cmds.push(Command::WriteTextureMip(h_tex, region, range, pitch, 0, l));
            }
        }
        cmds.push(Command::CreateTextureView(h_view, h_tex));
        cmds.push(Command::CreateSampler(
            h_samp,
            SamplerDesc {
                address: AddressMode::ClampToEdge,
                mag: Filter::Nearest,
                min: Filter::Nearest,
                mipmap: Filter::Nearest,
                compare: None,
            },
        ));
        cmds.push(Command::CreateBindGroupLayout(
            h_bgl,
            vec![
                BindingLayout {
                    binding: 0,
                    visibility: Stages::Fragment,
                    kind: BindingKind::TextureArray,
                },
                BindingLayout {
                    binding: 1,
                    visibility: Stages::Fragment,
                    kind: BindingKind::Sampler,
                },
            ],
        ));
        cmds.push(Command::CreateBindGroup(
            h_bg,
            h_bgl,
            vec![
                Binding {
                    binding: 0,
                    resource: BindingResource::Texture(h_view),
                },
                Binding {
                    binding: 1,
                    resource: BindingResource::Sampler(h_samp),
                },
            ],
        ));
        cmds.push(Command::CreatePipelineLayout(h_pl, vec![h_bgl]));
        if let Some(key) = baked_key {
            cmds.push(Command::CreateBakedShaderModule(
                h_sh,
                key,
                Capabilities::default(),
            ));
        } else {
            let src = push_bytes(SAMPLE_WGSL.as_bytes());
            cmds.push(Command::CreateShaderModule(
                h_sh,
                src,
                Capabilities::default(),
            ));
        }
        let vs_name = push_bytes(b"vs");
        let fs_name = push_bytes(if mip8 { b"fs_mip8" } else { b"fs_mip0" });
        cmds.push(Command::CreateRenderPipeline(
            h_pipe,
            PipelineDesc {
                layout: h_pl,
                shader: h_sh,
                vertex_entry: vs_name,
                fragment_entry: Some(fs_name),
                vertices: vec![],
                targets: vec![ColorTarget {
                    format: target_format,
                    blend: None,
                    write_mask: 0xF,
                }],
                depth: None,
                samples: SampleCount::One,
                topology: Topology::TriangleList,
                strip_index: None,
                cull: Cull::None,
                front: FrontFace::Ccw,
            },
        ));
        cmds.push(Command::CreateTexture(
            h_rt,
            TextureDesc {
                size: Size {
                    width: target_side,
                    height: target_side,
                },
                format: target_format,
                usage: TextureUsage::RENDER_ATTACHMENT | TextureUsage::COPY_SRC,
                samples: SampleCount::One,
                layers: 0,
            },
        ));
        cmds.push(Command::CreateTextureView(h_rt_view, h_rt));
        cmds.push(Command::BeginRenderPass(PassDesc {
            colors: vec![ColorAttachment {
                view: h_rt_view,
                resolve: None,
                load: ColorLoad::Clear([Scalar::new(0.0); 4]),
                store: Store::Store,
            }],
            depth: None,
            reads: vec![h_tex],
            pass: 0,
        }));
        cmds.push(Command::SetPipeline(h_pipe));
        cmds.push(Command::SetBindGroup(0, h_bg));
        cmds.push(Command::Draw(
            Span { start: 0, end: 3 },
            Span { start: 0, end: 1 },
        ));
        cmds.push(Command::EndRenderPass);
        cmds.push(Command::ReadTexture {
            texture: h_rt,
            into: 1,
        });

        let frame = Frame {
            commands: cmds,
            bytes,
        };
        dev.submit(SubmissionId(1), &frame);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        loop {
            for reply in dev.poll() {
                match reply.body {
                    ReplyBody::Readback { bytes, .. } => return bytes,
                    ReplyBody::Fault { reason, .. } => panic!("GPU fault: {reason}"),
                    ReplyBody::Refused(r) => panic!("GPU refused: {r:?}"),
                    _ => {}
                }
            }
            assert!(std::time::Instant::now() < deadline, "GPU readback timeout");
            std::thread::yield_now();
        }
    }

    fn rmse(a: &[u8], b: &[u8]) -> f64 {
        assert_eq!(a.len(), b.len());
        let sum: f64 = a
            .iter()
            .zip(b)
            .map(|(&x, &y)| {
                let d = f64::from(x) - f64::from(y);
                d * d
            })
            .sum();
        (sum / a.len() as f64).sqrt() / 255.0
    }

    fn fixtures() -> Vec<(&'static str, Vec<u8>, bool)> {
        let side = 256u32;
        let white = vec![255u8; (side * side * 4) as usize];
        let mut grad = Vec::with_capacity((side * side * 4) as usize);
        let mut cutout = Vec::with_capacity((side * side * 4) as usize);
        let mut normal = Vec::with_capacity((side * side * 4) as usize);
        for y in 0..side {
            for x in 0..side {
                grad.extend_from_slice(&[x as u8, y as u8, ((x + y) / 2) as u8, 255]);
                let dx = x as i32 - 128;
                let dy = y as i32 - 128;
                if dx * dx + dy * dy <= 90 * 90 {
                    cutout.extend_from_slice(&[
                        (60 + (x / 4)) as u8,
                        (140 + (y / 4)) as u8,
                        50,
                        255,
                    ]);
                } else {
                    cutout.extend_from_slice(&[60, 140, 50, 0]);
                }
                let nx = (128 + ((x as i32 % 32) - 16) * 3) as u8;
                let ny = (128 + ((y as i32 % 32) - 16) * 3) as u8;
                normal.extend_from_slice(&[nx, ny, 240, 255]);
            }
        }
        vec![
            ("white", white, true),
            ("gradient", grad, true),
            ("cutout", cutout, true),
            ("normal", normal, false),
        ]
    }

    fn verify_backend<F>(label: &str, mut open: F)
    where
        F: FnMut(Capabilities) -> Option<(Box<dyn Device>, Option<ShaderKey>)>,
    {
        let items = fixtures();
        let cases = [
            (
                Encoding::Astc4x4,
                Capabilities::TEXTURE_COMPRESSION_ASTC,
                14.0 / 255.0,
            ),
            (
                Encoding::Astc8x8,
                Capabilities::TEXTURE_COMPRESSION_ASTC,
                22.0 / 255.0,
            ),
            (
                Encoding::Bc7,
                Capabilities::TEXTURE_COMPRESSION_BC,
                10.0 / 255.0,
            ),
        ];

        for (enc, cap, bound) in cases {
            if open(cap).is_none() {
                eprintln!("{label}: capability {cap:?} unavailable; skipping {enc:?}");
                continue;
            }
            for (name, pixels, srgb) in &items {
                let png = crate::model_scene::encode::rgba_png(256, 256, pixels);
                let ref_rec =
                    model_picture::bake_encoded(&png, *srgb, Encoding::Rgba8, Seeds::default())
                        .unwrap();
                let enc_rec =
                    model_picture::bake_encoded(&png, *srgb, enc, Seeds::default()).unwrap();
                let ref_mips = Mips::read(&ref_rec).unwrap();
                let target_fmt = if *srgb {
                    Format::Rgba8UnormSrgb
                } else {
                    Format::Rgba8Unorm
                };

                let (mut dev0, key0) = open(cap).unwrap();
                let got_mip0 = run_sample(&mut *dev0, key0, &enc_rec, target_fmt, false);
                let err0 = rmse(&got_mip0, ref_mips.level(0).unwrap().1);
                eprintln!(
                    "{label} {enc:?} {name} (srgb={srgb}): mip0 RMSE = {:.5} (bound {:.5})",
                    err0, bound
                );
                if *name == "white" {
                    assert!(
                        got_mip0
                            .as_chunks::<4>()
                            .0
                            .iter()
                            .all(|p| *p == [255, 255, 255, 255]),
                        "{label} {enc:?} white mip0 deviated from solid opaque white"
                    );
                } else {
                    assert!(
                        err0 < bound,
                        "{label} {enc:?} {name} mip0 RMSE {err0:.5} >= {bound:.5}"
                    );
                }

                // Sample mip 8 (1×1 mip tail) and compare against reference 1×1 mip texel.
                let (mut dev8, key8) = open(cap).unwrap();
                let got_mip8 = run_sample(&mut *dev8, key8, &enc_rec, target_fmt, true);
                let ref_tail = ref_mips.level(8).unwrap().1;
                let max_diff = got_mip8[..4]
                    .iter()
                    .zip(ref_tail)
                    .map(|(&a, &b)| a.abs_diff(b))
                    .max()
                    .unwrap();
                assert!(
                    max_diff <= 3,
                    "{label} {enc:?} {name} 1x1 mip8 got {:?} vs ref {:?} (diff {max_diff})",
                    &got_mip8[..4],
                    ref_tail
                );
            }

            // Explicit sRGB vs linear hardware transfer check: sampling sRGB(128) into
            // linear Rgba8Unorm target decodes sRGB->linear (~55), while linear(128) stays ~128!
            let mid_png =
                crate::model_scene::encode::rgba_png(4, 4, &[128, 128, 128, 255].repeat(16));
            let srgb_rec =
                model_picture::bake_encoded(&mid_png, true, enc, Seeds::default()).unwrap();
            let lin_rec =
                model_picture::bake_encoded(&mid_png, false, enc, Seeds::default()).unwrap();
            let (mut dev_s, key_s) = open(cap).unwrap();
            let px_srgb = run_sample(&mut *dev_s, key_s, &srgb_rec, Format::Rgba8Unorm, true);
            let (mut dev_l, key_l) = open(cap).unwrap();
            let px_lin = run_sample(&mut *dev_l, key_l, &lin_rec, Format::Rgba8Unorm, true);
            assert!(
                (px_srgb[0] as i32 - 55).abs() <= 3,
                "{label} {enc:?} sRGB(128) into linear target should decode ~55, got {}",
                px_srgb[0]
            );
            assert!(
                (px_lin[0] as i32 - 128).abs() <= 2,
                "{label} {enc:?} linear(128) into linear target should stay ~128, got {}",
                px_lin[0]
            );
        }
    }

    #[test]
    fn live_gpu_sampling_verifies_astc4x4_astc8x8_and_bc7_on_wgpu_and_metal() {
        verify_backend("wgpu", |cap| {
            pollster::block_on(WgpuDevice::new(cap))
                .ok()
                .map(|d| (Box::new(d) as Box<dyn Device>, None))
        });

        #[cfg(target_os = "macos")]
        {
            use exact_gpu_bake::bake_metal;
            use exact_gpu_manifest::MetalMathMode;
            use exact_gpu_metal::MetalDevice;

            let baked = bake_metal(
                SAMPLE_WGSL,
                &[],
                exact_gpu_metal::target(),
                MetalMathMode::DefaultFast,
            )
            .expect("bake Metal sampling shader");
            let key = baked.key;
            verify_backend("metal", |cap| {
                let mut dev = MetalDevice::new(cap).ok()?;
                dev.register_shaders(vec![baked.clone()])
                    .expect("register Metal shader");
                Some((Box::new(dev) as Box<dyn Device>, Some(key)))
            });
        }
    }
}
