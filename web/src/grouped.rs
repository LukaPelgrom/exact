//! The compiler supplies the grouped sheet. Its web publication reads the
//! neutral column and leaves adjacency and paint to the browser.

use crate::plan::{bindings, Plan};
use crate::projection::escape;
use crate::projection::props::{self, direct, idref};
use exact_core_engine::{DevStyleSnapshot, SsrNode};
use exact_kernel_style::{
    generated::MetricValue,
    style::{
        metrics::{self, Column},
        relative::{self, Unit},
        roles,
    },
    ColorValue, NodeType, PropId, RowValue, StyleId,
};
use exact_plan::bytecode::Instruction;
use exact_plan::{
    ArmsId, BindingKind, BindingsId, Code, NodesId, NodesRow, Opcode, RegionKind, StrId, Value,
};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    fmt::Write,
};

pub(crate) const LIST: &str = "data-exact-list-style";
pub(crate) const ROW: &str = "data-exact-grouped-row";
pub(crate) const SYMBOL: &str = "data-exact-grouped-symbol";
pub(crate) const WRAP: &str = "data-exact-item";
const HEADER: &str = "_exact_group_";
const LOOK_PAST: usize = 2;

// A nested grouped list is both the owner of its sections and a row in
// the outer list. Its wrapper carries the outer list's item role.
#[derive(Clone, Copy, Default)]
pub(crate) struct Part {
    pub role: Option<&'static str>,
    pub wrapper: Option<&'static str>,
    pub label: Option<(&'static str, usize)>,
    computed: bool,
}

// The sheet puts the rows in one column between an optional header and footer.
// A transparent section has the same structure but no separator marks.
fn classify(plan: &Plan) -> BTreeMap<usize, Part> {
    let mut parts = BTreeMap::<usize, Part>::new();
    if !selected(plan) {
        return parts;
    }
    // Computed IDs can match even a repeated header's instance suffix.
    let references = plan
        .bindings
        .iter()
        .filter(|b| is_prop(b, PropId::Id))
        .all(|b| crate::plan::literal_string(plan, b.expr).is_some_and(|s| !s.starts_with(HEADER)));
    let parent = |n: &NodesRow| crate::mode::parent(plan, n).map(|p| p.0 as usize);
    for (i, section) in plan.nodes.iter().enumerate() {
        let Some(list) = parent(&section).filter(|&p| props::has_prop(plan, p, PropId::ListStyle))
        else {
            continue;
        };
        match direct(plan, list, PropId::AccessibilityRole) {
            Some("list") => parts.entry(list).or_default().role = Some("group"),
            None => parts.entry(list).or_default().computed = true,
            _ => continue,
        }
        let mut label = None;
        for &site in plan.children(Some(NodesId(i as u32)), section.arm).0 {
            match direct(plan, site, PropId::SemanticTag) {
                Some("header") if references => {
                    label = Some(("aria-labelledby", site));
                    if !props::has_prop(plan, site, PropId::Id) {
                        parts.entry(site).or_default().label = Some(("id", site));
                    }
                }
                None => {
                    let card = parts.entry(site).or_default();
                    card.role = Some("list");
                    card.label = label;
                }
                _ => {}
            }
        }
    }
    for (i, node) in plan.nodes.iter().enumerate() {
        if parent(&node).and_then(|p| parts.get(&p)?.role) != Some("list") {
            continue;
        }
        let row = parts.entry(i).or_default();
        let kind = NodeType::from_wire(node.node_type);
        let plain = matches!(kind, Some(NodeType::View | NodeType::Text))
            && !props::has_prop(plan, i, PropId::SemanticTag);
        if plain
            && (!props::has_prop(plan, i, PropId::AccessibilityRole)
                || direct(plan, i, PropId::AccessibilityRole) == Some("listitem"))
        {
            row.role = Some("listitem");
        } else {
            row.wrapper = Some("listitem");
        }
    }
    parts
}

fn parts<'a>(plan: &'a Plan) -> &'a BTreeMap<usize, Part> {
    plan.facts.grouped_parts.get_or_init(|| classify(plan))
}

pub(crate) fn part(plan: &Plan, site: usize) -> Part {
    parts(plan).get(&site).copied().unwrap_or_default()
}

pub(crate) fn changing(plan: &Plan) -> bool {
    use PropId::{AccessibilityElementsHidden, AccessibilityRole, Inert};
    parts(plan).keys().any(|&site| {
        [AccessibilityRole, AccessibilityElementsHidden, Inert]
            .into_iter()
            .filter_map(|id| props::binding(plan, site, id))
            .any(|b| crate::active::depends(plan, b.expr))
    })
}

// A retained static placeholder lacks the attributes read by a live ancestor.
pub(crate) fn needs_rows(plan: &Plan, site: usize) -> bool {
    let ancestors = crate::mode::ancestry(plan, Some(NodesId(site as u32)));
    !parts(plan).is_empty()
        && ancestors.map(|id| id.0 as usize).any(|site| {
            let p = part(plan, site);
            p.computed || p.role == Some("list") && may_be_empty(plan, site)
        })
}

