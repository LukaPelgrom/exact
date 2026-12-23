pub use crate::model_names::display_name;
use crate::{
    ahem::{Ahem, FaceSizes, Font, GlyphMetric, DEFAULT_SERIF},
    document::{default_display, metadata, AhemLoad, Child, Document},
    input::Files,
    model_names::{
        align_name, atomic, bidi_name, blockify, browser_css, clear_name, display_from, flex,
        float_name, font_face, grid, heading, inline, intrinsic_keyword, overflow_name,
        size_keyword, Family,
    },
    parity,
    replaced::{self, ReplacedInfo},
    values::{self, LineHeight, Units},
    VIEWPORT,
};
pub(crate) use controls::{field_metrics, select_size};
use exact_layout::*;
pub(crate) use grid_tracks::grid_area_parent;
use inline_spacing::css_whitespace;
use std::{
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
};

mod baseline;
mod boxes;
mod containment;
mod controls;
mod definite;
mod fieldset;
mod first_line;
mod flex_percentages;
mod flow;
mod grid_labels;
mod grid_tracks;
mod inline_spacing;
mod replaced_flow;
mod subgrid;
mod tables;

#[derive(Clone, Copy)]
struct FontStyle {
    family: Family,
    absolute_size: bool,
    size: f32,
    weight: u16,
    line_height: LineHeight,
}

impl FontStyle {
    fn ready(self, doc: &Document<'_>) -> bool {
        self.family == Family::Ahem && self.weight == 400 && doc.ahem != AhemLoad::Unavailable
    }

    fn monospace(self) -> bool {
        self.family == Family::Monospace
    }
}

impl Default for FontStyle {
    fn default() -> Self {
        Self {
            family: Family::Serif,
            absolute_size: false,
            size: 16.,
            weight: 400,
            line_height: LineHeight::Normal,
        }
    }
}

struct Resolved {
    css: String,
    reading: String,
    unstyled: bool,
    only_margins: bool,
    normal_flow_path: bool,
    nested_grid_box: Option<first_line::NestedGridBox>,
    font: FontStyle,
    display: Display,
    table: tables::TableStyle,
    writing: Writing,
    float: FloatSide,
    clear: ClearSide,
    text_align: TextAlign,
    vertical_align: VerticalAlign,
    bidi: UnicodeBidi,
    hidden: bool,
    positioned: bool,
    hypothetical_inline: bool,
    margin_trim: Option<exact_layout_block::BlockMarginTrim>,
    size_containment: Option<SizeContainment>,
    flex_item_keywords: FlexItemKeywords,
    basis_keyword: Option<SizeKeyword>,
    size_keywords: [Option<SizeKeyword>; 2],
    min_size_keywords: [Option<SizeKeyword>; 2],
    max_size_keywords: [Option<SizeKeyword>; 2],
    grid_areas: Option<Vec<String>>,
    grid_lines: [grid_tracks::AxisLines; 2],
    grid_placement_raw: [[String; 2]; 2],
    track_lists: [Option<String>; 4],
    subgrid: Option<subgrid::SharedTracks>,
    abspos_align_self: Option<String>,
    abspos_justify_self: Option<String>,
    replaced: Option<ReplacedInfo>,
    authored_aspect_ratio: Option<String>,
    unboxed: bool,
    intrinsic_box: Option<containment::Contents>,
}

mod trim;

pub struct Case {
    tree: SimpleTree,
    quirks_percentage_heights: bool,
    buttons: BTreeMap<NodeKey, bool>,
    pub lines: flow::LineChecks,
    pub nodes: Vec<NodeKey>,
    pub hidden: Vec<bool>,
    pub verified_font: Vec<bool>,
    pub flex_progress: Option<usize>,
    pub reading: crate::reading::Styles,
    /// The root or the body is right-to-left, so the viewport can scroll leftward.
    pub rtl: bool,
    pub shaper: Ahem,
    pub area: &'static str,
}

