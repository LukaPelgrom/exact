//! What each node carries, for a comparison with the current engine's properties.
use super::*;
use exact_core::scene_delta::{
    columns::{Set, Value},
    Properties, Text,
};
use exact_core_plan::vocab::PropId;

impl<const DATA: bool, const EDITS: bool, const ROUTES: bool, const SELECT: u32>
    CoreEngine<DATA, EDITS, ROUTES, SELECT>
{
    /// The session's journal lines, for a comparison of what each engine journals.
    #[doc(hidden)]
    pub fn journal_lines(&self) -> Vec<String> {
        let session = self.session.as_ref();
        session.map_or(vec![], |session| session.journal().to_vec())
    }
    fn properties(&self, node: u32) -> Option<exact_core::scene_delta::Properties> {
        let reader = self.session.as_ref()?.reader();
        let id = self
            .view
            .numbers
            .id(node)
            .or_else(|| reader.resolve(node))?;
        Some(reader.get(id)?.properties)
    }

    /// The carried columns of the node a host numbers `node`: each property ordinal and
    /// its value written as the kernel's property value of that kind is.
    #[doc(hidden)]
    pub fn carried(&self, node: u32) -> Vec<(u16, String)> {
        let Some(set) = self.properties(node).and_then(|props| props.carried()) else {
            return vec![];
        };
        let shown = |value: &Value| match value {
            Value::Str(s) => s.try_string().unwrap_or_default(),
            Value::Bool(b) => b.to_string(),
            Value::Int(n) => n.to_string(),
            Value::Float(bits) => format!("{:?}", f64::from_bits(*bits)),
        };
        (set.rows().iter())
            .map(|(column, value)| (*column, shown(value)))
            .collect()
    }
}

pub(super) fn column_text(set: &dyn Set, key: PropId) -> Option<&Text> {
    match set.get(key as u16)? {
        Value::Str(text) => Some(text),
        _ => None,
    }
}

pub(super) fn owned_text(props: &Properties, key: PropId) -> Option<String> {
    column_text(props.carried()?.as_ref(), key)?
        .try_string()
        .ok()
}

/// One representation in an authored drag assertion (LLP 1263.003 D1).
#[cfg(all(feature = "development", not(exact_core_no_std)))]
pub enum Offered {
    /// A public text format or a local type and its exact data.
    Value(String, String),
    /// A bundled file path and its requested export name.
    File(String, String),
}

#[cfg(all(feature = "development", not(exact_core_no_std)))]
impl CoreEngine {
    /// Read the published properties without starting a lift or consulting a provider.
    pub fn offered(&self, node: u32) -> Result<Vec<Offered>, String> {
        let props = self
            .properties(node)
            .ok_or("drag source is no longer mounted")?;
        let Some(offer) = crate::transfer::offer(&props)? else {
            return Ok(Vec::new());
        };
        let [a, b, c, d, e] = [
            offer.plain_end,
            offer.html_end,
            offer.type_end,
            offer.data_end,
            offer.assets_end,
        ]
        .map(|n| n as usize);
        let text = &offer.payload;
        if offer.files {
            return Ok(text[d..e]
                .lines()
                .zip(text[e..].lines())
                .map(|(p, n)| Offered::File(p.into(), n.into()))
                .collect());
        }
        Ok([
            ("text/plain", &text[..a]),
            ("text/html", &text[a..b]),
            (&text[b..c], &text[c..d]),
        ]
        .into_iter()
        .filter(|(k, v)| !k.is_empty() && (!v.is_empty() || k.starts_with("x-exact/")))
        .map(|(k, v)| Offered::Value(k.into(), v.into()))
        .collect())
    }
}

/// The native button's stacking policy is read only in a product with carried columns.
pub(super) fn button_policy(properties: &Properties) -> bool {
    button_policy_in(properties.carried().as_deref())
}

pub(super) fn button_policy_in(set: Option<&dyn Set>) -> bool {
    let Some(set) = set else {
        return false;
    };
    let Some(style) = column_text(set, PropId::ButtonStyle) else {
        return false;
    };
    let disabled = matches!(set.get(PropId::Disabled as u16), Some(Value::Bool(true)));
    style.with_str(|word| exact_schema::paint_order::button_policy(word, disabled))
}

/// An HTML rule is a native separator in an AppKit menu (LLP 1253.001 D1).
#[cfg(exact_native)]
pub(super) fn separator_role(kind: exact_scene::Kind, properties: &Properties) -> Option<u32> {
    use exact_core::scene_delta::StringProperty;
    (cfg!(exact_host_appkit)
        && kind == exact_scene::Kind::Box
        && properties
            .string(StringProperty::SemanticTag)
            .is_some_and(|tag| tag == "hr"))
    .then_some(exact_scene::Role::Separator as u32)
}

/// Audio shares the source and transport flags of its VideoMedia row.
#[cfg(exact_native)]
pub(super) fn publish_media(
    sides: &mut exact_scene::Sides,
    node: u32,
    properties: &Properties,
    fit: u32,
) -> Result<(), exact_core::CoreFault> {
    use exact_core::scene_delta::StringProperty;
    let Some(set) = properties.carried() else {
        return Ok(());
    };
    if properties
        .string(StringProperty::SemanticTag)
        .is_some_and(|tag| tag == "audio")
    {
        #[cfg(not(exact_audio))]
        return Ok(());
        #[cfg(exact_audio)]
        {
            let number = |id: PropId| match set.get(id as u16) {
                Some(Value::Float(bits)) if f64::from_bits(*bits).is_finite() => {
                    f64::from_bits(*bits) as f32
                }
                Some(Value::Int(n)) => *n as f32,
                _ => 1.,
            };
            let volume = number(PropId::Volume).clamp(0., 1.);
            let rate = number(PropId::PlaybackRate).clamp(0.25, 4.);
            crate::publication::side(sides, exact_scene::AudioPlayback::new(node, volume, rate));
        }
    }
    let src = match set.get(PropId::Src as u16) {
        Some(Value::Str(s)) => s.try_string()?,
        _ => String::new(),
    };
    let flags = video_flags(set.as_ref(), &src);
    crate::publication::insert(sides, exact_scene::VideoMedia::new(node, flags, fit), src);
    Ok(())
}