// Row exclusion applies to both the card count and a layout-free wrapper.
// Contract has no hidden attribute on rows. The live printer represents
// presence attributes by an empty string and absence by null.
pub(crate) fn excluded(row: SsrNode) -> bool {
    let visibility = row.style.get(StyleId::Visibility);
    row.props.bool(PropId::AccessibilityElementsHidden) == Some(true)
        || row.props.bool(PropId::Inert) == Some(true)
        || matches!(row.style.get(StyleId::Display), RowValue::Enum("none"))
        || matches!(visibility, RowValue::Enum("hidden" | "collapse"))
}

fn live_exclusion(plan: &Plan) -> String {
    const PREFIX: &str = "(hostStyles?.[a['data-site']]??'')+";
    let fixed = crate::control_emission::pick(plan.facts.development, PREFIX);
    format!("a=>a['aria-hidden']||a.hidden!=null||a.inert!=null||/(^|;)(display:none|visibility:(hidden|collapse));/.test({fixed}a.style)")
}

// A retained loop has no element of its own. Visit its children at the
// same depth, stopping at the first real section or row on each path.
fn through_ranges(plan: &Plan, range: &str, element: &str) -> String {
    if crate::viewport_list::enabled(plan) {
        format!("function visit(i){{return i.group?{range}:{element}}}")
    } else {
        format!("i=>{element}")
    }
}

fn header_id(plan: &Plan, id: usize) -> String {
    direct(plan, id, PropId::Id).map_or_else(|| format!("{HEADER}{id}"), str::to_owned)
}

