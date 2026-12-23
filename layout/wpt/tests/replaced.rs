use crate::input::{related, Files};
use exact_layout::{
    AspectRatio, BoxStyle, Display, FlexDirection, FloatSide, LayoutSession, LayoutTree,
    LayoutUnit, LeafFailure, LeafMetrics, LeafSizing, LengthValue, MeasureLeaf, NodeKey, Position,
    Rounding, Writing,
};
use std::rc::Rc;

#[derive(Clone, Copy, Debug)]
enum Dimensions {
    Natural([f32; 2]),
    DefaultObject,
    Pending,
    CssOnly { missing_src: bool },
}

/// Without a source or dimension hints, the image has no natural
/// size. The solver must supply both dimensions for measurement.
struct EmptyImage;

impl MeasureLeaf for EmptyImage {
    fn measure(&self, known: [Option<LayoutUnit>; 2]) -> Result<LeafMetrics, LeafFailure> {
        let [Some(inline), Some(block)] = known else {
            return Err(LeafFailure::Unavailable);
        };
        let mut metrics = LeafMetrics::fixed([inline, block]);
        metrics.has_natural_size = false;
        Ok(metrics)
    }
}

fn definite_image<'a>(
    style: &BoxStyle,
    mut ancestors: impl Iterator<Item = &'a BoxStyle>,
    missing_src: bool,
) -> bool {
    let Some(parent) = ancestors.next() else {
        return false;
    };
    let definite = |v: LengthValue| v.is_nonneg_finite_px() || !missing_src && v.is_percentage();
    if !matches!(parent.display, Display::Block | Display::FlowRoot)
        || parent.writing != Writing::default()
        || !parent.size[0].is_nonneg_finite_px()
        || style.writing != parent.writing
        || style.position != Position::Static
        || style.float != FloatSide::None
        || style.aspect_ratio.is_some()
        || !style.size.into_iter().all(definite)
        || !style
            .min_size
            .into_iter()
            .chain(style.max_size)
            .all(|v| v == LengthValue::Auto || definite(v))
    {
        return false;
    }
    if missing_src {
        return style.display == Display::Inline
            && !parent.has_intrinsic_bounds(0)
            && (parent.size[1] == LengthValue::Auto || parent.size[1].is_nonneg_finite_px());
    }
    // Intrinsic bounds and flex sizing can measure the image before
    // its containing block has a content box on the requested axis.
    let main_sides = ancestors
        .find(|s| s.display != Display::Contents)
        .filter(|s| crate::model_names::flex(s.display))
        .filter(|_| !matches!(parent.position, Position::Absolute | Position::Fixed))
        .map(|s| {
            let column = matches!(
                s.flex_direction,
                FlexDirection::Column | FlexDirection::ColumnReverse
            );
            s.writing.axis_sides(usize::from(column))
        });
    parent.size[1].is_nonneg_finite_px()
        && matches!(
            style.display,
            Display::Inline | Display::Block | Display::InlineBlock
        )
        && (0..2).all(|axis| {
            [style.size[axis], style.min_size[axis], style.max_size[axis]]
                .into_iter()
                .all(|v| !v.is_percentage())
                || !parent.has_intrinsic_bounds(axis)
                    && Some(parent.writing.axis_sides(axis)) != main_sides
        })
}

/// Intrinsic geometry of a replaced element.
#[derive(Clone, Debug)]
pub struct ReplacedInfo {
    dimensions: Dimensions,
    /// Natural intrinsic aspect ratio (`w / h`) when present.
    ratio: Option<(f64, f64)>,
    /// Presentational HTML/SVG `width`/`height` mapped to CSS `width`/`height` when not overridden by CSS.
    pub presentational_size: [Option<String>; 2],
    /// Presentational `aspect-ratio` hint (HTML `img[width][height]` maps to `auto w / h` at UA hint priority).
    presentational_ratio: Option<(f64, f64)>,
}

