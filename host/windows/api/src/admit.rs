//! What the packaged runner performs (LLP 1271.000 D3).
//!
//! These lists name what is accepted. A new style, property, event or command
//! is therefore refused until a change adds it here with its behaviour.
use crate::App;
use exact_core_plan::{AdmissionSite, StyleColumn};
use exact_plan::{BindingKind, BindingsRow, EventKind, FetchesRow, NodesId, NodesRow, Plan, Value};
use exact_schema::{NodeType, PropId, StyleId};
use sha2::{Digest, Sha256};

/// The smallest prebuilt program that covers a plan (LLP 1271.000 D1).
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Runner {
    Plain,
    Standard,
    Script,
}

impl Runner {
    pub const ALL: [Self; 3] = [Self::Plain, Self::Standard, Self::Script];

    pub fn name(self) -> &'static str {
        match self {
            Self::Plain => "plain",
            Self::Standard => "standard",
            Self::Script => "script",
        }
    }

    /// The executable beside the CLI, without its extension.
    pub fn program(self) -> String {
        format!("exact-windows-{}", self.name())
    }
}

/// Why the runner declines a plan, and where the author wrote it.
#[derive(Clone, Debug)]
pub struct Refusal {
    pub message: String,
    pub sites: Vec<AdmissionSite>,
}

impl From<String> for Refusal {
    fn from(message: String) -> Self {
        Self {
            message,
            sites: Vec::new(),
        }
    }
}

/// Layout, which the shared engine computes, and boxes, on any element.
const ANY: &[StyleId] = {
    use StyleId::*;
    &[
        Width,
        Height,
        MinWidth,
        MinHeight,
        MaxWidth,
        MaxHeight,
        AspectRatio,
        BoxSizing,
        PaddingTop,
        PaddingRight,
        PaddingBottom,
        PaddingLeft,
        MarginTop,
        MarginRight,
        MarginBottom,
        MarginLeft,
        Display,
        Direction,
        FlexDirection,
        FlexWrap,
        FlexGrow,
        FlexShrink,
        FlexBasis,
        JustifyContent,
        AlignItems,
        AlignSelf,
        RowGap,
        ColumnGap,
        GridTemplateColumns,
        PositionType,
        Top,
        Right,
        Bottom,
        Left,
        ZIndex,
        OverflowX,
        OverflowY,
        ScrollMarginTop,
        ScrollMarginRight,
        ScrollMarginBottom,
        ScrollMarginLeft,
        ScrollSnapAlign,
        BackgroundColor,
        Opacity,
        BorderWidthTop,
        BorderWidthRight,
        BorderWidthBottom,
        BorderWidthLeft,
        BorderStyleTop,
        BorderStyleRight,
        BorderStyleBottom,
        BorderStyleLeft,
        BorderColorTop,
        BorderColorRight,
        BorderColorBottom,
        BorderColorLeft,
        BorderRadiusTopLeft,
        BorderRadiusTopRight,
        BorderRadiusBottomLeft,
        BorderRadiusBottomRight,
        CornerShape,
        // Inherited, so any box can set them for the text inside it.
        FontFamily,
        FontSize,
        FontWeight,
        FontStyle,
        FontVariantNumeric,
        LetterSpacing,
        LineHeight,
        TextAlign,
        TextColor,
        WhiteSpace,
        OverflowWrap,
        // CSS leaves hyphenation to the platform's dictionaries. There are none here.
        Hyphens,
        ColorScheme,
        AccentColor,
        PointerEvents,
        // A window has no insets to keep clear of.
        SafeArea,
    ]
};

/// What only some elements draw.
const ONLY: &[(&[NodeType], &[StyleId])] = {
    use NodeType::*;
    &[
        (
            &[Text],
            &[
                StyleId::TextDecorationLine,
                StyleId::TextOverflow,
                StyleId::TextWrapStyle,
                StyleId::LineClamp,
            ],
        ),
        (
            &[ScrollView, List, View],
            &[
                StyleId::ScrollSnapType,
                StyleId::ScrollPaddingTop,
                StyleId::ScrollPaddingRight,
                StyleId::ScrollPaddingBottom,
                StyleId::ScrollPaddingLeft,
                StyleId::ScrollbarWidth,
            ],
        ),
        (&[Pressable, Control, TextInput], &[StyleId::Appearance]),
        (&[TextInput], &[StyleId::PlaceholderColor]),
        // A tint colours a symbol. It leaves a picture alone, as on the web.
        (&[Image], &[StyleId::ObjectFit, StyleId::TintColor]),
        (
            &[Svg],
            &[
                StyleId::Fill,
                StyleId::FillOpacity,
                StyleId::FillRule,
                StyleId::Stroke,
                StyleId::StrokeOpacity,
                StyleId::StrokeWidth,
                StyleId::StrokeLinecap,
                StyleId::StrokeLinejoin,
                StyleId::StrokeMiterlimit,
                StyleId::StrokeDasharray,
                StyleId::StrokeDashoffset,
            ],
        ),
    ]
};

