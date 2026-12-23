//! The browser propagates the body's background to the canvas, past a short page
//! and behind the status bar. Only the first root can supply that color (LLP 1115 D2).
use crate::control_emission::{optional, pick};
use crate::expr::{finite, Scope};
use crate::projection::styles::{self, Printer};
use crate::projection::unsupported;
use crate::{bindings, census::Census, mode, plan::Plan};
use exact_core_engine::{DevStyleSnapshot, SsrNode};
use exact_diag::Diagnostic;
use exact_kernel_style::style::{roles, ColorValue, Dimension, RowValue};
use exact_kernel_style::{
    PropId,
    StyleId::{self, *},
    StyleProps,
};
use exact_plan::{BindingKind, BindingsRow, NodesId, NodesRow, Value};

#[derive(Default)]
pub(crate) struct Ground {
    pub(crate) css: String,
    pub(crate) script: String,
}

/// A short page can fill the canvas. A panel with gutters or holes cannot, nor can one that moves
/// or fades. `None` is for a style that changes none of this, whatever its value.
fn covers(id: StyleId, style: &StyleProps) -> Option<bool> {
    let value = style.get(id);
    // `1em` is zero while the font is.
    let absolute = style.relative.get(id).is_none_or(|(_, n)| n == 0.);
    Some(match id {
        Width | MaxWidth => value == RowValue::Dimension(Dimension::Percent(100.)),
        PositionType => matches!(value, RowValue::Enum("relative" | "static")),
        // A cleared `display` is `inline`.
        Display => style.mask.has(id) && matches!(value, RowValue::Enum("block" | "flex" | "grid")),
        Visibility => value == RowValue::Enum("visible"),
        BackgroundClip => value == RowValue::Enum("border-box"),
        // A person can drag such a root narrower than the page.
        Resize => matches!(value, RowValue::Enum("none" | "vertical" | "block")),
        Top
        | Right
        | Bottom
        | Left
        | InsetBlockStart
        | InsetBlockEnd
        | InsetInlineStart
        | InsetInlineEnd
        | MarginTop
        | MarginRight
        | MarginBottom
        | MarginLeft
        | BorderRadiusTopLeft
        | BorderRadiusTopRight
        | BorderRadiusBottomRight
        | BorderRadiusBottomLeft => absolute && value == RowValue::Dimension(Dimension::Points(0.)),
        Opacity | ClipPath | MaskImage | Transform | Translate | TranslatePercent | Scale
        | Rotate | Filter | Animation | AspectRatio | PressScale | PressOpacity
        | PressOpacityTo | PressBackgroundColor => false,
        _ => return None,
    })
}

/// Whether the browser makes the element as wide as the page, with nothing around it. It sizes a
/// picture, a control or a run of text by what is in it, and puts a margin above and below a list.
fn wide(plan: &Plan, node: &NodesRow) -> bool {
    let element = crate::projection::nodes::plan_element(plan, node);
    element.is_ok_and(|(tag, _)| {
        matches!(
            tag.as_str(),
            "div"
                | "main"
                | "section"
                | "article"
                | "aside"
                | "nav"
                | "header"
                | "footer"
                | "form"
                | "li"
                | "h1"
                | "h2"
                | "h3"
                | "h4"
                | "h5"
                | "h6"
        )
    })
}

/// The root's color, unless what is behind it shows through in some appearance. A root that
/// `fades` between two colors shows it on the way to a clear one.
fn whole(style: &StyleProps, fades: bool) -> Option<ColorValue> {
    let RowValue::ColorValue(color) = style.get(BackgroundColor) else {
        return None;
    };
    // The fallback of a color with a web value of its own, or in another space, says nothing
    // about the alpha that the page paints.
    match roles::painted_override(color).unwrap_or(color) {
        ColorValue::Platform(id) if roles::platform(id)?.web.is_some() => return None,
        ColorValue::Profiled(_) => return None,
        _ => {}
    }
    let [light, dark] = [false, true].map(|dark| color.resolve(dark).a());
    (light == dark && (light == 255 || light == 0 && !fades)).then_some(color)
}