// The load check excludes authored ratios and dimension hints. The leaf and
// its containing flex row must see the same natural ratio in this transaction.
pub fn load_png(
    job: &mut LayoutSession,
    key: NodeKey,
    src: &str,
    path: &str,
    files: &Files,
) -> Result<(), String> {
    let (dimensions, ratio) = related(files, path, src)
        .and_then(parse_png_size)
        .map(raster)
        .ok_or("img png")??;
    let image = ReplacedInfo {
        dimensions,
        ratio,
        presentational_size: [None, None],
        presentational_ratio: None,
    };
    let mut style = job.tree().style(key).clone();
    let leaf = image.measurement(&mut style, std::iter::empty(), None)?;
    job.txn_set_style(key, style);
    job.txn_set_leaf(key, Some(leaf));
    Ok(())
}

impl ReplacedInfo {
    pub fn css_sized_without_src(&self) -> bool {
        matches!(self.dimensions, Dimensions::CssOnly { missing_src: true })
    }

    pub fn measurement<'a>(
        &self,
        style: &mut BoxStyle,
        ancestors: impl Iterator<Item = &'a BoxStyle>,
        authored_aspect_ratio: Option<&str>,
    ) -> Result<Rc<dyn MeasureLeaf>, String> {
        let mut size = match self.dimensions {
            Dimensions::Natural(size) => size,
            Dimensions::DefaultObject => [300., 150.],
            Dimensions::Pending => [0., 0.],
            Dimensions::CssOnly { missing_src } => {
                if missing_src && authored_aspect_ratio.is_some()
                    || !definite_image(style, ancestors, missing_src)
                {
                    return Err("img src".into());
                }
                style.leaf_sizing = LeafSizing::Replaced {
                    ratio_from_host: false,
                };
                return Ok(Rc::new(EmptyImage));
            }
        };
        let vertical = style.writing.mode.is_vertical();
        if vertical {
            size.swap(0, 1);
        }
        let [inline, block] = size
            .map(|v| LayoutUnit::from_f32(v, Rounding::Trunc).map_err(|_| "length out of range"));
        let mut leaf = LeafMetrics::fixed([inline?, block?]);
        leaf.has_natural_size = matches!(self.dimensions, Dimensions::Natural(_));
        let natural = self.ratio.filter(|&(w, h)| w > 0. && h > 0.);
        // `LeafMetrics.ratio` is logical inline / logical block.
        leaf.ratio = natural.map(|(w, h)| if vertical { h / w } else { w / h });

        let ratio_from_host = leaf.ratio.is_some()
            && authored_aspect_ratio.is_none_or(|v| {
                v.split_whitespace().any(|word| word == "auto") || style.aspect_ratio.is_none()
            });
        if ratio_from_host {
            let exact = |v: f64| f64::from(v as f32) == v;
            style.aspect_ratio = natural
                .filter(|&(w, h)| exact(w) && exact(h))
                .map(|(w, h)| AspectRatio::new(w as f32, h as f32));
            style.aspect_ratio_content_box = style.aspect_ratio.is_some();
        } else if style.aspect_ratio.is_none() {
            if let Some((w, h)) = self.presentational_ratio.filter(|&(w, h)| w > 0. && h > 0.) {
                style.aspect_ratio = Some(AspectRatio::new(w as f32, h as f32));
            }
        }
        style.leaf_sizing = LeafSizing::Replaced { ratio_from_host };
        Ok(Rc::new(leaf))
    }
}

pub fn is_replaced_tag(name: &str) -> bool {
    matches!(name, "img" | "canvas" | "svg" | "video" | "iframe")
}

/// Parse non-negative integer attribute (HTML unsigned integer rules for canvas width/height).
fn parse_canvas_dim(val: &str, default: f32) -> Result<f32, String> {
    let s = val.trim();
    if s.is_empty() {
        return Ok(default);
    }
    // HTML non-negative integer parser: optional '+' then ASCII digits.
    let digits = s.strip_prefix('+').unwrap_or(s);
    let end = digits.bytes().take_while(|b| b.is_ascii_digit()).count();
    if end == 0 {
        return Ok(default);
    }
    let n: u32 = digits[..end]
        .parse()
        .map_err(|_| "canvas dimension".to_owned())?;
    if n > 1_000_000 {
        return Err("length out of range".into());
    }
    Ok(n as f32)
}