#[cfg(any(test, exact_native))]
fn video_flags(set: &dyn Set, src: &str) -> u32 {
    let has_scheme = src.split_once(':').is_some_and(|(s, _)| {
        !s.is_empty()
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
    });
    let enabled = |id: PropId| matches!(set.get(id as u16), Some(Value::Bool(true)));
    let paused = match set.get(PropId::Paused as u16) {
        Some(Value::Bool(v)) => *v,
        _ => !enabled(PropId::Autoplay),
    };
    u32::from(paused)
        | (u32::from(enabled(PropId::Loop)) << 1)
        | (u32::from(enabled(PropId::Muted)) << 2)
        | (u32::from(enabled(PropId::Playsinline)) << 3)
        | (u32::from(!src.is_empty() && !has_scheme) << 4)
        | (u32::from(enabled(PropId::Controls)) << 5)
}

#[cfg(test)]
mod video_tests;

#[cfg(exact_native)]
const ARRANGEMENTS: bool = cfg!(any(not(exact_core_product), exact_arrangement));

#[cfg(exact_native)]
pub(super) fn controller_child(scene: &exact_scene::Snapshot, node: u32) -> bool {
    if node == 0 {
        return false;
    }
    let arranged = ARRANGEMENTS
        && scene.parent(node).is_some_and(|id| {
            scene
                .row::<exact_scene::NativeViewData>(id)
                .is_some_and(|(_, p)| p.starts_with("arranged-panes\0"))
                && scene.item(id).is_some_and(|item| {
                    item.children.len() == 2
                        && item.children.iter().all(|&c| {
                            scene
                                .item(c)
                                .is_some_and(|r| r.node.kind == exact_scene::Kind::Scroll as u32)
                        })
                })
        });
    arranged
        || scene
            .rows::<exact_scene::ChromeItem>()
            .values()
            .any(|(item, _)| item.results == node)
}

/// Read `<native-view>` module tag and serialized props JSON packed as `"{tag}\0{props_json}"` (`LLP 1024`).
#[cfg(exact_native)]
pub(super) fn native_view_payload(
    kind: exact_scene::Kind,
    properties: &Properties,
) -> Option<String> {
    if kind != exact_scene::Kind::NativeView {
        if !ARRANGEMENTS || kind != exact_scene::Kind::Box {
            return None;
        }
        let set = properties.carried()?;
        let hatch = column_text(set.as_ref(), PropId::Hatch)?;
        let data = column_text(set.as_ref(), PropId::Dataset);
        if *hatch == "navigation-bar" {
            return data?.with_str(|dataset| Some(format!("navigation-bar\0{dataset}")));
        }
        if *hatch != "arranged-panes" {
            return None;
        }
        let panes = |dataset: &str| {
            exact_core_plan::presentation::uses_native_panes(dataset)
                .then(|| format!("arranged-panes\0{dataset}"))
        };
        return data.map_or_else(|| panes("{}"), |data| data.with_str(panes));
    }
    let set = properties.carried()?;
    let tag = column_text(set.as_ref(), PropId::NativeViewModuleName)?
        .try_string()
        .ok()?;
    if tag.is_empty() {
        return None;
    }
    let props =
        column_text(set.as_ref(), PropId::NativeViewProps).and_then(|s| s.try_string().ok());
    Some(format!("{tag}\0{}", props.as_deref().unwrap_or("{}")))
}

/// Read a declared UIKit element hatch and its serialized dataset JSON packed as
/// `"{hatch}\0{dataset_json}"` (`LLP 1075.003.000`).
#[cfg(all(exact_native, exact_hatches))]
pub(super) fn hatch_payload(
    kind: exact_scene::Kind,
    properties: &Properties,
    plan: &exact_plan::Plan,
    uikit: bool,
) -> Option<String> {
    if !uikit || kind == exact_scene::Kind::NativeView {
        return None;
    }
    let set = properties.carried()?;
    let hatch = column_text(set.as_ref(), PropId::Hatch)?;
    if *hatch == "arranged-panes" {
        return None;
    }
    let ios = exact_plan::Plan::hatch_platform_bit("ios");
    let declared = hatch.with_str(|word| {
        !word.is_empty()
            && plan
                .hatches
                .iter()
                .any(|h| plan.str(h.word) == word && (h.platforms & ios) != 0)
    });
    if !declared {
        return None;
    }
    let tag = hatch.try_string().ok()?;
    let props = column_text(set.as_ref(), PropId::Dataset).and_then(|s| s.try_string().ok());
    Some(format!("{tag}\0{}", props.as_deref().unwrap_or("{}")))
}

/// The terminal supplies a decoded chord. Only the native wire format uses
/// line feeds to separate the chord from the other fields.
#[cfg(any(exact_native, not(exact_core_no_std)))]
pub(super) fn keyboard_event<'a>(
    chord: &'a str,
    native: Option<(&str, bool, bool)>,
) -> (&'a str, exact_plan::Value) {
    let (mut shift, mut ctrl, mut alt, mut meta) = (false, false, false, false);
    let mut rest = chord;
    while let Some((name, key)) = rest.split_once('+').filter(|(_, k)| !k.is_empty()) {
        match name {
            "Shift" => shift = true,
            "Control" => ctrl = true,
            "Alt" => alt = true,
            "Meta" => meta = true,
            _ => break,
        }
        rest = key;
    }
    if native.is_none() && rest == "Space" {
        rest = " ";
    }
    let record = keyboard_record(rest, [shift, ctrl, alt, meta], native.unwrap_or_default());
    (rest, record)
}