impl Part {
    pub(crate) fn html(
        mut self,
        plan: &Plan,
        runner: &DevStyleSnapshot,
        node: SsrNode<'_>,
        site: usize,
        attrs: &mut String,
    ) -> Self {
        let parent = |n: SsrNode| runner.view_node(n.parent.unwrap()).unwrap();
        let listed = |n: SsrNode| n.props.str(PropId::AccessibilityRole) == Some("list");
        let card_list = |card| listed(parent(parent(card)));
        if self.computed && listed(node)
            || self.role == Some("list") && (!card_list(node) || node.child_nodes().all(excluded))
        {
            self.role = Some("group");
        }
        if self.wrapper.is_some() && !card_list(parent(node)) {
            self.wrapper = Some("none");
        } else if self.role == Some("listitem") && !card_list(parent(node)) {
            self.role = Some("none");
        }
        if let Some(role) = self.role {
            write!(attrs, r#" role="{role}""#).unwrap();
        }
        if let Some((attr, id)) = self.label {
            let mut name = header_id(plan, id);
            if idref::repeated_site(plan, id) {
                let header = if id == site {
                    node
                } else {
                    parent(node).child_nodes().next().unwrap()
                };
                write!(name, "@{:?}", header.id).unwrap();
            }
            write!(attrs, r#" {attr}="{}""#, escape(&name)).unwrap();
        }
        self
    }

    pub(crate) fn live(self, plan: &Plan, site: usize, attrs: &mut Vec<String>) {
        if let Some(role) = self.role {
            attrs.push(format!("role:'{role}'"));
        }
        if let Some((attr, id)) = self.label {
            let value = idref::instance_id(plan, site, id, &header_id(plan, id));
            attrs.push(format!("'{attr}':{value}"));
        }
    }

    // Project after children have resolved. Siblings can be cached independently,
    // so replace a child whose attributes change without mutating its cached row.
    pub(crate) fn wrap(self, plan: &Plan, site: usize, row: String) -> String {
        let row = if self.computed {
            // A selector's change set describes the original items. Changing
            // the list role also affects rows outside that set.
            let clear = crate::control_emission::pick(
                !plan.facts.compared_rows.borrow().is_empty(),
                "compared:null,",
            );
            let range = format!("{{...i,{clear}children:i.children.map(visit)}}");
            let project = |element| through_ranges(plan, &range, element);
            let item = project("({...i,attrs:{...i.attrs,role:'none'}})");
            let section = project("({...i,children:i.children.map(card)})");
            let body = format!("g=>{{
                if(g.attrs.role==='list')g.attrs.role='group';
                else {{
                    const item={item};
                    const card=c=>c.tag!=='div'?c:{{...c,attrs:{{...c.attrs,role:'group'}},children:c.children.map(item)}};
                    g.children=g.children.map({section});
                }}
                return g;
            }}");
            let body = body.lines().map(str::trim).collect::<String>();
            format!("({body})({row})")
        } else if self.role == Some("list") && may_be_empty(plan, site) {
            let excluded = format!("({})(i.attrs)", live_exclusion(plan));
            let test = through_ranges(plan, "i.children.every(visit)", &excluded);
            format!("(c=>{{if(c.children.every({test}))c.attrs.role='group';return c}})({row})")
        } else {
            row
        };
        if self.wrapper.is_none() {
            return row;
        }
        let attrs = format!("role:'listitem','{WRAP}':''");
        if may_hide(plan, &plan.node(NodesId(site as u32))) {
            format!("(r=>({{tag:'div',key:'g{site}'+k,attrs:{{{attrs},'aria-hidden':({})(r.attrs)}},children:[r]}}))({row})", live_exclusion(plan))
        } else {
            format!("{{tag:'div',key:'g{site}'+k,attrs:{{{attrs}}},children:[{row}]}}")
        }
    }
}

fn may_be_empty(plan: &Plan, site: usize) -> bool {
    let card = NodesId(site as u32);
    let arm = plan.node(card).arm;
    let parent = Some(card);
    plan.nodes_at(parent, arm).all(|(_, n)| may_hide(plan, &n))
        && !plan.regions_at(parent, arm).any(|(_, region)| {
            if region.kind != RegionKind::Each
                || !crate::list_window::single_row(plan, region)
                    .is_some_and(|(_, _, n)| !may_hide(plan, &n))
            {
                return false;
            }
            let ops = crate::plan::decode(plan, region.subject).expect("compiled list");
            let results = result_operands(&ops);
            let nonempty = |op: &&Instruction| op.op == Opcode::List && op.args[0] > 0;
            !results.is_empty() && results.iter().all(nonempty)
        })
}

fn may_hide(plan: &Plan, node: &NodesRow) -> bool {
    display_states(plan, node).1
        || crate::mode::style(plan, node, StyleId::Visibility).is_some()
        || bindings(plan, node)
            .any(|b| is_prop(&b, PropId::AccessibilityElementsHidden) || is_prop(&b, PropId::Inert))
}

fn metric(text: &str) -> Option<MetricValue> {
    let metric = metrics::sheet(text).filter(|m| m.row.name.starts_with("grouped-"))?;
    Some(metric.value(Column::Neutral))
}

/// Specialize only the compiler's style operands. Shared bytecode and
/// authored strings keep their original entries.
pub(crate) fn neutral(plan: &mut exact_plan::Plan) {
    if !selected(plan) {
        return;
    }
    let mut resolved = BTreeMap::new();
    let mut bodies = HashMap::new();
    let mut removed = Vec::new();
    for index in 0..plan.bindings.len() {
        let b = plan.binding(BindingsId(index as u32));
        if b.kind != BindingKind::Style || b.written {
            continue;
        }
        let code = *bodies
            .entry(b.expr)
            .or_insert_with(|| specialize(plan, b.expr, &mut resolved));
        match code {
            Some(code) if code != b.expr => plan.bindings.to_mut()[index].expr = code,
            None => removed.push(index as u32),
            _ => {}
        }
    }
    if !removed.is_empty() {
        let remap = |at| at - removed.partition_point(|&index| index < at) as u32;
        let ranges = plan
            .nodes
            .to_mut()
            .iter_mut()
            .map(|n| &mut n.bindings)
            .chain(plan.looks.iter_mut().map(|look| &mut look.bindings));
        for range in ranges {
            let start = remap(range.start);
            range.len = remap(range.start + range.len) - start;
            range.start = start;
        }
        let mut index = 0;
        plan.bindings.to_mut().retain(|_| {
            let kept = removed.binary_search(&index).is_err();
            index += 1;
            kept
        });
    }
}

// Walk backwards from returns through the joins that carry a value. A
// conditional jump consumes a condition, so its operands never reach here.
fn result_operands(ops: &[Instruction]) -> Vec<&Instruction> {
    let mut needed = HashSet::new();
    let mut operands = Vec::new();
    let mut next = usize::MAX;
    for op in ops.iter().rev() {
        let feeds_result = match op.op {
            Opcode::Return => true,
            Opcode::Jump => needed.contains(&(op.args[0] as usize)),
            _ => needed.contains(&next),
        };
        if feeds_result {
            match op.op {
                Opcode::Return | Opcode::Jump | Opcode::DropLocal => {
                    needed.insert(op.pc);
                }
                _ => operands.push(op),
            }
        }
        next = op.pc;
    }
    operands
}

fn specialize(
    plan: &mut exact_plan::Plan,
    code: Code,
    strings: &mut BTreeMap<StrId, StrId>,
) -> Option<Code> {
    let ops = crate::plan::decode(plan, code).expect("compiled style bytecode");
    let changes = result_operands(&ops)
        .into_iter()
        .filter(|op| op.op == Opcode::Str)
        .filter_map(|op| {
            let id = StrId(op.args[0] as u32);
            Some((op.pc, (id, metric(plan.str(id))?)))
        })
        .collect::<BTreeMap<_, _>>();
    if changes.is_empty() {
        return Some(code);
    }
    // An unset sheet row has no declaration in either projection.
    if matches!(ops.as_slice(), [value, end] if end.op == Opcode::Return
        && matches!(changes.get(&value.pc), Some((_, MetricValue::Text("unset")))))
    {
        return None;
    }
    let offset = plan.code_len() as u32;
    let original = plan.code_at(code).to_vec();
    // Replacing a string operand with a number grows that instruction by
    // four bytes. Move the targets in the copied body by the same amount.
    let numbers = changes
        .iter()
        .filter_map(|(&pc, (_, v))| matches!(v, MetricValue::Number(_)).then_some(pc))
        .collect::<Vec<_>>();
    let moved = |pc: usize| pc as u32 + 4 * numbers.partition_point(|&at| at < pc) as u32;
    let mut body = Vec::<u8>::new();
    for (i, op) in ops.iter().enumerate() {
        let next = ops.get(i + 1).map_or(original.len(), |next| next.pc);
        let mut asm = exact_plan::asm::Asm::new();
        if let Some(&(id, value)) = changes.get(&op.pc) {
            match value {
                MetricValue::Number(n) => {
                    asm.number(n);
                }
                MetricValue::Text(text) => {
                    let id = *strings.entry(id).or_insert_with(|| {
                        let new = StrId(plan.strings.len() as u32);
                        plan.strings.push(css_length(text));
                        new
                    });
                    asm.str(id);
                }
                MetricValue::Em(_) | MetricValue::Rem(_) => {
                    unreachable!("style metric units are CSS text")
                }
            }
        } else if matches!(
            op.op,
            Opcode::Jump | Opcode::JumpIfFalse | Opcode::JumpIfNone | Opcode::Map | Opcode::Filter
        ) {
            asm.op(
                op.op,
                &[exact_plan::asm::Arg::U32(moved(op.args[0] as usize))],
            );
        } else {
            body.extend(&original[op.pc..next]);
            continue;
        }
        let bytes = asm.finish();
        body.extend(&bytes[..bytes.len() - 1]);
    }
    let len = body.len() as u32;
    plan.code_mut().extend(body);
    Some(Code { offset, len })
}

pub(crate) fn is_prop(binding: &exact_plan::BindingsRow, id: PropId) -> bool {
    binding.kind == BindingKind::Prop && binding.id == id as u16
}

fn says(plan: &Plan, node: &NodesRow, ids: &[StyleId]) -> bool {
    bindings(plan, node).any(|b| {
        b.kind == BindingKind::Style && b.written && ids.iter().any(|&id| id as u16 == b.id)
    })
}

fn top(plan: &Plan, node: &NodesRow) -> bool {
    use StyleId::{BorderStyleTop, BorderWidthTop};
    says(plan, node, &[BorderWidthTop, BorderStyleTop])
}

fn bottom(plan: &Plan, node: &NodesRow) -> bool {
    use StyleId::{BackgroundImage, BorderStyleBottom, BorderWidthBottom};
    let edges = [BorderWidthBottom, BorderStyleBottom, BackgroundImage];
    says(plan, node, &edges)
}

fn css_length(text: &str) -> String {
    match relative::named_length(text) {
        Some(unit @ Unit::Ramp(_)) => {
            let medium = relative::MEDIUM;
            let amount = unit.basis(medium, medium, 1.0, &Default::default()) / medium;
            format!("{amount}rem")
        }
        _ => text.to_owned(),
    }
}

fn length_metric(name: &str) -> String {
    match metric(name) {
        Some(MetricValue::Number(n)) => format!("{n}px"),
        Some(MetricValue::Text(text)) => css_length(text),
        _ => unreachable!("the grouped length is in the neutral sheet"),
    }
}

fn symbol(plan: &Plan, site: usize, source: &str) -> Option<(NodesId, &'static str)> {
    let row = plan.node(NodesId(site as u32));
    let name = source.strip_prefix("symbol:")?.trim_start_matches("sf/");
    let owner = crate::mode::parent(plan, &row)?;
    if !marked(plan, &plan.node(owner)) {
        return None;
    }
    if matches!(
        name,
        "forward-chevron" | "chevron.forward" | "chevron.right" | "checkmark"
    ) {
        return Some((owner, "accessory"));
    }
    let size = [StyleId::Width, StyleId::Height, StyleId::ObjectFit];
    (!says(plan, &row, &size)).then_some((owner, "lead"))
}

pub(crate) fn symbol_mark(
    plan: &Plan,
    site: usize,
    source: &str,
) -> Option<(&'static str, &'static str)> {
    symbol(plan, site, source).map(|(_, kind)| (SYMBOL, kind))
}

fn included<'a>(plan: &'a Plan) -> impl Iterator<Item = (usize, NodesRow)> + 'a {
    plan.nodes
        .iter()
        .enumerate()
        .filter(|(_, n)| crate::regions::included(plan, n.parent, n.arm))
}

