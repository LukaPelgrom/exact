//! Build-time intrinsic `<img>` dimension decoding and geometry-preserving axis policy.
use crate::{control_emission::pick, list_window::block_row, plan::Plan};
use exact_kernel_style::{PropId, StyleId};
use exact_plan::{BindingKind, NodesId};

const MAX_DIM: u32 = 65_535;
const SVG_HEADER_SCAN_LIMIT: usize = 8_192;

pub(crate) struct ImgPolicy {
    pub(crate) dims: (u32, u32),
    pub(crate) auto_css: &'static str,
}

fn valid(w: u32, h: u32) -> Option<(u32, u32)> {
    ((1..=MAX_DIM).contains(&w) && (1..=MAX_DIM).contains(&h)).then_some((w, h))
}

/// Decode intrinsic positive integer pixel dimensions `(width, height)` from a local
/// PNG, JPEG, GIF, WebP, or explicit-px SVG header. Fails open to `None`.
pub(crate) fn decode(bytes: &[u8]) -> Option<(u32, u32)> {
    decode_png(bytes)
        .or_else(|| decode_jpeg(bytes))
        .or_else(|| decode_gif(bytes))
        .or_else(|| decode_webp(bytes))
        .or_else(|| decode_svg_explicit_px(bytes))
}

fn decode_png(bytes: &[u8]) -> Option<(u32, u32)> {
    let bytes = bytes.first_chunk::<24>()?;
    (bytes.starts_with(b"\x89PNG\r\n\x1a\n") && &bytes[12..16] == b"IHDR").then_some(())?;
    let w = u32::from_be_bytes(bytes[16..20].try_into().ok()?);
    let h = u32::from_be_bytes(bytes[20..24].try_into().ok()?);
    valid(w, h)
}

fn decode_gif(bytes: &[u8]) -> Option<(u32, u32)> {
    let bytes = bytes.first_chunk::<10>()?;
    matches!(&bytes[..6], b"GIF87a" | b"GIF89a").then_some(())?;
    let w = u16::from_le_bytes([bytes[6], bytes[7]]) as u32;
    let h = u16::from_le_bytes([bytes[8], bytes[9]]) as u32;
    valid(w, h)
}

