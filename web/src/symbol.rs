use super::{has_prop, Plan, PropId};
use crate::control_emission::pick;
use crate::expr::{self, Scope};
use crate::projection::escape;
use crate::resource::quote;
use exact_core_engine::{DevStyleSnapshot, SsrNode};
use exact_kernel_style::NodeType;
use exact_plan::{ArmsId, Code, EventKind, NodesId, NodesRow};
use exact_scene::Role;
use std::collections::{BTreeMap, BTreeSet};

pub(crate) enum SymbolControl {
    Outside,
    Inside,
    ByRole(Vec<(NodesId, Code)>),
}

fn widget(role: &str) -> bool {
    matches!(Role::authored(role), Ok(Some(role)) if role.control())
}

// Fold choices before selecting the row's inputs. Switching between two
// non-widget roles must not make a retained image depend on the switch.
fn fixed_kind(plan: &Plan, code: Code, test: fn(&str) -> bool) -> Option<bool> {
    use crate::lowering::Expr;
    fn kind(expr: &Expr, test: fn(&str) -> bool) -> Option<bool> {
        match expr {
            Expr::Text(s) => Some(test(s)),
            Expr::Choose(_, a, b) => {
                let first = kind(a, test)?;
                (first == kind(b, test)?).then_some(first)
            }
            _ => None,
        }
    }
    kind(&crate::lowering::lower(plan, code).ok()?.value, test)
}

// A second button closes the first one and its open descendants. A second
// anchor closes the earlier anchor. Sites follow source order within a view.
fn control_ancestors<'a>(plan: &'a Plan, site: NodesId) -> impl Iterator<Item = NodesId> + 'a {
    let path = crate::mode::ancestry(plan, crate::mode::parent(plan, &plan.node(site)));
    let link = move |id: NodesId| has_prop(plan, id.0 as usize, PropId::Href);
    let mut closed = 0;
    path.collect::<Vec<_>>()
        .into_iter()
        .rev()
        .filter(move |&id| {
            if id.0 < closed {
                return false;
            }
            if plan.node(id).node_type != NodeType::Pressable as u8 {
                return true;
            }
            let anchor = link(id);
            let next = (id.0 + 1..site.0).map(NodesId).rfind(|&other| {
                plan.node(other).node_type == NodeType::Pressable as u8 && link(other) == anchor
            });
            if let Some(other) = next {
                if !anchor {
                    closed = other.0;
                }
                return false;
            }
            true
        })
}

// V11 checks literal widget roles. A bound role can also appear on an
// otherwise unnamed container, so look for a source of its name.
fn has_name_source(plan: &Plan, id: NodesId) -> bool {
    use PropId::*;
    let names = |node: &NodesRow| {
        [AccessibilityLabel, AccessibilityLabelledBy, Title, Text]
            .into_iter()
            .any(|prop| {
                crate::plan::first_prop(plan, node, prop).is_some_and(|b| {
                    crate::mode::literal(plan, b.expr).is_none_or(|s| !s.trim().is_empty())
                })
            })
    };
    let node = plan.node(id);
    names(&node) || crate::plan::descendants(plan, Some(id), node.arm, 0, &|child, _| names(child))
}

/// A symbol with its own semantics or focus target needs its own alternative.
/// For a bound role, the current instance determines whether the ancestor is a widget.
pub(crate) fn symbol_control(plan: &Plan, site: NodesId) -> SymbolControl {
    use PropId::*;
    use SymbolControl::*;
    let node = plan.node(site);
    if node.node_type != NodeType::Image as u8
        || [
            AccessibilityRole,
            AccessibilityLabel,
            AccessibilityLabelledBy,
            AccessibilityElementsHidden,
            Title,
            TabIndex,
        ]
        .into_iter()
        .any(|id| has_prop(plan, site.0 as usize, id))
    {
        return Outside;
    }
    if crate::plan::first_prop(plan, &node, ImageSource)
        .and_then(|b| fixed_kind(plan, b.expr, |s| s.starts_with("symbol:")))
        == Some(false)
    {
        return Outside;
    }
    let mut roles = Vec::new();
    for id in control_ancestors(plan, site) {
        let parent = plan.node(id);
        if matches!(
            NodeType::from_wire(parent.node_type),
            Some(NodeType::Pressable | NodeType::Control)
        ) {
            return Inside;
        }
        if let Some(role) = crate::plan::first_prop(plan, &parent, AccessibilityRole) {
            match fixed_kind(plan, role.expr, widget) {
                Some(false) => {}
                _ if !has_name_source(plan, id) => {}
                Some(true) => return Inside,
                None => roles.push((id, role.expr)),
            }
        }
    }
    if roles.is_empty() {
        Outside
    } else {
        ByRole(roles)
    }
}

