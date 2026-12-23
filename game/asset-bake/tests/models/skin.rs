#![allow(dead_code)]

pub const ARM: &[u8] = include_bytes!("arm.gltf");

pub fn source() -> (String, Vec<u8>) {
    let mut json = String::from_utf8(ARM.to_vec()).unwrap();
    let prefix = "data:application/octet-stream;base64,";
    let start = json.find(prefix).unwrap();
    let end = start + json[start..].find('"').unwrap();
    let mut bytes = Vec::new();
    let digits = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    for c in json.as_bytes()[start + prefix.len()..end]
        .as_chunks::<4>()
        .0
    {
        let d: [u32; 4] =
            std::array::from_fn(|i| digits.iter().position(|v| *v == c[i]).unwrap_or(0) as u32);
        let bits = (d[0] << 18) | (d[1] << 12) | (d[2] << 6) | d[3];
        bytes.push((bits >> 16) as u8);
        if c[2] != b'=' {
            bytes.push((bits >> 8) as u8);
        }
        if c[3] != b'=' {
            bytes.push(bits as u8);
        }
    }
    let uri = json[start..end].to_string();
    json = json.replace(&format!(",\n      \"uri\": \"{uri}\""), "");
    (json, bytes)
}

pub fn field(json: &str, name: &str, value: &str) -> String {
    let at = json.find(&format!("\"{name}\":")).unwrap();
    let start = at + json[at..].find('[').unwrap();
    let mut depth = 0;
    let mut end = start;
    for (i, b) in json.bytes().enumerate().skip(start) {
        if b == b'[' {
            depth += 1;
        }
        if b == b']' {
            depth -= 1;
            if depth == 0 {
                end = i + 1;
                break;
            }
        }
    }
    format!("{}{value}{}", &json[..start], &json[end..])
}

pub fn f32_at(bytes: &mut [u8], at: usize, value: f32) {
    bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
}

pub fn glb_parts(bytes: &[u8]) -> (String, Vec<u8>) {
    let length = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    (
        String::from_utf8(bytes[20..20 + length].to_vec()).unwrap(),
        bytes[28 + length..].to_vec(),
    )
}

pub fn translation(node: usize, root: bool) -> Vec<u8> {
    let (json, mut bin) = source();
    let json = field(&json, "children", "[1,2]");
    let json = field(&json, "scenes", r#"[{"nodes":[0]}]"#);
    let json = json
        .replace("\"path\": \"rotation\"", "\"path\": \"translation\"")
        .replace("\"node\": 0", &format!("\"node\": {node}"));
    let json = json.replace("\"bufferView\": 7,\n      \"componentType\": 5126,\n      \"count\": 2,\n      \"type\": \"VEC4\"", "\"bufferView\": 7,\n      \"componentType\": 5126,\n      \"count\": 2,\n      \"type\": \"VEC3\"");
    let json = if root {
        json.replace("\"name\": \"turn\"", "\"name\": \"turn\", \"extras\": {\"exact\": {\"rootMotion\": 0, \"markers\": [{\"time\": 0.5, \"name\": \"half\"}]}}")
    } else {
        json
    };
    for (i, v) in [node as f32, 0.0, 0.0, node as f32 + 2.0, 0.0, 0.0]
        .into_iter()
        .enumerate()
    {
        f32_at(&mut bin, 276 + i * 4, v);
    }
    super::models::glb(&json, bin)
}

pub fn digest() -> u64 {
    use exact_game_asset::animation::AnimatedModel;
    use exact_game_asset::skeleton::{compose, Matrix};
    use exact_game_clips_indexed::{sample_nodes, InPlay};
    use exact_game_core::data::Hasher;
    use exact_game_core::math::Pose;
    let baked = exact_game_asset_bake::gltf::bake_at(ARM, "arm.gltf", 1).unwrap();
    let r = AnimatedModel::read(&baked.record).unwrap();
    let mut hash = Hasher::new();
    hash.bytes(&baked.record);
    for position in [0, 32768, 65536] {
        let mut poses = [Pose::IDENTITY; 3];
        sample_nodes(
            r,
            &[InPlay {
                clip: r.clip(0).unwrap(),
                position,
                weight: 1.0,
            }],
            0,
            &mut poses,
        )
        .unwrap();
        let mut worlds = [Matrix::IDENTITY; 3];
        let mut palette = [Matrix::IDENTITY; 2];
        compose(r, &poses, &mut worlds, &mut palette).unwrap();
        for v in palette
            .iter()
            .chain(&worlds)
            .flat_map(|m| m.0.iter().flatten())
        {
            hash.u64(u64::from(v.to_bits()));
        }
    }
    hash.finish()
}

pub fn interpolation(cubic: bool) -> Vec<u8> {
    let (mut json, mut bin) = source();
    json = json.replace(
        "\"interpolation\": \"LINEAR\"",
        if cubic {
            "\"interpolation\": \"CUBICSPLINE\""
        } else {
            "\"interpolation\": \"STEP\""
        },
    );
    if cubic {
        bin.truncate(276);
        for v in [
            [0.0f32; 4],
            [0.0, 0.0, 0.0, 1.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, -1.0],
            [
                0.0,
                0.0,
                core::f32::consts::FRAC_1_SQRT_2,
                core::f32::consts::FRAC_1_SQRT_2,
            ],
            [0.0; 4],
        ]
        .into_iter()
        .flatten()
        {
            bin.extend(v.to_le_bytes());
        }
        json = json
            .replace("\"byteLength\": 308", "\"byteLength\": 372")
            .replace("\"byteLength\": 32", "\"byteLength\": 96")
            .replace(
                "\"bufferView\": 7,\n      \"componentType\": 5126,\n      \"count\": 2",
                "\"bufferView\": 7,\n      \"componentType\": 5126,\n      \"count\": 6",
            );
    }
    super::models::glb(&json, bin)
}

pub fn model_digest() -> u64 {
    let mut hash = exact_game_core::data::Hasher::new();
    hash.u64(super::models::verdicts());
    hash.u64(digest());
    hash.finish()
}
