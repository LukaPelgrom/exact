//! A painted side is the width and colours the core's published row resolved, unless the
//! side has a selected colour pair; the background, corners and the roles a scene row
//! cannot carry as colours are the selected paint's.
use alloc::string::String;
#[cfg(feature = "development")]
use alloc::{borrow::ToOwned, vec::Vec};
use exact_core::style_ir::{BorderPaint, ComputedStyle};
use exact_core_plan::paint::PaintInputs;
use exact_scene::KernelBorderStyle;

/// CSS `border-style: inset` shading for an RGBA colour (`P11` single source of truth).
pub fn inset_rgba(rgba: u32, shadowed: bool) -> u32 {
    inset_color(Some(rgba), shadowed)
}

fn inset_color(color: Option<u32>, shadowed: bool) -> u32 {
    let c = color
        .unwrap_or(exact_schema::metrics::INSET_CURRENT_RGBA)
        .to_be_bytes();
    let linear = |v: u8| {
        let v = v as f32 / 255.0;
        if v <= 0.040_45 {
            v / 12.92
        } else {
            let base = (v + 0.055) / 1.055;
            #[cfg(exact_core_no_std)]
            {
                libm::powf(base, 2.4)
            }
            #[cfg(not(exact_core_no_std))]
            {
                base.powf(2.4)
            }
        }
    };
    let lum = 0.2126 * linear(c[0]) + 0.7152 * linear(c[1]) + 0.0722 * linear(c[2]);
    let shift = |c: [u8; 4], delta: f32| {
        let v = c[0].max(c[1]).max(c[2]) as f32 / 255.0;
        if v == 0.0 {
            return if delta > 0.0 {
                [0x54, 0x54, 0x54, c[3]]
            } else {
                [0, 0, 0, c[3]]
            };
        }
        let m = ((v + delta).clamp(0.0, 1.0)) / v;
        let ch = |u: u8| ((u as f32 / 255.0) * m * 255.999_98).clamp(0.0, 255.0) as u8;
        [ch(c[0]), ch(c[1]), ch(c[2]), c[3]]
    };
    u32::from_be_bytes(match shadowed {
        _ if lum <= 0.014_443_844 => {
            if shadowed {
                shift(c, 0.33)
            } else {
                shift(shift(c, 0.33), 0.33)
            }
        }
        true => shift(c, -0.33),
        false if lum > 0.830_77 => c,
        false => shift(c, 0.33),
    })
}