pub(crate) fn opaque(style: &StyleProps) -> bool {
    whole(style, true).is_some()
}

/// Whether each value that a style can have passes, in each of the modes. An arm can unset it.
fn always(
    plan: &Plan,
    row: &BindingsRow,
    tuples: &mode::Tuples,
    passes: &mut dyn FnMut(Option<&StyleProps>) -> bool,
) -> bool {
    let mut scope = Scope::default();
    scope.string_choices = true;
    scope.optional_style = true;
    scope.root_background = row.id == BackgroundColor as u16;
    let mut leaf = |value: &Value| {
        let value = match value {
            Value::Option(payload) => payload.as_deref(),
            value => Some(value),
        };
        for &tuple in tuples {
            let read = value.map(|value| mode::read(plan, row, value, tuple));
            let style = read.transpose()?.map(|(style, _)| style);
            passes(style.as_ref())
                .then_some(())
                .ok_or("another value")?;
        }
        Ok(String::new())
    };
    match fixed(plan, row) {
        Some(value) => leaf(&value).is_ok(),
        None => finite(plan, row.expr, &scope, &mut leaf).is_ok(),
    }
}

/// The one value that a style has for the life of the page.
fn fixed(plan: &Plan, row: &BindingsRow) -> Option<Value> {
    bindings::fixed_value(plan, row.expr).or_else(|| bindings::constant_value(plan, row.expr))
}