fn compute(
    doc: &Document<'_>,
    doc_path: &str,
    files: &Files,
    overrides: &BTreeMap<usize, BTreeMap<String, String>>,
) -> Result<Vec<Resolved>, String> {
    let mut styles: Vec<Resolved> = vec![];
    let mut root_overflow = [Overflow::Visible; 2];
    for (index, cascade) in doc.cascades().enumerate() {
        let element = &doc.elements[index];
        let name = element.name.as_str();
        let parent = element.parent.map(|id| &styles[id]);
        if element
            .parent
            .is_some_and(|p| styles[p].unboxed || doc.elements[p].name == "svg")
        {
            if name == "svg"
                || !doc.actions.is_empty()
                || !cascade?.physical(Writing::default()).is_empty()
            {
                return Err("SVG content".into());
            }
            styles.push(Resolved::unboxed(parent));
            continue;
        }
        if name == "option" {
            if !element.parent.is_some_and(|p| {
                doc.elements[p].name == "select" && styles[p].intrinsic_box.is_some()
            }) || !element.attrs.is_empty()
                || !element.children.iter().all(|c| matches!(c, Child::Text(_)))
                || !cascade?.physical(Writing::default()).is_empty()
            {
                return Err("select option".into());
            }
            styles.push(Resolved::unboxed(parent));
            continue;
        }
        let cascade = cascade?;
        let direction = match cascade
            .get("direction")
            .or_else(|| element.attrs.get("dir").map(String::as_str))
        {
            Some("ltr") => Direction::Ltr,
            Some("rtl") => Direction::Rtl,
            _ => parent.map_or(Direction::Ltr, |style| style.writing.direction),
        };
        let mode = cascade
            .get("writing-mode")
            .and_then(values::writing_mode)
            .unwrap_or_else(|| {
                parent.map_or(WritingMode::HorizontalTb, |style| style.writing.mode)
            });
        let writing = Writing { mode, direction };
        let mut rules = cascade.physical_with_overrides(writing, overrides.get(&index))?;
        let nested_grid_box = first_line::NestedGridBox::from_rules(name, &rules);
        let button_item = element
            .parent
            .is_some_and(|i| doc.elements[i].name == "button");
        let native_font = crate::document::form_control(name) || button_item;
        let intrinsic_box = containment::intrinsic_box(element, &rules)?;
        if native_font && intrinsic_box.is_none() {
            // Inline-block controls require authored edges before defaults fill any gaps.
            controls::declarations(name, button_item, parent, &rules, nested_grid_box)?;
        }
        crate::model_names::element_defaults(name, writing, &mut rules)?;
        let br_clear_attr = if name == "br" {
            element
                .attrs
                .get("clear")
                .map(|v| match v.to_ascii_lowercase().as_str() {
                    "left" => ClearSide::Left,
                    "right" => ClearSide::Right,
                    "all" | "both" => ClearSide::Both,
                    _ => ClearSide::None,
                })
        } else {
            None
        };
        if name == "br" && rules.keys().any(|k| k != "clear") {
            return Err("br style".into());
        }
        if rules.contains_key("content") {
            return Err("property content".into());
        }
        let get = |key: &str| rules.get(key).map(String::as_str);
        let inherited = parent.map_or(FontStyle::default(), |style| style.font);
        let (family, weight) = font_face(
            name,
            get("font-family"),
            get("font-weight"),
            (inherited.family, inherited.weight),
        );
        let monospace = family == Family::Monospace;
        let heading = heading(name);
        let initial_rem = styles.first().map_or(16., |root| root.font.size);
        let authored_size = get("font-size");
        let absolute_size = inherited.absolute_size
            || authored_size.is_some_and(|v| v.ends_with("px") || v.ends_with("rem") || v == "0");
        let size = match authored_size {
            Some(value) => values::font_size(
                value,
                Units {
                    em: Some(inherited.size),
                    rem: initial_rem,
                    ahem: inherited.ready(doc),
                },
            )?,
            None => inherited.size * heading.map_or(1., |(size, _)| size),
        };
        // The browser profile uses 16px proportional and 13px fixed defaults.
        let size = match (absolute_size, inherited.monospace(), monospace) {
            (false, false, true) => size * (13. / 16.),
            (false, true, false) => size * (16. / 13.),
            _ => size,
        };
        let units = Units {
            em: (!native_font).then_some(size),
            rem: if index == 0 { size } else { initial_rem },
            ahem: family == Family::Ahem && weight == 400 && doc.ahem != AhemLoad::Unavailable,
        };
        let line_height = get("line-height")
            .map(|v| LineHeight::compute(v, units))
            .transpose()?
            .unwrap_or(inherited.line_height);
        let font = FontStyle {
            family,
            absolute_size,
            size,
            weight,
            line_height,
        };
        let default = default_display(name).expect("admitted element");
        let mut display = get("display").map(display_from).unwrap_or(default);
        let table = tables::resolve(name, default, display, &rules, units, parent)?;
        if metadata(name) && display != Display::None {
            return Err("visible metadata element".into());
        }
        let positioned = matches!(get("position"), Some("fixed" | "absolute"));
        let float = match get("float") {
            Some("left") => FloatSide::Left,
            Some("right") => FloatSide::Right,
            Some("inline-start") => FloatSide::InlineStart,
            Some("inline-end") => FloatSide::InlineEnd,
            _ => FloatSide::None,
        };
        let clear = match get("clear") {
            Some("left") => ClearSide::Left,
            Some("right") => ClearSide::Right,
            Some("both") => ClearSide::Both,
            Some("inline-start") => ClearSide::InlineStart,
            Some("inline-end") => ClearSide::InlineEnd,
            _ => br_clear_attr.unwrap_or(ClearSide::None),
        };
        let formatting_parent = element.parent;
        let atomic_parent = formatting_parent.is_some_and(|id| atomic(styles[id].display));
        let float = if positioned || atomic_parent {
            FloatSide::None
        } else {
            float
        };
        let clear = if atomic_parent {
            ClearSide::None
        } else {
            clear
        };
        // CSS 2.2 §10.3.7 takes the static position from the display before blockification.
        let hypothetical_inline = (positioned && inline(display)).then_some(display);
        if index == 0 || positioned || atomic_parent || float != FloatSide::None {
            display = blockify(display);
        }
        if name == "label" && (display != Display::Inline || !doc.single_static_check()) {
            return Err("inline label".into());
        }
        if display == Display::Contents {
            return Err("display contents".into());
        }
        if name == "body" && !matches!(display, Display::Block | Display::FlowRoot | Display::None)
        {
            return Err("body box".into());
        }
        let bidi = match get("unicode-bidi") {
            Some("normal") => UnicodeBidi::Normal,
            Some("embed") => UnicodeBidi::Embed,
            Some("isolate") => UnicodeBidi::Isolate,
            Some("bidi-override") => UnicodeBidi::BidiOverride,
            Some("isolate-override") => UnicodeBidi::IsolateOverride,
            Some("plaintext") => UnicodeBidi::Plaintext,
            _ if element.attrs.contains_key("dir")
                || (default_display(name) == Some(Display::Block)
                    && !matches!(name, "html" | "body")) =>
            {
                UnicodeBidi::Isolate
            }
            _ => UnicodeBidi::Normal,
        };
        let text_align = match get("text-align") {
            Some("start") => TextAlign::Start,
            Some("end") => TextAlign::End,
            Some("left") => TextAlign::Left,
            Some("right") => TextAlign::Right,
            Some("center") => TextAlign::Center,
            Some("justify") => TextAlign::Justify,
            _ => parent.map_or(TextAlign::Start, |style| style.text_align),
        };
        let hidden = display == Display::None || parent.is_some_and(|p| p.hidden);
        let mut css = String::new();
        let mut emit = |name: &str, value: &str| {
            css.push_str(name);
            css.push(':');
            css.push_str(value);
            css.push(';');
        };
        // Read the shared block properties through the parity adapter.
        // The solver and the browser keep the original formatting context.
        let adapter_display = match display {
            Display::Block
            | Display::FlowRoot
            | Display::Table
            | Display::TableRow
            | Display::TableCell => "block",
            _ => display_name(name, display),
        };
        emit("display", adapter_display);
        if matches!(name, "table" | "button" | "select") && get("box-sizing").is_none() {
            emit("box-sizing", "border-box");
        }
        tables::emit_defaults(name, &rules, &mut emit);
        if !native_font {
            emit("font-size", &size.to_string());
            emit("line-height", &font.line_height.css(font.size)?);
        }
        emit(
            "direction",
            if direction == Direction::Ltr {
                "ltr"
            } else {
                "rtl"
            },
        );
        emit(
            "writing-mode",
            match mode {
                WritingMode::HorizontalTb => "horizontal-tb",
                WritingMode::VerticalRl => "vertical-rl",
                WritingMode::VerticalLr => "vertical-lr",
                _ => unreachable!(),
            },
        );
        flow::default_margins(name, doc.quirks, size, &rules, &mut emit);
        if name == "pre" && get("white-space").is_none() {
            emit("white-space", "pre");
        }
        let replaced = if replaced::is_replaced_tag(name) && display != Display::None {
            Some(replaced::resolve_replaced(doc, index, doc_path, files)?)
        } else {
            None
        };
        let authored_aspect_ratio = get("aspect-ratio").map(str::to_owned);
        let mut overflow = match name {
            "input" => [Overflow::Clip; 2],
            "textarea" => [Overflow::Auto; 2],
            _ => [Overflow::Visible; 2],
        };
        if let Some(ref rep) = replaced {
            overflow = if name == "svg" {
                [Overflow::Hidden; 2]
            } else {
                [Overflow::Clip; 2]
            };
            // Presentational HTML/SVG width & height attributes apply when CSS does not override them.
            for (axis, prop) in [(0, "width"), (1, "height")] {
                if !rules.contains_key(prop) {
                    if let Some(ref val) = rep.presentational_size[axis] {
                        emit(prop, val);
                    }
                }
            }
        }
        let mut margin_trim = None;
        let mut flex_item_keywords = FlexItemKeywords::default();
        let mut basis_keyword = None;
        let mut size_keywords: [Option<SizeKeyword>; 2] = [None; 2];
        let mut min_size_keywords: [Option<SizeKeyword>; 2] = [None; 2];
        let mut max_size_keywords: [Option<SizeKeyword>; 2] = [None; 2];
        let mut grid_areas: Option<Vec<String>> = None;
        let mut grid_placement_raw = [
            ["auto".to_owned(), "auto".to_owned()],
            ["auto".to_owned(), "auto".to_owned()],
        ];
        let mut track_lists: [Option<String>; 4] = [None, None, None, None];
        let mut abspos_align_self: Option<String> = None;
        let mut abspos_justify_self: Option<String> = None;
        let mut reading_extras = table.reading(display, &rules);
        let mut vertical_align = VerticalAlign::Baseline;
        let viewport =
            name == "html" || (name == "body" && root_overflow == [Overflow::Visible; 2]);
        let flex_parent = formatting_parent.is_some_and(|id| flex(styles[id].display));
        let grid_parent = formatting_parent.is_some_and(|id| grid(styles[id].display));
        let subgrid = subgrid::shared_tracks(&rules, grid_parent && grid(display))?;
        let block_parent = formatting_parent.is_some_and(|id| {
            matches!(
                styles[id].display,
                Display::Block | Display::FlowRoot | Display::InlineBlock
            )
        });
        let block_self = matches!(
            display,
            Display::Block | Display::FlowRoot | Display::InlineBlock
        );
        let in_flow_flex_item = flex_parent && !positioned && display != Display::None;
        let size_containment =
            containment::resolve(&rules, display, in_flow_flex_item, intrinsic_box)?;
        let flex_column = matches!(get("flex-direction"), Some("column" | "column-reverse"));
        for (name, value) in &rules {
            match name.as_str() {
                "display" | "border-spacing" | "direction" | "writing-mode" | "font-family"
                | "font-size" | "font-weight" | "line-height" | "float" | "clear"
                | "text-align" | "background" | "background-color" | "color" | "outline"
                | "outline-offset" | "unicode-bidi" | "z-index" => continue,
                "visibility"
                | "content-visibility"
                | "contain"
                | "contain-intrinsic-width"
                | "contain-intrinsic-height" => {
                    reading_extras.push_str(&format!("{name}:{value};"));
                    continue;
                }
                "margin-trim" => {
                    margin_trim = values::margin_trim(value)?;
                    reading_extras.push_str(&format!("margin-trim:{value};"));
                    continue;
                }
                "caption-side" => continue,
                "vertical-align" if table.baseline => continue,
                "vertical-align" => {
                    if !inline(display) || display == Display::Inline {
                        return Err("vertical-align context".into());
                    }
                    vertical_align = match value.as_str() {
                        "top" => VerticalAlign::Top,
                        "bottom" => VerticalAlign::Bottom,
                        "baseline" => VerticalAlign::Baseline,
                        _ => return Err("value vertical-align".into()),
                    };
                    reading_extras.push_str(&format!("vertical-align:{value};"));
                    continue;
                }
                "scrollbar-gutter" | "scrollbar-width" => {
                    if name == "scrollbar-gutter"
                        && value != "auto"
                        && index != 0
                        && get("scrollbar-width") != Some("none")
                        && !(value == "stable"
                            && size_containment.is_some()
                            && get("overflow-x") == Some("auto")
                            && get("overflow-y") == Some("auto"))
                    {
                        return Err("scrollbar geometry".into());
                    }
                    reading_extras.push_str(&format!("{name}:{value};"));
                    continue;
                }
                "grid-template-areas" => {
                    let rows = values::parse_grid_template_areas(value)
                        .ok_or_else(|| "value grid-template-areas".to_owned())?;
                    if !rows.is_empty() {
                        grid_areas = Some(rows);
                    }
                    continue;
                }
                "grid-template-rows" | "grid-template-columns" if value == "subgrid" => {
                    reading_extras.push_str(&format!("{name}:{value};"));
                    continue;
                }
                "row-gap" | "column-gap" if subgrid.is_some() && value == "normal" => continue,
                "overflow-x" | "overflow-y" => {
                    overflow[usize::from(name == "overflow-y")] = match value.as_str() {
                        "hidden" => Overflow::Hidden,
                        "clip" => Overflow::Clip,
                        "auto" => Overflow::Auto,
                        "scroll" => Overflow::Scroll,
                        _ => Overflow::Visible,
                    };
                    continue;
                }
                "justify-items" if !grid(display) && !block_self => {
                    if value != "normal" && !flex(display) {
                        return Err("property justify-items".into());
                    }
                    continue;
                }
                "justify-self" if !grid_parent && !block_parent && !positioned => {
                    if !matches!(value.as_str(), "auto" | "normal") && !flex_parent {
                        return Err("property justify-self".into());
                    }
                    continue;
                }
                "width" | "height" | "min-width" | "min-height" | "max-width" | "max-height"
                | "flex-basis" => {
                    if let Some(keyword) = size_keyword(value) {
                        let axis =
                            usize::from(name.ends_with("height")) ^ usize::from(mode.is_vertical());
                        if name == "flex-basis" {
                            if !in_flow_flex_item {
                                return Err(format!("value {name}"));
                            }
                            basis_keyword = (!keyword.is_intrinsic()).then_some(keyword);
                            flex_item_keywords.set_basis(intrinsic_keyword(keyword));
                        } else if name.starts_with("min-") {
                            min_size_keywords[axis] = Some(keyword);
                        } else if name.starts_with("max-") {
                            max_size_keywords[axis] = Some(keyword);
                        } else if in_flow_flex_item && keyword.is_intrinsic() {
                            flex_item_keywords.set_preferred(axis, intrinsic_keyword(keyword));
                        } else {
                            size_keywords[axis] = Some(keyword);
                        }
                        reading_extras.push_str(&format!("{name}:{value};"));
                        continue;
                    }
                }
                "grid-column-start" | "grid-column-end" | "grid-row-start" | "grid-row-end" => {
                    let axis = usize::from(name.starts_with("grid-row"));
                    let side = usize::from(name.ends_with("-end"));
                    grid_placement_raw[axis][side] = value.clone();
                    reading_extras.push_str(&format!("{name}:{value};"));
                    continue;
                }
                "grid-template-columns"
                | "grid-template-rows"
                | "grid-auto-columns"
                | "grid-auto-rows"
                    if value.contains("fit-content(") || value.contains('[') =>
                {
                    let canonical = units.tracks(value)?;
                    let slot = match name.as_str() {
                        "grid-template-columns" => 0,
                        "grid-template-rows" => 1,
                        "grid-auto-columns" => 2,
                        _ => 3,
                    };
                    track_lists[slot] = Some(canonical.clone());
                    reading_extras.push_str(&format!("{name}:{canonical};"));
                    continue;
                }
                // The flex adapter drops justify-self because it assumes an in-flow item.
                "align-self" | "justify-self"
                    if positioned && !grid_parent && (name == "justify-self" || !flex_parent) =>
                {
                    let canonical = value
                        .strip_prefix("first ")
                        .filter(|v| *v == "baseline")
                        .unwrap_or(value)
                        .to_owned();
                    if name == "align-self" {
                        abspos_align_self = Some(canonical.clone());
                    } else {
                        abspos_justify_self = Some(canonical.clone());
                    }
                    reading_extras.push_str(&format!("{name}:{canonical};"));
                    continue;
                }
                _ => (),
            }
            if name.starts_with("border-") && name.ends_with("-color") {
                continue;
            }
            let grid_alignment = (matches!(name.as_str(), "justify-self" | "align-self")
                && (grid_parent || block_parent || positioned))
                || (matches!(name.as_str(), "justify-items" | "align-items")
                    && (grid(display) || (name == "justify-items" && block_self)));
            let canonical = match name.as_str() {
                "grid-template-rows"
                | "grid-template-columns"
                | "grid-auto-rows"
                | "grid-auto-columns" => units.tracks(value)?,
                "column-gap" if value == "normal" && get("column-count").is_some() => {
                    reading_extras.push_str("column-gap:normal;");
                    continue;
                }
                "row-gap" | "column-gap" if value == "normal" => "0px".into(),
                "max-width" | "max-height" if value == "none" => "auto".into(),
                "justify-content" | "align-content" | "align-items" | "align-self"
                | "justify-self" | "justify-items"
                    if grid_alignment =>
                {
                    value
                        .strip_prefix("first ")
                        .filter(|v| *v == "baseline")
                        .unwrap_or(value)
                        .to_owned()
                }
                "justify-content" | "align-content" | "align-items" | "align-self"
                | "justify-items" | "justify-self" => {
                    let value = value
                        .strip_prefix("first ")
                        .filter(|v| *v == "baseline")
                        .unwrap_or(value);
                    let position = value.strip_prefix("unsafe ").unwrap_or(value);
                    if position.starts_with("safe ") {
                        return Err(format!("value {name}"));
                    }
                    match name.as_str() {
                        "justify-content"
                            if flex(display) && matches!(position, "left" | "right") =>
                        {
                            let main_physical =
                                usize::from(flex_column) ^ usize::from(mode.is_vertical());
                            if main_physical != 0 {
                                // CSS Box Alignment 3 §5.2: `left`/`right` only operate on a
                                // horizontal axis; in vertical-rl/vertical-lr `flex-direction: row`
                                // (inline main axis = vertical), Chrome 156 still maps `justify-content: left|right`
                                // to `start`/`end` in the flex inline axis (`top`/`bottom` in ltr)!
                                if !flex_column {
                                    let rev = direction == Direction::Rtl;
                                    let is_start = (position == "left") ^ rev;
                                    if is_start { "start" } else { "end" }.to_owned()
                                } else {
                                    "start".to_owned()
                                }
                            } else {
                                let rev = writing.reversed_physical_axes()[0];
                                let is_start = (position == "left") ^ rev;
                                if is_start { "start" } else { "end" }.to_owned()
                            }
                        }
                        "justify-content"
                            if grid(display) && matches!(position, "left" | "right") =>
                        {
                            if mode.is_vertical() {
                                "start".to_owned()
                            } else {
                                let is_start = (position == "left") ^ (direction == Direction::Rtl);
                                if is_start { "start" } else { "end" }.to_owned()
                            }
                        }
                        "align-items"
                            if flex(display) && matches!(position, "self-start" | "self-end") =>
                        {
                            position.to_owned()
                        }
                        "align-self"
                            if flex_parent && matches!(position, "self-start" | "self-end") =>
                        {
                            position.to_owned()
                        }
                        _ if matches!(position, "self-start" | "self-end" | "left" | "right") => {
                            return Err(format!("value {name}"));
                        }
                        _ => position.to_owned(),
                    }
                }
                "flex-grow" | "flex-shrink" | "order" | "aspect-ratio" => value.clone(),
                "top" | "right" | "bottom" | "left" => units.translate_length(value, true)?,
                _ if name.starts_with("margin-") => units.translate_length(value, true)?,
                // An absolutely positioned box has a definite percentage
                // basis. Box sizing clamps the resolved result.
                "width" | "height"
                    if get("position") == Some("absolute") && value.contains('%') =>
                {
                    units.translate_length(value, true)?
                }
                _ => units.translate(value)?,
            };
            let canonical_name = match name
                .strip_prefix("border-")
                .and_then(|rest| rest.rsplit_once('-'))
            {
                Some((side, kind)) => format!("border-{kind}-{side}"),
                None => name.clone(),
            };
            emit(&canonical_name, &canonical);
        }
        if name == "html" {
            root_overflow = overflow;
        } else if !viewport {
            let computed = Overflow::computed_pair(overflow);
            if computed[0] == computed[1] {
                if computed[0] != Overflow::Visible || name == "hr" {
                    emit("overflow", overflow_name(computed[0]));
                }
            } else {
                emit("overflow-x", overflow_name(computed[0]));
                emit("overflow-y", overflow_name(computed[1]));
            }
        }
        if name == "body" && overflow != [Overflow::Visible; 2] && display == Display::None {
            return Err("scrollbar geometry".into());
        }
        let inherits_size = authored_size.is_none()
            && heading.is_none()
            && parent.is_some()
            && monospace == inherited.monospace();
        let mut reading = browser_css(
            &css,
            inherits_size,
            display_name(name, hypothetical_inline.unwrap_or(display)),
        );
        if viewport {
            // The viewport takes this overflow; the browser propagates it the same way.
            for (axis, value) in ["overflow-x", "overflow-y"].into_iter().zip(overflow) {
                reading.push_str(&format!("{axis}:{};", overflow_name(value)));
            }
        }
        if let Some(rows) = &grid_areas {
            reading.push_str("grid-template-areas:");
            for (i, row) in rows.iter().enumerate() {
                if i > 0 {
                    reading.push(' ');
                }
                reading.push('"');
                reading.push_str(row);
                reading.push('"');
            }
            reading.push(';');
        }
        reading.push_str(&reading_extras);
        if !native_font {
            // An unverified face can change the strut around vertical inline
            // grids. Strict containment isolates a label's metrics, but the
            // browser still observes its scroll width, including bold text.
            let contained_label =
                in_flow_flex_item && size_containment.is_some() && family == Family::Ahem;
            let reading_font = if font.ready(doc) || contained_label {
                "Ahem"
            } else if monospace {
                "monospace"
            } else {
                "serif"
            };
            reading.push_str(&format!(
                "font-family:{reading_font};font-weight:{};float:{};clear:{};text-align:{};unicode-bidi:{};",
                font.weight,
                float_name(float),
                clear_name(clear),
                align_name(text_align),
                bidi_name(bidi),
            ));
        }
        styles.push(Resolved {
            css,
            reading,
            unstyled: rules.is_empty(),
            only_margins: rules.keys().all(|key| flow::margin(key)),
            normal_flow_path: flow::normal_path(name, viewport, &rules),
            nested_grid_box,
            font,
            display,
            table,
            writing,
            float,
            clear,
            text_align,
            vertical_align,
            bidi,
            hidden,
            positioned,
            hypothetical_inline: hypothetical_inline.is_some(),
            margin_trim,
            size_containment,
            flex_item_keywords,
            basis_keyword,
            size_keywords,
            min_size_keywords,
            max_size_keywords,
            grid_areas,
            grid_lines: Default::default(),
            grid_placement_raw,
            track_lists,
            subgrid,
            abspos_align_self,
            abspos_justify_self,
            replaced,
            authored_aspect_ratio,
            unboxed: false,
            intrinsic_box,
        });
    }
    Ok(styles)
}