/// Parse HTML dimension attribute (`img width/height`, `svg width/height`).
/// Returns `Ok(Some(css_value))` for px or `%`, `Ok(None)` when absent, `Err` if unsupported.
fn parse_dimension_attr(val: &str) -> Result<Option<(f32, bool)>, String> {
    let s = val.trim();
    if s.is_empty() {
        return Ok(None);
    }
    let (num_str, is_pct) = if let Some(rest) = s.strip_suffix('%') {
        (rest.trim(), true)
    } else if let Some(rest) = s.strip_suffix("px") {
        (rest.trim(), false)
    } else {
        (s, false)
    };
    let n: f32 = num_str
        .parse()
        .map_err(|_| "replaced dimension attribute".to_owned())?;
    if !n.is_finite() || n < 0. || n > 1_000_000. {
        return Err("length out of range".into());
    }
    Ok(Some((n, is_pct)))
}

/// Parse PNG IHDR dimensions directly from raw PNG bytes.
fn parse_png_size(bytes: &[u8]) -> Option<(u32, u32)> {
    const SIG: [u8; 8] = [137, 80, 78, 71, 13, 10, 26, 10];
    if bytes.len() < 24 || bytes[..8] != SIG || &bytes[12..16] != b"IHDR" {
        return None;
    }
    let w = u32::from_be_bytes(bytes[16..20].try_into().ok()?);
    let h = u32::from_be_bytes(bytes[20..24].try_into().ok()?);
    (w > 0 && h > 0).then_some((w, h))
}

/// Parse GIF logical screen width/height from raw GIF bytes.
fn parse_gif_size(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() < 10 || (&bytes[..6] != b"GIF87a" && &bytes[..6] != b"GIF89a") {
        return None;
    }
    let w = u16::from_le_bytes(bytes[6..8].try_into().ok()?);
    let h = u16::from_le_bytes(bytes[8..10].try_into().ok()?);
    (w > 0 && h > 0).then_some((u32::from(w), u32::from(h)))
}

fn parse_viewbox(val: &str) -> Option<(f64, f64)> {
    let parts: Vec<f64> = val
        .split(|c: char| c.is_ascii_whitespace() || c == ',')
        .filter(|s| !s.is_empty())
        .map(|s| s.parse::<f64>().ok())
        .collect::<Option<Vec<_>>>()?;
    if parts.len() != 4 {
        return None;
    }
    let (w, h) = (parts[2], parts[3]);
    (w.is_finite() && h.is_finite() && w > 0. && h > 0.).then_some((w, h))
}

fn decode_percent(input: &str) -> Option<Vec<u8>> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hi = (bytes[i + 1] as char).to_digit(16)?;
            let lo = (bytes[i + 2] as char).to_digit(16)?;
            out.push(((hi << 4) | lo) as u8);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    Some(out)
}

fn decode_base64(input: &str) -> Option<Vec<u8>> {
    let mut vals = Vec::with_capacity(input.len());
    for b in input.bytes() {
        if b.is_ascii_whitespace() {
            continue;
        }
        if b == b'=' {
            vals.push(64u8);
            continue;
        }
        let v = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        vals.push(v);
    }
    if vals.len() % 4 != 0 {
        return None;
    }
    let mut out = Vec::with_capacity((vals.len() / 4) * 3);
    for chunk in vals.chunks_exact(4) {
        let (a, b, c, d) = (chunk[0], chunk[1], chunk[2], chunk[3]);
        if a == 64 || b == 64 {
            return None;
        }
        out.push((a << 2) | (b >> 4));
        if c != 64 {
            out.push((b << 4) | (c >> 2));
            if d != 64 {
                out.push((c << 6) | d);
            }
        }
    }
    Some(out)
}

