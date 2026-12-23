//! Lower the template once per visit. A new immutable input list publishes a
//! new table. A selection change only updates the highlight.
use crate::sites::{node_bindings, BindingKey};
use exact_plan::{
    bytecode::{instructions_of, Instruction},
    ArmsId, Code, EventKind, Items, NodesId, Opcode, Plan, RegionKind, Stdlib, StrId, TypeKind,
    TypesId, Value,
};
use exact_schema::{NodeType, PropId, StyleId};
use std::cell::{Cell, OnceCell, RefCell};
use std::sync::Arc;

pub struct Row<'a> {
    pub caption: &'a str,
    pub basic_latin: bool,
    original: &'a str,
    pub fill: u32,
}

impl<'a> Row<'a> {
    pub fn name(&self) -> &'a str {
        self.original
    }
}

// The name budget is four MiB. A normalized caption is at most as
// long as its name, so all three byte offsets fit in u32.
struct Entry {
    page: u16,
    name: u32,
    caption: u32,
    end: u32,
    fill: u32,
    basic_latin: bool,
}

pub struct Rows {
    index: Vec<Entry>,
    pages: Vec<String>,
}

impl Rows {
    pub fn len(&self) -> usize {
        self.index.len()
    }

    pub fn is_empty(&self) -> bool {
        self.index.is_empty()
    }

    pub fn at(&self, i: usize) -> Row<'_> {
        self.get(i).expect("row outside projected list")
    }

    pub fn get(&self, i: usize) -> Option<Row<'_>> {
        let e = self.index.get(i)?;
        let text = &self.pages[e.page as usize];
        let name_end = if e.name == e.caption {
            e.end
        } else {
            e.caption
        };
        Some(Row {
            caption: &text[e.caption as usize..e.end as usize],
            original: &text[e.name as usize..name_end as usize],
            basic_latin: e.basic_latin,
            fill: e.fill,
        })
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
    opening: bool,
    pub height: i32,
    pub rows: Arc<Rows>,
    selected: Option<(usize, u32)>,
    key: Column,
}

impl Snapshot {
    /// Copy only the identity across the mount that resolves an offscreen press.
    pub fn row_key(&self, item: &Value) -> Option<RowKey> {
        Some(RowKey {
            column: self.key,
            value: self.key.read(Input::Live(item))?.to_owned(),
        })
    }

    /// Rows touching at least one pixel of the given vertical viewport.
    pub fn visible(&self, top: i32, viewport: i32) -> std::ops::Range<usize> {
        if viewport <= 0 {
            return 0..0;
        }
        let row = self.height as usize;
        let start = top.max(0) as usize;
        let end = top.saturating_add(viewport).max(0) as usize;
        (start / row).min(self.rows.len())..end.div_ceil(row).min(self.rows.len())
    }

    /// A focused row entering or leaving the viewport needs an immediate update.
    pub fn stays_offscreen(&self, index: usize, from: i32, to: i32, viewport: i32) -> bool {
        !self.visible(from, viewport).contains(&index)
            && !self.visible(to, viewport).contains(&index)
    }

    pub fn fill(&self, index: usize) -> u32 {
        match self.selected {
            Some((at, fill)) if at == index => fill,
            _ => self.rows.index[index].fill,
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

/// A closed, full-window list that can be drawn before the first engine update.
/// The caption is centered in its row, with an absolute size and opaque sRGB ink.
pub struct Opening {
    pub table: Snapshot,
    pub size: u32,
    pub ink: u32,
    handoff: Option<Handoff>,
}

pub struct Handoff(Arc<Rows>);

/// One plan visit owns both the first projection and the rows used to
/// validate actions. Drop the visit when the page changes.
#[derive(Default)]
pub struct Visit {
    opening: Cell<Option<Handoff>>,
    program: OnceCell<Option<Program>>,
}

impl Visit {
    pub fn new(opening: Option<Handoff>) -> Self {
        Self {
            opening: Cell::new(opening),
            ..Self::default()
        }
    }

    pub fn project<'a>(
        &self,
        p: &Plan,
        read: impl Fn(&str) -> Option<&'a Value>,
        list: Option<crate::ListRows>,
        extent: i32,
    ) -> Option<Snapshot> {
        let list = list.filter(|list| list.end_slack == 0.)?;
        let program = self
            .program
            .get_or_init(|| {
                let program = Program::compile(p)?;
                if let Some(hint) = self.opening.take() {
                    let _ = program.adopt(p, hint, &read);
                }
                Some(program)
            })
            .as_ref()?;
        let snapshot = program.snapshot(read)?;
        (snapshot.rows.len() == list.count
            && list.count.checked_mul(snapshot.height as usize)? == extent as usize)
            .then_some(snapshot)
    }

    pub fn current<'a>(
        &self,
        seen: &Snapshot,
        read: impl Fn(&str) -> Option<&'a Value>,
    ) -> Option<&'a [Value]> {
        self.program.get()?.as_ref()?.current(seen, read)
    }
}

