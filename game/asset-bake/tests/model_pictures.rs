#[path = "common/encode.rs"]
mod encode;
mod models;

use exact_game_asset::catalogue::Catalogue;
use exact_game_asset::model_picture::{Encoding, EncodingSet, Mips};
use exact_game_asset::Kind;
use exact_game_asset_bake::{bake, compress, model_picture, Inputs, Memo, Named, Seeds};

/// ASTC 2D LDR void-extent solid white (`game/3d/src/models.rs::white_block`).
const ASTC_WHITE: [u8; 16] = [
    0xFC, 0xFD, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF,
];
/// BC7 Mode 6 solid opaque white (`game/3d/src/models.rs::white_block`).
const BC7_WHITE: [u8; 16] = [
    0xC0, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
];

/// Independent pure-Rust Khronos ASTC 2D LDR block decoder (void-extent +
/// 1-partition CEM 12 4×4 2-bit weight grid, exact Khronos bilinear weight infill).
fn decode_astc_block(block: &[u8; 16], bw: usize, bh: usize, srgb: bool) -> Vec<[u8; 4]> {
    let bits = u128::from_le_bytes(*block);
    // Check 2D LDR void-extent block (bits 0..=8 = 0x1FC, bit 9 D = 0, bits 10..=11 = 11).
    if (bits & 0xFFF) == 0xDFC {
        // Verify constant-colour no-extent sentinel (all 1s in bits 12..64).
        assert_eq!((bits >> 12) & ((1u128 << 52) - 1), (1u128 << 52) - 1);
        let ch = |shift: u32| -> u8 {
            let v16 = ((bits >> shift) & 0xFFFF) as u32;
            if srgb {
                (v16 >> 8) as u8
            } else {
                ((v16 * 255 + 32767) / 65535) as u8
            }
        };
        let rgba = [ch(64), ch(80), ch(96), ch(112)];
        return vec![rgba; bw * bh];
    }

    let mode = (bits & 0x7FF) as u32;
    let dual = (mode >> 10) & 1;
    let high_prec = (mode >> 9) & 1;
    assert_eq!(dual, 0, "expected single-plane ASTC block");
    assert_eq!(high_prec, 0, "expected low-precision ASTC weight range");
    assert_ne!(mode & 0x3, 0, "expected non-reserved block mode row");
    assert_eq!((mode >> 2) & 0x3, 0, "expected row 1 (w=B+4, h=A+2)");
    let r_val = ((mode & 0x3) << 1) | ((mode >> 4) & 1);
    assert_eq!(r_val, 4, "expected 2-bit weights (R=4)");
    let gw = (((mode >> 7) & 0x3) + 4) as usize;
    let gh = (((mode >> 5) & 0x3) + 2) as usize;
    assert_eq!((gw, gh), (4, 4));
    let weight_bits = gw * gh * 2;
    assert!(weight_bits <= 96, "ASTC weight bit cap exceeded");

    let part_count = ((bits >> 11) & 0x3) + 1;
    assert_eq!(part_count, 1, "expected 1-partition ASTC block");
    let cem = ((bits >> 13) & 0xF) as u32;
    assert_eq!(cem, 12, "expected CEM 12 (LDR RGBA Direct)");

    let color_bits = 128 - 17 - weight_bits;
    assert!(color_bits >= 64, "expected 8-bit endpoint ISE range");
    let ep: [u32; 8] = std::array::from_fn(|k| ((bits >> (17 + k * 8)) & 0xFF) as u32);
    let s0 = ep[0] + ep[2] + ep[4];
    let s1 = ep[1] + ep[3] + ep[5];
    let (e0, e1) = if s1 >= s0 {
        ([ep[0], ep[2], ep[4], ep[6]], [ep[1], ep[3], ep[5], ep[7]])
    } else {
        // Blue-contraction branch from Khronos ASTC spec §23.11.12.
        let bc = |r, g, b, a| [(r + b) >> 1, (g + b) >> 1, b, a];
        (
            bc(ep[1], ep[3], ep[5], ep[7]),
            bc(ep[0], ep[2], ep[4], ep[6]),
        )
    };

    // Read bit-reversed weight stream from bit 127 downwards.
    let rev = bits.reverse_bits();
    let unquant_2bit = |q: u32| -> u32 {
        let u = (q << 4) | (q << 2) | q;
        if u > 32 {
            u + 1
        } else {
            u
        }
    };
    let mut grid = [0u32; 16];
    for (i, slot) in grid.iter_mut().enumerate() {
        *slot = unquant_2bit(((rev >> (2 * i)) & 0x3) as u32);
    }

    let ds = (1024 + bw / 2) / (bw - 1);
    let dt = (1024 + bh / 2) / (bh - 1);
    let mut out = vec![[0u8; 4]; bw * bh];
    for t in 0..bh {
        for s in 0..bw {
            let eff_w = if bw == gw && bh == gh {
                grid[t * gw + s]
            } else {
                let gs = (ds * s * (gw - 1) + 32) >> 6;
                let gt = (dt * t * (gh - 1) + 32) >> 6;
                let js = gs >> 4;
                let jt = gt >> 4;
                let fs = gs & 0xF;
                let ft = gt & 0xF;
                let w11 = ((fs * ft + 8) >> 4) as u32;
                let w10 = ft as u32 - w11;
                let w01 = fs as u32 - w11;
                let w00 = 16 + w11 - fs as u32 - ft as u32;
                let js1 = (js + 1).min(gw - 1);
                let jt1 = (jt + 1).min(gh - 1);
                let p00 = grid[jt * gw + js];
                let p01 = grid[jt * gw + js1];
                let p10 = grid[jt1 * gw + js];
                let p11 = grid[jt1 * gw + js1];
                (p00 * w00 + p01 * w01 + p10 * w10 + p11 * w11 + 8) >> 4
            };
            let mut px = [0u8; 4];
            for c in 0..4 {
                if srgb && c < 3 {
                    let c0 = (e0[c] << 8) | 0x80;
                    let c1 = (e1[c] << 8) | 0x80;
                    let v = (c0 * (64 - eff_w) + c1 * eff_w + 32) >> 6;
                    px[c] = (v >> 8) as u8;
                } else {
                    let c0 = (e0[c] << 8) | e0[c];
                    let c1 = (e1[c] << 8) | e1[c];
                    let v = (c0 * (64 - eff_w) + c1 * eff_w + 32) >> 6;
                    px[c] = ((v * 255 + 32767) / 65535) as u8;
                }
            }
            out[t * bw + s] = px;
        }
    }
    out
}