#[inline(never)]
pub(super) fn paint<const BORDERS: bool>(
    sides: &mut exact_scene::Sides,
    node: u32,
    border: BorderPaint,
    style: &ComputedStyle,
    paint: Option<&PaintInputs>,
    text: bool,
    symbol: bool,
    native_button: bool,
) -> Result<Option<exact_scene::Paint>, String> {
    let widths = if BORDERS {
        border.widths.map(f32::from_bits)
    } else {
        [0.; 4]
    };
    let [light, dark] = paint.map_or([0; 2], |p| p.background);
    let corners = paint.map_or([[0.; 2]; 4], |p| p.corners);
    let mut roles = paint.map_or([0; 5], |p| p.roles);
    let ink = style
        .text
        .role_ink()
        .then_some(style.color as u8)
        .unwrap_or(0);
    let drawn = roles[0] != 0
        || widths != [0.; 4]
        || (light | dark) & 255 != 0
        || (!native_button && corners != [[0.; 2]; 4]);
    let text_role = u8::from(text && style.text.colour()) * ink;
    let symbol_role = u8::from(symbol && style.text.colour()) * ink;
    if !drawn && text_role == 0 && symbol_role == 0 {
        return Ok(None);
    }
    let mut colours = [[0; 2]; 4];
    let mut patterns = [0; 4];
    // A pair that stands for the accent keeps that fact where the pair itself is painted.
    #[cfg(all(exact_native, not(any(exact_host_appkit, target_os = "android"))))]
    let selected = paint.map_or(0, |p| u32::from(p.accent));
    #[cfg(all(exact_native, not(any(exact_host_appkit, target_os = "android"))))]
    let mut accent = selected & 1;
    #[cfg(not(any(target_os = "ios", exact_no_scene_colours)))]
    let mut inset = 0;
    for (i, out) in colours.iter_mut().enumerate() {
        if widths[i] == 0. {
            roles[i + 1] = 0;
            continue;
        }
        if matches!(
            KernelBorderStyle::of(style.border_style[i].into()),
            Some(KernelBorderStyle::Dotted | KernelBorderStyle::Dashed)
        ) {
            patterns[i] = style.border_style[i];
        }
        if roles[i + 1] != 0 {
            #[cfg(not(any(target_os = "ios", exact_no_scene_colours)))]
            {
                inset |= u32::from(style.border_style[i] == 3) << i;
            }
            continue;
        }
        let color = paint.and_then(|p| p.borders[i]);
        *out = if color.is_none() && border.roles & 1 << i == 0 {
            // The core resolved this side: an inset shade or the box's colour.
            let (light, dark) = border.colours[i];
            [light, dark]
        } else if style.border_style[i] == 3 {
            [0, 1].map(|scheme| inset_color(color.map(|v| v[scheme]), i == 0 || i == 3))
        } else if color.is_none() && ink != 0 {
            roles[i + 1] = ink;
            [0; 2]
        } else {
            if let Some(pair) = color {
                #[cfg(all(exact_native, not(any(exact_host_appkit, target_os = "android"))))]
                {
                    accent |= selected & (2 << i);
                }
                pair
            } else {
                #[cfg(any(target_os = "ios", exact_no_scene_colours))]
                return Err("border needs a scene colour role".into());
                #[cfg(not(any(target_os = "ios", exact_no_scene_colours)))]
                {
                    roles[i + 1] = exact_scene::ColourRole::CanvasText as u8;
                    [0; 2]
                }
            }
        };
    }
    #[cfg(not(any(target_os = "ios", exact_no_scene_colours)))]
    if roles != [0; 5] || text_role != 0 || symbol_role != 0 {
        use exact_scene::{ColourRole, ColourRoles};
        let role = |id: u8| ColourRole::of(id.into()).ok_or("unknown scene colour role");
        let [bg, t, r, b, l] = roles;
        super::publication::side(
            sides,
            ColourRoles {
                node,
                background: role(bg)?,
                top: role(t)?,
                right: role(r)?,
                bottom: role(b)?,
                left: role(l)?,
                text: role(text_role)?,
                symbol_tint: role(symbol_role)?,
                inset,
                ..Default::default()
            },
        );
    }
    if !drawn {
        return Ok(None);
    }
    let [t, r, b, l] = widths;
    let [[tl, td], [rl, rd], [bl, bd], [ll, ld]] = colours;
    let [[tlx, tly], [trx, try_], [brx, bry], [blx, bly]] = corners;
    let styles = u32::from_le_bytes(patterns);
    #[cfg(all(exact_native, not(any(exact_host_appkit, target_os = "android"))))]
    let styles = styles | (accent << exact_scene::BorderPattern::ACCENT_SHIFT);
    if styles != 0 {
        super::publication::side(sides, exact_scene::BorderPattern::new(node, styles));
    }
    Ok(Some(exact_scene::Paint::new(
        node, light, dark, t, tl, td, r, rl, rd, b, bl, bd, l, ll, ld, tlx, tly, trx, try_, brx,
        bry, blx, bly,
    )))
}

#[cfg(not(exact_core_no_std))]
pub(super) struct VectorPaintData {
    pub site: u32,
    pub current: (u32, u32, u32),
    pub fill: (u32, u32, u32),
    pub stroke: (u32, u32, u32),
    #[cfg(exact_vectors)]
    pub metrics: [f32; 3],
}