impl Opening {
    pub fn take_handoff(&mut self) -> Option<Handoff> {
        self.handoff.take()
    }

    pub fn lower(p: &Plan) -> Option<Self> {
        if p.slots.len() > 2
            || p.slots.iter().enumerate().any(|(i, s)| {
                s.owner.is_some() || crate::code::external_slot(p, exact_plan::SlotsId(i as u32))
            })
            || p.actions.len() != 1
            || p.handlers.len() != 1
            || !p.timers.is_empty()
            || p.router.is_some()
            || !p.resources.is_empty()
            || !p.derives.is_empty()
            || !p.component_defs.is_empty()
        {
            return None;
        }
        // Number, optional Neg, Return.
        let slot = p
            .slots
            .iter()
            .find(|s| s.init.len <= 11 && p.type_(s.ty).kind == TypeKind::Number)?;
        let mut init = instructions_of(p.code_at(slot.init));
        let v = init.next()?.ok()?;
        let n = match init.next()?.ok()?.op {
            Opcode::Neg if init.next()?.ok()?.op == Opcode::Return => -v.number,
            Opcode::Return => v.number,
            _ => return None,
        };
        if v.op != Opcode::Number || !n.is_finite() || init.next().is_some() {
            return None;
        }
        let initial = Value::Number(n);
        let program = Program::compile(p)?;
        let (size, ink) = opening_style(p)?;
        let selected = |name: &str| (name == p.str(slot.name)).then_some(&initial);
        let table = program.table(&selected, Some(p))?;
        (table.live == (p.slots.len() == 2) && (!table.live || program.selection.is_some())).then(
            || Self {
                handoff: table.live.then(|| Handoff(table.rows.clone())),
                table,
                size,
                ink,
            },
        )
    }
}
fn opening_style(p: &Plan) -> Option<(u32, u32)> {
    use exact_schema::{PropId as P, StyleId as S};
    let mut size = None;
    let mut ink = None;
    let mut present = 0_u32;
    for (i, n) in p.nodes.iter().enumerate() {
        for b in node_bindings(p, &n) {
            let value = literal(p, b.expr);
            let text = value.and_then(|op| string(p, op));
            let number = value.filter(|v| v.op == Opcode::Number).map(|v| v.number);
            let enabled = value.is_some_and(|v| v.op == Opcode::Bool && v.args[0] == 1);
            let eq = |s| text == Some(s);
            let bit = match i {
                0 if b.is_prop(P::EstimatedItemHeight) => 0,
                1 if b.is_style(S::Height) => 1,
                1 if b.is_style(S::BackgroundColor) => 2,
                2 if b.is_prop(P::Text) => 3,
                0 if b.is_prop(P::AccessibilityRole) && eq("list") => 4,
                0 if b.is_prop(P::Virtualized) && enabled => 5,
                0 if b.is_style(S::Width) && eq("100%") => 6,
                0 if b.is_style(S::Height) && eq("100%") => 7,
                0 if b.is_style(S::Appearance) && eq("none") => 8,
                0 if b.is_style(S::PositionType) && eq("relative") => 9,
                1 if b.is_prop(P::AccessibilityRole) && eq("button") => 10,
                1 if b.is_style(S::TextAlign) && eq("center") => 11,
                1 if b.is_style(S::Display) && eq("flex") => 12,
                1 if b.is_style(S::Width) && eq("100%") => 13,
                1 if b.is_style(S::FlexShrink) && number == Some(0.) => 14,
                1 if b.is_style(S::Appearance) && eq("none") => 15,
                1 if b.is_style(S::AlignItems) && eq("center") => 16,
                1 if b.is_style(S::JustifyContent) && eq("center") => 17,
                2 if b.is_style(S::TextAlign) && eq("center") => 18,
                2 if b.is_style(S::TextColor) => {
                    ink = Some(color(text?)?);
                    19
                }
                2 if b.is_style(S::FontSize) => {
                    let n = number?;
                    if n.fract() != 0. || !(12.0..=24.0).contains(&n) {
                        return None;
                    }
                    size = Some(n as u32);
                    20
                }
                _ => return None,
            };
            if present & (1 << bit) != 0 {
                return None;
            }
            present |= 1 << bit;
        }
    }
    (present == (1 << 21) - 1).then_some((size?, ink?))
}