/// Styles of which only these values are drawn.
const VALUES: &[(StyleId, &[&str])] = {
    use StyleId::*;
    const LINE: &[&str] = &["solid", "none"];
    &[
        (BorderStyleTop, LINE),
        (BorderStyleRight, LINE),
        (BorderStyleBottom, LINE),
        (BorderStyleLeft, LINE),
        // DirectWrite breaks a word only when it is wider than its line.
        (OverflowWrap, &["break-word", "anywhere"]),
        // A grouped list asks for the platform's corners, which are round here.
        (CornerShape, &["round", "squircle"]),
    ]
};

const PROPS: &[PropId] = {
    use PropId::*;
    &[
        Text,
        Type,
        Id,
        TestId,
        SemanticTag,
        Disabled,
        DisabledStyled,
        FontShorthand,
        Href,
        HeadTitle,
        Value,
        AccessibilityLabel,
        AccessibilityRole,
        AccessibilityHeadingLevel,
        AccessibilityElementsHidden,
        AccessibilityChecked,
        Checked,
        Min,
        Max,
        Step,
        AccessibilitySelected,
        AccessibilityExpanded,
        AccessibilityPressed,
        AccessibilityBusy,
        AccessibilityControls,
        NavigationKey,
        NavigationBack,
        NavigationBar,
        NavigationScroll,
        Virtualized,
        ListRows,
        ListItemKey,
        EstimatedItemHeight,
        ReachMargin,
        Command,
        Commandfor,
        Closedby,
        // The compiler groups an alert this way. Its boxes are drawn as they are.
        AlertPart,
        Destructive,
        // The compiler writes a grouped list's look as styles.
        ListStyle,
        GroupedAction,
        GroupedRowSeparator,
        // These describe a phone's surroundings and have no effect in a window.
        ViewportFit,
        KeyboardDismissMode,
    ]
};

/// What only a text field reads.
const FIELD: &[PropId] = {
    use PropId::*;
    &[
        Placeholder,
        InputMode,
        EnterKeyHint,
        Autocapitalize,
        Autocomplete,
        Autocorrect,
        Spellcheck,
        Editable,
        Maxlength,
        Autofocus,
        AccessibilityInvalid,
    ]
};

const NODES: &[NodeType] = {
    use NodeType::*;
    &[
        View, Text, List, ScrollView, Pressable, Control, TextInput, Head, Image, Svg,
    ]
};

/// What only an image or a drawing reads.
const IMAGE: &[PropId] = &[PropId::ImageSource, PropId::Loading];
const VECTOR: &[PropId] = &[PropId::ViewBox, PropId::PreserveAspectRatio];

/// The control types that the host draws and operates.
const CONTROLS: &[&str] = &[
    "button", "submit", "progress", "checkbox", "switch", "range", "select",
];

/// The single-line fields. Each edits plain text and differs in its keyboard.
const FIELDS: &[&str] = &[
    "text", "search", "email", "tel", "url", "number", "password",
];

const EVENTS: &[EventKind] = {
    use EventKind::*;
    &[
        Press, Navigate, Reachend, Hover, Input, Change, Submit, Load, Error, Close, Cancel,
    ]
};

const COMMANDS: &[(&str, u64)] = &[
    ("focus", 1),
    ("preventDefault", 0),
    ("scrollIntoView", 4),
    ("showModal", 1),
    ("close", 1),
    ("blur", 0),
    ("copyText", 1),
    ("openURL", 1),
    ("saveFile", 4),
    ("setScheme", 1),
];

/// The commands that app.json must allow.
const GRANTS: &[(&str, &str)] = &[
    ("copyText", "clipboard.write"),
    ("saveFile", "fs.write doc:/"),
];