#[cfg(not(exact_core_no_std))]
pub(super) fn resolve_vector_paint(
    kind: exact_scene::Kind,
    site: exact_core_plan::Site,
    row: &exact_core::scene_delta::TextNode,
    paint: Option<&exact_core_plan::paint::PaintInputs<'_>>,
    core: &exact_core_plan::paint::Reader<'_>,
    parent_site: impl Fn(exact_core::SlotId) -> Option<exact_core_plan::Site>,
) -> Result<VectorPaintData, String> {
    use exact_core_plan::paint::VectorColor;
    let is_label = |id: u8| {
        exact_schema::metrics::role_of(id)
            .is_some_and(|role| matches!(role.name, "CanvasText" | "label"))
    };
    let current = match row.layout {
        Some(l) if l.text.role_ink() => {
            if is_label((l.color - 1) as u8) {
                (0, 0, 0)
            } else if cfg!(feature = "vector-roles") {
                (2, l.color, l.color)
            } else {
                return Err(
                    "vector paint needs sRGB or light-dark colours; replace the platform or wide-gamut colour"
                        .into(),
                );
            }
        }
        Some(l) if l.text.paired_ink() => (1, l.color, l.dark),
        Some(l) if l.text.colour() => (1, l.color, l.color),
        _ => (0, 0, 0),
    };
    let mut fill = paint.and_then(|p| p.fill);
    let mut stroke = paint.and_then(|p| p.stroke);
    if kind == exact_scene::Kind::SvgPart && (fill.is_none() || stroke.is_none()) {
        let mut parent = row.layout.and_then(|l| l.parent);
        while let Some(pid) = parent {
            let Some(prow) = core.reader().get(pid) else {
                break;
            };
            if let Some(psite) = parent_site(pid) {
                if let Some(pp) = core.paint(psite.declaration, &prow, [0.; 2]) {
                    fill = fill.or(pp.fill);
                    stroke = stroke.or(pp.stroke);
                }
            }
            if fill.is_some() && stroke.is_some() {
                break;
            }
            parent = prow.layout.and_then(|l| l.parent);
        }
    }
    let resolve = |vc: VectorColor| -> Result<(u32, u32, u32), String> {
        match vc {
            VectorColor::None => Ok((1, 0, 0)),
            VectorColor::Current => Ok(current),
            VectorColor::Pair([l, d]) => Ok((1, l, d)),
            VectorColor::Role(r) if is_label(r - 1) => Ok((0, 0, 0)),
            VectorColor::Role(r) if cfg!(feature = "vector-roles") => {
                Ok((2, r.into(), r.into()))
            }
            VectorColor::Role(_) => Err(
                "vector paint needs sRGB or light-dark colours; replace the platform or wide-gamut colour"
                    .into(),
            ),
        }
    };
    let fill = resolve(fill.unwrap_or(VectorColor::Current))?;
    let stroke = resolve(stroke.unwrap_or(VectorColor::None))?;
    Ok(VectorPaintData {
        site: site.declaration,
        #[cfg(exact_vectors)]
        metrics: paint.map_or([0.; 3], |p| core::array::from_fn(|i| p.vector_metrics[i])),
        current,
        fill,
        stroke,
    })
}

#[cfg(exact_vectors)]
pub(super) fn project_vector_paint(
    _plan: &exact_plan::Plan,
    sides: &mut exact_scene::Sides,
    node: u32,
    kind: exact_scene::Kind,
    site: exact_core_plan::Site,
    row: &exact_core::scene_delta::TextNode,
    paint: Option<&exact_core_plan::paint::PaintInputs<'_>>,
    core: &exact_core_plan::paint::Reader<'_>,
    parent_site: impl Fn(exact_core::SlotId) -> Option<exact_core_plan::Site>,
) -> Result<(), String> {
    #[cfg(any(not(exact_core_product), exact_bound_path))]
    let path = if kind == exact_scene::Kind::SvgPart
        && exact_vector::lower::has_bound_path(_plan, site.declaration)
    {
        use base64::Engine as _;
        use exact_core::style_ir::StyleValue;
        use exact_core_plan::paint::{field, PaintField};
        use exact_schema::{NodeType, StyleId};
        let ty = _plan.node(exact_plan::NodesId(site.declaration)).node_type;
        let outline = match NodeType::from_wire(ty) {
            Some(NodeType::SvgRect | NodeType::SvgCircle | NodeType::SvgEllipse) => {
                exact_vector::lower::shape_wire(_plan, site.declaration, |key| {
                    let id = StyleId::from_bit(key.into())?;
                    if let Some(PaintField::VectorMetric(i)) = field(id.name()) {
                        return Some(paint?.vector_metrics[i as usize]);
                    }
                    let style = core.computed_style(row.id)?;
                    match if id == StyleId::Width {
                        style.width
                    } else {
                        style.height
                    } {
                        StyleValue::Length(n) => Some(n as f32 / 64.),
                        _ => None,
                    }
                })
            }
            _ => vector_path(ty, &row.properties),
        };
        outline
            .map(|bytes| base64::engine::general_purpose::STANDARD.encode(bytes))
            .unwrap_or_default()
    } else {
        String::new()
    };
    #[cfg(all(exact_core_product, not(exact_bound_path)))]
    let path = String::new();
    let data = resolve_vector_paint(kind, site, row, paint, core, parent_site)?;
    super::publication::insert(
        sides,
        exact_scene::VectorPaint::new(
            node,
            data.site,
            data.current.0,
            data.current.1,
            data.current.2,
            data.fill.0,
            data.fill.1,
            data.fill.2,
            data.stroke.0,
            data.stroke.1,
            data.stroke.2,
            data.metrics[0],
            data.metrics[1],
            data.metrics[2],
        ),
        path,
    );
    Ok(())
}