#[cfg(any(exact_native, not(exact_core_no_std)))]
pub(super) fn keyboard_record(
    key: &str,
    [shift, ctrl, alt, meta]: [bool; 4],
    (code, repeat, is_composing): (&str, bool, bool),
) -> exact_plan::Value {
    use exact_plan::Value;
    Value::record(vec![
        Value::str(key),
        Value::Bool(shift),
        Value::Bool(ctrl),
        Value::Bool(alt),
        Value::Bool(meta),
        Value::str(code),
        Value::Bool(repeat),
        Value::Bool(is_composing),
    ])
}

/// Parse the wire keyboard record (`chord[\ncode\nrepeat[\nisComposing]]`).
#[cfg(exact_native)]
pub(super) fn parse_keyboard_event(payload: &str) -> Option<(String, exact_plan::Value)> {
    let mut lines = payload.split('\n');
    let chord = lines.next().filter(|s| !s.is_empty())?;
    let (mut code, mut repeat, mut is_composing) = ("", false, false);
    if let Some(c) = lines.next() {
        if !c.bytes().all(|b| b.is_ascii_alphanumeric()) {
            return None;
        }
        code = c;
        let flag = |line: Option<&str>| match line? {
            "true" => Some(true),
            "false" => Some(false),
            _ => None,
        };
        repeat = flag(lines.next())?;
        if let Some(comp) = lines.next() {
            is_composing = flag(Some(comp))?;
        }
        if lines.next().is_some() {
            return None;
        }
    }
    let (key, record) = keyboard_event(chord, Some((code, repeat, is_composing)));
    Some((key.to_owned(), record))
}

/// Carried material / Liquid Glass / native button-style state (`LLP 1053.000`, `LLP 1069.011`).
#[cfg(exact_native)]
pub(super) fn material_row_in(
    node: u32,
    kind: exact_scene::Kind,
    set: Option<&dyn Set>,
    computed_style: Option<&exact_core::style_ir::ComputedStyle>,
    glass_tint: Option<[u32; 2]>,
) -> Option<exact_scene::Material> {
    use exact_core::style_ir::{Display, FlexDirection, StyleValue};
    let style_index = |key, names: &[&str]| {
        set.and_then(|s| column_text(s, key))
            .and_then(|text| text.with_str(|name| names.iter().position(|&s| s == name)))
            .map_or(0, |index| (index + 1) as u32)
    };
    let material = style_index(PropId::BackgroundMaterial, exact_schema::MATERIALS);
    let resolve_auto_gap = || -> f32 {
        let Some(style) = computed_style else {
            return 0.0;
        };
        let gap_px = |raw: StyleValue| match raw {
            StyleValue::Length(u) => (u as f32 / 64.0).clamp(0.0, 10000.0),
            StyleValue::Points(b) if f32::from_bits(b).is_finite() => {
                f32::from_bits(b).clamp(0.0, 10000.0)
            }
            _ => 0.0,
        };
        match (style.display, style.flex_direction) {
            (Display::Flex, FlexDirection::Row | FlexDirection::RowReverse) => gap_px(style.gap[1]),
            (Display::Flex, _) => gap_px(style.gap[0]),
            (Display::Grid, _) => gap_px(style.gap[0]).min(gap_px(style.gap[1])),
            _ => 0.0,
        }
    };
    let (group, group_spacing) = match set.and_then(|s| s.get(PropId::GlassGroup as u16)) {
        Some(Value::Float(bits)) => match f64::from_bits(*bits) {
            v if !v.is_finite() => (0, 0.0),
            v if v == -1.0 => (1, resolve_auto_gap()),
            v => (2, (v as f32).clamp(0.0, 10000.0)),
        },
        Some(Value::Int(-1)) => (1, resolve_auto_gap()),
        Some(Value::Int(v)) => (2, (*v as f32).clamp(0.0, 10000.0)),
        _ => (0, 0.0),
    };
    let button_style = if kind == exact_scene::Kind::Button {
        style_index(PropId::ButtonStyle, exact_schema::BUTTON_STYLES)
    } else {
        0
    };
    #[cfg(exact_button_metrics)]
    let control_size = computed_style.map_or(0, |s| s.button_configuration()[1]);
    #[cfg(not(exact_button_metrics))]
    let control_size = 0;
    let button_style = button_style.max(u32::from(control_size != 0));
    // `-exact-glass-tint` and `glassInteractive` apply only while a glass material
    // (`glass` = 21, `glass-clear` = 22) or glass button style (`9..=12`) is active.
    let is_glass = matches!(material, 21 | 22) || matches!(button_style, 9..=12);
    let interactive = match (
        is_glass,
        set.and_then(|s| s.get(PropId::GlassInteractive as u16)),
    ) {
        (true, Some(Value::Bool(false))) => 1,
        (true, Some(Value::Bool(true))) => 2,
        _ => 0,
    };
    let (tinted, tint_light, tint_dark) = match (is_glass, glass_tint) {
        (true, Some([l, d])) => (1, l, d),
        _ => (0, 0, 0),
    };
    (material != 0 || group != 0 || button_style != 0).then(|| {
        exact_scene::Material::new(
            node,
            material,
            group,
            group_spacing,
            interactive,
            tinted,
            tint_light,
            tint_dark,
            button_style,
            control_size,
        )
    })
}