pub fn convert(
    doc: &Document<'_>,
    doc_path: &str,
    files: &Files,
    font: &Font<'_>,
) -> Result<Case, String> {
    convert_with_overrides(
        doc,
        doc_path,
        files,
        font,
        &BTreeMap::new(),
        &mut FaceSizes::default(),
    )
}

pub fn convert_with_overrides(
    doc: &Document<'_>,
    doc_path: &str,
    files: &Files,
    font: &Font<'_>,
    overrides: &BTreeMap<usize, BTreeMap<String, String>>,
    faces: &mut FaceSizes,
) -> Result<Case, String> {
    let mut styles = compute(doc, doc_path, files, overrides)?;
    grid_tracks::validate_placement_edits(doc, &styles)?;
    let mut tree = SimpleTree::default();
    let mut computed: Vec<parity::Computed> = Vec::new();
    let mut leaves: Vec<Option<Rc<dyn MeasureLeaf>>> = vec![None; styles.len()];
    for index in 0..styles.len() {
        if styles[index].unboxed {
            computed.push(parity::compute("display:none;", None, &mut tree.calc).unwrap());
            continue;
        }
        let parent_id = doc.elements[index].parent;
        let parent = parent_id.map(|id| &computed[id]);
        let mut style = styles[index].compute_with_columns(parent, &mut tree.calc)?;
        if style.style.position == Position::Sticky
            && (matches!(doc.elements[index].name.as_str(), "html" | "body")
                || matches!(styles[index].display, Display::Inline | Display::Contents)
                || style.style.margin.contains(&LengthValue::Auto))
        {
            return Err("sticky placement".into());
        }
        if doc.inline_call
            && matches!(doc.elements[index].name.as_str(), "html" | "body")
            && !matches!(
                style.text.white_space,
                WhiteSpace::Normal | WhiteSpace::Nowrap
            )
        {
            return Err("script with trailing preserved whitespace".into());
        }
        if index == 0
            && (style.style.margin != [LengthValue::Px(0.); 4]
                || style.style.inset != [LengthValue::Auto; 4]
                || styles[index].positioned
                || styles[index].float != FloatSide::None
                || !matches!(styles[index].display, Display::Block | Display::FlowRoot))
        {
            return Err("root placement".into());
        }
        style.style.display = styles[index].display;
        style.style.hypothetical_inline = styles[index].hypothetical_inline;
        style.style.float = styles[index].float;
        style.style.clear = styles[index].clear;
        style.style.flex_item_keywords = styles[index].flex_item_keywords;
        if let Some(kw) = styles[index].basis_keyword {
            style.style.flex_basis = LengthValue::Keyword(kw);
        }
        for a in 0..2 {
            if let Some(kw) = styles[index].size_keywords[a] {
                style.style.size[a] = LengthValue::Keyword(kw);
            }
            if let Some(kw) = styles[index].min_size_keywords[a] {
                style.style.min_size[a] = LengthValue::Keyword(kw);
            }
            if let Some(kw) = styles[index].max_size_keywords[a] {
                style.style.max_size[a] = LengthValue::Keyword(kw);
            }
        }
        if let Some(ref raw) = styles[index].abspos_align_self {
            let align = values::parse_grid_alignment(raw)?;
            style.style.grid_item.align_self = align;
            if let GridAlignment::Standard(a) | GridAlignment::Safe(a) | GridAlignment::Unsafe(a) =
                align
            {
                style.style.align_self = a;
            }
        }
        if let Some(ref raw) = styles[index].abspos_justify_self {
            let align = values::parse_grid_alignment(raw)?;
            style.style.grid_item.justify_self = align;
        }
        let font = styles[index].font;
        style.text.font.weight = font.weight;
        style.text.font.font = match (font.family, font.weight, styles[index].writing.mode) {
            (Family::Serif, 400, WritingMode::HorizontalTb) => DEFAULT_SERIF,
            _ if font.ready(doc) => faces.record(font.size)?,
            _ => FontId(index.try_into().unwrap()),
        };
        style.text.text_align = styles[index].text_align;
        style.text.vertical_align = styles[index].vertical_align;
        style.text.unicode_bidi = styles[index].bidi;

        let parent_display = parent_id.map(|id| styles[id].display);
        styles[index].apply_grid_tracks(&mut style.style, parent_display, &mut tree.calc)?;
        if let Some(pid) =
            grid_area_parent(doc, index, style.style.position, |p| &computed[p].style)
        {
            style.style.grid_item.placement =
                styles[index].grid_placement(&styles[pid], &computed[pid].style.grid)?;
        }
        if let Some(ref rep) = styles[index].replaced {
            leaves[index] = Some(rep.measurement(
                &mut style.style,
                doc.ancestors(index).map(|i| &computed[i].style),
                styles[index].authored_aspect_ratio.as_deref(),
            )?);
        }
        computed.push(style);
    }
    tables::validate_positioned(doc, &styles, &computed)?;
    let mut before_boxes: Vec<Option<(parity::Computed, String)>> =
        (0..styles.len()).map(|_| None).collect();
    let rem = styles.first().map_or(16., |r| r.font.size);
    for (index, maybe_before) in doc.sheet_cascades(crate::css::Subject::Before).enumerate() {
        let Some(before_cascade) = maybe_before? else {
            continue;
        };
        if styles[index].hidden {
            continue;
        }
        let b_units = Units {
            em: (!crate::document::form_control(&doc.elements[index].name))
                .then_some(styles[index].font.size),
            rem,
            ahem: styles[index].font.ready(doc),
        };
        before_boxes[index] = crate::model_names::resolve_before_box(
            before_cascade,
            styles[index].writing,
            b_units,
            &computed[index],
            &mut tree.calc,
        )?;
    }
    fieldset::prepare(doc, &styles, &mut computed)?;
    let generated = before_boxes.iter().any(Option::is_some);
    let formatted = first_line::prepare(doc, &styles, &computed, generated, &tree.calc)?;
    let intrinsic_boxes = styles.iter().any(|s| s.intrinsic_box.is_some());
    let mut independent_text = if intrinsic_boxes {
        containment::intrinsic_boxes(doc, &styles, &mut computed, &before_boxes)?
    } else if doc.elements.iter().any(|node| node.name == "select") {
        controls::selects(doc, &styles, &mut computed, &mut leaves, generated)?
    } else {
        let mut labels = controls::prepare(
            doc,
            &styles,
            &mut computed,
            &mut leaves,
            generated,
            &formatted.grid_fields,
        )?;
        flex_percentages::prepare(doc, &styles, &computed, &mut labels)?;
        labels.extend(containment::labels(doc, &styles, &computed, &before_boxes)?);
        labels
    };
    if let Some(labels) = flow::scroll_labels(doc, &styles, &computed, generated) {
        independent_text.extend(labels);
    } else if doc.elements.iter().any(|node| node.name == "em") {
        // The browser supplies the italic face. Its advances must be unobserved.
        return Err("element em".into());
    } else if formatted.lines.is_empty() {
        independent_text.extend(flow::labels(doc, &styles, &computed, generated)?);
    } else {
        independent_text.extend(formatted.labels);
    }
    let mut nodes = vec![NodeKey::default(); styles.len()];
    let mut glyphs = BTreeMap::new();
    let mut buttons = BTreeMap::new();
    let mut add = Build {
        doc,
        buttons: &mut buttons,
        first_float: styles
            .iter()
            .position(|s| !s.hidden && s.float != FloatSide::None),
        checks_sticky_offset: crate::compare::may_check_offset(doc, |i| {
            !styles[i].hidden && computed[i].style.position == Position::Sticky
        }),
        independent_text,
        flex_progress: None,
        lines: flow::line_checks(doc, &styles, generated),
        styles: &styles,
        computed: &computed,
        before_boxes: &before_boxes,
        split_sizes_only: !generated && boxes::split_sizes_only(doc, &styles, &computed),
        group_sizes_only: intrinsic_boxes
            || !generated && inline_spacing::group_sizes_only(doc, &styles, &computed),
        table_widths_only: !generated && tables::independent_widths(doc, &computed),
        leaves: &leaves,
        font,
        glyphs: &mut glyphs,
        tree: &mut tree,
        nodes: &mut nodes,
        fixed_grids: vec![false; styles.len()],
        fixed_lines: BTreeMap::new(),
        single_lines: &formatted.lines,
        atomic_tables: BTreeSet::new(),
    };
    add.fixed_lines = add.baseline_lines().unwrap_or_default();
    add.atomic_tables = add.atomic_table_offsets().unwrap_or_default();
    add.validate_stretched_parts()?;
    add.flex_progress = add.flex_progress_log();
    add.node(0, None, false)?;
    let (lines, flex_progress) = (add.lines, add.flex_progress);
    controls::validate_box_sizing_edits(doc, &styles)?;
    trim::apply(doc, &styles, &nodes, &mut tree)?;
    subgrid::apply(doc, &styles, &nodes, &mut tree)?;
    let before_reading = before_boxes
        .into_iter()
        .map(|b| b.map(|(_, css)| css))
        .collect();
    let winning_area =
        |f: fn(&Resolved) -> bool| styles.iter().any(|style| !style.hidden && f(style));
    let area = if winning_area(|s| s.positioned) {
        "positioned"
    } else if winning_area(|s| self::grid(s.display)) {
        "grid"
    } else if winning_area(|s| flex(s.display)) {
        "flex"
    } else {
        "block"
    };
    let verified_font = styles.iter().map(|style| style.font.ready(doc)).collect();
    let hidden = styles.iter().map(|style| style.hidden).collect();
    let elements = styles.iter().map(|style| style.reading.clone()).collect();
    let rtl = styles.iter().enumerate().any(|(index, style)| {
        matches!(doc.elements[index].name.as_str(), "html" | "body")
            && (style.writing.direction == Direction::Rtl
                || style.writing.mode == WritingMode::VerticalRl)
    });
    Ok(Case {
        tree,
        quirks_percentage_heights: doc.quirks,
        buttons,
        lines,
        nodes,
        hidden,
        verified_font,
        flex_progress,
        reading: crate::reading::Styles {
            elements,
            before: before_reading,
            first: formatted.rules,
        },
        rtl,
        area,
        shaper: Ahem::new(glyphs),
    })
}

