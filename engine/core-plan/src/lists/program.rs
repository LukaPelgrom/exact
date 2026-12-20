//! Lower the template once per visit. A new immutable input list publishes a
//! new table. A selection change only updates the highlight.
use crate::sites::{node_bindings, BindingKey};
use exact_plan::{
    bytecode::{instructions_of, Instruction},
    ArmsId, Code, EventKind, Items, NodesId, Opcode, Plan, RegionKind, Stdlib, StrId, Value,
};
use exact_schema::{NodeType, PropId, StyleId};
use std::cell::RefCell;
use std::sync::Arc;

pub struct Row {
    pub caption: String,
    original: Option<Box<str>>,
    pub fill: u32,
}

impl Row {
    pub fn name(&self) -> &str {
        self.original.as_deref().unwrap_or(&self.caption)
    }
}

pub struct Program {
    height: i32,
    source: Source,
    selection: Option<(String, u32)>,
}

#[derive(Clone)]
pub struct Snapshot {
    pub live: bool,
    pub height: i32,
    pub rows: Arc<[Row]>,
    selected: Option<(usize, u32)>,
}

impl Snapshot {
    pub fn fill(&self, index: usize) -> u32 {
        match self.selected {
            Some((at, fill)) if at == index => fill,
            _ => self.rows[index].fill,
        }
    }
}

fn literal(p: &Plan, code: Code) -> Option<Instruction> {
    let mut it = instructions_of(p.code_at(code));
    let value = it.next()?.ok()?;
    (it.next()?.ok()?.op == Opcode::Return && it.next().is_none()).then_some(value)
}

fn color(text: &str) -> Option<u32> {
    crate::computed::srgb(text).filter(|rgba| rgba & 255 == 255)
}

fn string(p: &Plan, op: Instruction) -> Option<&str> {
    (op.op == Opcode::Str).then(|| p.str(StrId(op.args[0] as u32)))
}

enum Part {
    Text(Box<str>),
    Item,
    Index,
}

fn caption(p: &Plan, expr: Code) -> Option<Vec<Part>> {
    let mut code = instructions_of(p.code_at(expr));
    let mut parts = Vec::new();
    let mut depth = 0;
    while let Some(op) = code.next() {
        let op = op.ok()?;
        let part = match op.op {
            Opcode::Str => Part::Text(string(p, op)?.into()),
            Opcode::LoadItem if op.args[0] == 0 => Part::Item,
            Opcode::LoadIndex if op.args[0] == 0 => {
                let cast = code.next()?.ok()?;
                (cast.op == Opcode::Call && cast.args[0] == Stdlib::ToString as u64)
                    .then_some(Part::Index)?
            }
            Opcode::Concat if depth >= 2 => {
                depth -= 1;
                continue;
            }
            Opcode::Return if depth == 1 && code.next().is_none() => return Some(parts),
            _ => return None,
        };
        depth += 1;
        parts.push(part);
    }
    None
}

fn fill(p: &Plan, expr: Code) -> Option<(Option<u32>, Option<(String, u32)>)> {
    use Opcode::{Eq, Jump, JumpIfFalse, LoadIndex, LoadItem, LoadSlot, Return, Str};
    let ops = instructions_of(p.code_at(expr))
        .take(9)
        .collect::<Result<Vec<_>, _>>()
        .ok()?;
    let (normal, selection) = match ops.as_slice() {
        [normal, ret] if ret.op == Return => (normal, None),
        [slot, index, eq, branch, chosen, jump, normal, ret]
            if slot.op == LoadSlot
                && index.op == LoadIndex
                && index.args[0] == 0
                && eq.op == Eq
                && branch.op == JumpIfFalse
                && branch.args[0] == normal.pc as u64
                && jump.op == Jump
                && jump.args[0] == ret.pc as u64
                && ret.op == Return =>
        {
            let slot = p.slots.get(slot.args[0] as usize)?;
            if slot.owner.is_some() || p.type_(slot.ty).kind != exact_plan::TypeKind::Number {
                return None;
            }
            (
                normal,
                Some((p.str(slot.name).to_owned(), color(string(p, *chosen)?)?)),
            )
        }
        _ => return None,
    };
    let fixed = match normal.op {
        LoadItem if normal.args[0] == 0 => None,
        Str => Some(color(string(p, *normal)?)?),
        _ => return None,
    };
    Some((fixed, selection))
}