/// The engine compares the plan's own schema digest when it admits the plan.
pub(crate) fn digest() -> String {
    let lists =
        format!("{ANY:?}{ONLY:?}{VALUES:?}{PROPS:?}{FIELD:?}{IMAGE:?}{VECTOR:?}{NODES:?}{CONTROLS:?}{FIELDS:?}{EVENTS:?}{COMMANDS:?}");
    Sha256::digest(lists)[..8]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

struct Report<'a> {
    plan: &'a Plan,
    refusals: Vec<Refusal>,
    /// The page has a control that the plain program does not draw.
    controls: bool,
}

impl Report<'_> {
    /// One finding for each construct, with every place that uses it.
    fn refuse(&mut self, message: String, site: Option<AdmissionSite>) {
        match self.refusals.iter_mut().find(|r| r.message == message) {
            Some(found) => found.sites.extend(site),
            None => self.refusals.push(Refusal {
                message,
                sites: site.into_iter().collect(),
            }),
        }
    }

    fn node(&mut self, id: NodesId, node: &NodesRow) {
        let site = AdmissionSite::Node(id);
        let Some(kind) = NodeType::from_wire(node.node_type) else {
            return self.refuse("Windows does not know this element.".into(), Some(site));
        };
        // The vector compiler checks a drawing's parts and paint.
        if kind.is_svg_element() {
            return;
        }
        if !NODES.contains(&kind) {
            let name = kind.name();
            return self.refuse(format!("Windows does not show `{name}` yet."), Some(site));
        }
        let accepted = match kind {
            NodeType::Control => CONTROLS,
            NodeType::TextInput => FIELDS,
            _ => &[],
        };
        if !accepted.is_empty() {
            let bindings = node.bindings.iter().map(|id| self.plan.binding(id));
            let mut types =
                bindings.filter(|b| b.kind == BindingKind::Prop && b.id == PropId::Type as u16);
            // An input without a type takes plain text.
            let types = match types.next() {
                Some(b) => exact_core_plan::literal_values(self.plan, &b),
                None if kind == NodeType::TextInput => Some(Vec::new()),
                None => None,
            };
            let names = types.as_ref().map(|all| all.iter().map(Value::as_str));
            match names {
                Some(names) => {
                    for name in names {
                        let name = name.unwrap_or("untyped");
                        self.controls |= !["button", "submit"].contains(&name);
                        if accepted.contains(&name) {
                            continue;
                        }
                        let message = format!("Windows does not operate `{name}` controls yet.");
                        self.refuse(message, Some(site));
                    }
                }
                None => self.refuse("Windows needs a literal control type.".into(), Some(site)),
            }
        }
        for index in node.bindings.iter() {
            let binding = self.plan.binding(index);
            // The painter shows a field's text on one line.
            if kind == NodeType::TextInput
                && (binding.kind, binding.id) == (BindingKind::Prop, PropId::SemanticTag as u16)
            {
                let tags = exact_core_plan::literal_values(self.plan, &binding);
                if tags.is_none_or(|all| all.iter().any(|v| v.as_str() == Some("textarea"))) {
                    self.refuse("Windows does not show `textarea` yet.".into(), Some(site));
                }
            }
            self.binding(kind, &binding, AdmissionSite::NodeBinding(id, index));
        }
    }

    fn binding(&mut self, on: NodeType, b: &BindingsRow, site: AdmissionSite) {
        match b.kind {
            BindingKind::Style => match StyleId::from_bit(b.id.into()) {
                Some(style) => self.style(on, style, b, site),
                None => self.refuse("Windows does not know this style.".into(), Some(site)),
            },
            BindingKind::Prop => match PropId::from_wire(b.id) {
                Some(prop) if PROPS.contains(&prop) => (),
                Some(prop) if on == NodeType::TextInput && FIELD.contains(&prop) => (),
                Some(prop) if on == NodeType::Image && IMAGE.contains(&prop) => (),
                Some(prop) if on == NodeType::Svg && VECTOR.contains(&prop) => (),
                Some(prop) => self.refuse(
                    format!("Windows does not support the property {prop:?} yet."),
                    Some(site),
                ),
                None => self.refuse("Windows does not know this property.".into(), Some(site)),
            },
        }
    }

    fn style(&mut self, on: NodeType, style: StyleId, b: &BindingsRow, site: AdmissionSite) {
        let name = css(style);
        let drawn = |(nodes, styles): &(&[NodeType], &[StyleId])| {
            styles.contains(&style).then(|| nodes.contains(&on))
        };
        match ONLY.iter().find_map(drawn) {
            None if !ANY.contains(&style) => {
                let mut message = format!("Windows does not draw the style `{name}` yet.");
                if matches!(style, StyleId::Rotate | StyleId::RotateAxis) {
                    message.push_str(" Remove `rotate` from the Windows entry.");
                }
                return self.refuse(message, Some(site));
            }
            Some(false) => {
                let message = format!("Windows does not draw `{name}` on this element.");
                return self.refuse(message, Some(site));
            }
            _ => (),
        }
        // Only a scroll view or a list moves its content.
        let scrolls = matches!(on, NodeType::ScrollView | NodeType::List);
        if matches!(style, StyleId::OverflowX | StyleId::OverflowY) && !scrolls {
            let still = |v: &Value| matches!(v.as_str(), Some("visible" | "hidden" | "clip"));
            let values = exact_core_plan::literal_values(self.plan, b);
            if !values.is_some_and(|all| all.iter().all(still)) {
                self.refuse(OVERFLOW.into(), Some(site));
            }
            return;
        }
        let Some((_, allowed)) = VALUES.iter().find(|(id, _)| *id == style) else {
            return;
        };
        let values = exact_core_plan::literal_values(self.plan, b);
        // The compiler names a grouped list's look, and the theme draws it.
        let drawn = |v: &str| allowed.contains(&v) || v.starts_with("-exact-grouped-card-");
        if !values.is_some_and(|all| all.iter().all(|v| v.as_str().is_some_and(drawn))) {
            let allowed = allowed.join("`, `");
            self.refuse(
                format!("Windows draws `{name}` only as a literal `{allowed}`."),
                Some(site),
            );
        }
    }
}