fn leading_rows(plan: &Plan) -> BTreeSet<NodesId> {
    included(plan)
        .filter(|(_, n)| n.node_type == NodeType::Image as u8)
        .filter_map(|(site, _)| {
            let source = props::literal(plan, site, PropId::ImageSource)?;
            let (owner, kind) = symbol(plan, site, &source)?;
            (kind == "lead").then_some(owner)
        })
        .collect()
}

fn fixed_length(plan: &Plan, node: &NodesRow, id: StyleId) -> Option<String> {
    let Some(binding) = crate::mode::style(plan, node, id) else {
        return Some(String::new());
    };
    let scope = crate::expr::Scope::at_arm(plan, node.arm);
    let value = crate::expr::constant(plan, binding.expr, &scope)?;
    if value.as_str() == Some("unset") {
        return Some("0px".into());
    }
    let styles = if id == StyleId::ColumnGap {
        let (styles, tokens) = crate::mode::read(plan, &binding, &value, 0).ok()?;
        if !tokens.is_empty() {
            return None;
        }
        styles
    } else {
        let mut styles = exact_kernel_style::StyleProps::default();
        exact_plan_kernel_helpers::bridge::set_binding_style(&mut styles, &binding, &value, plan)
            .ok()?;
        styles
    };
    let declaration = crate::projection::styles::declaration(&styles, id, plan).ok()?;
    let value = declaration
        .strip_prefix(crate::projection::styles::css_name(id))?
        .strip_prefix(':')?
        .strip_suffix(';')?;
    // A percentage and a background offset use different bases.
    (!value.contains('%')).then(|| value.into())
}

