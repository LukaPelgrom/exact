//! Contract text rows at a keyed scene parent.
#![cfg_attr(exact_core_no_std, no_std)]
#![forbid(unsafe_code)]
extern crate alloc;
use alloc::{format, string::String, vec, vec::Vec};
pub mod template;
use exact_core_eval::{Scope, Step, Trap};
use exact_plan::{Plan, Value};
struct Region<B = template::ExecBody> {
    subject: B,
    key: Option<B>,
    /// The subject is computed in place, where no slot or derive has refused a number
    /// that is not finite: its NaNs are made the one NaN before its items are retained.
    computed: bool,
}
pub use exact_core::keyed::text::{attach, find, role, views};
pub type Row = exact_core::keyed::text::Row<Value>;
use exact_core::{layout_seam::Constraints, CoreFault, SlotId, Turn};
pub fn mount(turn: &mut Turn<'_>, space: Constraints, rows: Vec<Row>) -> Result<SlotId, CoreFault> {
    exact_core::keyed::text::mount(turn, space, rows, Value::text)
}
pub fn reconcile(turn: &mut Turn<'_>, parent: SlotId, rows: Vec<Row>) -> Result<(), CoreFault> {
    exact_core::keyed::text::reconcile(turn, parent, rows, Value::text)
}
use alloc::collections::{BTreeMap, BTreeSet};
use exact_plan::{Opcode, SlotsId};

// A window subscribes to captured slots even when a component or a fill
// supplies the value before the read reaches the enclosing item.
fn read_slot(
    context: &exact_core::keyed::instances::Context<Value>,
    outer: &mut dyn Scope,
    track_owned: bool,
    id: SlotsId,
    pc: usize,
) -> Result<Value, Trap> {
    let Some(value) = context.render_slot(id.0) else {
        return outer.slot(id, pc);
    };
    if track_owned {
        if let Some(reads) = outer.reads() {
            reads.insert(id.0 as usize);
        }
    }
    Ok(value.clone())
}

pub(crate) struct Item<'a> {
    region: Option<u32>,
    value: Option<&'a Value>,
    index: Option<usize>,
    outer: &'a mut dyn Scope,
    context: exact_core::keyed::instances::Context<Value>,
    initializing: BTreeMap<u32, Value>,
    track_owned: bool,
    forward_siblings: bool,
    track: Option<&'a dyn Fn(template::WindowRead)>,
}
impl<'a> Item<'a> {
    fn inputs(
        context: &exact_core::keyed::instances::Context<Value>,
        outer: &'a mut dyn Scope,
        track: Option<&'a dyn Fn(template::WindowRead)>,
    ) -> Self {
        Self {
            region: None,
            value: None,
            index: None,
            outer,
            context: context.clone(),
            initializing: Default::default(),
            track_owned: true,
            forward_siblings: false,
            track,
        }
    }

    fn row(outer: &'a mut dyn Scope, region: Option<u32>, value: &'a Value, index: usize) -> Self {
        Self {
            index: Some(index),
            ..Self::branch(outer, region, Some(value))
        }
    }

    fn branch(outer: &'a mut dyn Scope, region: Option<u32>, value: Option<&'a Value>) -> Self {
        Self {
            region,
            value,
            index: None,
            outer,
            context: Default::default(),
            initializing: BTreeMap::new(),
            track_owned: false,
            forward_siblings: false,
            track: None,
        }
    }