/// All visible outer & `inset` `box-shadow` layers (1..=8) encoded via schema-generated `EXSH`
/// wire payload (`Table::BoxShadow`, `LLP 1258.003` D2, `P11`).
#[cfg(exact_native)]
pub(super) fn box_shadow_row(
    node: u32,
    paint: Option<&exact_core_plan::paint::PaintInputs<'_>>,
) -> Option<(exact_scene::BoxShadow, String)> {
    let paint = paint?;
    let layers = paint
        .owned_shadows
        .as_ref()
        .map_or(paint.shadows, |list| list.layers());
    let mut out = Vec::new();
    let finite = |v: f32| if v.is_finite() { v } else { 0.0 };
    for layer in layers.iter().take(exact_scene::shadow::SHADOW_MAX_LAYERS) {
        let [light_rgba, dark_rgba] = match layer.colour {
            exact_core_plan::paint::ShadowColour::Fixed(c) => [c, c],
            exact_core_plan::paint::ShadowColour::Pair(pair) => pair,
        };
        if (light_rgba | dark_rgba) & 0xff == 0 {
            continue;
        }
        let [x, y, blur, spread] = layer.geometry.map(f32::from_bits);
        out.push(exact_scene::shadow::ShadowLayer {
            inset: layer.inset,
            offset_x: finite(x),
            offset_y: finite(y),
            blur: finite(blur).max(0.0),
            spread: finite(spread),
            light_rgba,
            dark_rgba,
        });
    }
    (!out.is_empty()).then(|| {
        exact_scene::shadow::encode_base64_wire(&out)
            .ok()
            .map(|wire| (exact_scene::BoxShadow::new(node), wire))
    })?
}

/// Sanitize a range value using the HTML `input type="range"` algorithm (`kernel/style/src/control.rs`).
#[cfg(any(exact_native, feature = "form-controls"))]
pub(super) fn range_bounds_from_props(properties: &Properties) -> (f64, f64, Option<f64>) {
    let Some(set) = properties.carried() else {
        return (0.0, 100.0, Some(1.0));
    };
    let num = |id: PropId| -> Option<f64> {
        match set.get(id as u16)? {
            Value::Str(s) => s.with_str(|t| t.trim().parse::<f64>().ok().filter(|n| n.is_finite())),
            Value::Int(n) => Some(*n as f64),
            Value::Float(bits) => Some(f64::from_bits(*bits)).filter(|n| n.is_finite()),
            _ => None,
        }
    };
    let min = num(PropId::Min).unwrap_or(0.0);
    let max = num(PropId::Max).unwrap_or(100.0).max(min);
    let is_any = column_text(set.as_ref(), PropId::Step)
        .is_some_and(|s| s.with_str(|t| t.trim().eq_ignore_ascii_case("any")));
    let step = (!is_any).then(|| num(PropId::Step).filter(|n| *n > 0.0).unwrap_or(1.0));
    (min, max, step)
}

#[cfg(any(exact_native, feature = "form-controls"))]
pub(super) fn sanitize_range_value(min: f64, max: f64, step: Option<f64>, value: f64) -> f64 {
    let clamped = value.clamp(min, max);
    let Some(step) = step else {
        return clamped;
    };
    #[cfg(not(exact_core_no_std))]
    let (floor, round) = (f64::floor, f64::round);
    #[cfg(exact_core_no_std)]
    let (floor, round) = (libm::floor, libm::round);
    let tidy = |x: f64| round(x * 1e9) / 1e9;
    let mut snapped = min + floor((clamped - min) / step + 0.5) * step;
    if snapped > max && (tidy(snapped) != max || tidy(min) != min || tidy(step) != step) {
        snapped -= step;
    }
    tidy(snapped).clamp(min, max)
}

/// Shared form-control row and authored state for native controls
/// (`LLP 1258.001` D1, `P11`). Emits nothing for unpresented `Radio`.
#[cfg(exact_native)]
pub(super) fn form_control_row(
    node: u32,
    kind: exact_scene::Kind,
    properties: &Properties,
    authored_state: &mut (u32, u32),
) -> Option<exact_scene::FormControl> {
    use exact_scene::{FormControl, Kind};
    match kind {
        Kind::Checkbox | Kind::Switch => {
            let crate::forms::FormState::Toggle { checked, mixed } =
                crate::forms::FormState::read(kind, properties)?
            else {
                return None;
            };
            if checked {
                authored_state.0 |= exact_scene::state::CHECKED;
            }
            let flags = u32::from(checked) | (u32::from(mixed) << 1);
            Some(FormControl::new(node, flags, 0.0, 0.0, 1.0, 1.0))
        }
        #[cfg(any(not(exact_core_product), exact_file_input))]
        Kind::File => {
            let m = u32::from(properties.flag(PropId::Multiple as u16) == Some(true));
            Some(FormControl::new(node, m << 5, 0., 0., 0., 0.))
        }
        #[cfg(any(not(exact_core_product), exact_date_input))]
        Kind::Date | Kind::Time => {
            let set = properties.carried()?;
            let bound = |id| {
                let text = column_text(set.as_ref(), id)?;
                if kind == Kind::Time {
                    text.with_str(exact_core_plan::clock_minutes).map(f32::from)
                } else {
                    text.with_str(exact_stdlib::time::iso_day).map(|d| d as f32)
                }
            };
            let (min, max) = (bound(PropId::Min), bound(PropId::Max));
            let flags = (u32::from(min.is_some()) << 3) | (u32::from(max.is_some()) << 4);
            (flags != 0).then(|| {
                FormControl::new(
                    node,
                    flags,
                    0.0,
                    min.unwrap_or(0.0),
                    max.unwrap_or(0.0),
                    0.0,
                )
            })
        }
        Kind::Range => {
            let crate::forms::FormState::Range {
                value,
                min,
                max,
                step,
            } = crate::forms::FormState::read(kind, properties)?
            else {
                return None;
            };
            let span = (max - min).max(0.0);
            if span > 0.0 {
                authored_state.0 |= exact_scene::state::VALUED;
                authored_state.1 = (((value - min) / span).clamp(0.0, 1.0) * 1e6 + 0.5) as u32;
            }
            Some(FormControl::new(
                node,
                1 << 2,
                value as f32,
                min as f32,
                max as f32,
                step.unwrap_or(0.0) as f32,
            ))
        }
        _ => None,
    }
}