/// Independent pure-Rust Khronos BC7 Mode 6 block decoder.
fn decode_bc7_mode6_block(block: &[u8; 16]) -> [[u8; 4]; 16] {
    const W4: [u32; 16] = [0, 4, 9, 13, 17, 21, 26, 30, 34, 38, 43, 47, 51, 55, 60, 64];
    let bits = u128::from_le_bytes(*block);
    assert_eq!(bits & 0x7F, 0x40, "expected BC7 Mode 6 header (0b1000000)");
    let ep7: [u32; 8] = std::array::from_fn(|k| ((bits >> (7 + k * 7)) & 0x7F) as u32);
    let p0 = ((bits >> 63) & 1) as u32;
    let p1 = ((bits >> 64) & 1) as u32;
    let e0 = [
        (ep7[0] << 1) | p0,
        (ep7[2] << 1) | p0,
        (ep7[4] << 1) | p0,
        (ep7[6] << 1) | p0,
    ];
    let e1 = [
        (ep7[1] << 1) | p1,
        (ep7[3] << 1) | p1,
        (ep7[5] << 1) | p1,
        (ep7[7] << 1) | p1,
    ];
    let mut out = [[0u8; 4]; 16];
    for (i, pixel) in out.iter_mut().enumerate() {
        let idx = if i == 0 {
            ((bits >> 65) & 0x7) as usize
        } else {
            ((bits >> (68 + (i - 1) * 4)) & 0xF) as usize
        };
        let w = W4[idx];
        for c in 0..4 {
            pixel[c] = (((64 - w) * e0[c] + w * e1[c] + 32) >> 6) as u8;
        }
    }
    out
}