struct Build<'a, 'doc, 'font> {
    doc: &'a Document<'doc>,
    buttons: &'a mut BTreeMap<NodeKey, bool>,
    first_float: Option<usize>,
    checks_sticky_offset: bool,
    independent_text: BTreeSet<usize>,
    flex_progress: Option<usize>,
    lines: flow::LineChecks,
    styles: &'a [Resolved],
    computed: &'a [parity::Computed],
    before_boxes: &'a [Option<(parity::Computed, String)>],
    split_sizes_only: bool,
    group_sizes_only: bool,
    table_widths_only: bool,
    leaves: &'a [Option<Rc<dyn MeasureLeaf>>],
    font: &'a Font<'font>,
    glyphs: &'a mut BTreeMap<char, GlyphMetric>,
    tree: &'a mut SimpleTree,
    nodes: &'a mut [NodeKey],
    fixed_grids: Vec<bool>,
    fixed_lines: BTreeMap<usize, LeafMetrics>,
    single_lines: &'a BTreeMap<usize, LeafMetrics>,
    atomic_tables: BTreeSet<usize>,
}

mod breaks;

impl Build<'_, '_, '_> {
    fn node(
        &mut self,
        index: usize,
        parent: Option<NodeKey>,
        unmeasured_text: bool,
    ) -> Result<(), String> {
        let node = &self.doc.elements[index];
        let style = &self.styles[index];
        let computed = &self.computed[index];
        let key = self.tree.insert(parent, computed.style.clone());
        if computed.style.leaf_sizing == LeafSizing::Button {
            let parent = parent.map(|p| self.tree.style(p).display);
            self.buttons.insert(
                key,
                exact_layout_block::button_fits(&computed.style, parent),
            );
        }
        self.nodes[index] = key;
        self.tree.set_text_style(key, computed.text.clone());
        if !style.hidden && style.display == Display::Table {
            return self.table(index, key);
        }
        // CSS Pseudo 4 §4.1 suppresses generated children of replaced elements.
        if let Some(leaf) = &self.leaves[index] {
            let epoch = self.tree.epoch(key);
            self.tree
                .set_measured_leaf(key, epoch, Some(Rc::clone(leaf)))
                .expect("fresh measured leaf");
            // SVG shapes retain DOM indices for checker visits but the
            // measured leaf must have no layout children.
            for child in &node.children {
                if let Child::Element(id) = child {
                    if !self.styles[*id].unboxed {
                        return Err("replaced content".into());
                    }
                    self.node(*id, None, false)?;
                }
            }
            return Ok(());
        }
        if style.display == Display::Inline && self.has_in_flow_block(index) {
            return self.split_inline(index, key, parent);
        }
        if style.intrinsic_box != Some(containment::Contents::Skipped) {
            self.insert_before_box(index, key);
        }
        let maintained_space = matches!(
            computed.text.white_space,
            WhiteSpace::Pre | WhiteSpace::PreWrap | WhiteSpace::PreLine | WhiteSpace::BreakSpaces
        );
        let verified_font = style.font.ready(self.doc);
        let local_scroll =
            node.name == "body" && !maintained_space && self.local_scroll_checks(index);
        let mut independent_labels = self.independent_text.contains(&index)
            || (node.name == "body" && self.anonymous_body_lines(index));
        // Even an empty inline contributes its font's metrics. An unmeasured
        // paragraph must cover both the parent line and every inline in it.
        if !style.hidden
            && !verified_font
            && !independent_labels
            && style.display == Display::Inline
            && style.replaced.is_none()
            && node.name != "br"
        {
            return Err("font".into());
        }
        let labels_fit = self.labels_fit(index);
        if !style.hidden && !verified_font && !atomic(style.display) && !labels_fit {
            let line_height_zero = matches!(
                style.font.line_height,
                LineHeight::Factor(n) | LineHeight::Px(n) if n == 0.
            );
            let mut has_inline_atom = false;
            let mut needs_inline_font = false;
            let mut atom_dominates = true;
            for child in &node.children {
                if let Child::Element(id) = child {
                    let cs = &self.styles[*id];
                    let is_br = self.doc.elements[*id].name == "br";
                    if !cs.hidden
                        && !cs.positioned
                        && cs.float == FloatSide::None
                        && inline(cs.display)
                        && !is_br
                    {
                        if cs.display == Display::Inline && cs.replaced.is_none() {
                            if self.split_sizes_only && self.has_in_flow_block(*id) {
                                continue;
                            }
                            needs_inline_font |=
                                !independent_labels || !self.independent_text.contains(id);
                        } else {
                            has_inline_atom = true;
                            if !(cs.font.ready(self.doc) && cs.font.size >= style.font.size) {
                                atom_dominates = false;
                            }
                        }
                    }
                }
            }
            // Even an empty atom shares a line with its parent's strut.
            // Floats and wrapping can turn its height into a horizontal shift.
            if needs_inline_font || (has_inline_atom && self.checks_sticky_offset) {
                return Err("font".into());
            }
            if has_inline_atom && !self.independent_text.is_empty() {
                self.check_unverified_row(index)?;
            }
            if has_inline_atom && !line_height_zero && !local_scroll {
                let has_visible_text = node.children.iter().any(|child| {
                    matches!(child, Child::Text(t) if !css_whitespace(t) || maintained_space)
                });
                if has_visible_text {
                    independent_labels = node.name == "body"
                        && computed.text.white_space == WhiteSpace::Normal
                        && self.independent_label_lines(index);
                    if !independent_labels {
                        return Err("font".into());
                    }
                } else if !atom_dominates {
                    if style.display == Display::TableCell && !self.table_widths_only {
                        return Err("font".into());
                    }
                    // A sibling block has its own lines. The strut supplies
                    // no glyph advances for text inside an atomic container.
                    let all_atoms_safe = node.children.iter().all(|child| match child {
                        Child::Text(t) => css_whitespace(t) && !maintained_space,
                        Child::Element(id) => {
                            !self.subtree_needs_text_metrics(*id)
                                || (self.styles[*id].font.ready(self.doc)
                                    && atomic(self.styles[*id].display))
                        }
                    });
                    if !all_atoms_safe {
                        return Err("font".into());
                    }
                }
            }
        }
        let mut children = Vec::new();
        let mut hidden = Vec::new();
        for child in &node.children {
            match child {
                Child::Element(id) if self.styles[*id].hidden => hidden.push((children.len(), *id)),
                Child::Element(id) => children.push(Child::Element(*id)),
                Child::Text(text) if !style.hidden && !independent_labels => {
                    match children.last_mut() {
                        Some(Child::Text(run)) => run.push_str(text),
                        _ => children.push(Child::Text(text.clone())),
                    }
                }
                Child::Text(_) => (),
            }
        }
        self.check_image_line(index, &children)?;
        if node.name == "fieldset" && style.intrinsic_box.is_none() {
            self.fieldset(index, &mut children, key)?;
        }
        self.break_text(index, &mut children, key)?;
        let rendered_children = children
            .iter()
            .any(|child| matches!(child, Child::Element(_)));
        // Hidden boxes do not separate text runs. Insert them in document
        // order so a later display change keeps the visible siblings in place.
        let mut hidden = hidden.into_iter().peekable();
        let independent_lines = !verified_font
            && node.name == "body"
            && children
                .iter()
                .any(|child| matches!(child, Child::Text(t) if !css_whitespace(t)))
            && self.independent_replaced_sizes(index);
        let atomic_gaps = local_scroll || (!maintained_space && self.atomic_gaps(index, &children));
        let measured_spaces = !verified_font
            && !atomic_gaps
            && (self.zero_grid_spaces(index, &children) || self.serif_spaces(index, &children));
        let body = node.name == "body" && !maintained_space;
        let local_geometry =
            body && self.styles[0].unstyled && style.unstyled && self.local_geometry_only(index);
        for (child_index, child) in children.iter().enumerate() {
            while let Some((_, next)) = hidden.next_if(|(position, next)| match child {
                Child::Element(id) => next < id,
                Child::Text(_) => *position <= child_index,
            }) {
                self.node(next, Some(key), false)?;
            }
            match child {
                Child::Element(id)
                    if node.name == "body"
                        && self.doc.elements[*id].name == "br"
                        && self.styles[*id].clear == ClearSide::None =>
                {
                    // A zero-height separator omits the break's line box.
                    if self.checks_sticky_offset {
                        return Err("br context".into());
                    }
                    let bkey = self.tree.insert(
                        Some(key),
                        BoxStyle {
                            display: Display::Block,
                            ..Default::default()
                        },
                    );
                    self.nodes[*id] = bkey;
                }
                Child::Element(id) => {
                    if local_geometry {
                        self.fixed_grids[*id] =
                            grid_labels::independent(self.doc, self.computed, *id);
                    }
                    let independent = labels_fit || local_scroll && self.plain_text_block(*id);
                    self.node(*id, Some(key), independent)?;
                    if self.doc.elements[*id].name == "br"
                        && self.styles[*id].clear == ClearSide::None
                    {
                        let control = '\u{2028}';
                        self.glyphs
                            .insert(control, self.font.glyph(control).unwrap());
                        self.tree.set_text(self.nodes[*id], control.to_string());
                    }
                }
                Child::Text(text) => {
                    let collapsible = css_whitespace(text) && !maintained_space;
                    if independent_lines
                        || atomic_gaps
                        || (atomic(style.display) && css_whitespace(text))
                        || (collapsible
                            && style.display != Display::Inline
                            && (!self.inline_neighbor(children[..child_index].iter().rev())
                                || !self.inline_neighbor(children[child_index + 1..].iter())))
                    {
                        continue;
                    }
                    if !verified_font && self.precedes_floats(index) {
                        continue;
                    }
                    if !verified_font && !measured_spaces {
                        if self.add_fixed_lines(index, key, text)? {
                            continue;
                        }
                        if unmeasured_text || node.parent.is_some_and(|p| self.fixed_grids[p]) {
                            continue;
                        }
                        return Err("font".into());
                    }
                    let synthetic_hyphen = text.contains('\u{ad}').then_some('\u{2010}');
                    for ch in text.chars().chain([' ']).chain(synthetic_hyphen) {
                        if self.glyphs.contains_key(&ch) {
                            continue;
                        }
                        let Some(glyph) = self.font.glyph(ch) else {
                            return Err("font missing glyph".into());
                        };
                        self.glyphs.insert(ch, glyph);
                    }
                    let owner = if rendered_children || atomic(style.display) {
                        // Only collapsible whitespace needs an inline owner to
                        // survive the contents walk. An extra box edge changes
                        // where a preserved space or a positioned child wraps.
                        let anon = self.tree.insert(
                            Some(key),
                            BoxStyle {
                                display: if atomic(style.display) {
                                    Display::Block
                                } else if collapsible
                                    || computed.text.white_space == WhiteSpace::PreLine
                                        && css_whitespace(text)
                                {
                                    Display::Inline
                                } else {
                                    Display::Contents
                                },
                                writing: computed.style.writing,
                                text_orientation: computed.style.text_orientation,
                                ..Default::default()
                            },
                        );
                        let mut text = computed.text.clone();
                        text.vertical_align = VerticalAlign::Baseline;
                        text.unicode_bidi = UnicodeBidi::Normal;
                        self.tree.set_text_style(anon, text);
                        anon
                    } else {
                        key
                    };
                    self.tree.set_text(owner, text.clone());
                }
            }
        }
        for (_, next) in hidden {
            self.node(next, Some(key), false)?;
        }
        Ok(())
    }
}