/// Carried `PropId::AccessibilityKeyShortcuts` string (`Table::Shortcut`, `LLP 1258.001` D2).
#[cfg(exact_native)]
pub(super) fn shortcut_prop(properties: &Properties) -> Option<String> {
    owned_text(properties, PropId::AccessibilityKeyShortcuts).filter(|v| !v.trim().is_empty())
}

#[cfg(exact_native)]
pub(super) fn uses_reorder(uses: &exact_core_plan::Counts) -> bool {
    uses.contains_key("handlers.event.reorderdrop")
        || uses.contains_key("prop.reorderFor")
        || uses.contains_key("prop.reorderGroup")
}

#[cfg(exact_native)]
impl<const SELECT: u32> crate::publication::Sites<SELECT> {
    /// Refresh rows exist only for scrollers with an authored pull handler or spinner state.
    pub(super) fn publish_refresh(
        &self,
        sides: &mut exact_scene::Sides,
        node: u32,
        kind: exact_scene::Kind,
        declaration: u32,
        properties: &Properties,
    ) {
        if !self.refresh || kind != exact_scene::Kind::Scroll {
            return;
        }
        let has_handler = declaration != exact_core_plan::lists::VIEW
            && self
                .plan
                .node(exact_plan::NodesId(declaration))
                .handlers
                .iter()
                .any(|id| self.plan.handler(id).event == exact_plan::EventKind::Refresh);
        let carried = properties.carried();
        let refreshing_prop = carried
            .as_ref()
            .and_then(|set| set.get(PropId::Refreshing as u16));
        if !has_handler && refreshing_prop.is_none() {
            return;
        }
        let refreshing = matches!(refreshing_prop, Some(Value::Bool(true)));
        let flags = u32::from(refreshing) | (u32::from(has_handler) << 1);
        crate::publication::side(sides, exact_scene::Refresh::new(node, flags));
    }
}

/// An identity transform still needs a row when it carries a presentation policy.
#[cfg(exact_native)]
pub(super) fn transform_row(
    node: u32,
    paint: Option<&exact_core_plan::paint::PaintInputs<'_>>,
    policy: exact_core_plan::presentation::Presentation,
) -> Option<exact_scene::Transform> {
    let scale = paint
        .and_then(|p| p.scale)
        .filter(|n| n.is_finite())
        .unwrap_or(1.0);
    let [mut tx, mut ty] = paint.and_then(|p| p.translate).unwrap_or_default();
    let mut policy = policy;
    if let Some(paint) = paint {
        // Keep the same policy and keys. The next change starts at the model
        // value reached during direct manipulation, including a reversal.
        if let Some(list) = paint.transition {
            list.apply(&mut policy);
        }
        if paint.skip_transition[0] {
            // Distinguish none from a zero-duration linear transition.
            let disabled = exact_scene::TransitionTiming {
                curve: u32::MAX,
                ..Default::default()
            };
            policy.timing = [disabled; 4];
            policy.background = disabled;
            policy.rotate = disabled;
        }
        if let Some(duration) = paint.layout_duration {
            policy.layout.duration = duration;
        }
        if paint.skip_transition[1] {
            policy.layout = Default::default();
        }
    }
    if let Some([x, y]) = paint.and_then(|p| p.scale_origin) {
        // Scaling around P with a centre-anchored layer adds (P - centre) * (1 - scale).
        tx += x * (1. - scale);
        ty += y * (1. - scale);
        // Recomputing the pivot on resize is not a translate transition.
        policy.transitions &= !4;
        if policy.transitions & 1 != 0 {
            policy.transitions |= 32;
        }
    }
    let [tx_pct, ty_pct] = paint.and_then(|p| p.translate_percent).unwrap_or_default();
    let tz = paint.and_then(|p| p.translate_z).unwrap_or(0.0);
    let [tx, ty, tx_pct, ty_pct, tz] =
        [tx, ty, tx_pct, ty_pct, tz].map(|v| if v.is_finite() { v } else { 0.0 });
    let ([axis_x, axis_y, axis_z], angle) = paint
        .and_then(|p| p.rotation)
        .map(exact_core_plan::paint::Rotation::transform)
        .unwrap_or(exact_core_plan::paint::IDENTITY_ROTATION);
    if [tx, ty, tx_pct, ty_pct, tz, angle] == [0.0; 6] && scale == 1.0 && !policy.styled() {
        return None;
    }
    Some(exact_scene::Transform::new(
        node,
        tx,
        ty,
        tx_pct,
        ty_pct,
        tz,
        scale,
        angle,
        axis_x,
        axis_y,
        axis_z,
        policy.continuous.into(),
        policy.touch,
        policy.transitions,
        policy.timing[0],
        policy.timing[1],
        policy.timing[2],
        policy.timing[3],
        policy.layout,
        policy.rotate,
        policy.background,
    ))
}

