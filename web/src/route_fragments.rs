use crate::plan::Plan;
use std::collections::{BTreeMap, BTreeSet};

// Stands in an address for text that publication cannot know.
const UNKNOWN: &str = "\u{1}";
// Stands for one encoded segment. Any parameter of a route takes it, and no literal does.
const SEGMENT: &str = "\u{2}";

pub(crate) fn fragment_link(plan: &Plan, code: exact_plan::Code) -> bool {
    can_hold(plan, code, false)
}

/// Whether an address can be one that no route matches.
pub(crate) fn unmatched_link(plan: &Plan, code: exact_plan::Code) -> bool {
    can_hold(plan, code, true)
}

fn matched(plan: &Plan, address: &str) -> bool {
    let path = address.split(['?', '#']).next().unwrap_or_default();
    let fits = |(part, text): (&str, &str)| part.starts_with(':') || part == text;
    path.starts_with("mailto:")
        || path.starts_with("tel:")
        || !path.contains(UNKNOWN)
            && (super::href(plan, path).is_ok()
                || plan.route_pattern(path).is_some()
                || path.contains(SEGMENT)
                    && plan.routes.iter().any(|route| {
                        let parts = plan.str(route.pattern).split('/');
                        parts.clone().count() == path.split('/').count()
                            && parts.zip(path.split('/')).all(fits)
                    }))
}

/// Follow an address through state and derived values, to a fragment or to a missing route.
fn can_hold(plan: &Plan, code: exact_plan::Code, missing: bool) -> bool {
    use exact_plan::{Opcode, SlotsId};
    let mut pending = vec![(None, code)];
    let mut seen = BTreeSet::new();
    let mut slots = BTreeSet::new();
    while let Some((destination, code)) = pending.pop() {
        if !seen.insert((destination, code.offset, code.len)) {
            continue;
        }
        let Some(sources) = fragment_sources(plan, code, destination, missing) else {
            return true;
        };
        if !missing && sources.raw
            || missing && sources.texts.iter().any(|text| !matched(plan, text))
        {
            return true;
        }
        for id in sources.derives {
            let Some((def, prop)) = plan.component_prop(id).filter(|_| missing) else {
                pending.push((None, plan.derives[id as usize].body));
                continue;
            };
            // Each use of a component gives the prop its own value.
            let uses = plan.component_uses.iter().filter(|site| site.def == def);
            let args = uses.filter_map(|site| site.args.iter().nth(prop as usize));
            pending.extend(args.map(|arg| (None, plan.arg(arg).expr)));
        }
        for id in sources.slots {
            if !slots.insert(id) {
                continue;
            }
            let slot = &plan.slots[id as usize];
            if plan.router == Some(SlotsId(id))
                || slot.persist
                || plan.mutations.iter().any(|m| m.slot == SlotsId(id))
            {
                return true;
            }
            pending.push((None, slot.init));
            let writes = plan.facts.href_writes.get_or_init(|| {
                let mut writes = BTreeMap::<_, Vec<_>>::new();
                for action in &plan.actions {
                    for slot in crate::active::access(plan, action.body, Opcode::StoreSlot) {
                        writes.entry(slot).or_default().push(action.body);
                    }
                }
                writes
            });
            if let Some(bodies) = writes.get(&id) {
                pending.extend(bodies.iter().map(|&body| (Some(id), body)));
            }
        }
    }
    false
}

#[derive(Clone, Default)]
struct FragmentSources {
    raw: bool,
    texts: BTreeSet<String>,
    slots: BTreeSet<u32>,
    derives: BTreeSet<u32>,
}

impl FragmentSources {
    fn text(text: &str, raw: bool) -> Self {
        Self {
            raw,
            texts: BTreeSet::from([text.into()]),
            ..Self::default()
        }
    }

    fn join(&self, end: &Self) -> Self {
        let texts = |part: &Self| {
            let mut texts = part.texts.clone();
            if texts.is_empty() || !part.slots.is_empty() || !part.derives.is_empty() {
                texts.insert(UNKNOWN.into());
            }
            texts
        };
        let (starts, ends) = (texts(self), texts(end));
        let past_the_path = ends.iter().all(|text| text.starts_with(['?', '#']));
        if starts.contains(UNKNOWN) && past_the_path {
            return self.clone();
        }
        let size = |texts: &BTreeSet<String>| texts.iter().map(String::len).sum::<usize>();
        if starts.len() * ends.len() > 64 || size(&starts) + size(&ends) > 4096 {
            return Self::text(UNKNOWN, true);
        }
        let joined = starts
            .iter()
            .flat_map(|a| ends.iter().map(move |b| format!("{a}{b}")));
        Self {
            texts: joined.collect(),
            ..Self::default()
        }
    }