impl Program {
    pub fn compile(p: &Plan) -> Option<Self> {
        if p.nodes.len() != 3
            || p.regions.len() != 1
            || p.arms.len() != 1
            || !p.looks.is_empty()
            || !p.component_uses.is_empty()
            || !p.routes.is_empty()
        {
            return None;
        }
        let region = &p.regions[0];
        let key = literal(p, region.key)?;
        let slot = match literal(p, region.subject) {
            Some(op) if op.op == Opcode::LoadSlot => {
                let field = p.slots.get(op.args[0] as usize)?;
                let ty = p.type_(field.ty);
                if field.owner.is_some()
                    || ty.kind != exact_plan::TypeKind::List
                    || p.type_(ty.elem?).kind != exact_plan::TypeKind::String
                {
                    return None;
                }
                Some(p.str(field.name).to_owned())
            }
            _ => None,
        };
        if region.kind != RegionKind::Each
            || region.parent != Some(NodesId(0))
            || region.arm.is_some()
            || !matches!(
                (key.op, slot.is_some()),
                (Opcode::LoadItem, true) | (Opcode::LoadIndex, false)
            )
            || key.args[0] != 0
        {
            return None;
        }
        let mut virtualized = false;
        let mut estimate = None;
        let mut height = None;
        let mut title = None;
        let mut background = None;
        let shape = [
            (NodeType::List, None, None),
            (NodeType::Pressable, None, Some(ArmsId(0))),
            (NodeType::Text, Some(NodesId(1)), Some(ArmsId(0))),
        ];
        for (node, (kind, parent, arm)) in p.nodes.iter().zip(shape) {
            if node.node_type != kind as u8
                || node.parent != parent
                || node.arm != arm
                || node.surface.is_some()
                || node.handlers.len != u32::from(kind == NodeType::Pressable)
                || node
                    .handlers
                    .iter()
                    .any(|id| p.handler(id).event != EventKind::Press)
            {
                return None;
            }
            for b in node_bindings(p, &node) {
                if kind == NodeType::Text && b.is_prop(PropId::Text) {
                    title = Some(caption(p, b.expr)?);
                    continue;
                }
                if kind == NodeType::Pressable && b.is_style(StyleId::BackgroundColor) {
                    background = Some(fill(p, b.expr)?);
                    continue;
                }
                let value = crate::literal_value(p, &b)?;
                if kind == NodeType::List && b.is_prop(PropId::Virtualized) {
                    virtualized = matches!(value, Value::Bool(true));
                } else if kind == NodeType::List && b.is_prop(PropId::EstimatedItemHeight) {
                    estimate = Some(value.as_number()?);
                } else if kind == NodeType::Pressable && b.is_style(StyleId::Height) {
                    height = Some(value.as_number()?);
                } else if !(b.is_prop(PropId::AccessibilityRole)
                    || [
                        StyleId::Width,
                        StyleId::Height,
                        StyleId::FlexShrink,
                        StyleId::PositionType,
                        StyleId::Display,
                        StyleId::Appearance,
                        StyleId::TextAlign,
                        StyleId::TextColor,
                        StyleId::FontSize,
                        StyleId::JustifyContent,
                        StyleId::AlignItems,
                    ]
                    .into_iter()
                    .any(|style| b.is_style(style)))
                {
                    return None;
                }
            }
        }
        let height = height?;
        if !virtualized
            || height != estimate?
            || height.fract() != 0.
            || !(1.0..=16384.).contains(&height)
        {
            return None;
        }
        let template = title?;
        let (fixed, selection) = background?;
        let source = if let Some(name) = slot {
            Source::Slot(Bound {
                name,
                fixed,
                template,
                cached: RefCell::default(),
            })
        } else {
            let mut items = Vec::new();
            let mut code = instructions_of(p.code_at(region.subject));
            loop {
                let op = code.next()?.ok()?;
                if op.op == Opcode::List {
                    if op.args[0] != items.len() as u64
                        || items.is_empty()
                        || code.next()?.ok()?.op != Opcode::Return
                        || code.next().is_some()
                    {
                        return None;
                    }
                    break;
                }
                if items.len() >= 65536 {
                    return None;
                }
                items.push(string(p, op)?);
            }
            Source::Literal(expand(&template, fixed, items.into_iter().map(Some))?)
        };
        Some(Self {
            source,
            height: height as i32,
            selection,
        })
    }