    fn forwards_payload(&self) -> bool {
        if self.region.is_some() {
            return false;
        }
        if let Some(record) = self.track {
            record(template::WindowRead::Enclosing);
        }
        true
    }
}
// Lexical frames resolve props, slots and payloads locally. All other
// dependencies belong to the same outer graph and read set.
macro_rules! forward_reads {
    ($outer:ident $(, $before:ident)?) => {
        fn derive(&mut self, id: u32, pc: usize) -> Result<Value, Trap> {
            $(self.$before();)?
            self.$outer.derive(id, pc)
        }
        fn resource(
            &mut self,
            index: u32,
            part: exact_core_eval::ResourcePart,
            pc: usize,
        ) -> Result<Value, Trap> {
            $(self.$before();)?
            self.$outer.resource(index, part, pc)
        }
        fn mutation(&mut self, index: usize, failed: bool, pc: usize) -> Result<Value, Trap> {
            $(self.$before();)?
            self.$outer.mutation(index, failed, pc)
        }
        fn resource_failure(&mut self, index: usize, pc: usize) -> Result<Value, Trap> {
            $(self.$before();)?
            self.$outer.resource_failure(index, pc)
        }
        fn mutation_failure(&mut self, index: usize, pc: usize) -> Result<Value, Trap> {
            $(self.$before();)?
            self.$outer.mutation_failure(index, pc)
        }
        fn executable(&self, id: u32) -> Option<alloc::rc::Rc<[Step]>> {
            self.$outer.executable(id)
        }
        fn clock(&mut self) -> Option<f64> {
            $(self.$before();)?
            self.$outer.clock()
        }
        fn routes(&self) -> Option<&exact_core_eval::routes::Routes> {
            $(self.$before();)?
            self.$outer.routes()
        }
        fn refuse(&mut self, intent: &str, message: &str) {
            $(self.$before();)?
            self.$outer.refuse(intent, message)
        }
        fn reads(&mut self) -> Option<&mut alloc::collections::BTreeSet<usize>> {
            $(self.$before();)?
            self.$outer.reads()
        }
    };
}
pub(crate) use forward_reads;

// Item and component frames share local initialization and sibling ownership.
macro_rules! forward_frame {
    () => {
        fn slot(&mut self, id: SlotsId, pc: usize) -> Result<Value, Trap> {
            if let Some(v) = self.initializing.get(&id.0) {
                return Ok(v.clone());
            }
            read_slot(&self.context, self.outer, self.track_owned, id, pc)
        }
        crate::forward_reads!(outer);
        fn siblings(
            &mut self,
        ) -> Option<(
            &mut exact_core::keyed::tree::Siblings<Value>,
            &mut BTreeSet<usize>,
        )> {
            self.forward_siblings
                .then(|| self.outer.siblings())
                .flatten()
        }
    };
}

impl Scope for Item<'_> {
    fn component_prop(
        &mut self,
        plan: &Plan,
        derive: u32,
        pc: usize,
        depth: usize,
    ) -> Result<Option<Value>, Trap> {
        let value = match self.context.component_prop(derive) {
            Some(value) => Some(value.clone()),
            None => self.outer.component_prop(plan, derive, pc, depth)?,
        };
        if let (Some(_), Some(record)) = (&value, self.track) {
            record(template::WindowRead::Prop(derive));
        }
        Ok(value)
    }
    forward_frame!();
    fn cut(&self, region: Option<u32>) -> Option<u16> {
        if self.region.is_none() {
            return self.outer.cut(region);
        }
        if region.is_some() && self.region == region {
            Some(0)
        } else {
            self.outer.cut(region)?.checked_add(1)
        }
    }
    fn bound(&self, depth: u16, pc: usize) -> Result<Value, Trap> {
        if self.forwards_payload() {
            return self.outer.bound(depth, pc);
        }
        if depth == 0 {
            self.value
                .filter(|_| self.index.is_none())
                .cloned()
                .ok_or(Trap::BadScope { pc, depth })
        } else {
            self.outer.bound(depth - 1, pc)
        }
    }
    fn item(&self, depth: u16, pc: usize) -> Result<Value, Trap> {
        if self.forwards_payload() {
            return self.outer.item(depth, pc);
        }
        if depth == 0 {
            self.value
                .filter(|_| self.index.is_some())
                .cloned()
                .ok_or(Trap::BadScope { pc, depth })
        } else {
            self.outer.item(depth - 1, pc)
        }
    }
    fn index(&self, depth: u16, pc: usize) -> Result<Value, Trap> {
        if self.forwards_payload() {
            return self.outer.index(depth, pc);
        }
        if depth == 0 {
            self.index
                .map(|i| Value::Number(i as f64))
                .ok_or(Trap::BadScope { pc, depth })
        } else {
            self.outer.index(depth - 1, pc)
        }
    }
}
// A cached argument or a kept row records its own reads and contributes them to its caller.
fn finish_reads(scope: &mut dyn Scope, prior: Option<BTreeSet<usize>>) -> BTreeSet<usize> {
    let (Some(cells), Some(prior)) = (scope.reads(), prior) else {
        return BTreeSet::new();
    };
    let reads = core::mem::replace(cells, prior);
    cells.extend(&reads);
    reads
}