pub struct RowKey {
    column: Column,
    value: String,
}

impl RowKey {
    pub fn matches(&self, item: &Value) -> bool {
        self.column.read(Input::Live(item)) == Some(self.value.as_str())
    }
}

#[derive(Clone, Copy)]
enum Input<'a> {
    Literal(&'a str),
    Fields(&'a [&'a str]),
    Live(&'a Value),
}

#[derive(Clone, Copy)]
enum Column {
    Item,
    Field(usize),
}

impl Column {
    fn read<'a>(self, item: Input<'a>) -> Option<&'a str> {
        match (self, item) {
            (Self::Item, Input::Literal(s)) => Some(s),
            (Self::Item, Input::Live(value)) => value.as_str(),
            (Self::Field(i), Input::Fields(fields)) => fields.get(i).copied(),
            (Self::Field(i), Input::Live(Value::Record(fields))) => fields.get(i)?.as_str(),
            _ => None,
        }
    }

    fn parse(p: &Plan, elem: Option<TypesId>, ops: &[Instruction]) -> Option<Self> {
        let (item, rest) = ops.split_first()?;
        if item.op != Opcode::LoadItem || item.args[0] != 0 {
            return None;
        }
        match rest {
            [] if elem.is_none_or(|t| p.type_(t).kind == TypeKind::String) => Some(Self::Item),
            [op] if op.op == Opcode::Field => {
                let ty = p.type_(elem?);
                let i = op.args[0] as usize;
                let field = p.field(ty.fields.iter().nth(i)?);
                (ty.kind == TypeKind::Record && p.type_(field.ty).kind == TypeKind::String)
                    .then_some(Self::Field(i))
            }
            _ => None,
        }
    }
}

#[derive(Clone, Copy)]
enum Fill {
    Constant(u32),
    Column(Column),
}

enum Part {
    Text(Box<str>),
    Column(Column),
    Index(i32),
}