/// Only non-default styles or hidden edges need a presenter (LLP 1172.002 E7).
#[cfg(exact_native)]
pub(super) fn scroll_edge_row(
    node: u32,
    paint: Option<&exact_core_plan::paint::PaintInputs<'_>>,
) -> Option<exact_scene::ScrollEdge> {
    let paint = paint?;
    let (effect, soft, hard) =
        exact_schema::ScrollEdgeEffect::unpack_style(paint.scroll_edge_effect);
    let hidden = u32::from(paint.scroll_edge_hidden);
    (effect | soft | hard | hidden != 0)
        .then(|| exact_scene::ScrollEdge::new(node, effect, soft, hard, hidden))
}

/// Tactile press feedback (`press_opacity`, `press_opacity_to`, `press_scale`,
/// `press_background_color`) projected onto `Table::PressFeedback`. Returns `None` when
/// every press property is absent or at its resting default.
#[cfg(exact_native)]
pub(super) fn press_feedback_row(
    node: u32,
    paint: Option<&exact_core_plan::paint::PaintInputs<'_>>,
) -> Option<exact_scene::PressFeedback> {
    use exact_scene::motion::press_flag;
    let paint = paint?;
    let (mut flags, mut opacity, mut scale) = (0u32, 1.0, 1.0);
    if let Some(abs) = paint.press_opacity_to.filter(|v| v.is_finite()) {
        flags |= press_flag::HAS_OPACITY | press_flag::OPACITY_ABSOLUTE;
        opacity = abs.clamp(0.0, 1.0);
    } else if let Some(mul) = paint
        .press_opacity
        .filter(|v| exact_core_plan::paint::press_opacity_active(*v))
    {
        flags |= press_flag::HAS_OPACITY;
        opacity = mul.clamp(0.0, 1.0);
    }
    if let Some(s) = paint
        .press_scale
        .filter(|v| exact_core_plan::paint::press_scale_active(*v))
    {
        flags |= press_flag::HAS_SCALE;
        scale = s;
    }
    let (bg_light, bg_dark) = match paint.press_background_color {
        Some([l, d]) => {
            flags |= press_flag::HAS_BG;
            (l, d)
        }
        None => (0, 0),
    };
    (flags != 0)
        .then(|| exact_scene::PressFeedback::new(node, opacity, scale, bg_light, bg_dark, flags))
}

/// Resolved CSS keyframe animations (`animation` and `-exact-exit-animation`) projected onto
/// `Table::KeyframeAnim` via compact `EXKA` v1 base64 wire.
#[cfg(exact_native)]
pub(super) fn keyframe_anim_row(
    node: u32,
    paint: Option<&exact_core_plan::paint::PaintInputs<'_>>,
) -> Result<Option<(exact_scene::KeyframeAnim, String)>, String> {
    use exact_core_plan::paint::{AnimEasing, AnimEntry};
    use exact_scene::motion::{anim_flag, encode_base64_wire, WireAnim, WireEasing, WireStop};
    let Some(paint) = paint else {
        return Ok(None);
    };
    let [enter, exit] = &paint.animations;
    if enter.is_empty() && exit.is_empty() {
        return Ok(None);
    }
    let map_easing = |e: AnimEasing| match e {
        AnimEasing::Linear => WireEasing::Linear,
        AnimEasing::Ease => WireEasing::Ease,
        AnimEasing::EaseIn => WireEasing::EaseIn,
        AnimEasing::EaseOut => WireEasing::EaseOut,
        AnimEasing::EaseInOut => WireEasing::EaseInOut,
        AnimEasing::CubicBezier([x1, y1, x2, y2]) => WireEasing::CubicBezier {
            x1: f32::from_bits(x1),
            y1: f32::from_bits(y1),
            x2: f32::from_bits(x2),
            y2: f32::from_bits(y2),
        },
    };
    let map_entries = |slice: &[AnimEntry]| -> Vec<WireAnim> {
        slice
            .iter()
            .map(|e| WireAnim {
                name: e.name.as_ref().into(),
                duration_ms: f32::from_bits(e.duration_ms),
                delay_ms: f32::from_bits(e.delay_ms),
                iterations: f32::from_bits(e.iterations),
                infinite: e.infinite,
                paused: e.paused,
                direction: e.direction,
                fill_mode: e.fill_mode,
                easing: map_easing(e.easing),
                stops: e
                    .stops
                    .iter()
                    .map(|s| WireStop {
                        offset: f32::from_bits(s.offset),
                        easing: s.easing.map(map_easing),
                        opacity: s.opacity.map(f32::from_bits),
                        translate: s.translate.map(|t| t.map(f32::from_bits)),
                        scale: s.scale.map(f32::from_bits),
                        rotate: s.rotate.map(f32::from_bits),
                        background: s.background,
                    })
                    .collect(),
            })
            .collect()
    };
    let enter_wire = map_entries(enter);
    let exit_wire = map_entries(exit);
    let flags = u32::from(!enter_wire.is_empty()) * anim_flag::HAS_ENTER
        | u32::from(!exit_wire.is_empty()) * anim_flag::HAS_EXIT;
    let wire = encode_base64_wire(&enter_wire, &exit_wire)
        .map_err(|e| format!("node {node} keyframe animation wire encoding failed: {e}"))?;
    Ok(Some((exact_scene::KeyframeAnim::new(node, flags), wire)))
}

#[cfg(all(exact_native, exact_host_appkit))]
pub(super) fn uses_pointer(uses: &exact_core_plan::Counts) -> bool {
    [
        "style.cursor",
        "handlers.event.pointerdown",
        "handlers.event.pointermove",
        "handlers.event.pointerup",
        "handlers.event.wheel",
        "handlers.event.historyswipe",
    ]
    .iter()
    .any(|key| uses.contains_key(*key))
}