type PropCache = Vec<Option<(Value, BTreeSet<usize>)>>;

pub(crate) enum Props {
    Captured(alloc::rc::Rc<[Value]>),
    Lazy {
        args: alloc::rc::Rc<[template::ExecBody]>,
        cache: PropCache,
    },
}

/// Lexical frame of one mounted `component_uses` occurrence (`LLP 1243.002` D2):
/// anchors `cut(Some(carrier_region))` to depth 0, resolves `def.props` placeholders
/// from the captured prop values (or by lazily evaluating caller argument expressions in `outer`),
/// and resolves def-local slots from `context` (or `initializing` during first-render slot init).
pub(crate) struct ComponentFrame<'a> {
    pub(crate) carrier_region: u32,
    pub(crate) props_start: u32,
    pub(crate) props: Props,
    pub(crate) context: exact_core::keyed::instances::Context<Value>,
    pub(crate) initializing: BTreeMap<u32, Value>,
    pub(crate) outer: &'a mut dyn Scope,
    pub(crate) track_owned: bool,
    pub(crate) forward_siblings: bool,
}

fn caller_depth(depth: u16, pc: usize) -> Result<u16, Trap> {
    depth.checked_sub(1).ok_or(Trap::BadScope { pc, depth })
}

impl Scope for ComponentFrame<'_> {
    fn component_prop(
        &mut self,
        plan: &Plan,
        derive: u32,
        pc: usize,
        depth: usize,
    ) -> Result<Option<Value>, Trap> {
        let Some(index) = derive.checked_sub(self.props_start) else {
            return self.outer.component_prop(plan, derive, pc, depth);
        };
        let index = index as usize;
        match &mut self.props {
            Props::Captured(values) if index < values.len() => Ok(Some(values[index].clone())),
            Props::Lazy { args, cache } if index < args.len() => {
                if cache.len() <= index {
                    cache.resize_with(index + 1, || None);
                }
                // A header, key and row can share the value but subscribe separately.
                if let Some((value, reads)) = &cache[index] {
                    if let Some(cells) = self.outer.reads() {
                        cells.extend(reads);
                    }
                    return Ok(Some(value.clone()));
                }
                if depth >= 64 {
                    return Err(Trap::CallDepth { pc });
                }
                let prior = self.outer.reads().map(core::mem::take);
                let mut caller = Item::inputs(&self.context, self.outer, None);
                let value = args[index].run_at_depth(plan, &mut caller, depth + 1);
                let reads = finish_reads(self.outer, prior);
                let value = value?;
                cache[index] = Some((value.clone(), reads));
                Ok(Some(value))
            }
            _ => self.outer.component_prop(plan, derive, pc, depth),
        }
    }
    forward_frame!();
    fn cut(&self, region: Option<u32>) -> Option<u16> {
        if region == Some(self.carrier_region) {
            Some(0)
        } else {
            self.outer.cut(region)?.checked_add(1)
        }
    }
    fn bound(&self, depth: u16, pc: usize) -> Result<Value, Trap> {
        self.outer.bound(caller_depth(depth, pc)?, pc)
    }
    fn item(&self, depth: u16, pc: usize) -> Result<Value, Trap> {
        self.outer.item(caller_depth(depth, pc)?, pc)
    }
    fn index(&self, depth: u16, pc: usize) -> Result<Value, Trap> {
        self.outer.index(caller_depth(depth, pc)?, pc)
    }
}

/// The bytes every row of one candidate materializes, together.
struct Budget(usize);
impl Budget {
    fn charge_pc(&mut self, bytes: usize, pc: usize) -> Result<(), Trap> {
        self.0 = self.0.saturating_add(bytes);
        if self.0 > exact_plan::strings::MAX_STRING {
            return Err(Trap::ValueTooLarge { pc });
        }
        Ok(())
    }
}

pub(crate) struct Run<'a, 'h> {
    scratch: exact_core_eval::Scratch,
    props: PropCache,
    args: Vec<Value>,
    budget: Budget,
    hook: &'a mut template::Hook<'h>,
}

impl<'a, 'h> Run<'a, 'h> {
    fn new(hook: &'a mut template::Hook<'h>) -> Self {
        Self {
            scratch: Default::default(),
            props: Vec::new(),
            args: Vec::new(),
            budget: Budget(0),
            hook,
        }
    }