fn caption(p: &Plan, expr: Code, elem: Option<TypesId>) -> Option<Vec<Part>> {
    let mut code = instructions_of(p.code_at(expr));
    let mut parts = Vec::new();
    let mut depth = 0;
    while let Some(op) = code.next() {
        let op = op.ok()?;
        let part = match op.op {
            Opcode::Str => Part::Text(string(p, op)?.into()),
            Opcode::LoadItem => {
                let column = if elem.is_some_and(|t| p.type_(t).kind == TypeKind::Record) {
                    Column::parse(p, elem, &[op, code.next()?.ok()?])?
                } else {
                    Column::parse(p, elem, &[op])?
                };
                Part::Column(column)
            }
            Opcode::LoadIndex if op.args[0] == 0 => {
                let mut cast = code.next()?.ok()?;
                let mut offset = 0;
                if cast.op == Opcode::Number {
                    // The literal and the sum with any admitted index must stay
                    // exact integers in the evaluator's number representation.
                    offset = cast.number as i32;
                    if f64::from(offset) != cast.number || code.next()?.ok()?.op != Opcode::Add {
                        return None;
                    }
                    cast = code.next()?.ok()?;
                }
                (cast.op == Opcode::Call && cast.args[0] == Stdlib::ToString as u64)
                    .then_some(Part::Index(offset))?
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

fn fill(p: &Plan, expr: Code, elem: Option<TypesId>) -> Option<(Fill, Option<(String, u32)>)> {
    use Opcode::{Eq, Jump, JumpIfFalse, LoadIndex, LoadSlot, Return, Str};
    let ops = instructions_of(p.code_at(expr))
        .take(10)
        .collect::<Result<Vec<_>, _>>()
        .ok()?;
    let (normal, selection) = match ops.as_slice() {
        [slot, index, eq, branch, chosen, jump, normal @ .., ret]
            if slot.op == LoadSlot
                && index.op == LoadIndex
                && index.args[0] == 0
                && eq.op == Eq
                && branch.op == JumpIfFalse
                && branch.args[0] == normal.first()?.pc as u64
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
        [normal @ .., ret] if ret.op == Return => (normal, None),
        _ => return None,
    };
    let fill = match normal {
        [op] if op.op == Str => Fill::Constant(color(string(p, *op)?)?),
        _ => Fill::Column(Column::parse(p, elem, normal)?),
    };
    Some((fill, selection))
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
        if region.kind != RegionKind::Each
            || region.parent != Some(NodesId(0))
            || region.arm.is_some()
        {
            return None;
        }
        let slot = match literal(p, region.subject) {
            Some(op) if op.op == Opcode::LoadSlot => {
                let field = p.slots.get(op.args[0] as usize)?;
                let ty = p.type_(field.ty);
                if field.owner.is_some() || ty.kind != TypeKind::List {
                    return None;
                }
                Some((p.str(field.name), ty.elem?))
            }
            _ => None,
        };
        let elem = slot.map(|(_, t)| t);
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
                    title = Some(caption(p, b.expr, elem)?);
                    continue;
                }
                if kind == NodeType::Pressable && b.is_style(StyleId::BackgroundColor) {
                    background = Some(fill(p, b.expr, elem)?);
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
        let (fill, selection) = background?;
        let source = if let Some((name, _)) = slot {
            let ops = instructions_of(p.code_at(region.key))
                .take(4)
                .collect::<Result<Vec<_>, _>>()
                .ok()?;
            let (ret, body) = ops.split_last()?;
            if ret.op != Opcode::Return {
                return None;
            }
            Source::Slot(Bound {
                name: name.into(),
                key: Column::parse(p, elem, body)?,
                fill,
                template,
                cached: RefCell::default(),
            })
        } else {
            let key = literal(p, region.key)?;
            if key.op != Opcode::LoadIndex || key.args[0] != 0 {
                return None;
            }
            let fields = literal_rows(p, region.subject, None, None)?;
            let mut items = fields.into_iter().map(|s| Some(Input::Literal(s)));
            Source::Literal(project_rows(&template, fill, &mut items, None)?)
        };
        Some(Self {
            source,
            height: height as i32,
            selection,
        })
    }

    pub fn snapshot<'a>(&self, read: impl Fn(&str) -> Option<&'a Value>) -> Option<Snapshot> {
        self.table(&read, None)
    }

    fn table<'a>(
        &self,
        read: &dyn Fn(&str) -> Option<&'a Value>,
        opening: Option<&Plan>,
    ) -> Option<Snapshot> {
        let (rows, key) = match (&self.source, opening) {
            (Source::Literal(rows), _) => (rows.clone(), Column::Item),
            (Source::Slot(s), Some(p)) => (s.opening(p)?, s.key),
            (Source::Slot(s), None) => (s.rows(read(&s.name)?)?, s.key),
        };
        let selected = if let Some((name, color)) = &self.selection {
            let n = read(name)?.as_number()?;
            (n.fract() == 0. && n >= 0. && n < rows.len() as f64).then_some((n as usize, *color))
        } else {
            None
        };
        Some(Snapshot {
            live: matches!(self.source, Source::Slot(_)),
            opening: opening.is_some(),
            rows,
            key,
            height: self.height,
            selected,
        })
    }

    fn committed<'a>(
        &self,
        read: impl Fn(&str) -> Option<&'a Value>,
    ) -> Option<(&Bound, &'a Items)> {
        let Source::Slot(slot) = &self.source else {
            return None;
        };
        match read(&slot.name)? {
            Value::List(items) => Some((slot, items)),
            _ => None,
        }
    }
    /// Only the first worker visit may adopt the opening's pixels.
    /// The committed input still owns every action.
    fn adopt<'a>(
        &self,
        p: &Plan,
        hint: Handoff,
        read: impl Fn(&str) -> Option<&'a Value>,
    ) -> Option<()> {
        let (slot, items) = self.committed(read)?;
        (slot.cached.borrow().is_none() && items.len() == hint.0.len()).then_some(())?;
        slot.fields(p, Some(items))?;
        let rows = slot.project(items.iter().map(Input::Live), Some(&hint.0))?;
        *slot.cached.borrow_mut() = Some((items.clone(), Some(rows)));
        Some(())
    }

    /// Validate the committed input and the exact rendering before resolving an action.
    pub fn current<'a>(
        &self,
        seen: &Snapshot,
        read: impl Fn(&str) -> Option<&'a Value>,
    ) -> Option<&'a [Value]> {
        let (slot, current) = self.committed(read)?;
        let cache = slot.cached.borrow();
        let (items, rows) = cache.as_ref()?;
        (!seen.opening && Items::ptr_eq(items, current) && Arc::ptr_eq(rows.as_ref()?, &seen.rows))
            .then_some(current.as_slice())
    }
}