fn decode_webp(bytes: &[u8]) -> Option<(u32, u32)> {
    let payload = bytes.get(20..).filter(|p| p.len() >= 5)?;
    (bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP").then_some(())?;
    match &bytes[12..16] {
        b"VP8 " if payload[0] & 1 == 0 && payload.get(3..6)? == [0x9d, 0x01, 0x2a] => {
            let [wl, wh, hl, hh] = *payload.get(6..)?.first_chunk::<4>()?;
            let dim = |lo, hi| u32::from(u16::from_le_bytes([lo, hi]) & 0x3fff);
            valid(dim(wl, wh), dim(hl, hh))
        }
        b"VP8L" if payload[0] == 0x2f => {
            let bits = u32::from_le_bytes(payload[1..5].try_into().ok()?);
            valid((bits & 0x3fff) + 1, ((bits >> 14) & 0x3fff) + 1)
        }
        b"VP8X" => {
            let [a, b, c, d, e, f] = *payload[4..].first_chunk::<6>()?;
            valid(
                u32::from_le_bytes([a, b, c, 0]) + 1,
                u32::from_le_bytes([d, e, f, 0]) + 1,
            )
        }
        _ => None,
    }
}

fn decode_jpeg(bytes: &[u8]) -> Option<(u32, u32)> {
    bytes.starts_with(&[0xff, 0xd8]).then_some(())?;
    let mut i = 2;
    let mut frame = None;
    let mut exif = None;
    // APP1 can follow the frame header. Stop at the first scan, before compressed data.
    while bytes.get(i) == Some(&0xff) {
        while i < bytes.len() && bytes[i] == 0xff {
            i += 1;
        }
        let Some(&marker) = bytes.get(i) else { break };
        i += 1;
        if matches!(marker, 0x00 | 0x01 | 0xd0..=0xd8) {
            continue;
        }
        if matches!(marker, 0xd9 | 0xda) || i + 2 > bytes.len() {
            break;
        }
        let len = u16::from_be_bytes([bytes[i], bytes[i + 1]]) as usize;
        if len < 2 || i + len > bytes.len() {
            break;
        }
        if matches!(marker, 0xc0..=0xc3 | 0xc5..=0xc7 | 0xc9..=0xcb | 0xcd..=0xcf) {
            if len < 7 || frame.is_some() {
                break;
            }
            let h = u16::from_be_bytes([bytes[i + 3], bytes[i + 4]]) as u32;
            let w = u16::from_be_bytes([bytes[i + 5], bytes[i + 6]]) as u32;
            frame = Some((w, h));
        } else if marker == 0xe1 && exif.is_none() {
            exif = bytes[i + 2..i + len]
                .strip_prefix(b"Exif\0\0")
                .filter(|tiff| !tiff.is_empty());
        }
        if frame.is_some() && exif.is_some() {
            break;
        }
        i += len;
    }
    let (w, h) = frame?;
    match exif.and_then(exif_orientation) {
        Some(5..=8) => valid(h, w),
        _ => valid(w, h),
    }
}

/// With `image-orientation: from-image` (CSS Images 3), orientations 5 to 8
/// exchange the axes. The main image's Exif tag 0x0112 holds one inline SHORT.
fn exif_orientation(tiff: &[u8]) -> Option<u16> {
    let (short, long): (fn([u8; 2]) -> u16, fn([u8; 4]) -> u32) = match tiff.get(..4)? {
        b"II*\0" => (u16::from_le_bytes, u32::from_le_bytes),
        b"MM\0*" => (u16::from_be_bytes, u32::from_be_bytes),
        _ => return None,
    };
    let offset = long(tiff.get(4..8)?.try_into().ok()?);
    let (count, entries) = tiff.get(offset as usize..)?.split_first_chunk::<2>()?;
    let entry = entries
        .chunks_exact(12)
        .take(short(*count) as usize)
        .find(|entry| short([entry[0], entry[1]]) == 0x0112)?;
    (short([entry[2], entry[3]]) == 3 && long(entry[4..8].try_into().ok()?) == 1).then_some(())?;
    Some(short([entry[8], entry[9]]))
}

/// Strictly decode `<svg ...>` only when both explicit positive numeric unitless or `px`
/// `width` AND `height` attributes exist. Ignores `viewBox`, `%`, `em`, and missing sizes.
fn decode_svg_explicit_px(bytes: &[u8]) -> Option<(u32, u32)> {
    let head_len = bytes.len().min(SVG_HEADER_SCAN_LIMIT);
    let head = std::str::from_utf8(&bytes[..head_len])
        .or_else(|e| std::str::from_utf8(&bytes[..e.valid_up_to()]))
        .ok()?;
    let text = head.strip_prefix('\u{feff}').unwrap_or(head);
    let tag = find_svg_open_tag(text)?;
    let (mut width, mut height) = (None, None);
    let mut rest = tag;
    while !rest.is_empty() {
        rest = rest.trim_start_matches(|c: char| c.is_ascii_whitespace() || c == '/');
        if rest.is_empty() {
            break;
        }
        let name_end = rest
            .find(|c: char| c.is_ascii_whitespace() || c == '=' || c == '/' || c == '>')
            .unwrap_or(rest.len());
        let name = &rest[..name_end];
        rest = rest[name_end..].trim_start();
        let Some(after_eq) = rest.strip_prefix('=') else {
            continue;
        };
        rest = after_eq.trim_start();
        let val;
        (val, rest) = match rest.chars().next() {
            Some(q @ ('"' | '\'')) => rest[1..].split_once(q)?,
            _ => {
                let end = rest
                    .find(|c: char| c.is_ascii_whitespace() || c == '/')
                    .unwrap_or(rest.len());
                rest.split_at(end)
            }
        };
        if name.eq_ignore_ascii_case("width") {
            width = Some(parse_svg_px(val)?);
        } else if name.eq_ignore_ascii_case("height") {
            height = Some(parse_svg_px(val)?);
        }
    }
    valid(width?, height?)
}

fn find_svg_open_tag(mut text: &str) -> Option<&str> {
    loop {
        let tag = &text[text.find('<')?..];
        let end = if tag.starts_with("<!--") {
            "-->"
        } else if tag.starts_with("<?") {
            "?>"
        } else if tag.starts_with("<!") {
            ">"
        } else {
            (tag.get(1..4)?.eq_ignore_ascii_case("svg")
                && tag.as_bytes().get(4)?.is_ascii_whitespace())
            .then_some(())?;
            let body = &tag[5..];
            return Some(&body[..crate::sanitize::tag_end(body)?]);
        };
        text = tag.split_once(end)?.1;
    }
}

fn parse_svg_px(raw: &str) -> Option<u32> {
    let s = raw.trim();
    let num = if s.len() >= 2 && s[s.len() - 2..].eq_ignore_ascii_case("px") {
        s[..s.len() - 2].trim_end()
    } else {
        s
    };
    num.bytes()
        .all(|b| b.is_ascii_digit() || b == b'.')
        .then_some(())?;
    let v: f64 = num.parse().ok()?;
    let rounded = v.round();
    ((1.0..=MAX_DIM as f64).contains(&rounded) && (v - rounded).abs() <= 1e-6)
        .then_some(rounded as u32)
}

/// Resolve geometry-preserving intrinsic `<img>` dimensions and single-axis `auto` CSS
/// for a static local `assets/*` image node. Returns `None` when the image is non-`<img>`,
/// dynamic, lacks decoded dimensions, or has dynamic sizing styles.
pub(crate) fn resolve(plan: &Plan, site: usize, tag: &str) -> Option<ImgPolicy> {
    (tag == "img" && !plan.facts.asset_dims.is_empty()).then_some(())?;
    let node = plan.node(NodesId(site as u32));
    let src_binding = crate::plan::first_prop(plan, &node, PropId::ImageSource)?;
    let source = crate::lowering::text(plan, src_binding.expr).ok()??;
    (!source.starts_with("//")).then_some(())?;
    let name = source
        .trim_start_matches('/')
        .split(['?', '#'])
        .next()
        .unwrap();
    let dims = *plan.facts.asset_dims.get(name)?;

    use StyleId::*;
    let (mut has_w, mut has_h, mut width_bound_or_ratio, mut height_bound) =
        (false, false, false, false);
    for b in crate::plan::bindings(plan, &node).filter(|b| b.kind == BindingKind::Style) {
        match StyleId::from_bit(b.id as u32) {
            Some(Width) => has_w = true,
            Some(Height) => has_h = true,
            Some(MinWidth | MaxWidth | AspectRatio) => width_bound_or_ratio = true,
            Some(MinHeight | MaxHeight) => height_bound = true,
            _ => continue,
        }
        exact_plan::bytecode::is_literal(plan, plan.code(b.expr)).then_some(())?;
    }
    let need_h_auto = (has_w || width_bound_or_ratio) && !has_h;
    let need_w_auto = (has_h || height_bound) && !has_w;
    let auto_css = match (need_w_auto, need_h_auto) {
        (true, true) => "width:auto;height:auto;",
        (false, true) => "height:auto;",
        (true, false) => "width:auto;",
        (false, false) => "",
    };
    Some(ImgPolicy { dims, auto_css })
}

/// Defaults that make an inline element a row or give its image one automatic side.
pub(crate) fn auto_css(plan: &Plan, site: usize, tag: &str) -> String {
    let row = matches!(tag, "a" | "button" | "img" | "svg") && block_row(plan, site);
    pick(row, "display:block;").to_owned() + resolve(plan, site, tag).map_or("", |p| p.auto_css)
}

#[cfg(test)]
#[path = "img_dims_jpeg_tests.rs"]
mod jpeg_tests;

#[cfg(test)]
mod tests {
    use super::*;

    fn minimal_png(w: u32, h: u32) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(b"\x89PNG\r\n\x1a\n");
        out.extend_from_slice(&13u32.to_be_bytes());
        out.extend_from_slice(b"IHDR");
        out.extend_from_slice(&w.to_be_bytes());
        out.extend_from_slice(&h.to_be_bytes());
        out.extend_from_slice(&[8, 2, 0, 0, 0, 0, 0, 0, 0]);
        out
    }

    fn minimal_gif(magic: &[u8; 6], w: u16, h: u16) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(magic);
        out.extend_from_slice(&w.to_le_bytes());
        out.extend_from_slice(&h.to_le_bytes());
        out
    }

    fn minimal_webp(kind: &[u8; 4], payload: &[u8]) -> Vec<u8> {
        let mut out = b"RIFF\0\0\0\0WEBP".to_vec();
        out.extend_from_slice(kind);
        out.extend_from_slice(&[0; 4]);
        out.extend_from_slice(payload);
        out
    }

    fn minimal_webp_vp8(w: u16, h: u16) -> Vec<u8> {
        let mut data = vec![0, 0, 0, 0x9d, 0x01, 0x2a];
        data.extend_from_slice(&w.to_le_bytes());
        data.extend_from_slice(&h.to_le_bytes());
        minimal_webp(b"VP8 ", &data)
    }

    fn minimal_webp_vp8l(w: u32, h: u32) -> Vec<u8> {
        let mut data = vec![0x2f];
        let bits = (w - 1) | ((h - 1) << 14);
        data.extend_from_slice(&bits.to_le_bytes());
        minimal_webp(b"VP8L", &data)
    }

    fn minimal_webp_vp8x(w: u32, h: u32) -> Vec<u8> {
        let mut data = vec![0; 4];
        data.extend_from_slice(&(w - 1).to_le_bytes()[..3]);
        data.extend_from_slice(&(h - 1).to_le_bytes()[..3]);
        minimal_webp(b"VP8X", &data)
    }

    #[test]
    fn seeded_tx_img_dims_decoders() {
        assert_eq!(decode(&minimal_png(1200, 800)), Some((1200, 800)));
        assert_eq!(decode(&minimal_gif(b"GIF87a", 320, 200)), Some((320, 200)));
        assert_eq!(decode(&minimal_gif(b"GIF89a", 128, 64)), Some((128, 64)));
        assert_eq!(decode(&minimal_webp_vp8(800, 600)), Some((800, 600)));
        assert_eq!(decode(&minimal_webp_vp8l(512, 384)), Some((512, 384)));
        assert_eq!(decode(&minimal_webp_vp8x(1920, 1080)), Some((1920, 1080)));
        assert_eq!(
            decode(b"<?xml version=\"1.0\"?><!-- note --><svg width=\"640\" height=\"480\" viewBox=\"0 0 100 100\"></svg>"),
            Some((640, 480))
        );
        assert_eq!(
            decode(b"<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"320px\" height=\"240px\"/>"),
            Some((320, 240))
        );
        // Seeded refusals: viewBox-only SVG, percentage/em SVG, zero dims, truncated bytes.
        assert_eq!(decode(b"<svg viewBox=\"0 0 800 600\"></svg>"), None);
        assert_eq!(
            decode(b"<svg width=\"100%\" height=\"100%\" viewBox=\"0 0 800 600\"></svg>"),
            None
        );
        assert_eq!(decode(b"<svg width=\"10em\" height=\"5em\"></svg>"), None);
        assert_eq!(decode(b"<svg width=\"10.5\" height=\"20\"></svg>"), None);
        assert_eq!(decode(&minimal_png(0, 800)), None);
        assert_eq!(decode(&minimal_gif(b"GIF89a", 0, 10)), None);
        assert_eq!(decode(b"\x89PNG\r\n\x1a\nshort"), None);
    }

    #[test]
    fn seeded_tx_img_geometry_preservation_and_cache() {
        let dir = tempfile::tempdir().unwrap();
        let assets_dir = dir.path().join("assets");
        std::fs::create_dir_all(&assets_dir).unwrap();
        std::fs::write(assets_dir.join("photo.png"), minimal_png(1200, 800)).unwrap();
        std::fs::write(
            assets_dir.join("diagram.svg"),
            b"<svg viewBox=\"0 0 800 450\"></svg>",
        )
        .unwrap();
        let src = concat!(
            "component App\n",
            "  state wide: bool = false\n",
            "  action toggle\n",
            "    wide = !wide\n",
            "  view\n",
            "    column\n",
            "      button press=toggle\n",
            "        text \"Toggle\"\n",
            "      image \"/assets/photo.png\" alt=\"Square\" testId=\"img-sq\" width=\"100%\" aspect-ratio=\"1 / 1\"\n",
            "      image \"/assets/photo.png\" alt=\"FixedW\" testId=\"img-w\" width=96 object-fit=\"contain\"\n",
            "      image \"/assets/photo.png\" alt=\"FixedH\" testId=\"img-h\" height=48\n",
            "      image \"/assets/photo.png\" alt=\"Both\" testId=\"img-both\" width=200 height=100\n",
            "      image \"/assets/photo.png\" alt=\"Bare\" testId=\"img-bare\"\n",
            "      image \"/assets/photo.png\" alt=\"Dyn\" testId=\"img-dyn\" width=(wide ? \"100%\" : \"200px\")\n",
            "      image \"/assets/diagram.svg\" alt=\"Svg\" testId=\"img-svg\" width=\"100%\" aspect-ratio=\"16 / 9\"\n",
        );
        std::fs::write(
            dir.path().join("app.json"),
            r#"{"name":"Imgs","app":{"id":"test.imgs","name":"Imgs"}}"#,
        )
        .unwrap();
        std::fs::write(dir.path().join("app.contract"), src).unwrap();
        let out = dir.path().join("out");
        let html = crate::tests::publish(dir.path(), &out);
        // Five static sized/unsized raster images receive width="1200" height="800"; dynamic & viewBox-SVG omit it.
        assert_eq!(
            html.matches("width=\"1200\" height=\"800\"").count(),
            5,
            "expected exactly 5 static raster <img> elements to carry intrinsic width/height"
        );
        // Single-axis width/height CSS images receive author `height:auto` / `width:auto` rules.
        assert!(
            html.contains("height:auto"),
            "single-axis width images must emit height:auto"
        );
        assert!(
            html.contains("width:auto"),
            "single-axis height images must emit width:auto"
        );
        // VDOM JS also emits width:'1200',height:'800' for static raster <img> nodes.
        assert!(
            html.contains("width:'1200',height:'800',"),
            "VDOM JS must match SSR intrinsic width/height attributes"
        );
        // Incremental cache soundness: stamp-hit entry with `dims: None` reads once and populates `dims`.
        let compiled = contract::compile(src).unwrap();
        let plan = Plan::new(&compiled);
        let app_canon = dir.path().canonicalize().unwrap();
        let collect = |cached| {
            crate::assets::collect(
                &plan,
                &app_canon,
                None,
                cached,
                false,
                &mut std::path::Path::canonicalize,
            )
            .unwrap()
        };
        let first = collect(None);
        assert_eq!(first.reads, 2);
        assert_eq!(first.dims().get("assets/photo.png"), Some(&(1200, 800)));
        assert_eq!(first.dims().get("assets/diagram.svg"), None);
        let second = collect(Some(&first.fingerprints));
        assert_eq!(
            second.reads, 0,
            "populated dims cache must hit with zero reads"
        );
        let mut stale = first.fingerprints.clone();
        stale.get_mut("assets/photo.png").unwrap().dims = None;
        let third = collect(Some(&stale));
        assert_eq!(
            third.reads, 1,
            "stale cache entry missing dims must re-read once"
        );
        assert_eq!(third.dims().get("assets/photo.png"), Some(&(1200, 800)));
    }

    #[test]
    fn seeded_tx_authoring_shorthands_compile() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("app.json"),
            r#"{"name":"Short","app":{"id":"test.short","name":"Short"}}"#,
        )
        .unwrap();
        std::fs::write(
            dir.path().join("views.contract"),
            concat!(
                "fn label() -> string = \"Ready\"\n",
                "component Badge\n",
                "  view\n",
                "    text label()\n",
            ),
        )
        .unwrap();
        std::fs::write(
            dir.path().join("app.contract"),
            concat!(
                "use Badge, label from \"./views.contract\"\n\n",
                "style Card\n",
                "  padding=\"10px 18px\"\n",
                "  margin=\"0 auto\"\n",
                "  border=\"1px solid #e2e8f0\"\n",
                "  border-bottom=\"1px solid #e2e8f0\"\n",
                "  border-radius=10\n",
                "  gap=12\n\n",
                "component App\n",
                "  state open: bool = false\n",
                "  state email: string = \"\"\n",
                "  action toggle\n",
                "    open = !open\n",
                "  action setEmail(v: string)\n",
                "    email = v\n",
                "  action send\n",
                "    open = true\n",
                "  view\n",
                "    column class=Card\n",
                "      Badge()\n",
                "      text label()\n",
                "      input type=\"email\" value=email input=setEmail submit=send aria-label=\"Email\"\n",
                "      button press=toggle\n",
                "        text \"Toggle\"\n",
                "      if open\n",
                "        for item in [\"One\", \"Two\"] key=item\n",
                "          text item\n",
            ),
        )
        .unwrap();
        let out = dir.path().join("out");
        crate::tests::publish(dir.path(), &out);
    }
}