fn css(style: StyleId) -> String {
    let mut out = String::new();
    for ch in format!("{style:?}").chars() {
        if ch.is_ascii_uppercase() && !out.is_empty() {
            out.push('-');
        }
        out.push(ch.to_ascii_lowercase());
    }
    out
}

const OVERFLOW: &str =
    "Windows scrolls only a `scroll` or a list. Use one in place of `overflow` on this element.";

/// What stops a box from becoming a scroll view, for the compiler's search.
pub fn scrolling(plan: &Plan, app: &App) -> Vec<String> {
    let refusals = admit(plan, app).err().unwrap_or_default();
    let messages = refusals.into_iter().map(|r| r.message);
    messages.filter(|m| m != OVERFLOW).collect()
}

/// Choose the program for a plan, or name everything that it cannot perform.
pub fn admit(plan: &Plan, app: &App) -> Result<Runner, Vec<Refusal>> {
    let mut report = Report {
        plan,
        refusals: Vec::new(),
        controls: false,
    };
    for (index, node) in plan.nodes.iter().enumerate() {
        report.node(NodesId(index as u32), &node);
    }
    for id in exact_core_plan::select_mounts(plan).collect::<std::collections::BTreeSet<_>>() {
        report.refuse(
            "Windows does not support changing options in a select (select.options). Use fixed options or put a button for each choice in a column.".into(),
            Some(AdmissionSite::Node(id)),
        );
    }
    for (index, handler) in plan.handlers.iter().enumerate() {
        if !EVENTS.contains(&handler.event) {
            let owner = plan
                .nodes
                .iter()
                .position(|n| n.handlers.iter().any(|id| id.0 == index as u32));
            report.refuse(
                format!(
                    "Windows does not deliver the event {:?} yet.",
                    handler.event
                ),
                owner.map(|n| AdmissionSite::Node(NodesId(n as u32))),
            );
        }
    }
    // The plain program answers a press only inside the page.
    let mut outside = plan.bindings.iter().any(|b| {
        let href = b.kind == BindingKind::Prop && b.id == PropId::Href as u16;
        let inside = |v: &Value| v.as_str().is_some_and(|s| s.starts_with('/'));
        let all = |values: Vec<Value>| values.iter().all(inside);
        href && !exact_core_plan::literal_values(plan, &b).is_some_and(all)
    });
    exact_core_plan::any_command(plan, |name, arity| {
        outside |= matches!(name, "copyText" | "openURL" | "saveFile" | "setScheme");
        let grant = GRANTS.iter().find(|(command, _)| *command == name);
        if let Some((_, grant)) = grant.filter(|(_, g)| !app.grants.iter().any(|a| a == g)) {
            report.refuse(
                format!("`{name}` needs \"{grant}\" in the grants of app.json."),
                None,
            );
        }
        if !COMMANDS.contains(&(name, arity)) {
            let known = COMMANDS.iter().any(|(command, _)| *command == name);
            let message = match known {
                true => format!("Windows does not run `{name}` with these arguments yet."),
                false => format!("Windows does not run the command `{name}` yet."),
            };
            report.refuse(message, None);
        }
        false
    });
    for resource in &plan.resources {
        let name = plan.str(resource.source);
        if exact_plan::host_owned_source(name)
            && !["exactTime", "exactPage", "exactViewport"].contains(&name)
        {
            report.refuse(format!("Windows does not supply `{name}()` yet."), None);
        }
    }
    let calls = exact_core_plan::has_app_sources(plan);
    for name in exact_core_plan::app_source_names(plan).filter(|_| !app.script) {
        report.refuse(
            format!(
                "Export `{name}` from app.ts. Windows runs app functions written in TypeScript."
            ),
            None,
        );
    }
    if !plan.modules.is_empty() {
        report.refuse(
            "Windows apps cannot include native modules yet.".into(),
            None,
        );
    }
    if let Some(Err(message)) = app
        .local
        .as_ref()
        .map(|rows| rows.covers(plan, Default::default()))
    {
        report.refuse(format!("`local` under `host.windows`: {message}."), None);
    }
    for resource in plan.resources.iter().filter(|_| app.local.is_none()) {
        let mut named = plan
            .fetches
            .iter()
            .filter(|r| plan.sources[r.source.0 as usize].name == resource.source);
        // A `query` that only reads is the one POST the carrier sends for a page.
        let query = |r: &FetchesRow| plan.fetch_parts(r.params).any(|(name, _)| name == "query");
        if named.any(|r| plan.str(r.method) == "POST" && !query(r)) {
            let name = plan.str(resource.source);
            report.refuse(
                format!("Windows cannot load a page's data with POST. Use GET in `{name}`, or send it from an action."),
                None,
            );
        }
    }
    for request in plan.fetches.iter().filter(|_| app.local.is_none()) {
        let (method, url) = (plan.str(request.method), plan.str(request.url));
        let sent = match (method, plan.str(request.body)) {
            ("GET", "") => request.headers.is_empty(),
            ("POST" | "PATCH", "" | "json") => request.headers.is_empty(),
            _ => false,
        };
        if !sent
            || plan.str(request.origin) == Plan::SERVING_ORIGIN
            || !exact_linux_api::read_url(url)
        {
            report.refuse(
                format!("Windows cannot send `{method} {url}` yet. It sends GET, and POST or PATCH with a JSON body, over HTTPS or numeric loopback HTTP."),
                None,
            );
        }
    }
    if app.id == crate::package::UNNAMED && crate::keeps(app, plan) {
        report.refuse(
            "Set app.id in app.json, so that what this app saves is its own.".into(),
            None,
        );
    }
    if !app.start.is_empty() {
        let found = match plan.router {
            Some(_) => exact_core_route::canonical_url(plan, Some(&app.start)).is_ok(),
            None => app.start == "/",
        };
        if !found {
            let message = format!("The app has no page at its start_url, {:?}.", app.start);
            report.refuse(message, None);
        }
    }
    if !report.refusals.is_empty() {
        return Err(report.refusals);
    }
    // The engine's own checks cover expressions, sources and layout. Only the
    // standard program links data sources and the host's facts.
    let links = exact_core_link::dynamic(StyleColumn::Neutral);
    let bare = exact_core_plan::Links {
        data: None,
        fetches: None,
        ..links
    };
    let supported = |admission: Result<_, String>| {
        admission.and_then(|a| exact_core_plan::require_supported::<{ u32::MAX }>(&a))
    };
    let fields = plan
        .nodes
        .iter()
        .any(|n| n.node_type == NodeType::TextInput as u8);
    let drawn = |n: exact_plan::NodesRow| {
        [NodeType::Image as u8, NodeType::Svg as u8].contains(&n.node_type)
    };
    let art = plan.nodes.iter().any(drawn);
    let saved = plan.root_settings_required();
    let controls = report.controls;
    let page = !plan.fetches.is_empty() || fields || art || controls;
    let plain = !page && !saved && !outside;
    if plain && supported(bare.admit_selected::<false>(plan)).is_ok() {
        return Ok(Runner::Plain);
    }
    let links = exact_core_link::dynamic_desktop(StyleColumn::Neutral).with_clipboard_writer(true);
    match supported(links.admit_selected::<true>(plan)) {
        Ok(()) if calls => Ok(Runner::Script),
        Ok(()) => Ok(Runner::Standard),
        Err(message) => {
            report.refuse(message, None);
            Err(report.refusals)
        }
    }
}