enum Source {
    Literal(Arc<Rows>),
    Slot(Bound),
}

struct Bound {
    name: String,
    key: Column,
    fill: Fill,
    template: Vec<Part>,
    // Retain the immutable backing list on the worker. Its address alone
    // can be reused after a deletion. Only derived rows leave this thread.
    cached: RefCell<Option<(Items, Option<Arc<Rows>>)>>,
}
// Both closed list forms end in an exact count and an unconditional return.
fn literal_rows<'a>(
    p: &'a Plan,
    code: Code,
    record: Option<TypesId>,
    check: Option<&Items>,
) -> Option<Vec<&'a str>> {
    let mut width = 1;
    let mut budget = usize::MAX;
    if let Some(id) = record {
        let ty = p.type_(id);
        width = ty.fields.len as usize;
        budget = 4 << 20;
        let non_string = |i| p.type_(p.field(i).ty).kind != TypeKind::String;
        if code.len > 1 << 16
            || ty.kind != TypeKind::Record
            || width == 0
            || ty.fields.iter().any(non_string)
        {
            return None;
        }
    }
    let mut fields = Vec::new();
    let mut count = 0;
    let mut ops = instructions_of(p.code_at(code)).peekable();
    while ops.peek()?.as_ref().ok()?.op == Opcode::Str {
        (count < 65536 / width).then_some(())?;
        let columns = match check {
            None => None,
            Some(items) => match items.get(count)? {
                Value::Record(row) if row.len() == width => Some(row),
                _ => return None,
            },
        };
        count += 1;
        for i in 0..width {
            let text = string(p, ops.next()?.ok()?)?;
            budget = budget.checked_sub(text.len())?;
            match columns {
                Some(actual) => (actual[i].as_str() == Some(text)).then_some(())?,
                None => fields.push(text),
            }
        }
        if let Some(id) = record {
            let end = ops.next()?.ok()?;
            (end.op == Opcode::Record && end.args[0] == u64::from(id.0)).then_some(())?;
        }
    }
    let list = ops.next()?.ok()?;
    (list.op == Opcode::List
        && count != 0
        && check.is_none_or(|items| items.len() == count)
        && list.args[0] == count as u64
        && ops.next()?.ok()?.op == Opcode::Return
        && ops.next().is_none())
    .then_some(fields)
}

impl Bound {
    // Only the worker builds values. Here the record cells borrow the plan strings.
    fn fields<'a>(&self, p: &'a Plan, check: Option<&Items>) -> Option<(Vec<&'a str>, usize)> {
        let slot = p.slots.iter().find(|s| p.str(s.name) == self.name)?;
        let elem = p.type_(slot.ty).elem?;
        let fields = literal_rows(p, slot.init, Some(elem), check)?;
        let width = p.type_(elem).fields.len as usize;
        Some((fields, width))
    }
    fn opening(&self, p: &Plan) -> Option<Arc<Rows>> {
        let (fields, width) = self.fields(p, None)?;
        self.project(fields.chunks_exact(width).map(Input::Fields), None)
    }

    fn rows(&self, value: &Value) -> Option<Arc<Rows>> {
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
        let table = self.project(items.iter().map(Input::Live), None);
        *cache = Some((items.clone(), table.clone()));
        table
    }

    fn project<'a>(
        &self,
        items: impl ExactSizeIterator<Item = Input<'a>>,
        prior: Option<&Arc<Rows>>,
    ) -> Option<Arc<Rows>> {
        if !(1..=65536).contains(&items.len()) {
            return None;
        }
        let mut seen = std::collections::HashSet::with_capacity(items.len());
        let mut budget = 4usize << 20;
        let mut inputs = items.map(|input| {
            let key = self.key.read(input)?;
            budget = budget.checked_sub(key.len())?;
            seen.insert(key).then_some(input)
        });
        project_rows(&self.template, self.fill, &mut inputs, prior)
    }
}