#[cfg(all(exact_native, exact_host_appkit))]
pub(super) fn keyboard_hints(carried: &dyn Set, node: u32, sides: &mut exact_scene::Sides) {
    let (rank, explicit) = match carried.get(PropId::TabIndex as u16) {
        Some(Value::Int(rank)) => (*rank, 1),
        _ => (0, 0),
    };
    let retain = matches!(
        carried.get(PropId::RetainFocus as u16),
        Some(Value::Bool(true))
    );
    let activation = match carried.get(PropId::ReturnPresses as u16) {
        Some(Value::Str(policy)) => policy.with_str(|word| match word {
            "descendants" => 2,
            "none" => 1,
            _ => 0,
        }),
        _ => 0,
    };
    let flags = explicit | (u32::from(retain) << 1) | (activation << 2);
    if flags != 0 {
        crate::publication::side(sides, exact_scene::KeyboardHints::new(node, flags, rank));
    }
}

#[cfg(all(exact_native, exact_host_appkit))]
pub(super) fn pointer_target(
    plan: &exact_plan::Plan,
    site: exact_core_plan::Site,
    node: u32,
    sides: &mut exact_scene::Sides,
) {
    use exact_plan::{BindingKind, EventKind, NodesId, Opcode, StrId};
    if site.declaration == exact_core_plan::lists::VIEW {
        return;
    }
    let item = plan.node(NodesId(site.declaration));
    let mut flags = [0u32; 5];
    for id in item.handlers.iter() {
        match plan.handler(id).event {
            EventKind::Pointerdown => flags[0] = 1,
            EventKind::Pointermove => flags[1] = 1,
            EventKind::Pointerup => flags[2] = 1,
            EventKind::Wheel => {
                let veto = exact_core_plan::wheel_consumption(plan, plan.handler(id).action)
                    .expect("conditional wheel veto refused at admission");
                flags[3] = 1 + u32::from(veto);
            }
            EventKind::Historyswipe => flags[4] = 1,
            _ => {}
        }
    }
    let cursor = item
        .bindings
        .iter()
        .find_map(|id| {
            let b = plan.binding(id);
            (b.kind == BindingKind::Style && b.id == exact_schema::StyleId::Cursor as u16)
                .then(|| exact_core_plan::direct(&plan.code_at(b.expr), Opcode::Str))?
                .map(|i| plan.str(StrId(i)))
        })
        .unwrap_or("");
    let [down, motion, up, wheel, history] = flags;
    if down | motion | up | wheel | history != 0 || !cursor.is_empty() {
        let row = exact_scene::PointerTarget::new(node, down, motion, up, wheel, 0, 0);
        crate::publication::insert(sides, row, cursor.into());
    }
}

#[cfg(exact_markdown_runs)]
pub(crate) mod markdown;

#[cfg(not(exact_core_no_std))]
pub(super) fn markdown_text(text: &str) -> String {
    exact_markdown::pieces(text)
        .into_iter()
        .map(|p| p.text)
        .collect()
}

#[cfg(all(exact_native, not(exact_core_no_std)))]
pub(super) fn publish_markdown_links(
    sides: &mut exact_scene::Sides,
    node: u32,
    properties: &Properties,
    pieces: &[exact_markdown::Piece],
) {
    use std::fmt::Write;
    if !properties.carried().is_some_and(|set| {
        column_text(set.as_ref(), PropId::Dataset)
            .is_some_and(|dataset| dataset.with_str(exact_core_plan::presentation::markdown_links))
    }) {
        return;
    }
    let mut links = String::new();
    let mut start = 0;
    for piece in pieces {
        let length = piece.text.encode_utf16().count();
        let href = &piece.href;
        if length > 0 && web_link(href) {
            writeln!(links, "{start}:{length}:{href}").unwrap();
        }
        start += length;
    }
    if !links.is_empty() {
        crate::publication::insert(sides, exact_scene::ParagraphLinks::new(node), links);
    }
}

#[cfg(all(exact_native, not(exact_core_no_std)))]
fn web_link(href: &str) -> bool {
    let Some((scheme, rest)) = href.split_once("://") else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    (scheme.eq_ignore_ascii_case("https") || scheme.eq_ignore_ascii_case("http"))
        && !authority.is_empty()
        && !authority.contains('@')
        && !href
            .chars()
            .any(|c| c == '\\' || c.is_control() || c.is_whitespace())
}

pub(super) fn markdown_in(set: Option<&dyn Set>) -> bool {
    set.is_some_and(|set| {
        column_text(set, PropId::Markup)
            .is_some_and(|s| s.with_str(|m| m.eq_ignore_ascii_case("markdown")))
    })
}

/// Carried `PropId::Target` string on a link node (`LLP 1212.002` D3).
pub(super) fn target_prop(properties: &Properties) -> Option<String> {
    match properties.carried()?.get(PropId::Target as u16) {
        Some(Value::Str(s)) => s.try_string().ok(),
        #[cfg(all(exact_native, exact_host_appkit))]
        None if shortcut_prop(properties)
            .as_deref()
            .is_some_and(exact_core_plan::native_tables::appkit_settings_shortcut) =>
        {
            Some("settings".into())
        }
        _ => None,
    }
}

pub(super) fn control_is(
    properties: Option<&exact_core::scene_delta::Properties>,
    fallback: Option<&str>,
    kind: &str,
) -> bool {
    use exact_core::scene_delta::columns::Value;
    let set = properties.and_then(|p| p.carried());
    match set
        .as_ref()
        .and_then(|s| s.get(exact_core_plan::vocab::PropId::Type as u16))
    {
        Some(Value::Str(s)) => s.with_str(|value| value.eq_ignore_ascii_case(kind)),
        _ => fallback.is_some_and(|value| value.eq_ignore_ascii_case(kind)),
    }
}