fn padding_bottom(plan: &Plan, node: &NodesRow) -> Option<String> {
    let value = fixed_length(plan, node, StyleId::PaddingBottom)?;
    Some(if value == "0px" { String::new() } else { value })
}

pub(crate) fn row(
    plan: &Plan,
    site: usize,
    enabled: Option<bool>,
) -> Result<Option<String>, String> {
    if !enabled.ok_or("the grouped separator needs a literal Boolean")? {
        return Ok(None);
    }
    let node = plan.node(NodesId(site as u32));
    let padding = padding_bottom(plan, &node)
        .filter(|value| !value.is_empty())
        .map(|_| format!("p{site}"));
    let gap = says(plan, &node, &[StyleId::ColumnGap]).then(|| format!("g{site}"));
    let flags = [
        top(plan, &node).then_some("top"),
        bottom(plan, &node).then_some("bottom"),
        padding.as_deref(),
        gap.as_deref(),
    ];
    Ok(Some(
        flags.into_iter().flatten().collect::<Vec<_>>().join(" "),
    ))
}

fn separator_color() -> String {
    let Some(MetricValue::Text(name)) = metric("-exact-grouped-separator") else {
        unreachable!("the neutral separator reads a color role")
    };
    let role = roles::role(name).expect("the separator names a color role");
    let ColorValue::LightDark(light, dark) = roles::role_pair(role, roles::Column::Neutral) else {
        unreachable!("the separator has ink in both schemes");
    };
    let ink = |color: exact_kernel_style::Color| {
        let alpha = (color.0 & 255) as f64 * 100.0 / 255.0;
        format!("color-mix(in srgb,CanvasText {alpha:.3}%,transparent)")
    };
    format!("light-dark({},{})", ink(light), ink(dark))
}

pub(crate) fn selected(plan: &exact_plan::Plan) -> bool {
    plan.bindings.iter().any(|b| is_prop(&b, PropId::ListStyle))
}

pub(crate) fn document_sheet(
    plan: &Plan,
    runner: &DevStyleSnapshot,
    changes_route: bool,
) -> String {
    let mut document = Plan::new(plan);
    let mut arms = if plan.router.is_some() && !changes_route {
        crate::regions::selection(plan, runner)
    } else {
        BTreeMap::new()
    };
    for (id, region) in plan.regions.iter().enumerate() {
        if !matches!(region.kind, RegionKind::When | RegionKind::Match)
            || arms.contains_key(&(id as u32))
        {
            continue;
        }
        let scope = crate::expr::Scope::at_arm(&document, region.arm);
        let subject = crate::expr::constant(&document, region.subject, &scope);
        if let Some(selected) = selected_arm(region.kind, subject.as_ref()) {
            arms.insert(id as u32, selected);
        }
    }
    document.facts.route_arms = (!arms.is_empty()).then_some(arms);
    stylesheet(&document)
}

fn selected_arm(kind: RegionKind, value: Option<&Value>) -> Option<usize> {
    match (kind, value?) {
        (RegionKind::When, Value::Bool(on)) => Some(usize::from(!on)),
        (RegionKind::Match, Value::Option(v)) => Some(usize::from(v.is_none())),
        _ => None,
    }
}