fn project_rows<'a>(
    template: &[Part],
    fill: Fill,
    items: &mut dyn ExactSizeIterator<Item = Option<Input<'a>>>,
    prior: Option<&Arc<Rows>>,
) -> Option<Arc<Rows>> {
    let mut rows = Vec::with_capacity(if prior.is_some() { 0 } else { items.len() });
    let mut bytes = 4usize << 20;
    let mut colors = 4usize << 20;
    let mut name = String::new();
    let mut normalized = String::new();
    let count = items.len();
    let mut pages = Vec::<String>::new();
    let mut active = 0usize;
    for (index, item) in items.enumerate() {
        let item = item?;
        name.clear();
        for part in template {
            let text = match part {
                Part::Text(s) => s.as_ref(),
                Part::Column(column) => column.read(item)?,
                Part::Index(offset) => {
                    use std::fmt::Write;
                    let start = name.len();
                    write!(name, "{}", index as i64 + i64::from(*offset)).ok()?;
                    bytes = bytes.checked_sub(name.len() - start)?;
                    continue;
                }
            };
            bytes = bytes.checked_sub(text.len())?;
            name.push_str(text);
        }
        let rgba = match fill {
            Fill::Constant(rgba) => rgba,
            Fill::Column(column) => {
                let text = column.read(item)?;
                colors = colors.checked_sub(text.len())?;
                color(text)?
            }
        };
        if let Some(rows) = prior {
            let row = rows.get(index)?;
            (row.fill == rgba && row.name() == name).then_some(())?;
            continue;
        }
        let basic = |s: &str| {
            s.len() <= 256
                && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b' ')
                && s.bytes().any(|b| b.is_ascii_alphabetic())
        };
        // A plain caption with single interior spaces is already normalized.
        let (extra, basic_latin) = if !name.starts_with(' ')
            && !name.ends_with(' ')
            && basic(&name)
            && !name.contains("  ")
        {
            ("", true)
        } else {
            normalized.clear();
            normalized.reserve(name.len());
            crate::presentation::append_caption(&mut normalized, &name, 0);
            let caption = normalized.trim_end_matches(' ');
            if caption.is_empty() || caption.contains(['\0', '\n', '\r', '\u{2028}', '\u{2029}']) {
                return None;
            }
            (if caption == name { "" } else { caption }, basic(caption))
        };
        let split = if extra.is_empty() { 0 } else { name.len() };
        let width = name.len() + extra.len();
        // Move large names into their own storage. They neither displace
        // short captions nor leave a large scratch buffer behind.
        let (page, start) = if width > 4096 {
            name.reserve_exact(extra.len());
            name.push_str(extra);
            name.shrink_to_fit();
            normalized = String::new();
            pages.push(std::mem::take(&mut name));
            (pages.len() - 1, 0)
        } else {
            if pages
                .get(active)
                .is_none_or(|s| s.capacity() - s.len() < width)
            {
                if let Some(text) = pages.get_mut(active) {
                    text.shrink_to_fit();
                }
                let reserve = ((count - index) * width.clamp(32, 128)).min(32 * 1024);
                active = pages.len();
                pages.push(String::with_capacity(width.max(reserve)));
            }
            let text = &mut pages[active];
            let start = text.len();
            text.push_str(&name);
            text.push_str(extra);
            (active, start)
        };
        rows.push(Entry {
            page: u16::try_from(page).ok()?,
            name: start as u32,
            caption: (start + split) as u32,
            end: (start + width) as u32,
            basic_latin,
            fill: rgba,
        });
    }
    if let Some(text) = pages.get_mut(active) {
        text.shrink_to_fit();
    }
    Some(
        prior
            .cloned()
            .unwrap_or_else(|| Arc::new(Rows { index: rows, pages })),
    )
}

#[cfg(test)]
#[path = "program_tests.rs"]
mod tests;