pub(crate) fn of(
    plan: &Plan,
    site: NodesId,
    style: &StyleProps,
    live: bool,
    census: &mut Census,
) -> Result<Ground, String> {
    let node = plan.node(site);
    let declared = |id| mode::style(plan, &node, id);
    // A popover is hidden until it opens over the page.
    let popover = crate::plan::first_prop(plan, &node, PropId::Popover).is_some();
    // A server-driven document holds the root's paint in a class, which the script can't read.
    let page = census.embed.is_none() && census.fragment.is_none() && !census.sdui_document;
    let page = page && !popover && wide(plan, &node);
    let fades = declared(Transition).is_some();
    let (Some(background), Some(initial)) = (
        declared(BackgroundColor).filter(|_| page),
        whole(style, fades),
    ) else {
        return Ok(Ground::default());
    };
    let tuples = mode::control_tuples(plan, site);
    let modes = tuples.len() > 1;
    let state = |b: &BindingsRow| live && fixed(plan, b).is_none();
    // The root's own styles count by each value they can have, and so do its hover and focus looks.
    let fills = |b: &BindingsRow, look: bool| {
        let id = StyleId::from_bit(b.id.into()).expect("validated style");
        let mut passes =
            |style: Option<&StyleProps>| style.is_none_or(|style| covers(id, style) != Some(false));
        // The page follows no look or media query that paints the root. The binding of a media
        // query has only its value for a mouse left.
        let media = census.pointer.style(site.0, id);
        let paints = matches!(id, BackgroundColor | ColorScheme) && (look || media);
        !paints
            && !(media && covers(id, style).is_some())
            && (look || passes(Some(style)))
            && (!(look || modes || state(b)) || always(plan, b, &tuples, &mut passes))
    };
    let own = crate::plan::bindings(plan, &node).filter(|b| b.kind == BindingKind::Style);
    let looks = plan.looks.iter().filter(|look| look.node == site);
    let mut looks = looks.flat_map(|look| look.bindings.iter());
    let clear = initial.resolve(false).a() == 0;
    let mut changes = false;
    let mut takes = |style: Option<&StyleProps>| {
        let color = style.map(|style| whole(style, fades));
        changes |= color.map_or(!clear, |color| color != Some(initial));
        color.map_or(!fades, |color| color.is_some())
    };
    if !own.into_iter().all(|b| fills(&b, false))
        || !looks.all(|id| fills(&plan.binding(id), true))
        || (modes || state(&background)) && !always(plan, &background, &tuples, &mut takes)
        || clear && !changes
    {
        return Ok(Ground::default());
    }
    let edited = census.development;
    let pinned = modes && mode::has_pin(plan, site);
    // Window variables already live on the body. Share the root's declaration
    // even when a single button changes the mode without a live template.
    let window = crate::plan::style_literal(plan, background.expr)
        .filter(|_| !state(&background) && !pinned && !edited);
    let mut follow = String::new();
    let paint = match window {
        _ if !changes && !edited => styles::declaration(style, BackgroundColor, plan)?,
        Some(value) => {
            mode::leaf(plan, &background, &value, &tuples, census)?
                .0
                .text
        }
        None => {
            // Set only private variables inline so a later app stylesheet still wins. The body
            // starts with the first color in one, not behind it: a root that clears its own
            // unsets the variable, and what is behind the page shows again.
            // Resolve a pin's variable in its own scope, keeping light-dark() live in CSS.
            let own = pick(
                pinned,
                "if(c.startsWith('var(--exact-mode-'))c=getComputedStyle(e).getPropertyValue(c.slice(4,-1));",
            );
            follow = format!("let c=e.style.backgroundColor;{own}r.style.setProperty('--exact-ground',c||'unset');");
            // An edit of the color changes the root alone, so its page doesn't state it.
            let color = styles::value(style, BackgroundColor, Printer::Color, plan)?;
            let color = optional(!edited, || format!("--exact-ground:{color};"));
            format!("{color}background-color:var(--exact-ground)")
        }
    };
    let scheme = match declared(ColorScheme) {
        None => String::new(),
        Some(b) if edited || state(&b) => {
            follow.push_str("r.style.setProperty('--exact-scheme',e.style.colorScheme||'unset');");
            let initial = styles::value(style, ColorScheme, Printer::Keyword, plan)?;
            let initial = optional(!edited, || format!("--exact-scheme:{initial};"));
            format!("{initial}color-scheme:var(--exact-scheme);")
        }
        Some(_) => styles::declaration(style, ColorScheme, plan)?,
    };
    let css = format!("body{{{scheme}{}}}", paint.trim_end_matches(';'));
    let mode = pick(pinned, ",'data-exact-mode'");
    // Only scripts stand beside the root, which stays for the life of the page. This one leaves,
    // so that the activation finds what it expects there.
    let script = optional(!follow.is_empty(), || {
        let body = crate::sanitize::escape_inline_script(&format!("{{const r=document.body,e=r.querySelector(':scope>:not(script)'),f=()=>{{{follow}}};f();new MutationObserver(f).observe(e,{{attributeFilter:['style'{mode}]}});document.currentScript.remove();}}"));
        format!("<script>{body}</script>")
    });
    Ok(Ground { css, script })
}

impl crate::projection::Page {
    /// Read what a document root asks of the page. The canvas follows the first one.
    pub(crate) fn open_root(
        &mut self,
        plan: &Plan,
        site: NodesId,
        node: &SsrNode<'_>,
        live: bool,
        runner: &DevStyleSnapshot,
        census: &mut Census,
    ) -> Result<(), Diagnostic> {
        self.root_height |= styles::root_value(node.style);
        if runner.roots().first() == Some(&node.id) {
            self.ground = of(plan, site, node.style, live, census).map_err(unsupported)?;
            census.inline_ground = (!self.ground.script.is_empty()).then_some(site);
        }
        Ok(())
    }

    /// The canvas script stands beside the root. The shared rows stay last, because the
    /// activation reads them from its preceding sibling.
    pub(crate) fn close_root(&mut self) {
        self.html.push_str(&self.ground.script);
        self.has_inline_script |= !self.ground.script.is_empty();
        self.html.push_str(&self.shape_data);
    }
}