pub(crate) fn role_inputs(plan: &Plan, site: NodesId) -> impl Iterator<Item = Code> {
    let roles = match symbol_control(plan, site) {
        SymbolControl::ByRole(roles) => roles,
        _ => Vec::new(),
    };
    roles.into_iter().map(|(_, code)| code)
}

/// Use the decision that wrote aria-hidden on every rendered instance.
pub(crate) fn decorative(plan: &Plan, site: usize, initial: Option<bool>) -> bool {
    let id = NodesId(site as u32);
    let node = plan.node(id);
    if let Some(hidden) = initial {
        if !hidden {
            return false;
        }
        let source = crate::plan::first_prop(plan, &node, PropId::ImageSource);
        let changing = source
            .into_iter()
            .map(|b| b.expr)
            .chain(role_inputs(plan, id))
            .any(|code| crate::active::depends(plan, code));
        if !changing {
            return true;
        }
    }
    // Unmounted rows and changing bindings also need the live emitter's
    // decision. Keep the probe's expression helpers out of the publication.
    let probe = plan.unselected();
    let mut scope = Scope::at_arm(&probe, node.arm);
    scope.finite_items = true;
    scope.string_choices = true;
    symbol_control(&probe, id)
        .live(&probe, &scope)
        .is_ok_and(|hidden| hidden.as_deref() == Some("true"))
        && crate::projection::nodes::plan_element_in(&probe, &node, Some(&scope))
            .is_ok_and(|(tag, _)| tag == "svg")
}

impl SymbolControl {
    pub(crate) fn initial(self, runner: &DevStyleSnapshot, node: SsrNode<'_>) -> bool {
        match self {
            Self::Outside => false,
            Self::Inside => true,
            Self::ByRole(roles) => {
                let parent = |n: &SsrNode<'_>| n.parent.and_then(|id| runner.view_node(id));
                std::iter::successors(parent(&node), parent).any(|ancestor| {
                    roles
                        .iter()
                        .any(|(id, _)| Some(*id) == runner.view_site(ancestor.id))
                        && ancestor
                            .props
                            .str(PropId::AccessibilityRole)
                            .is_some_and(widget)
                })
            }
        }
    }

    fn live(self, plan: &Plan, scope: &Scope) -> Result<Option<String>, String> {
        let roles = match self {
            Self::Outside => return Ok(None),
            Self::Inside => return Ok(Some("true".into())),
            Self::ByRole(roles) => roles,
        };
        let mut tests = Vec::new();
        for (id, code) in roles {
            let mut owner = scope.owner(plan, plan.node(id).arm)?;
            owner.finite_items = true;
            let (mut widget_role, mut other) = (false, false);
            let (test, _) = expr::finite(plan, code, &owner, &mut |value| {
                let control = value.as_str().is_some_and(widget);
                widget_role |= control;
                other |= !control;
                Ok(control.to_string())
            })?;
            if widget_role && !other {
                return Ok(Some("true".into()));
            }
            if widget_role {
                tests.push(test);
            }
        }
        Ok((!tests.is_empty()).then(|| tests.join("||")))
    }
}

#[derive(Debug)]
pub(crate) struct Symbol {
    view_box: String,
    pub content: String,
    mask: Option<String>,
}

pub(crate) fn hide_when_empty(plan: &Plan, site: usize) -> bool {
    !has_prop(plan, site, PropId::AccessibilityRole)
        && !has_prop(plan, site, PropId::AccessibilityElementsHidden)
}