fn stylesheet(plan: &Plan) -> String {
    let styles = included(plan)
        .filter_map(|(id, _)| direct(plan, id, PropId::ListStyle))
        .collect::<BTreeSet<_>>();
    if styles.is_empty() {
        return String::new();
    }

    let list = crate::resource::comma(styles.iter().map(|s| format!("[{LIST}=\"{s}\"]")));
    let list = format!(":is({list})");
    let card = format!("{list}>section>div");
    let hidden = ":is([style*='display:none;'],[style*='display: none;'])";
    let shown = format!(":not({hidden})");
    let color = separator_color();
    let mut css = format!(
        "{list}{{--exact-background:Canvas;--exact-label:CanvasText;--exact-secondary-label:color-mix(in srgb,CanvasText 72%,Canvas);--exact-tertiary-label:GrayText;--exact-separator:{color}}}"
    );
    let wrapped = included(plan).any(|(i, _)| part(plan, i).wrapper.is_some());
    let row_selector = if wrapped {
        write!(
            css,
            "[{WRAP}]{{display:contents}}[{WRAP}]:has(>{hidden}){{display:none}}"
        )
        .unwrap();
        format!(">[{ROW}],>[{WRAP}]>[{ROW}]")
    } else {
        format!(">[{ROW}]")
    };
    if styles.contains("inset-grouped") {
        let inset = format!("[{LIST}=inset-grouped]>section>div");
        let Some(MetricValue::Number(radius)) = metric("-exact-grouped-card-radius") else {
            unreachable!("the neutral inset surface has a radius");
        };
        write!(css, "{inset}:empty{{border-style:none!important}}").unwrap();
        write!(css, "@supports(corner-shape:superellipse(2)){{{inset}:has({row_selector}){{border-radius:calc({radius}px * 1.52)!important;corner-shape:superellipse(1.6)}}}}").unwrap();
    }
    let cards = cards(plan);
    if cards.is_empty() {
        return css;
    }
    // Test adjacency on the card's children. Paint on the row inside a
    // layout-free list item when the row has semantics of its own.
    let sibling = |step: &str, test: &str| {
        if wrapped {
            format!(":has({step}:not([{WRAP}]){test},{step}[{WRAP}]>{test})")
        } else {
            format!(":has({step}{test})")
        }
    };
    let rows = || {
        included(plan)
            .map(|(_, n)| n)
            .filter(|n| crate::mode::parent(plan, n).is_some_and(|p| cards.contains(&p)))
    };
    let can_hide = rows().any(|n| display_states(plan, &n).1);
    let mut adjacent = if can_hide {
        sibling("~", &shown)
    } else {
        ":not(:last-child)".into()
    };
    if rows().any(|n| top(plan, &n)) {
        let edge = format!(
            r#"{shown}:is([{ROW}~=top],:not([{ROW}]):is([style*="border-top-width:"],[style*="border-top-style:"]))"#
        );
        let mut skip = String::new();
        let limit = if can_hide { LOOK_PAST } else { 0 };
        for n in 0..=limit {
            let step = format!("{}+", "+*".repeat(n));
            write!(adjacent, ":not({skip}{})", sibling(&step, &edge)).unwrap();
            skip.push_str(&sibling(&step, hidden));
        }
    }
    let row = format!("{card} [{ROW}]");
    let eligible = if wrapped {
        format!(":is({card}>{adjacent}[{ROW}],{card}>[{WRAP}]{adjacent}>[{ROW}])")
    } else {
        format!("{card}>[{ROW}]{adjacent}")
    };
    let eligible = format!("{eligible}{shown}:not([{ROW}~=bottom],[aria-hidden=true])");
    // Direction follows the document and the inline style projection.
    for (dir, x, sign) in [("ltr", 0, 1), ("rtl", 100, -1)] {
        write!(css, ":where([dir={dir}],[dir=auto]:dir({dir})){{--exact-separator-origin:{x}%;--exact-separator-sign:{sign}}}").unwrap();
    }
    if included(plan).any(|(_, n)| crate::mode::style(plan, &n, StyleId::Direction).is_some()) {
        for (dir, x, sign) in [("ltr", 0, 1), ("rtl", 100, -1)] {
            write!(css, ":where([style^='direction:{dir};'],[style*=';direction:{dir};']){{--exact-separator-origin:{x}%;--exact-separator-sign:{sign}}}").unwrap();
        }
    }
    // The content box resolves the inline inset, including percentages.
    // The last background layer preserves the row's background colour clip.
    write!(
        css,
        "{eligible}{{background-image:linear-gradient(var(--exact-separator),var(--exact-separator)),none!important;\
         background-origin:content-box,padding-box!important;background-clip:padding-box,border-box!important;\
         background-size:calc(100% + 100vw) 1px,auto!important;background-repeat:no-repeat!important;\
         background-position:calc(var(--exact-separator-origin,0%) + var(--exact-separator-sign,1) * var(--exact-separator-lead,0px)) \
         calc(100% + var(--exact-separator-bottom,0px)),0 0!important}}"
    ).unwrap();

    let mut offsets = false;
    for (site, node) in included(plan).filter(|(_, n)| marked(plan, n)) {
        if let Some(value) = padding_bottom(plan, &node).filter(|value| !value.is_empty()) {
            if !offsets {
                write!(css, "{row}{{--exact-separator-bottom:0px}}").unwrap();
                offsets = true;
            }
            write!(
                css,
                "{row}[{ROW}~=p{site}]{{--exact-separator-bottom:{value}}}"
            )
            .unwrap();
        }
    }
    let symbols = leading_rows(plan);
    if !symbols.is_empty() {
        let leading = format!("{row}:has(>[{SYMBOL}=lead]:nth-child(1 of {shown})):has(>:nth-child(2 of {shown}:not([{SYMBOL}=accessory])))");
        let width = length_metric("-exact-grouped-symbol-width");
        let gap = length_metric("-exact-grouped-row-gap");
        let margin = length_metric("-exact-grouped-symbol-gap");
        write!(css, "{row}{{--exact-separator-lead:0px}}{leading}{{--exact-separator-lead:calc({width} + {gap} + {margin})}}").unwrap();
        for site in symbols {
            let node = plan.node(site);
            if says(plan, &node, &[StyleId::ColumnGap]) {
                if let Some(gap) = fixed_length(plan, &node, StyleId::ColumnGap) {
                    write!(css, "{leading}[{ROW}~=g{}]{{--exact-separator-lead:calc({width} + {gap} + {margin})}}", site.0).unwrap();
                }
            }
        }
    }

    css
}