/// Absolute SVG dimensions determine the natural ratio before the viewBox
/// (SVG 2 §8.12). A degenerate pair cannot supply a ratio.
fn svg_ratio(size: Option<[f32; 2]>, view_box: Option<(f64, f64)>) -> Option<(f64, f64)> {
    size.filter(|&[w, h]| w > 0. && h > 0.)
        .map(|[w, h]| (f64::from(w), f64::from(h)))
        .or(view_box)
}

/// Extract natural size/ratio from an SVG document (root `<svg ...>` tag).
fn parse_svg_image(bytes: &[u8]) -> Result<(Dimensions, Option<(f64, f64)>), String> {
    let text = std::str::from_utf8(bytes).map_err(|_| "svg encoding".to_owned())?;
    let start = text.find("<svg").ok_or_else(|| "svg image".to_owned())?;
    let rest = &text[start..];
    let end = rest.find('>').ok_or_else(|| "svg image".to_owned())?;
    let tag = &rest[..end];
    let extract_attr = |attr: &str| -> Option<String> {
        for quote in ['"', '\''] {
            let pat = format!("{attr}={quote}");
            if let Some(pos) = tag.find(&pat) {
                let val_start = pos + pat.len();
                let val_end = tag[val_start..].find(quote)?;
                return Some(tag[val_start..val_start + val_end].to_owned());
            }
        }
        None
    };
    let w = extract_attr("width")
        .map(|v| parse_dimension_attr(&v))
        .transpose()?
        .flatten();
    let h = extract_attr("height")
        .map(|v| parse_dimension_attr(&v))
        .transpose()?
        .flatten();
    let vb = extract_attr("viewBox")
        .or_else(|| extract_attr("viewbox"))
        .and_then(|v| parse_viewbox(&v));
    if matches!(w, Some((_, true))) || matches!(h, Some((_, true))) {
        return Err("svg percentage image".into());
    }
    let size = match (w, h) {
        (Some((w, false)), Some((h, false))) => Some([w, h]),
        _ => None,
    };
    Ok((
        size.map_or(Dimensions::DefaultObject, Dimensions::Natural),
        svg_ratio(size, vb),
    ))
}

/// Refuse a side that `f32` rounds: the leaf and its ratio would disagree.
fn raster(sides: (u32, u32)) -> Result<(Dimensions, Option<(f64, f64)>), String> {
    let ratio = (f64::from(sides.0), f64::from(sides.1));
    let size = [sides.0 as f32, sides.1 as f32];
    if size.map(f64::from) != [ratio.0, ratio.1] {
        return Err("length out of range".into());
    }
    Ok((Dimensions::Natural(size), Some(ratio)))
}

fn resolve_img_data(
    src: &str,
    doc_path: &str,
    files: &Files,
) -> Result<(Dimensions, Option<(f64, f64)>), String> {
    if let Some(rest) = src.strip_prefix("data:") {
        let (meta, payload) = rest.split_once(',').ok_or_else(|| "img src".to_owned())?;
        let is_b64 = meta.ends_with(";base64");
        let mime = meta.split(';').next().unwrap_or("").to_ascii_lowercase();
        let bytes = if is_b64 {
            decode_base64(payload).ok_or_else(|| "img data".to_owned())?
        } else {
            decode_percent(payload).ok_or_else(|| "img data".to_owned())?
        };
        return match mime.as_str() {
            "image/png" => parse_png_size(&bytes).ok_or("img png").map(raster)?,
            "image/gif" => parse_gif_size(&bytes).ok_or("img gif").map(raster)?,
            "image/svg+xml" => parse_svg_image(&bytes),
            _ => Err("img data mime".into()),
        };
    }
    let bytes = related(files, doc_path, src).ok_or_else(|| "img src".to_owned())?;
    if let Some(size) = parse_png_size(bytes).or_else(|| parse_gif_size(bytes)) {
        return raster(size);
    }
    if src.ends_with(".svg") {
        return parse_svg_image(bytes);
    }
    Err("img format".into())
}