pub struct LaidOut {
    pub job: LayoutSession,
    pub root: FragmentId,
    pub lines: flow::LineChecks,
}

impl Case {
    pub fn tree(&self) -> &SimpleTree {
        &self.tree
    }

    pub fn run(self) -> Result<LaidOut, LayoutRefusal> {
        let mut registry = SolverRegistry::new(exact_layout_block::block_factory);
        registry.register_measured_leaves();
        exact_layout_columns::register_columns(&mut registry);
        exact_layout_flex::register_flex(&mut registry);
        if self.quirks_percentage_heights {
            registry.flex = exact_layout_flex::quirks_flex_factory;
        }
        exact_layout_grid::register_grid(&mut registry);
        registry.table = registry.grid;
        let (flex, grid) = (registry.flex, registry.grid);
        let metrics = self.shaper.clone();
        let registry = registry.with_configured_factory(move |question| match question.solver {
            Solver::Block => Some(Ok(Box::new(
                exact_layout_block::BlockFrame::new(&question.kind)
                    .with_block_alignment()
                    .with_quirks_percentage_heights(self.quirks_percentage_heights)
                    .with_font_services(Box::new(metrics.clone())),
            ))),
            Solver::Flex => controls::frame(&self.buttons, question, flex),
            Solver::Grid => controls::frame(&self.buttons, question, grid),
            _ => None,
        });
        let root = self.nodes[0];
        let mut shaper = self.shaper;
        let releases = LayoutReleases::default();
        let mut job = releases.into_job(1, 1, self.tree, registry);
        job.set_shaper(Some(Box::new(shaper.clone())));
        let root_frag = relayout_session(&mut job, root, &mut shaper)?;
        Ok(LaidOut {
            job,
            root: root_frag,
            lines: self.lines,
        })
    }
}

pub fn relayout_session(
    job: &mut LayoutSession,
    root: NodeKey,
    shaper: &mut Ahem,
) -> Result<FragmentId, LayoutRefusal> {
    let writing = job.tree().style(root).writing;
    let vp = if writing.mode.is_vertical() {
        [VIEWPORT[1], VIEWPORT[0]]
    } else {
        VIEWPORT
    };
    let mut space = ConstraintSpace::root(
        vp.map(|px| Available::Definite(parity::unit(px))),
        EnvRevision(1),
    );
    space.writing = writing;
    let solver = match job.tree().style(root).display {
        Display::Flex => Solver::Flex,
        Display::Grid => Solver::Grid,
        _ => Solver::Block,
    };
    job.start(root, space, solver)?;
    for _ in 0..100_000 {
        match job.step(&mut Budget::new(4096)) {
            Poll::Done(accepted) => return Ok(accepted.root),
            Poll::NeedsShaping(batch) => {
                for (ticket, input) in batch.requests {
                    job.deliver_shaping(ticket, Ok(shaper.shape(&input.request())))
                        .unwrap();
                }
            }
            Poll::Yielded => (),
            Poll::Refused(reason) => return Err(reason),
        }
    }
    panic!("layout did not finish within 100000 steps")
}