fn decode_mip_level(bytes: &[u8], side: u32, encoding: Encoding, srgb: bool) -> Vec<u8> {
    if encoding == Encoding::Rgba8 {
        return bytes.to_vec();
    }
    let bs = encoding.block_size() as usize;
    let blocks = (side as usize).div_ceil(bs);
    let mut out = vec![0u8; (side * side * 4) as usize];
    for by in 0..blocks {
        for bx in 0..blocks {
            let at = (by * blocks + bx) * 16;
            let block: [u8; 16] = bytes[at..at + 16].try_into().unwrap();
            let decoded: Vec<[u8; 4]> = match encoding {
                Encoding::Astc4x4 => decode_astc_block(&block, 4, 4, srgb),
                Encoding::Astc8x8 => decode_astc_block(&block, 8, 8, srgb),
                Encoding::Bc7 => decode_bc7_mode6_block(&block).to_vec(),
                Encoding::Rgba8 => unreachable!(),
            };
            for ly in 0..bs {
                let py = by * bs + ly;
                if py >= side as usize {
                    continue;
                }
                for lx in 0..bs {
                    let px = bx * bs + lx;
                    if px >= side as usize {
                        continue;
                    }
                    let dst = (py * side as usize + px) * 4;
                    out[dst..dst + 4].copy_from_slice(&decoded[ly * bs + lx]);
                }
            }
        }
    }
    out
}