    pub fn snapshot<'a>(&self, read: impl Fn(&str) -> Option<&'a Value>) -> Option<Snapshot> {
        let rows = match &self.source {
            Source::Literal(rows) => rows.clone(),
            Source::Slot(slot) => slot.rows(read(&slot.name)?)?,
        };
        let selected = if let Some((name, color)) = &self.selection {
            let n = read(name)?.as_number()?;
            (n.fract() == 0. && n >= 0. && n < rows.len() as f64).then_some((n as usize, *color))
        } else {
            None
        };
        Some(Snapshot {
            live: matches!(self.source, Source::Slot(_)),
            rows,
            height: self.height,
            selected,
        })
    }

    /// Validate the committed input and the exact rendering before resolving an action.
    pub fn current<'a>(
        &self,
        seen: &Snapshot,
        read: impl Fn(&str) -> Option<&'a Value>,
    ) -> Option<&'a [Value]> {
        let Source::Slot(slot) = &self.source else {
            return None;
        };
        let Value::List(current) = read(&slot.name)? else {
            return None;
        };
        let cache = slot.cached.borrow();
        let (items, rows) = cache.as_ref()?;
        (Items::ptr_eq(items, current) && Arc::ptr_eq(rows.as_ref()?, &seen.rows))
            .then_some(current.as_slice())
    }
}

enum Source {
    Literal(Arc<[Row]>),
    Slot(Bound),
}

struct Bound {
    name: String,
    fixed: Option<u32>,
    template: Vec<Part>,
    // Retain the immutable backing list on the worker. Its address alone
    // can be reused after a deletion. Only derived rows leave this thread.
    cached: RefCell<Option<(Items, Option<Arc<[Row]>>)>>,
}
impl Bound {
    fn rows(&self, value: &Value) -> Option<Arc<[Row]>> {
        let Value::List(items) = value else {
            return None;
        };
        let mut cache = self.cached.borrow_mut();
        if let Some((before, table)) = cache.as_ref() {
            if Items::ptr_eq(before, items) {
                return table.clone();
            }
        }
        cache.take();
        if items.is_empty() || items.len() > 65536 {
            return None;
        }
        let mut seen = std::collections::HashSet::with_capacity(items.len());
        let mut budget = 4usize << 20;
        let keys = items.iter().map(|value| {
            let key = value.as_str()?;
            budget = budget.checked_sub(key.len())?;
            seen.insert(key).then_some(key)
        });
        let table = expand(&self.template, self.fixed, keys);
        *cache = Some((items.clone(), table.clone()));
        table
    }
}

fn expand<'a>(
    template: &[Part],
    fixed: Option<u32>,
    items: impl ExactSizeIterator<Item = Option<&'a str>>,
) -> Option<Arc<[Row]>> {
    let mut rows = Vec::with_capacity(items.len());
    let mut bytes = 4usize << 20;
    for item in items {
        let item = item?;
        let mut name = String::new();
        for part in template {
            let digits;
            let text = match part {
                Part::Text(s) => s.as_ref(),
                Part::Item => item,
                Part::Index => {
                    digits = rows.len().to_string();
                    &digits
                }
            };
            bytes = bytes.checked_sub(text.len())?;
            name.push_str(text);
        }
        let mut caption = String::with_capacity(name.len());
        crate::presentation::append_caption(&mut caption, &name, 0);
        caption.truncate(caption.trim_end_matches(' ').len());
        if caption.is_empty() || caption.contains(['\0', '\n', '\r', '\u{2028}', '\u{2029}']) {
            return None;
        }
        rows.push(Row {
            original: (name != caption).then(|| name.into_boxed_str()),
            caption,
            fill: fixed.or_else(|| color(item))?,
        });
    }
    Some(rows.into())
}

#[cfg(test)]
#[path = "program_tests.rs"]
mod tests;
