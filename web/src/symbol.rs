use super::{has_prop, Plan, PropId};
use crate::projection::escape;
use crate::resource::quote;
use std::collections::BTreeMap;

#[derive(Debug)]
pub(crate) struct Symbol {
    view_box: String,
    pub content: String,
    mask: Option<String>,
}

impl Symbol {
    pub(crate) fn attributes(
        &self,
        plan: &Plan,
        site: usize,
        props: &exact_kernel_style::PropList,
    ) -> String {
        let role = has_prop(plan, site, PropId::AccessibilityRole);
        let hidden = has_prop(plan, site, PropId::AccessibilityLabel)
            && props
                .str(PropId::AccessibilityLabel)
                .is_none_or(str::is_empty)
            && !role
            && !has_prop(plan, site, PropId::AccessibilityElementsHidden);
        let mark = props
            .str(PropId::ImageSource)
            .and_then(|source| crate::grouped::symbol_mark(plan, site, source))
            .map(|(name, value)| format!(" {name}=\"{value}\""))
            .unwrap_or_default();
        let mask = self
            .mask
            .as_ref()
            .map(|m| format!(" mask=\"{}\"", escape(m)))
            .unwrap_or_default();
        format!(
            " viewBox=\"{}\" width=\"1em\" height=\"1em\"{mask}{}{}{mark}",
            escape(&self.view_box),
            if role { "" } else { " role=\"img\"" },
            if hidden { " aria-hidden=\"true\"" } else { "" }
        )
    }
}

pub(super) fn live(plan: &Plan, site: usize, source: &str) -> Result<String, String> {
    let art = symbol(plan, source)?;
    let role = if has_prop(plan, site, PropId::AccessibilityRole) {
        ""
    } else {
        ",role:'img'"
    };
    let mark = crate::grouped::symbol_mark(plan, site, source)
        .map(|(name, value)| format!(",'{name}':'{value}'"))
        .unwrap_or_default();
    let mask = art
        .mask
        .as_ref()
        .map(|m| format!(",mask:{}", quote(m)))
        .unwrap_or_default();
    Ok(format!(
        "viewBox:{},width:'1em',height:'1em'{role},'data-symbol':{}{mask}{mark}",
        quote(&art.view_box),
        quote(&art.content)
    ))
}

/// WebKit paints the whole rectangle if the mask is on the rectangle itself.
/// Apply it to the outer SVG so the image scales with the symbol box.
fn file_symbol(plan: &Plan, file: &str, view_box: &str) -> Result<Symbol, String> {
    let published = plan.facts.asset_urls.get(file).ok_or_else(|| {
        format!("Supply the declared icon file {file} under the app's assets directory")
    })?;
    let url = url::form_urlencoded::byte_serialize(published.as_bytes())
        .collect::<String>()
        .replace("%2F", "/")
        .replace('+', "%20");
    // The external image applies its own viewBox origin.
    let size = view_box
        .splitn(3, ' ')
        .nth(2)
        .ok_or("An icon needs a viewBox with a width and height")?;
    Ok(Symbol {
        view_box: format!("0 0 {size}"),
        content: r#"<rect width="100%" height="100%" fill="currentColor"></rect>"#.into(),
        mask: Some(format!("url(/{url}) center/contain no-repeat")),
    })
}

/// Portable web artwork is declared in the schema under the repository's MIT licence.
/// Opaque platform names with no web row remain a named build refusal.
pub(crate) fn symbol(plan: &Plan, source: &str) -> Result<Symbol, String> {
    let icon = exact_core_plan::icons::resolve_source(plan, source);
    let source = icon.as_deref().unwrap_or(source);
    let name = source
        .strip_prefix("symbol:")
        .ok_or("symbol source needs its namespace")?;
    if let Some(icon) = exact_kernel_style::Icon::parse(name) {
        if let Some(file) = crate::assets::icon_file(icon) {
            return file_symbol(plan, &file, icon.view_box);
        }
    }
    let art = exact_kernel_style::symbol_path(name).ok_or_else(|| {
        format!("imageSource {source} has no licensed portable web glyph; supply application SVG art or a browser image URL")
    })?;
    let paint = if art.filled {
        format!(
            "fill=\"currentColor\" fill-rule=\"{}\"",
            if art.even_odd { "evenodd" } else { "nonzero" }
        )
    } else {
        "fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\"".into()
    };
    Ok(Symbol {
        view_box: art.view_box.into(),
        mask: None,
        content: art
            .d
            .split(';')
            .map(|d| format!("<path d=\"{}\" {paint}></path>", escape(d)))
            .collect(),
    })
}

/// A design with portable icons can construct icon names from live data.
/// Literal sources still go through the static symbol and URL checks.
pub(crate) fn dynamic(plan: &Plan, code: exact_plan::Code) -> bool {
    !plan.icons.is_empty()
        && !matches!(
            crate::lowering::lower(plan, code),
            Ok(crate::lowering::Body {
                value: crate::lowering::Expr::Text(_),
                ..
            })
        )
}

pub(crate) fn wrap(plan: &Plan, node: &exact_plan::NodesRow, row: String) -> String {
    if node.node_type != exact_kernel_style::NodeType::Image as u8
        || !node.bindings.iter().any(|b| {
            let b = plan.binding(b);
            b.kind == exact_plan::BindingKind::Prop
                && b.id == PropId::ImageSource as u16
                && dynamic(plan, b.expr)
        })
    {
        return row;
    }
    let tinted = crate::mode::style(plan, node, exact_kernel_style::StyleId::TintColor).is_some();
    format!("$symbolRow({row},{tinted})")
}

pub(crate) const METHODS: &str = concat!(
    "const $art={make(){return document.createElementNS(this.ns,this.tag)},",
    "paint(n){const s=this.attrs['data-symbol'];if(n.innerHTML!==s)n.innerHTML=s}};"
);

pub(crate) fn namespace(ns: &str, node: &exact_plan::NodesRow, deferred: bool) -> String {
    let methods = if deferred && node.node_type == exact_kernel_style::NodeType::Image as u8 {
        ",...$art"
    } else {
        ""
    };
    format!(",ns:{}{methods}", quote(ns))
}

/// Only declared portable art reaches data-symbol. A live string selects an
/// entry or takes the normal guarded browser URL path.
pub(crate) fn runtime(plan: &Plan, deferred: bool) -> String {
    let mut sources = BTreeMap::new();
    let mut masks = false;
    let keys =
        plan.icons
            .iter()
            .map(|icon| plan.str(icon.name))
            .chain(plan.strings.iter().filter_map(|s| {
                s.strip_prefix("symbol:")
                    .or_else(|| exact_kernel_style::generated::symbol_role(s).map(|_| s))
            }));
    for name in keys {
        let source = format!("symbol:{name}");
        if let Ok(art) = symbol(plan, &source) {
            masks |= art.mask.is_some();
            let mut row = vec![art.view_box, art.content];
            row.extend(art.mask);
            sources.insert(source, row);
        }
    }
    // A row that switches back to a path must clear its previous image mask.
    let mask = if masks { "mask:src[2]||'none'," } else { "" };
    let urls = serde_json::to_string(&sources).unwrap();
    format!(
        "const $symbols={};{}",
        crate::sanitize::escape_inline_script(&urls),
        include_str!("symbol.js").replace("/*mask*/", mask).replace(
            "/*methods*/",
            if deferred {
                "Object.assign(row,$art);"
            } else {
                ""
            }
        )
    )
}