    fn extend(&mut self, other: Self) {
        self.raw |= other.raw;
        self.texts.extend(other.texts);
        self.slots.extend(other.slots);
        self.derives.extend(other.derives);
    }
}

#[derive(Clone, Default)]
struct FragmentStack {
    values: Vec<FragmentSources>,
    locals: Vec<FragmentSources>,
}

impl FragmentStack {
    fn join(&mut self, incoming: Self) -> Option<()> {
        if self.values.len() != incoming.values.len() || self.locals.len() != incoming.locals.len()
        {
            return None;
        }
        for (value, other) in self
            .values
            .iter_mut()
            .chain(&mut self.locals)
            .zip(incoming.values.into_iter().chain(incoming.locals))
        {
            value.extend(other);
        }
        Some(())
    }
}

// Follow the value returned by an expression or written to the requested slot.
// A branch test selects a value without contributing any characters to it.
fn fragment_sources(
    plan: &Plan,
    code: exact_plan::Code,
    destination: Option<u32>,
    missing: bool,
) -> Option<FragmentSources> {
    use exact_plan::{Opcode as O, Stdlib as F, StrId};
    let mut output = FragmentSources::default();
    let ops = exact_plan::bytecode::instructions(plan.code(code)).map(Result::ok);
    let complete = super::forward(ops, FragmentStack::join, |current, op| {
        let id = op.args[0] as u32;
        let values = &mut current.values;
        let (arity, produces) = plan.stack_effect(op)?;
        let result = match op.op {
            O::Str => {
                let text = plan.str(StrId(id));
                Some(FragmentSources::text(text, text.contains('#')))
            }
            O::LoadSlot => Some(FragmentSources {
                slots: BTreeSet::from([id]),
                ..Default::default()
            }),
            O::LoadDerive => Some(FragmentSources {
                derives: BTreeSet::from([id]),
                ..Default::default()
            }),
            O::LoadResource
            | O::LoadParam
            | O::LoadItem
            | O::LoadBound
            | O::FailureResource
            | O::FailureMoreResource
            | O::FailureMutation
            | O::Map => Some(FragmentSources::text(UNKNOWN, true)),
            O::BindLocal => {
                current.locals.push(values.pop()?);
                return Some(());
            }
            O::DropLocal => {
                current.locals.pop()?;
                return Some(());
            }
            O::LoadLocal => Some(current.locals.get(id as usize)?.clone()),
            O::StoreSlot => {
                let value = values.pop()?;
                if destination == Some(id) {
                    output.extend(value);
                }
                return Some(());
            }
            O::Return => {
                if destination.is_none() {
                    output.extend(values.pop()?);
                }
                return Some(());
            }
            O::Call => match F::from_wire(id as u8)? {
                F::EncodeURIComponent => Some(FragmentSources::text(UNKNOWN, false)),
                F::EncodeRouteSegment => Some(FragmentSources::text(SEGMENT, false)),
                F::SearchParam | F::Fragment | F::T => Some(FragmentSources::text(UNKNOWN, true)),
                _ => missing.then(|| FragmentSources::text(UNKNOWN, true)),
            },
            O::Concat if missing => {
                let [start, end] = values.last_chunk::<2>()?;
                Some(start.join(end))
            }
            // The result can carry characters from any of its operands.
            O::Field
            | O::Some
            | O::Unwrap
            | O::Filter
            | O::Concat
            | O::Record
            | O::List
            | O::NativeProps => None,
            _ => Some(FragmentSources::default()),
        };
        let first = values.len().checked_sub(arity)?;
        if !produces {
            values.truncate(first);
        } else if let Some(result) = result {
            values.truncate(first);
            values.push(result);
        } else if arity != 1 {
            let mut result = FragmentSources::default();
            for value in values.drain(first..) {
                result.extend(value);
            }
            values.push(result);
        }
        Some(())
    })?;
    complete.then_some(output)
}