#[cfg(not(exact_core_no_std))]
pub(super) fn dialog_command_of<const DATA: bool, const SELECT: u32>(
    session: &exact_core_plan::Session<DATA, SELECT>,
    id: exact_core::SlotId,
) -> Option<(String, String)> {
    let set = session.reader().get(id)?.properties.carried()?;
    let cmd = column_text(set.as_ref(), PropId::Command)?
        .try_string()
        .ok()?;
    let target = column_text(set.as_ref(), PropId::Commandfor)?
        .try_string()
        .ok()?;
    (!cmd.is_empty() && !target.is_empty()).then_some((cmd, target))
}

#[cfg(not(exact_core_no_std))]
pub(super) fn run_dialog_command_button<const DATA: bool, const SELECT: u32>(
    session: &mut exact_core_plan::Session<DATA, SELECT>,
    command: &str,
    target_id: &str,
) -> exact_engine_api::Verdict {
    let reader = session.reader();
    let found = (0..reader.len()).any(|i| {
        reader.node_at(i).is_some_and(|row| {
            row.properties
                .string(exact_core::scene_delta::StringProperty::Id)
                .is_some_and(|id| id == target_id)
        })
    });
    if !found {
        return exact_engine_api::Verdict::CommitRefused;
    }
    match command {
        "show-modal" => session.open_modal(target_id),
        "close" | "request-close" => {
            session.close_modal(target_id);
        }
        _ => return exact_engine_api::Verdict::CommitRefused,
    }
    exact_engine_api::Verdict::Accepted
}

impl<const DATA: bool, const EDITS: bool, const ROUTES: bool, const SELECT: u32>
    CoreEngine<DATA, EDITS, ROUTES, SELECT>
{
    /// Where the node a host numbers `node` comes from in the plan, for a comparison that
    /// holds two engines' nodes to one place: the declaration that made it and, for a node
    /// a region mounted, its row's key, which is its address in the region's render. A
    /// generic method no product calls, so no product holds it.
    #[doc(hidden)]
    pub fn place(&self, node: u32) -> Option<(u32, Option<String>)> {
        let session = self.session.as_ref()?;
        let id = self
            .view
            .numbers
            .id(node)
            .or_else(|| session.reader().resolve(node))?;
        let core = session.core();
        let (_, site) = self.view.sites.site(core, id)?;
        let key = core.repeated_row(id).and_then(|row| match row.key(0) {
            Some(exact_core::keyed::Scalar::Utf8(key)) => Some(key.clone()),
            _ => None,
        });
        Some((site.declaration, key))
    }
}

#[cfg(any(exact_canvas_images, not(exact_core_no_std)))]
pub(crate) fn image_edges(
    row: &exact_core::scene_delta::TextNode,
) -> Result<u32, exact_core::CoreFault> {
    let Some(set) = row.properties.carried() else {
        return Ok(0);
    };
    let Some(text) = column_text(set.as_ref(), PropId::SafeAreaExtend) else {
        return Ok(0);
    };
    let dir = if row
        .layout
        .is_some_and(|l| l.direction == exact_core_plan::Direction::Rtl)
    {
        exact_schema::Direction::Rtl
    } else {
        exact_schema::Direction::Ltr
    };
    Ok(dir.image_edges(&text.try_string()?).unwrap_or_default())
}

/// Returns `true` when carried `PropId::Loading` is `"lazy"` (case-insensitive).
#[cfg_attr(not(any(exact_canvas_images, feature = "ssr")), allow(dead_code))]
pub(crate) fn image_is_lazy(props: &Properties) -> bool {
    props.carried().is_some_and(|set| {
        column_text(set.as_ref(), PropId::Loading)
            .is_some_and(|s| s.with_str(|v| v.eq_ignore_ascii_case("lazy")))
    })
}

/// Computes the scaled `fraction * 1e6` state word for `Kind::Progress` nodes.
pub(crate) fn progress_valued_state(
    props: &Properties,
) -> Result<Option<u32>, exact_core::CoreFault> {
    let Some(value) = props.owned(exact_core::scene_delta::StringProperty::Value)? else {
        return Ok(None);
    };
    let number = |s: &str| s.trim().parse::<f32>().ok().filter(|v| v.is_finite());
    let value = number(&value);
    let max = owned_text(props, PropId::Max)
        .as_deref()
        .and_then(number)
        .filter(|m| *m > 0.)
        .unwrap_or(1.);
    let fraction = value.unwrap_or(0.).clamp(0., max) / max;
    Ok(Some((f64::from(fraction * 1e6) + 0.5) as u32))
}

#[cfg(all(test, exact_native))]
mod material_tests;

pub(super) fn display_fields(
    row: &exact_core::scene_delta::TextNode,
    kind: exact_scene::Kind,
) -> Result<exact_core::scene_delta::DisplayFields, exact_core::CoreFault> {
    use exact_core::scene_delta::StringProperty;
    use exact_scene::Kind;
    let mut fields = row.display_fields(
        kind == Kind::Text,
        matches!(kind, Kind::Field | Kind::Select)
            || (cfg!(all(
                exact_native,
                any(not(exact_core_product), exact_date_input)
            )) && matches!(kind, Kind::Date | Kind::Time)),
    )?;
    #[cfg(all(exact_native, any(not(exact_core_product), exact_file_input)))]
    if kind == Kind::File {
        if let Some(set) = row.properties.carried() {
            if let Some(accept) = column_text(set.as_ref(), PropId::Accept) {
                fields.text = Some(accept.try_string()?);
            }
        }
    }
    if kind == Kind::Text
        && fields.label.is_none()
        && row
            .properties
            .string(StringProperty::SemanticTag)
            .is_some_and(|tag| tag == "option")
    {
        fields.label = row.properties.owned(StringProperty::Value)?;
    }
    Ok(fields)
}