fn marked(plan: &Plan, node: &NodesRow) -> bool {
    bindings(plan, node).any(|b| is_prop(&b, PropId::GroupedRowSeparator))
}

fn cards(plan: &Plan) -> BTreeSet<NodesId> {
    included(plan)
        .filter(|(_, n)| marked(plan, n))
        .filter_map(|(_, n)| crate::mode::parent(plan, &n))
        .collect()
}

#[derive(Default)]
pub(crate) struct PointerChecks {
    guards: BTreeMap<u32, Vec<(usize, Code)>>,
    always_shown: BTreeSet<u32>,
}

/// Read the display alternatives before the pointer lowerer bakes a default
/// value. Also keep the guard identities to detect rows hidden by media arms.
pub(crate) fn pointer_checks(plan: &exact_plan::Plan) -> PointerChecks {
    if !selected(plan) || !crate::viewport_pointer::declared(plan) {
        return PointerChecks::default();
    }
    let plan = Plan::new(plan);
    let cards = cards(&plan);
    let mut guards = BTreeMap::<u32, Vec<_>>::new();
    let mut always_shown = BTreeSet::new();
    for (site, node) in plan.nodes.iter().enumerate() {
        if !crate::mode::parent(&plan, &node).is_some_and(|p| cards.contains(&p)) {
            continue;
        }
        let site = site as u32;
        if !display_states(&plan, &node).1 {
            always_shown.insert(site);
        }
        let mut arm = node.arm.filter(|_| node.parent.is_none());
        while let Some(id) = arm {
            let guard = plan.arm(id).region;
            let region = plan.region(guard);
            if region.kind == RegionKind::When {
                guards
                    .entry(site)
                    .or_default()
                    .push((guard.0 as usize, region.subject));
            }
            arm = region.arm.filter(|_| region.parent.is_none());
        }
    }
    PointerChecks {
        guards,
        always_shown,
    }
}

// Separators follow layout. A visibility-hidden row still occupies its box.
fn display_states(plan: &Plan, node: &NodesRow) -> (bool, bool) {
    let Some(display) = crate::mode::style(plan, node, StyleId::Display) else {
        return (true, false);
    };
    let hidden = |text: &str| text.trim().eq_ignore_ascii_case("none");
    let scope = crate::expr::Scope::at_arm(plan, node.arm);
    if let Some(value) = crate::expr::constant(plan, display.expr, &scope) {
        let hides = value.as_str().is_some_and(hidden);
        return (!hides, hides);
    }
    let mut possible = (false, false);
    let mut record = |value: &Value| {
        let hides = value.as_str().is_some_and(hidden);
        possible.0 |= !hides;
        possible.1 |= hides;
        Ok(String::new())
    };
    if crate::expr::finite(plan, display.expr, &scope, &mut record).is_ok() {
        return possible;
    }
    // Some presentation-only inputs are consumed by the pointer lowerer.
    // Direct literals at the value's joins still establish the alternatives.
    let ops = crate::plan::decode(plan, display.expr).expect("compiled display bytecode");
    let leaves = result_operands(&ops);
    if !leaves.is_empty() && leaves.iter().all(|op| op.op == Opcode::Str) {
        let hides = |op: &&Instruction| hidden(plan.str(StrId(op.args[0] as u32)));
        return (!leaves.iter().all(hides), leaves.iter().any(hides));
    }
    (true, true)
}