#[cfg(exact_canvas_images)]
pub(super) fn image_tint(
    sides: &mut exact_scene::Sides,
    node: u32,
    row: &exact_core::scene_delta::TextNode,
    tint: exact_core_plan::paint::Tint,
) -> Result<[u32; 2], String> {
    use exact_core_plan::paint::Tint;
    let role = match tint {
        Tint::Pair(pair) => return Ok(pair),
        Tint::Role(id) => id,
        Tint::Current => match row.layout {
            Some(layout) if layout.text.role_ink() => layout.color as u8,
            Some(layout) if layout.text.colour() => {
                return Ok(layout.text.ink(layout.color, layout.dark));
            }
            _ => {
                #[cfg(not(any(target_os = "ios", exact_no_scene_colours)))]
                {
                    exact_scene::ColourRole::CanvasText as u8
                }
                #[cfg(any(target_os = "ios", exact_no_scene_colours))]
                {
                    return Err("raster tint needs a scene colour role".into());
                }
            }
        },
    };
    #[cfg(not(any(target_os = "ios", exact_no_scene_colours)))]
    {
        use exact_scene::{ColourRole, ColourRoles, Side};
        let (row, _) = ColourRoles::of_mut(sides)
            .entry(node.into())
            .or_insert_with(|| {
                (
                    ColourRoles {
                        node,
                        ..Default::default()
                    },
                    String::new(),
                )
            });
        row.tint = ColourRole::of(role.into()).ok_or("unknown raster tint role")?;
    }
    #[cfg(any(target_os = "ios", exact_no_scene_colours))]
    return Err(alloc::format!("raster tint requires colour role {role}"));
    #[cfg(not(any(target_os = "ios", exact_no_scene_colours)))]
    Ok([0; 2])
}

#[cfg(feature = "development")]
pub(super) fn unsupported_colours(plan: &exact_plan::Plan) -> Vec<(u32, &'static str, String)> {
    use exact_core_plan::vocab::StyleId;
    use exact_plan::{BindingKind, Opcode, StrId};
    let mut out = Vec::new();
    for (i, node) in plan.nodes.iter().enumerate() {
        for b_id in node.bindings.iter() {
            let b = plan.binding(b_id);
            if b.kind != BindingKind::Style {
                continue;
            }
            let css = match StyleId::from_bit(u32::from(b.id)).map(|id| id.name()) {
                Some("background_color") => "background-color",
                Some("text_color") => "color",
                Some("border_color") => "border-color",
                Some("border_top_color") => "border-top-color",
                Some("border_right_color") => "border-right-color",
                Some("border_bottom_color") => "border-bottom-color",
                Some("border_left_color") => "border-left-color",
                _ => continue,
            };
            let Some(id) = exact_core_plan::direct(&plan.read_code_at(b.expr).0, Opcode::Str)
            else {
                continue;
            };
            let raw = plan.str(StrId(id));
            if raw.trim_start().starts_with("color(") {
                out.push((i as u32, css, raw.to_owned()));
            }
        }
    }
    out
}

#[cfg(test)]
#[path = "border_tests.rs"]
mod tests;

/// The path row transports a bounded, parsed record. Empty means no outline.
#[cfg(all(exact_vectors, any(not(exact_core_product), exact_bound_path)))]
fn vector_path(ty: u8, properties: &exact_core::scene_delta::Properties) -> Option<Vec<u8>> {
    use exact_core::scene_delta::columns::Value;
    let set = properties.carried()?;
    use exact_schema::{NodeType, PropId};
    use exact_vector::lower::{line_coordinate, line_wire, path_wire, points_wire};
    let get = |key: PropId| set.get(key as u16);
    match NodeType::from_wire(ty) {
        Some(NodeType::SvgLine) => line_wire([PropId::X1, PropId::Y1, PropId::X2, PropId::Y2].map(
            |key| match get(key) {
                Some(Value::Int(n)) => *n as f32,
                Some(Value::Float(n)) => f64::from_bits(*n) as f32,
                Some(Value::Str(t)) => t.with_str(line_coordinate),
                _ => 0.,
            },
        )),
        Some(shape @ (NodeType::SvgPolygon | NodeType::SvgPolyline)) => match get(PropId::Points) {
            Some(Value::Str(t)) => t.with_str(|s| points_wire(s, shape == NodeType::SvgPolygon)),
            _ => None,
        },
        _ => match get(PropId::D) {
            Some(Value::Str(d)) => d.with_str(path_wire),
            _ => None,
        },
    }
}
