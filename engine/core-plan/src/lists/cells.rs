//! A cells list supplies the padding its row's author left unsaid. Compile that
//! decision against the host's metric column once for each row declaration.
use super::*;
use crate::{RegionLinks, StyleColumn};
use alloc::{boxed::Box, vec::Vec};
use core::any::Any;
use exact_core::keyed::tree::Node;
use exact_core::scene_delta::Field;
use exact_core::style_ir::{StylePropId as P, StyleRule, StyleValue};
use exact_core_eval::Trap;

// The same bits select the static rules and the fields of each rendered occurrence.
const DEFAULTS: [(u8, StyleId, P); 4] = [
    (1, StyleId::FlexShrink, P::SHRINK),
    (2, StyleId::PaddingLeft, P::PAD_LEFT),
    (4, StyleId::PaddingRight, P::PAD_RIGHT),
    (8, StyleId::BoxSizing, P::BOX_SIZING),
];
const MASK_PAD_ALL: u8 = 0b1110;

fn properties(mask: u8) -> impl Iterator<Item = P> {
    DEFAULTS
        .into_iter()
        .filter_map(move |(bit, _, prop)| (mask & bit != 0).then_some(prop))
}

pub(crate) fn pads_rows(p: &Plan, parent: NodesId) -> bool {
    bindings(p, parent).any(|b| {
        option(&b, PropId::ListRows) && crate::literal_value(p, &b) == Some(Value::Bool(true))
    })
}

fn parent_flags(p: &Plan, parent: NodesId, host: &crate::Links, has_inset: bool) -> u8 {
    u8::from(enabled(p, parent) && fallback_eager(p, parent, host))
        | (u8::from(has_inset && pads_rows(p, parent)) * MASK_PAD_ALL)
}

fn node_mask(p: &Plan, id: NodesId, mut mask: u8) -> u8 {
    let n = p.node(id);
    if n.node_type == NodeType::TextInput as u8
        || (n.node_type == NodeType::Control as u8 && !crate::sites::button(p, &n))
    {
        mask &= !MASK_PAD_ALL;
    }
    for b in bindings(p, id).filter(|b| b.written && b.kind == BindingKind::Style) {
        if let Some((bit, _, _)) = DEFAULTS.iter().find(|(_, style, _)| *style as u16 == b.id) {
            mask &= !bit;
        }
    }
    mask
}

fn host_inset(host: &crate::Links) -> Option<f64> {
    let col = host.style_column.unwrap_or(StyleColumn::Web);
    if col == StyleColumn::Terminal {
        return None;
    }
    crate::vocab::list_row_inset(col).map(f64::from)
}

pub(crate) fn rules(p: &Plan, id: NodesId, host: &crate::Links, out: &mut Vec<StyleRule>) {
    let Some(parent) = p
        .layout_parent(&p.node(id))
        .filter(|&pid| p.node(pid).node_type == NodeType::List as u8)
    else {
        return;
    };
    let inset = host_inset(host);
    let mask = node_mask(p, id, parent_flags(p, parent, host, inset.is_some()));
    for property in properties(mask) {
        let value = match property {
            P::SHRINK => StyleValue::Factor(0.0f32.to_bits()),
            P::BOX_SIZING => StyleValue::Keyword(1),
            _ => StyleValue::Length((inset.unwrap_or(0.0) * 64.) as i32),
        };
        crate::tags::implied(out, property, value);
    }
}

fn mask_for(fields: &[(u32, u8)], id: u32) -> Option<u8> {
    let at = fields.binary_search_by_key(&id, |&(d, _)| d).ok()?;
    Some(fields[at].1)
}

type Program = Box<dyn Any>;
struct Cells {
    program: Program,
    links: RegionLinks,
    inset: f64,
    fields: Box<[(u32, u8)]>,
}
impl Cells {
    fn get(program: &dyn Any) -> Result<&Self, Trap> {
        program.downcast_ref().ok_or(Trap::Malformed { pc: 0 })
    }
    fn apply(&self, nodes: &mut [Node<Value>]) {
        for node in nodes {
            if let Some(mask) = mask_for(&self.fields, node.declaration) {
                for prop in properties(mask) {
                    let value = match prop {
                        P::SHRINK => Value::Number(0.0),
                        P::BOX_SIZING => Value::str("border-box"),
                        _ => Value::Number(self.inset),
                    };
                    node.fields.push((Field::Style(prop, false), Some(value)));
                }
            }
            self.apply(&mut node.children);
        }
    }
}

pub(crate) fn authored(program: &dyn Any) -> &dyn Any {
    program
        .downcast_ref::<Cells>()
        .map_or(program, |c| c.program.as_ref())
}

/// A region's original entries continue to render the authored bindings. Only
/// a region with a cell row links this final application of its implied fields.
pub(crate) fn select(
    p: &Plan,
    host: &crate::Links,
    mut links: RegionLinks,
    program: Program,
) -> (RegionLinks, Program) {
    let inset = host_inset(host);
    let mut lists = Vec::new();
    for (i, node) in p.nodes.iter().enumerate() {
        if node.node_type == NodeType::List as u8 {
            let mask = parent_flags(p, NodesId(i as u32), host, inset.is_some());
            if mask != 0 {
                lists.push((i as u32, mask));
            }
        }
    }
    if lists.is_empty() {
        return (links, program);
    }
    let parent = p.layout_parents();
    let mut fields = Vec::new();
    for (i, node) in p.nodes.iter().enumerate().filter(|(_, n)| n.arm.is_some()) {
        if let Some(mask) = parent(&node).and_then(|id| mask_for(&lists, id.0)) {
            let mask = node_mask(p, NodesId(i as u32), mask);
            if mask != 0 {
                fields.push((i as u32, mask));
            }
        }
    }
    if fields.is_empty() {
        return (links, program);
    }
    let cells = Box::new(Cells {
        program,
        links,
        inset: inset.unwrap_or(0.0),
        fields: fields.into_boxed_slice(),
    });
    links.render = |erased, p, scope, previous, writes, hook| {
        let cells = Cells::get(erased)?;
        let (mut nodes, live) =
            (cells.links.render)(&*cells.program, p, scope, previous, writes, hook)?;
        cells.apply(&mut nodes);
        Ok((nodes, live))
    };
    if let Some(k) = links.kept.as_mut() {
        k.rows = |erased| {
            let c = Cells::get(erased).ok()?;
            (c.links.kept?.rows)(&*c.program)
        };
        k.occurrences = |erased, p, region, scope, kept| {
            let c = Cells::get(erased)?;
            (c.links.kept.expect("keyed cell").occurrences)(&*c.program, p, region, scope, kept)
        };
        k.occurrence = |erased,
                        p,
                        region,
                        path,
                        context,
                        scope,
                        previous,
                        writes,
                        live,
                        keyed,
                        index,
                        hook| {
            let c = Cells::get(erased)?;
            let mut row = (c.links.kept.expect("keyed cell").occurrence)(
                &*c.program,
                p,
                region,
                path,
                context,
                scope,
                previous,
                writes,
                live,
                keyed,
                index,
                hook,
            )?;
            c.apply(&mut row.nodes);
            Ok(row)
        };
    }
    (links, cells)
}