pub(crate) fn admit(
    plan: &Plan,
    map: &contract::SourceMap,
    app: &std::path::Path,
    census: &mut crate::census::Census,
    pointer: &PointerChecks,
) {
    if !selected(plan) {
        return;
    }
    let refuse = |census: &mut crate::census::Census, site, message, fix| {
        let mut diagnostic = crate::diagnostic::refusal(crate::diagnostic::STATIC, message, fix);
        diagnostic.range = crate::provenance::range(map, site, app).ok();
        census.refuse_unmapped_node(Some(NodesId(site as u32)), diagnostic);
    };
    let cards = cards(plan);
    let mut media = BTreeMap::new();
    for (site, node) in plan.nodes.iter().enumerate() {
        let Some(card) = crate::mode::parent(plan, &node).filter(|p| cards.contains(p)) else {
            continue;
        };
        let marker = site as u32;
        let can_hide = census.pointer.style(marker, StyleId::Display)
            && !pointer.always_shown.contains(&marker);
        let has_media_arm = census.pointer.marks(marker)
            && pointer.guards.get(&marker).is_some_and(|guards| {
                guards
                    .iter()
                    .any(|&(guard, before)| plan.regions[guard].subject != before)
            });
        if can_hide || has_media_arm {
            media.entry(card).or_insert(site);
        }
    }
    for site in media.into_values() {
        refuse(census, site,
            "groupedListMediaVisibility: a pointer media rule controls row visibility inside this card",
            "Move the pointer condition to a separate grouped section",
        );
    }
    for (site, node) in plan.nodes.iter().enumerate() {
        if !marked(plan, &node) || bottom(plan, &node) {
            continue;
        }
        if node.node_type == NodeType::Image as u8
            && !props::literal(plan, site, PropId::ImageSource)
                .is_some_and(|source| source.starts_with("symbol:"))
        {
            refuse(
                census,
                site,
                "groupedListReplacedRow: the separator under a raster image needs a row box",
                "Wrap the image in a row, or give it an authored bottom edge",
            );
        } else if padding_bottom(plan, &node).is_none() {
            refuse(
                census,
                site,
                "groupedListSeparatorPadding: a separator needs a fixed block-end padding length",
                "Give the row a fixed bottom inset or an authored bottom edge",
            );
        }
    }
    for site in leading_rows(plan) {
        let node = plan.node(site);
        if !bottom(plan, &node)
            && says(plan, &node, &[StyleId::ColumnGap])
            && (census.pointer.style(site.0, StyleId::ColumnGap)
                || fixed_length(plan, &node, StyleId::ColumnGap).is_none())
        {
            refuse(
                census,
                site.0 as usize,
                "groupedListSeparatorGap: a separator after a leading symbol needs a fixed column gap",
                "Give the row a literal column gap or an authored bottom edge",
            );
        }
    }
    for card in cards {
        if let Err(site) = runs(plan, Some(card), None, 0) {
            refuse(census, site,
                "groupedListNextShownEdge: three or more potentially hidden rows separate this authored top edge from its preceding row",
                "Give the edge to the row above, or show the rows in a separate section",
            );
        }
    }
}

/// A bit per possible length of the hidden run after a separating row.
/// The final bit includes all runs longer than the selector can express.
fn runs(
    plan: &Plan,
    card: Option<NodesId>,
    arm: Option<ArmsId>,
    mut state: u8,
) -> Result<u8, usize> {
    const LONG: u8 = 1 << (LOOK_PAST + 1);
    let nodes = plan
        .nodes_at(card, arm)
        .map(|(site, node)| (node.order, site, true));
    let regions = plan
        .regions_at(card, arm)
        .map(|(site, region)| (region.order, site, false));
    let mut children = nodes.chain(regions).collect::<Vec<_>>();
    children.sort_unstable();
    for (_, site, node) in children {
        if node {
            let row = plan.node(NodesId(site as u32));
            let (can_show, can_hide) = display_states(plan, &row);
            if can_show && state & LONG != 0 && top(plan, &row) {
                return Err(site);
            }
            state = if can_hide {
                ((state << 1) & (2 * LONG - 1)) | (state & LONG)
            } else {
                0
            };
            if can_show
                && marked(plan, &row)
                && !bottom(plan, &row)
                && props::hidden(plan, site) != Some(true)
            {
                state |= 1;
            }
        } else {
            let region = &plan.regions[site];
            let constant = crate::expr::constant(plan, region.subject, &Default::default());
            let selected = selected_arm(region.kind, constant.as_ref());
            let apply = |state| {
                region
                    .arms
                    .iter()
                    .enumerate()
                    .filter(|(index, _)| selected.is_none_or(|n| *index == n))
                    .try_fold(0, |after, (_, arm)| {
                        runs(plan, None, Some(arm), state).map(|next| after | next)
                    })
            };
            if region.kind != RegionKind::Each {
                state = apply(state)?;
                continue;
            }
            // Unknown lengths include zero and every reachable run length.
            // Each step adds a bit or reaches a fixed point.
            let count = match constant {
                Some(Value::List(items)) => Some(items.len()),
                _ => None,
            };
            for _ in 0..count.unwrap_or(u8::BITS as usize) {
                let next = apply(state)? | if count.is_none() { state } else { 0 };
                if next == state {
                    break;
                }
                state = next;
            }
        }
    }
    Ok(state)
}