    fn usage(&self, rows: usize) -> (usize, usize, usize) {
        (
            rows,
            self.budget.0,
            self.hook.as_deref().map_or(0, template::Sole::outer_bytes),
        )
    }

    fn charge(&mut self, p: &Plan, bytes: usize, pc: usize) -> Result<(), Trap> {
        self.budget.charge_pc(bytes, pc)?;
        if let Some(keep) = self.hook.as_deref_mut() {
            keep.charge_outer(p, bytes)?;
        }
        Ok(())
    }

    fn caller<'s>(
        &self,
        context: &'s exact_core::keyed::instances::Context<Value>,
        base: &'s mut dyn Scope,
    ) -> template::CallerScope<'s> {
        template::CallerScope {
            context,
            base,
            track_owned: self
                .hook
                .as_deref()
                .is_some_and(template::Sole::tracks_owned),
        }
    }

    fn evaluate(
        &mut self,
        body: &template::ExecBody,
        p: &Plan,
        scope: &mut dyn Scope,
        row: Option<u32>,
    ) -> Result<Value, Trap> {
        let capture = row.and_then(|r| self.hook.as_deref_mut()?.row_style(r));
        let Some(slot) = capture.filter(|s| s.as_ref().is_none_or(|s| s.checks.len() < 16)) else {
            return body.run_with(&mut self.scratch, p, scope);
        };
        let Some(mut prior) = scope.reads().map(core::mem::take) else {
            return body.run_with(&mut self.scratch, p, scope);
        };
        let result = body.run_with(&mut self.scratch, p, scope);
        let reads = scope.reads().unwrap();
        if let Ok(value) = &result {
            if !reads.is_empty() {
                let style = slot.get_or_insert_with(Default::default);
                style.checks.push((body.clone(), value.clone()));
                style.reads.append(reads);
            }
        }
        prior.append(reads);
        *reads = prior;
        result
    }

    fn reuse(
        &mut self,
        scope: &mut dyn Scope,
        position: usize,
        path: &str,
        rows: usize,
        guard_unchanged: bool,
    ) -> bool {
        let (parts, reads) = scope.siblings().unwrap();
        let bytes = parts.begin(
            position,
            path,
            reads,
            self.usage(rows),
            exact_plan::strings::MAX_STRING - self.budget.0,
            guard_unchanged,
            |outer| {
                self.hook
                    .as_deref_mut()
                    .is_none_or(|h| h.retain(path, outer))
            },
        );
        if let Some(bytes) = bytes {
            self.budget.0 += bytes;
        }
        bytes.is_some()
    }

    fn finish(&self, scope: &mut dyn Scope, position: usize, rows: usize, first_else: bool) {
        let (parts, reads) = scope.siblings().unwrap();
        parts.finish(position, reads, self.usage(rows), first_else);
    }
}
impl Region {
    /// The subject as its items and payload are retained (LLP 1190 C10).
    fn subject(
        &self,
        p: &Plan,
        scope: &mut dyn Scope,
        scratch: &mut exact_core_eval::Scratch,
    ) -> Result<Value, Trap> {
        let subject = self.subject.run_with(scratch, p, scope)?;
        Ok(if self.computed {
            exact_core_eval::one_nan(subject)
        } else {
            subject
        })
    }
    fn visit(
        &self,
        p: &Plan,
        scope: &mut dyn Scope,
        (region, path, watch_row): (u32, &str, Option<u32>),
        run: &mut Run<'_, '_>,
        mut emit: impl FnMut(usize, String, &mut Item<'_>, &mut Run<'_, '_>) -> Result<(), Trap>,
    ) -> Result<(), Trap> {
        let subject = match (&self.subject, watch_row) {
            (body, Some(_)) => run.evaluate(body, p, scope, watch_row)?,
            _ => self.subject(p, scope, &mut run.scratch)?,
        };
        let mismatch = Trap::TypeMismatch {
            pc: self.subject.return_pc(),
            op: Opcode::Return,
        };
        let Some(key) = self.key.as_ref() else {
            let (branch, value) = match p.regions[region as usize].kind {
                exact_plan::RegionKind::Match => match &subject {
                    Value::Option(some) => (usize::from(some.is_none()), some.as_deref()),
                    _ => return Err(mismatch),
                },
                _ => {
                    let cond = subject.as_bool().ok_or(mismatch)?;
                    (usize::from(!cond), None)
                }
            };
            let prefix = template::address(path, if branch == 0 { "0" } else { "1" });
            return emit(
                branch,
                prefix,
                &mut Item::branch(scope, Some(region), value),
                run,
            );
        };
        let Value::List(items) = subject else {
            return Err(mismatch);
        };
        // Every key is validated before any row is initialized, as the kept rows and the
        // current engine validate them: a later row's refused key is the turn's refusal.
        let mut keys = Keys {
            text: String::new(),
            ends: Vec::with_capacity(items.len()),
        };
        for (index, value) in items.iter().enumerate() {
            let mut frame = Item::row(scope, Some(region), value, index);
            let (raw, bytes) = self.raw(key, p, &mut frame, &mut run.scratch, &mut run.budget)?;
            keys.push(key.return_pc(), &raw)?;
            if let Some(keep) = run.hook.as_deref_mut() {
                keep.charge_outer(p, bytes)?;
            }
        }
        let mut addresses = keys
            .numbered(&template::Fresh, 0)
            .map(|id| template::address(path, &id));
        let mut buffered = Vec::new();
        if let Some((parts, _)) = scope.siblings() {
            buffered.extend(addresses.by_ref());
            parts.occurrences(&buffered, &items, exact_core_eval::equivalent);
        }
        let prefixes = buffered.into_iter().chain(addresses);
        for ((index, value), prefix) in items.iter().enumerate().zip(prefixes) {
            let mut frame = Item::row(scope, Some(region), value, index);
            emit(0, prefix, &mut frame, run)?;
        }
        Ok(())
    }
    /// An item's key, with the bytes it charges.
    fn raw(
        &self,
        key: &template::ExecBody,
        p: &Plan,
        frame: &mut dyn Scope,
        scratch: &mut exact_core_eval::Scratch,
        budget: &mut Budget,
    ) -> Result<(Value, usize), Trap> {
        let raw = key.run_with(scratch, p, frame)?;
        let bytes = raw.text_len().saturating_add(24);
        budget.charge_pc(bytes, key.return_pc())?;
        Ok((raw, bytes))
    }
    /// Evaluate `occurrences` for a keyed region, emitting `runs: Some(...)` for pure
    /// end-only appends, prepends, or end-trims when every kept key is unique and depends
    /// only on its item. Falls back to the full `keys` walk on any duplicate or general edit.
    fn occurrences_with_runs(
        &self,
        p: &Plan,
        scope: &mut dyn Scope,
        region: u32,
        kept: &dyn template::Kept,
    ) -> Result<template::Occurrences, Trap> {
        let mut scratch = Default::default();
        let subject = self.subject(p, scope, &mut scratch)?;
        let mismatch = Trap::TypeMismatch {
            pc: self.subject.return_pc(),
            op: Opcode::Return,
        };
        let (Value::List(items), Some(key)) = (subject, self.key.as_ref()) else {
            return Err(mismatch);
        };
        if let Some(old_len) = kept.unique_len(false) {
            if old_len > 0
                && items.len() != old_len
                && template::delivered::own_item_only(&p.code_at(p.regions[region as usize].key))
            {
                if let Some(fast) =
                    self.try_end_runs(&items, key, p, scope, region, kept, old_len)?
                {
                    return Ok(fast);
                }
            }
        }
        let mut keyed = Vec::new();
        let mut keys = Keys::default();
        let mut budget = Budget(0);
        let key_pc = key.return_pc();
        for (index, value) in items.iter().enumerate() {
            if keys.ends.is_empty() {
                if let Some(bytes) = kept.stands(index, value) {
                    budget.charge_pc(bytes, key_pc)?;
                    continue;
                }
            }
            let mut frame = Own {
                frame: Item::row(scope, Some(region), value, index),
                beyond: core::cell::Cell::new(false),
            };
            // A key is charged as it is read, before its type is checked, as a whole
            // render charges it: a key that crosses the budget and is not a key at all
            // refuses for its size.
            let (raw, bytes) = self.raw(key, p, &mut frame, &mut scratch, &mut budget)?;
            let own = !frame.beyond.get();
            let standing = keys
                .ends
                .is_empty()
                .then(|| kept.identity(index, &raw))
                .flatten();
            let identity = if let Some(id) = standing {
                id
            } else {
                keys.push(key_pc, &raw)?;
                String::new()
            };
            keyed.push((
                index,
                template::Keyed {
                    identity,
                    key: raw,
                    item: value.clone(),
                    bytes,
                    own,
                },
            ));
        }
        let from = keyed.len() - keys.ends.len();
        let prefix = items.len() - keys.ends.len();
        if prefix < items.len() {
            for ((_, row), id) in keyed[from..].iter_mut().zip(keys.numbered(kept, prefix)) {
                row.identity = id.into_owned();
            }
        }
        Ok(template::Occurrences {
            len: items.len(),
            keyed,
            runs: None,
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn end_keys(
        &self,
        slice: &[Value],
        key: &template::ExecBody,
        p: &Plan,
        scope: &mut dyn Scope,
        region: u32,
        kept: &dyn template::Kept,
        start_index: usize,
        budget: &mut Budget,
    ) -> Result<Option<Vec<(usize, template::Keyed)>>, Trap> {
        let mut keyed = Vec::with_capacity(slice.len());
        let mut seen: Option<alloc::collections::BTreeSet<String>> =
            (slice.len() > 8).then(Default::default);
        let mut scratch = Default::default();
        for (offset, value) in slice.iter().enumerate() {
            let index = start_index + offset;
            let mut frame = Own {
                frame: Item::row(scope, Some(region), value, index),
                beyond: core::cell::Cell::new(false),
            };
            let (raw, bytes) = self.raw(key, p, &mut frame, &mut scratch, budget)?;
            let own = !frame.beyond.get();
            let identity = typed(key.return_pc(), &raw)?;
            let dup = kept.identity_index(&identity).is_some()
                || match &mut seen {
                    Some(set) => !set.insert(identity.clone()),
                    None => keyed
                        .iter()
                        .any(|(_, k): &(usize, template::Keyed)| k.identity == identity),
                };
            if dup {
                return Ok(None);
            }
            keyed.push((
                index,
                template::Keyed {
                    identity,
                    key: raw,
                    item: value.clone(),
                    bytes,
                    own,
                },
            ));
        }
        Ok(Some(keyed))
    }

    #[allow(clippy::too_many_arguments)]
    fn try_end_runs(
        &self,
        items: &[Value],
        key: &template::ExecBody,
        p: &Plan,
        scope: &mut dyn Scope,
        region: u32,
        kept: &dyn template::Kept,
        old_len: usize,
    ) -> Result<Option<template::Occurrences>, Trap> {
        let new_len = items.len();
        if new_len == 0 {
            return Ok(None);
        }
        let count = old_len.min(new_len);
        // Try a change at the back, then one at the front. Charge keys in document order.
        for (old, new) in [(0, 0), (old_len - count, new_len - count)] {
            let mut standing = items[new..new + count].iter().enumerate();
            let Some(bytes) = standing.try_fold(0usize, |sum, (i, item)| {
                Some(sum.saturating_add(kept.stands(old + i, item)?))
            }) else {
                continue;
            };
            let mut budget = Budget(0);
            if new == 0 {
                budget.charge_pc(bytes, key.return_pc())?;
            }
            let keyed = if new_len > count {
                let (start, fresh) = if new == 0 {
                    (count, &items[count..])
                } else {
                    (0, &items[..new])
                };
                let Some(rows) =
                    self.end_keys(fresh, key, p, scope, region, kept, start, &mut budget)?
                else {
                    return Ok(None);
                };
                rows
            } else {
                Vec::new()
            };
            if new != 0 {
                budget.charge_pc(bytes, key.return_pc())?;
            }
            return Ok(Some(template::Occurrences {
                len: new_len,
                keyed,
                runs: Some(vec![(old, new, count)]),
            }));
        }
        Ok(None)
    }
}

/// A key's evaluation in its item's frame, noting whether it read anything but its own
/// item and index: a key that did not is a function of them alone.
struct Own<'a> {
    frame: Item<'a>,
    beyond: core::cell::Cell<bool>,
}
impl Own<'_> {
    fn outside(&self) {
        self.beyond.set(true);
    }
}
macro_rules! forward_outside {
    ($($name:ident($($arg:ident: $ty:ty),*) -> $ret:ty;)*) => {
        $(
            fn $name(&mut self, $($arg: $ty),*) -> $ret {
                self.outside();
                self.frame.$name($($arg),*)
            }
        )*
    };
}

impl Scope for Own<'_> {
    crate::forward_reads!(frame, outside);
    forward_outside! {
        component_prop(plan: &Plan, derive: u32, pc: usize, depth: usize) -> Result<Option<Value>, Trap>;
        slot(id: SlotsId, pc: usize) -> Result<Value, Trap>;
        store(slot: SlotsId, value: Value, pc: usize) -> Result<(), Trap>;
        demand(resource: usize, demand: exact_core_eval::Demand, pc: usize) -> Result<(), Trap>;
        send(index: usize, source: exact_plan::StrId, args: Vec<Value>, pc: usize) -> Result<(), Trap>;
    }
    fn param(&self, index: u16, pc: usize) -> Result<Value, Trap> {
        self.outside();
        self.frame.param(index, pc)
    }
    fn bound(&self, depth: u16, pc: usize) -> Result<Value, Trap> {
        self.outside();
        self.frame.bound(depth, pc)
    }
    fn cut(&self, region: Option<u32>) -> Option<u16> {
        self.frame.cut(region)
    }
    fn index(&self, depth: u16, pc: usize) -> Result<Value, Trap> {
        if depth != 0 {
            self.outside();
        }
        self.frame.index(depth, pc)
    }
    fn item(&self, depth: u16, pc: usize) -> Result<Value, Trap> {
        if depth != 0 {
            self.outside();
        }
        self.frame.item(depth, pc)
    }
}

/// The same typed identity indexes a row at render time and locates it on reveal.
pub fn key_identity(raw: &Value) -> Option<String> {
    typed(0, raw).ok()
}

fn typed(pc: usize, raw: &Value) -> Result<String, Trap> {
    let mut out = String::with_capacity((raw.text_len() + 2).max(8));
    write_key(&mut out, pc, raw)?;
    Ok(out)
}

fn write_key(out: &mut String, pc: usize, raw: &Value) -> Result<(), Trap> {
    match raw {
        Value::Number(n) if !n.is_finite() => return Err(Trap::NonFiniteKey { pc }),
        Value::Number(n) => {
            out.push_str("n:");
            if (0.0..1e15).contains(n) && (*n as u64) as f64 == *n {
                template::push_u64(out, *n as u64);
            } else {
                use core::fmt::Write;
                write!(out, "{}", exact_num::Shortest(*n)).unwrap();
            }
        }
        Value::Bool(b) => out.push_str(if *b { "b:true" } else { "b:false" }),
        v if v.is_str() => {
            out.push_str("s:");
            out.push_str(v.text());
        }
        _ => {
            return Err(Trap::TypeMismatch {
                pc,
                op: Opcode::Return,
            })
        }
    }
    Ok(())
}

/// Keep the changed keys together so duplicate counts can borrow their text.
/// A kept prefix already contains the occurrence numbers for its repeated keys.
#[derive(Default)]
struct Keys {
    text: String,
    ends: Vec<usize>,
}

impl Keys {
    fn push(&mut self, pc: usize, value: &Value) -> Result<(), Trap> {
        write_key(&mut self.text, pc, value)?;
        self.ends.push(self.text.len());
        Ok(())
    }

    fn numbered<'a>(
        &'a self,
        kept: &'a dyn template::Kept,
        prefix: usize,
    ) -> impl Iterator<Item = alloc::borrow::Cow<'a, str>> {
        use alloc::borrow::Cow;
        let mut counts = BTreeMap::new();
        for i in 0..prefix {
            let id = kept.at(i);
            let (key, next) = id
                .strip_prefix('d')
                .and_then(|s| s.split_once(':'))
                .and_then(|(n, key)| Some((key, n.parse::<usize>().ok()? + 1)))
                .unwrap_or((id, 1));
            let count = counts.entry(key).or_insert(0usize);
            *count = (*count).max(next);
        }
        let mut start = 0;
        self.ends.iter().map(move |&end| {
            let key = &self.text[start..end];
            start = end;
            let n = counts.entry(key).or_default();
            let id = if *n == 0 {
                Cow::Borrowed(key)
            } else {
                Cow::Owned(format!("d{n}:{key}"))
            };
            *n += 1;
            id
        })
    }
}
pub mod mounted;