pub fn resolve_replaced(
    doc: &crate::Document<'_>,
    index: usize,
    doc_path: &str,
    files: &Files,
) -> Result<ReplacedInfo, String> {
    let name = doc.elements[index].name.as_str();
    let attrs = &doc.elements[index].attrs;
    let dimension = |name: &str| {
        attrs
            .get(name)
            .map_or(Ok(None), |v| parse_dimension_attr(v))
    };
    let css = |dimension: Option<(f32, bool)>| {
        dimension.map(|(n, percent)| {
            if percent {
                format!("{n}%")
            } else {
                format!("{n}px")
            }
        })
    };
    match name {
        "video" | "iframe" => Ok(ReplacedInfo {
            dimensions: Dimensions::DefaultObject,
            ratio: None,
            presentational_size: [None, None],
            presentational_ratio: None,
        }),
        "canvas" => {
            let w = match attrs.get("width") {
                Some(v) => parse_canvas_dim(v, 300.)?,
                None => 300.,
            };
            let h = match attrs.get("height") {
                Some(v) => parse_canvas_dim(v, 150.)?,
                None => 150.,
            };
            let ratio = (w > 0. && h > 0.).then_some((f64::from(w), f64::from(h)));
            Ok(ReplacedInfo {
                dimensions: Dimensions::Natural([w, h]),
                ratio,
                presentational_size: [None, None],
                presentational_ratio: None,
            })
        }
        "img" => {
            let src = attrs
                .get("src")
                .map(String::as_str)
                .filter(|s| !s.is_empty());
            let attr_w = dimension("width")?;
            let attr_h = dimension("height")?;
            let presentational_size = [attr_w, attr_h].map(css);
            let presentational_ratio = match (attr_w, attr_h) {
                (Some((w, false)), Some((h, false))) if w > 0. && h > 0. => {
                    Some((f64::from(w), f64::from(h)))
                }
                _ => None,
            };
            let (dimensions, ratio) = if let Some(src) = src {
                resolve_img_data(src, doc_path, files)?
            } else if doc.loading_image() == Some(index) {
                (Dimensions::Pending, None)
            } else if let (Some((w, false)), Some((h, false))) = (attr_w, attr_h) {
                (Dimensions::Natural([w, h]), presentational_ratio)
            } else if !["alt", "width", "height"]
                .iter()
                .any(|&key| attrs.contains_key(key))
            {
                let missing_src = !attrs.contains_key("src");
                (Dimensions::CssOnly { missing_src }, None)
            } else {
                return Err("img src".into());
            };
            Ok(ReplacedInfo {
                dimensions,
                ratio,
                presentational_size,
                presentational_ratio,
            })
        }
        "svg" => {
            let attr_w = dimension("width")?;
            let attr_h = dimension("height")?;
            let vb = attrs
                .get("viewbox")
                .or_else(|| attrs.get("viewBox"))
                .map(|v| parse_viewbox(v).ok_or_else(|| "svg viewBox".to_owned()))
                .transpose()?;
            let presentational_size = [attr_w, attr_h].map(css);
            let (dimensions, ratio) = match (attr_w, attr_h, vb) {
                (Some((w, false)), Some((h, false)), _) => {
                    (Dimensions::Natural([w, h]), svg_ratio(Some([w, h]), vb))
                }
                (Some((w, false)), None, Some((vw, vh))) => (
                    Dimensions::Natural([w, (f64::from(w) * vh / vw) as f32]),
                    Some((vw, vh)),
                ),
                (None, Some((h, false)), Some((vw, vh))) => (
                    Dimensions::Natural([(f64::from(h) * vw / vh) as f32, h]),
                    Some((vw, vh)),
                ),
                (None, None, ratio) => (Dimensions::DefaultObject, ratio),
                _ => return Err("svg sizing".into()),
            };
            Ok(ReplacedInfo {
                dimensions,
                ratio,
                presentational_size,
                presentational_ratio: None,
            })
        }
        _ => Err(format!("element {name}")),
    }
}

pub fn allowed_svg_child(name: &str) -> bool {
    matches!(
        name,
        "rect"
            | "circle"
            | "ellipse"
            | "line"
            | "polyline"
            | "polygon"
            | "path"
            | "g"
            | "defs"
            | "title"
            | "desc"
    )
}