fn rmse_rgba(a: &[u8], b: &[u8]) -> f64 {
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

#[test]
fn a_constant_picture_keeps_its_colour_through_every_mip() {
    let png = encode::rgba_png(2, 2, &[40, 80, 120, 200].repeat(4));
    let bytes = model_picture::bake(&png, true, Seeds::default()).expect("picture mips bake");
    let mips = Mips::read(&bytes).unwrap();
    assert_eq!(mips.size, 256);
    assert!(mips.srgb);
    assert_eq!(bytes.len(), 16 + 349524);
    assert_eq!(mips.levels(), 9);
    for mip in 0..mips.levels() {
        let (size, bytes) = mips.level(mip).unwrap();
        assert_eq!(size, 256 >> mip);
        assert!(bytes
            .as_chunks::<4>()
            .0
            .iter()
            .all(|p| *p == [40, 80, 120, 200]));
    }
    assert!(mips.level(9).is_none());
}

#[test]
fn solid_white_matches_white_block_byte_for_byte_across_all_mips() {
    let png = encode::rgba_png(4, 4, &[255, 255, 255, 255].repeat(16));
    for (enc, expected) in [
        (Encoding::Astc4x4, &ASTC_WHITE),
        (Encoding::Astc8x8, &ASTC_WHITE),
        (Encoding::Bc7, &BC7_WHITE),
    ] {
        for srgb in [false, true] {
            let record =
                model_picture::bake_encoded(&png, srgb, enc, Seeds::default()).expect("bake white");
            let mips = Mips::read(&record).unwrap();
            assert_eq!(mips.encoding, enc);
            assert_eq!(mips.size, 256);
            assert_eq!(mips.levels(), 9);
            for l in 0..mips.levels() {
                let (side, level) = mips.level(l).unwrap();
                assert_eq!(level.len(), enc.level_bytes(side));
                for block in level.as_chunks::<16>().0 {
                    assert_eq!(
                        block, expected,
                        "{enc:?} srgb={srgb} mip {l} ({side}x{side}) differed from white_block"
                    );
                }
            }
        }
    }
}

#[test]
fn independent_software_decode_and_determinism_meet_rmse_bounds() {
    let side = 256u32;
    // Fixture 1: smooth sRGB gradient
    let mut grad = Vec::with_capacity((side * side * 4) as usize);
    for y in 0..side {
        for x in 0..side {
            grad.extend_from_slice(&[x as u8, y as u8, ((x + y) / 2) as u8, 255]);
        }
    }
    // Fixture 2: alpha cutout leaf shape (sRGB)
    let mut cutout = Vec::with_capacity((side * side * 4) as usize);
    for y in 0..side {
        for x in 0..side {
            let dx = x as i32 - 128;
            let dy = y as i32 - 128;
            let inside = dx * dx + dy * dy <= 90 * 90;
            if inside {
                cutout.extend_from_slice(&[(60 + (x / 4)) as u8, (140 + (y / 4)) as u8, 50, 255]);
            } else {
                cutout.extend_from_slice(&[60, 140, 50, 0]);
            }
        }
    }
    // Fixture 3: linear tangent-space normal/roughness pattern
    let mut normal = Vec::with_capacity((side * side * 4) as usize);
    for y in 0..side {
        for x in 0..side {
            let nx = (128 + ((x as i32 % 32) - 16) * 3) as u8;
            let ny = (128 + ((y as i32 % 32) - 16) * 3) as u8;
            normal.extend_from_slice(&[nx, ny, 240, 255]);
        }
    }

    for (name, pixels, srgb) in [
        ("gradient", grad, true),
        ("cutout", cutout, true),
        ("normal", normal, false),
    ] {
        let png = encode::rgba_png(side, side, &pixels);
        let ref_rec = model_picture::bake_encoded(&png, srgb, Encoding::Rgba8, Seeds::default())
            .expect("rgba8");
        let ref_mips = Mips::read(&ref_rec).unwrap();

        // Direct quantized RGBA chain determinism check
        let ref_chain = &ref_rec[16..];
        for (enc, bound) in [
            (Encoding::Bc7, 10.0 / 255.0),
            (Encoding::Astc4x4, 14.0 / 255.0),
            (Encoding::Astc8x8, 22.0 / 255.0),
        ] {
            let a = compress::encode_chain(ref_chain, side, srgb, enc).unwrap();
            let b = compress::encode_chain(ref_chain, side, srgb, enc).unwrap();
            assert_eq!(a, b, "quantized chain encoding must be bit-identical");

            let baked1 = model_picture::bake_encoded(&png, srgb, enc, Seeds::default()).unwrap();
            let baked2 = model_picture::bake_encoded(&png, srgb, enc, Seeds::default()).unwrap();
            assert_eq!(baked1, baked2, "PNG bake must be bit-identical");
            assert_eq!(baked1, a);

            let mips = Mips::read(&baked1).unwrap();
            assert_eq!(mips.levels(), 9);
            for l in 0..mips.levels() {
                let (lvl_side, enc_bytes) = mips.level(l).unwrap();
                let (_, ref_bytes) = ref_mips.level(l).unwrap();
                let decoded = decode_mip_level(enc_bytes, lvl_side, enc, srgb);
                let err = rmse_rgba(&decoded, ref_bytes);
                if l == 0 {
                    assert!(
                        err < bound,
                        "{name} {enc:?} mip 0 RMSE {:.5} >= bound {:.5}",
                        err,
                        bound
                    );
                } else if lvl_side == 1 {
                    assert!(
                        err <= 2.0 / 255.0,
                        "{name} {enc:?} 1x1 mip tail RMSE {:.5} > 2/255",
                        err
                    );
                }
            }
        }
    }
}

#[test]
fn memo_key_invalidates_when_encoding_changes() {
    let png = encode::rgba_png(4, 4, &[90, 140, 200, 255].repeat(16));
    let mut input = Inputs {
        root: "assets".into(),
        files: vec![
            ("m.glb".into(), models::textured("paint.png", true)),
            ("paint.png".into(), png),
            ("manifest".into(), b"pictures astc4x4\n".to_vec()),
        ],
        declared: vec![],
        named: vec![Named {
            path: "m.glb".into(),
            kind: Kind::Model,
            file: "scene".into(),
            line: 1,
        }],
        hz: 60,
    };
    let first = bake(&input, &Memo::default(), Seeds::default()).unwrap();
    let cat1 = Catalogue::read(&first.catalogue).unwrap();
    let pic1 = (0..cat1.len())
        .filter_map(|i| cat1.entry(i))
        .find(|e| e.kind == Kind::ModelPicture)
        .unwrap();
    assert_eq!(pic1.keepers, Encoding::Astc4x4 as u32);
    assert_eq!(first.work.decoded, 2);

    let warm = bake(&input, &first.memo, Seeds::default()).unwrap();
    assert_eq!(warm.work.decoded, 0);
    assert_eq!(warm.catalogue, first.catalogue);

    // Switch encoding from astc4x4 to bc7 reusing memo -> picture must re-bake!
    input.files[2].1 = b"pictures bc7\n".to_vec();
    let switched = bake(&input, &first.memo, Seeds::default()).unwrap();
    assert_eq!(
        switched.work.decoded, 1,
        "model stays cached; picture re-bakes"
    );
    let cat2 = Catalogue::read(&switched.catalogue).unwrap();
    let pic2 = (0..cat2.len())
        .filter_map(|i| cat2.entry(i))
        .find(|e| e.kind == Kind::ModelPicture)
        .unwrap();
    assert_eq!(pic2.keepers, Encoding::Bc7 as u32);
    assert_ne!(pic2.digest, pic1.digest);
}

#[test]
fn primary_collision_fallback_keeps_distinct_layers_so_m_layer_holds() {
    // Two distinct 256×256 images whose ASTC 4×4 encodings collide byte-for-byte
    // across all 9 mip levels while their RGBA8 encodings differ: swapping 84 and 85
    // inside the same 2×2 texel quad preserves every downsampled mip and every ASTC
    // 4×4 block (both values quantize to weight 1 with the exact same multiset).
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
        encode::rgba_png(256, 256, &px)
    };
    let png_a = make_img(84, 85);
    let png_b = make_img(85, 84);
    let astc_a =
        model_picture::bake_encoded(&png_a, true, Encoding::Astc4x4, Seeds::default()).unwrap();
    let astc_b =
        model_picture::bake_encoded(&png_b, true, Encoding::Astc4x4, Seeds::default()).unwrap();
    let rgba_a =
        model_picture::bake_encoded(&png_a, true, Encoding::Rgba8, Seeds::default()).unwrap();
    let rgba_b =
        model_picture::bake_encoded(&png_b, true, Encoding::Rgba8, Seeds::default()).unwrap();
    assert_eq!(
        astc_a, astc_b,
        "fixture must collide in primary ASTC 4x4 bytes"
    );
    assert_ne!(
        rgba_a, rgba_b,
        "fixture must differ in RGBA8 fallback bytes"
    );

    let input = Inputs {
        root: "assets".into(),
        files: vec![
            ("a.glb".into(), models::textured("a.png", true)),
            ("b.glb".into(), models::textured("b.png", true)),
            ("a.png".into(), png_a),
            ("b.png".into(), png_b),
            ("manifest".into(), b"pictures astc4x4 rgba8\n".to_vec()),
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

    // Project to ASTC 4×4 and to RGBA8 fallback.
    let proj_astc = Catalogue::select_encoding(&baked.catalogue, EncodingSet::ALL).unwrap();
    let proj_rgba = Catalogue::select_encoding(&baked.catalogue, EncodingSet::RGBA8).unwrap();
    let c_astc = Catalogue::read(&proj_astc).unwrap();
    let c_rgba = Catalogue::read(&proj_rgba).unwrap();

    let ha = exact_game_core::data::fnv1a(b"a.png#colour");
    let hb = exact_game_core::data::fnv1a(b"b.png#colour");
    let ea_astc = c_astc.find(ha).unwrap();
    let eb_astc = c_astc.find(hb).unwrap();
    let ea_rgba = c_rgba.find(ha).unwrap();
    let eb_rgba = c_rgba.find(hb).unwrap();

    assert_eq!(
        ea_astc.digest, eb_astc.digest,
        "primary ASTC digests collide"
    );
    assert_ne!(ea_rgba.digest, eb_rgba.digest, "RGBA8 digests differ");
    assert_ne!(
        ea_rgba.layer, eb_rgba.layer,
        "joint variant dedup must assign distinct layers so RGBA8 fallback never violates M-layer"
    );
    assert_eq!(ea_astc.layer, ea_rgba.layer);
    assert_eq!(eb_astc.layer, eb_rgba.layer);
}

fn build_ktx2(
    vk_format: u32,
    width: u32,
    height: u32,
    levels: u32,
    supercompression: u32,
    orientation: Option<&[u8]>,
    mip_payloads: &[Vec<u8>],
) -> Vec<u8> {
    let mut kvd = Vec::new();
    if let Some(orient) = orientation {
        let mut entry = Vec::new();
        entry.extend_from_slice(b"KTXorientation\0");
        entry.extend_from_slice(orient);
        kvd.extend_from_slice(&(entry.len() as u32).to_le_bytes());
        kvd.extend_from_slice(&entry);
        while kvd.len() % 4 != 0 {
            kvd.push(0);
        }
    }
    let level_index_end = 80 + levels as usize * 24;
    let kvd_off = if kvd.is_empty() { 0 } else { level_index_end };
    let mut data_off = level_index_end + kvd.len();
    let mut index = Vec::new();
    for payload in mip_payloads {
        index.extend_from_slice(&(data_off as u64).to_le_bytes());
        index.extend_from_slice(&(payload.len() as u64).to_le_bytes());
        index.extend_from_slice(&(payload.len() as u64).to_le_bytes());
        data_off += payload.len();
    }

    let mut out = Vec::new();
    out.extend_from_slice(&compress::KTX2_MAGIC);
    for word in [
        vk_format,
        1u32, // typeSize
        width,
        height,
        0, // depth
        0, // layers
        1, // faces
        levels,
        supercompression,
        0, // dfdByteOffset
        0, // dfdByteLength
        kvd_off as u32,
        kvd.len() as u32,
    ] {
        out.extend_from_slice(&word.to_le_bytes());
    }
    out.extend_from_slice(&0u64.to_le_bytes()); // sgdByteOffset
    out.extend_from_slice(&0u64.to_le_bytes()); // sgdByteLength
    out.extend_from_slice(&index);
    out.extend_from_slice(&kvd);
    for payload in mip_payloads {
        out.extend_from_slice(payload);
    }
    out
}

#[test]
fn bounded_ktx2_ingestion_accepts_valid_and_refuses_hostile() {
    let png = encode::rgba_png(4, 4, &[255, 255, 255, 255].repeat(16));
    for (enc, srgb, vk) in [
        (Encoding::Bc7, false, 145u32),
        (Encoding::Bc7, true, 146u32),
        (Encoding::Astc4x4, false, 157u32),
        (Encoding::Astc4x4, true, 158u32),
        (Encoding::Astc8x8, false, 171u32),
        (Encoding::Astc8x8, true, 172u32),
    ] {
        let exar = model_picture::bake_encoded(&png, srgb, enc, Seeds::default()).unwrap();
        let mips = Mips::read(&exar).unwrap();
        let level_vecs: Vec<Vec<u8>> = (0..mips.levels())
            .map(|l| mips.level(l).unwrap().1.to_vec())
            .collect();

        // Valid top-left KTX2 (`KTXorientation = "rd\0"`) matches EXAR byte-for-byte.
        let valid = build_ktx2(vk, 256, 256, 9, 0, Some(b"rd\0"), &level_vecs);
        let ingested = model_picture::bake_ktx2(&valid, srgb).unwrap();
        assert_eq!(ingested, exar);

        // Wrong sRGB/linear expectation refused fail-closed.
        assert!(model_picture::bake_ktx2(&valid, !srgb).is_err());

        // Supercompression != 0 refused.
        let zstd = build_ktx2(vk, 256, 256, 9, 2, Some(b"rd\0"), &level_vecs);
        assert!(model_picture::bake_ktx2(&zstd, srgb).is_err());

        // Bottom-left orientation (`ru`) refused.
        let bottom_left = build_ktx2(vk, 256, 256, 9, 0, Some(b"ru\0"), &level_vecs);
        assert!(model_picture::bake_ktx2(&bottom_left, srgb).is_err());

        // Incomplete mip chain refused.
        let short_mips = build_ktx2(vk, 256, 256, 1, 0, Some(b"rd\0"), &level_vecs[..1]);
        assert!(model_picture::bake_ktx2(&short_mips, srgb).is_err());
    }

    // Unsupported VkFormat (RGBA8 = 37, ETC2 = 147) and non-class size (128) refused.
    let dummy = vec![vec![0u8; 16]; 9];
    assert!(model_picture::bake_ktx2(&build_ktx2(37, 256, 256, 9, 0, None, &dummy), true).is_err());
    assert!(
        model_picture::bake_ktx2(&build_ktx2(147, 256, 256, 9, 0, None, &dummy), true).is_err()
    );
    assert!(
        model_picture::bake_ktx2(&build_ktx2(158, 128, 128, 8, 0, None, &dummy[..8]), true)
            .is_err()
    );
}