impl Symbol {
    pub(crate) fn attributes(
        &self,
        plan: &Plan,
        site: usize,
        decorative: bool,
        node: SsrNode<'_>,
    ) -> String {
        let role = has_prop(plan, site, PropId::AccessibilityRole);
        let props = node.props;
        let empty_label = has_prop(plan, site, PropId::AccessibilityLabel)
            && props
                .str(PropId::AccessibilityLabel)
                .is_none_or(str::is_empty)
            && hide_when_empty(plan, site);
        let mark = props
            .str(PropId::ImageSource)
            .and_then(|source| crate::grouped::symbol_mark(plan, site, source))
            .map(|(name, value)| format!(" {name}=\"{value}\""))
            .unwrap_or_default();
        let mask = self
            .mask
            .as_ref()
            .map(|m| super::html_attribute("mask", m))
            .unwrap_or_default();
        format!(
            " viewBox=\"{}\" width=\"1em\" height=\"1em\"{mask}{}{}{mark}",
            escape(&self.view_box),
            pick(!role && !decorative, " role=\"img\""),
            pick(empty_label || decorative, " aria-hidden=\"true\"")
        )
    }
}

pub(super) fn live(
    plan: &Plan,
    site: usize,
    source: &str,
    scope: &Scope,
) -> Result<String, String> {
    let art = symbol(plan, source)?;
    let hidden = symbol_control(plan, NodesId(site as u32)).live(plan, scope)?;
    let role = match hidden.as_deref() {
        Some("true") => ",'aria-hidden':true".into(),
        // The keyed writer sets only the listed attributes. Write false as well
        // as true so a widget that becomes a group exposes the image again.
        Some(test) => format!(",role:'img','aria-hidden':{test}"),
        None if has_prop(plan, site, PropId::AccessibilityRole) => String::new(),
        None => ",role:'img'".into(),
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
    !plan.icons.is_empty() && !matches!(crate::lowering::text(plan, code), Ok(Some(_)))
}

pub(super) fn live_source(
    plan: &Plan,
    site: usize,
    code: Code,
    scope: &Scope,
    value: String,
) -> Result<String, String> {
    let src = format!("$symbolSource({value})");
    if let Some(test) = symbol_control(plan, NodesId(site as u32)).live(plan, scope)? {
        let mut symbol = false;
        let finite = expr::finite(plan, code, scope, &mut |v| {
            symbol |= v.as_str().is_some_and(|s| s.starts_with("symbol:"));
            Ok(String::new())
        });
        if symbol || finite.is_err() {
            return Ok(format!(
                "...((src,h)=>Array.isArray(src)?{{src,'aria-hidden':h}}:{{src}})({src},{test})"
            ));
        }
    }
    Ok(format!("src:{src}"))
}

/// Whether an image can go from one icon to another, or to a browser URL.
fn changing(plan: &Plan, node: &NodesRow) -> bool {
    node.node_type == NodeType::Image as u8
        && crate::plan::bindings(plan, node).any(|b| {
            b.kind == exact_plan::BindingKind::Prop
                && b.id == PropId::ImageSource as u16
                && dynamic(plan, b.expr)
        })
}

/// SVG elements have no `click()`. Shared modules may also replace artwork
/// during activation, so the recorder needs its control before the modules load.
#[derive(Clone, Copy, Default)]
pub(crate) struct Pressed {
    pub any: bool,
    pub target: bool,
    pub in_control: bool,
    pub redrawn: bool,
    pub fallback: bool,
}

fn under_control(plan: &Plan, parent: Option<NodesId>, arm: Option<ArmsId>) -> bool {
    crate::mode::ancestry(plan, crate::mode::dom_parent(plan, parent, arm)).any(|id| {
        let node = plan.node(id);
        let button = matches!(
            NodeType::from_wire(node.node_type),
            Some(NodeType::Pressable | NodeType::Control)
        );
        (button || plan.events(&node).any(|event| event == EventKind::Press))
            && !has_prop(plan, id.0 as usize, PropId::Href)
    })
}

// A shared body can have callers both inside and outside controls. Follow each
// body and slot fill once, even when a component repeats another component.
fn control_arms(plan: &Plan) -> BTreeSet<ArmsId> {
    let slots: BTreeSet<_> = plan
        .component_slots
        .iter()
        .filter(|slot| under_control(plan, slot.parent, slot.arm))
        .map(|slot| slot.def)
        .collect();
    let bodies = plan
        .component_uses
        .iter()
        .map(|site| (plan.component_def(site.def).arm, site, false));
    let fills = plan.component_use_frames.iter().filter_map(|frame| {
        let site = plan.component_use(frame.use_id);
        Some((frame.slot_arm?, site, slots.contains(&site.def)))
    });
    let mut nested = BTreeMap::<_, Vec<_>>::new();
    let mut pending = Vec::new();
    for (arm, site, in_slot) in bodies.chain(fills) {
        let caller = plan.caller_arm(site);
        if !plan.baked_path(caller) {
            continue;
        }
        if in_slot || under_control(plan, site.parent, caller) {
            pending.push(arm);
        } else if let Some((owner, _)) = plan.arm_path(caller).last() {
            nested.entry(owner).or_default().push(arm);
        }
    }
    let mut reached = BTreeSet::new();
    while let Some(arm) = pending.pop() {
        reached.insert(arm);
        if let Some(children) = nested.remove(&arm) {
            pending.extend(children);
        }
    }
    reached
}

pub(crate) fn pressed(plan: &Plan) -> Pressed {
    use crate::projection::nodes::{disposition, plan_element_in, Disposition, SVG};
    let probe = std::cell::LazyCell::new(|| plan.unselected());
    let svg = |node: &NodesRow| {
        if node.node_type != NodeType::Image as u8 {
            return NodeType::from_wire(node.node_type)
                .is_some_and(|kind| matches!(disposition(kind), Disposition::Element(_, SVG)));
        }
        let mut scope = Scope::at_arm(&probe, node.arm);
        scope.finite_items = true;
        plan_element_in(&probe, node, Some(&scope)).is_ok_and(|(_, space)| space == SVG)
    };
    let shared = std::cell::LazyCell::new(|| control_arms(plan));
    let mut drawings = Pressed::default();
    for (_, node) in plan.view_nodes() {
        let redrawn = changing(plan, &node);
        if !redrawn && !svg(&node) {
            continue;
        }
        drawings.any = true;
        // A role can match the recorder even when the press bubbles to a parent.
        let target = plan.events(&node).any(|event| event == EventKind::Press)
            || crate::plan::first_prop(plan, &node, PropId::AccessibilityRole)
                .is_some_and(|role| fixed_kind(plan, role.expr, widget) != Some(false));
        let in_component = plan
            .arm_path(node.arm)
            .last()
            .is_some_and(|(arm, _)| shared.contains(&arm));
        if target || in_component || under_control(plan, node.parent, node.arm) {
            drawings.fallback |= redrawn || in_component;
            drawings.target |= target;
            drawings.in_control = true;
            drawings.redrawn |= redrawn;
        }
    }
    drawings
}

pub(crate) fn wrap(plan: &Plan, node: &NodesRow, row: String) -> String {
    if !changing(plan, node) {
        return row;
    }
    let tinted = crate::mode::style(plan, node, exact_kernel_style::StyleId::TintColor).is_some();
    format!("$symbolRow({row},{tinted})")
}

pub(crate) const METHODS: &str = concat!(
    "const $art={make(){return document.createElementNS(this.ns,this.tag)},",
    "paint(n){const s=this.attrs['data-symbol'];if(n.innerHTML!==s)n.innerHTML=s}};"
);

pub(crate) fn namespace(ns: &str, node: &NodesRow, deferred: bool) -> String {
    let methods = pick(
        deferred && node.node_type == NodeType::Image as u8,
        ",...$art",
    );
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
        include_str!("symbol.js")
            .replace("/*mask*/", mask)
            .replace("/*methods*/", pick(deferred, "Object.assign(row,$art);"))
    )
}
