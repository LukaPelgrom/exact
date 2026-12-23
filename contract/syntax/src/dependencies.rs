//! Free value dependencies shared by state initializers and derives.

use crate::{Binding, Component, Expr, Span};
use std::collections::HashMap;

/// Find the first free value or call accepted by its predicate. A `let`,
/// `match` or arrow parameter hides a name only inside its body.
pub fn first_free(
    e: &Expr,
    calls: &dyn Fn(&str, Span) -> bool,
    hit: &mut dyn FnMut(&str) -> bool,
) -> Option<(String, Span)> {
    fn walk<'a>(
        e: &'a Expr,
        calls: &dyn Fn(&str, Span) -> bool,
        hit: &mut dyn FnMut(&str) -> bool,
        bound: &mut Vec<&'a str>,
    ) -> Option<(String, Span)> {
        match e {
            Expr::Ident(name, span) => {
                return (!bound.contains(&name.as_str()) && hit(name))
                    .then(|| (name.clone(), *span));
            }
            Expr::Call(name, _, span) if !bound.contains(&name.as_str()) && calls(name, *span) => {
                return Some((name.clone(), *span));
            }
            _ => {}
        }
        e.scoped_operands().find_map(|(x, binds)| {
            let depth = bound.len();
            bound.extend(binds.iter());
            let found = walk(x, calls, hit, bound);
            bound.truncate(depth);
            found
        })
    }
    walk(e, calls, hit, &mut Vec::new())
}

/// Free reads and depth-first completion order for a set of bindings.
pub struct BindingDependencies {
    /// Indices of the bindings read by each expression, excluding call heads.
    pub reads: Vec<Vec<usize>>,
    /// The order in which the checker infers derives.
    pub order: Vec<usize>,
}

impl BindingDependencies {
    /// Resolve dependencies between declarations in the same component.
    pub fn new(bindings: &[Binding]) -> Self {
        let index: HashMap<_, _> = bindings
            .iter()
            .enumerate()
            .map(|(i, b)| (b.name.as_str(), i))
            .collect();
        Self::resolve(bindings, &index)
    }

    fn resolve(bindings: &[Binding], index: &HashMap<&str, usize>) -> Self {
        let reads: Vec<Vec<usize>> = bindings
            .iter()
            .map(|b| {
                let mut out = Vec::new();
                first_free(&b.expr, &|_, _| false, &mut |name| {
                    if let Some(&i) = index.get(name) {
                        out.push(i);
                    }
                    false
                });
                out
            })
            .collect();
        let mut seen = vec![false; bindings.len()];
        let mut order = Vec::with_capacity(bindings.len());
        for i in 0..bindings.len() {
            visit(i, &reads, &mut seen, &mut order);
        }
        Self { reads, order }
    }

    /// Mark members of cycles, leaving their readers unmarked.
    pub fn cyclic(&self) -> Vec<bool> {
        let mut cyclic = vec![false; self.reads.len()];
        self.groups(|group| {
            if group.len() > 1 || self.reads[group[0]].contains(&group[0]) {
                for &i in group.iter() {
                    cyclic[i] = true;
                }
            }
        });
        cyclic
    }

    /// Reverse traversal visits strongly connected groups, readers first.
    fn groups(&self, mut emit: impl FnMut(&mut [usize])) {
        let n = self.reads.len();
        let mut reverse = vec![Vec::new(); n];
        for (i, deps) in self.reads.iter().enumerate() {
            for &d in deps {
                reverse[d].push(i);
            }
        }
        let mut seen = vec![false; n];
        let mut group = Vec::new();
        for &i in self.order.iter().rev() {
            if !seen[i] {
                group.clear();
                visit(i, &reverse, &mut seen, &mut group);
                emit(&mut group);
            }
        }
    }
}

fn visit(start: usize, reads: &[Vec<usize>], seen: &mut [bool], order: &mut Vec<usize>) {
    if std::mem::replace(&mut seen[start], true) {
        return;
    }
    let mut stack = vec![(start, 0usize)];
    while let Some((node, next)) = stack.last_mut() {
        if let Some(&dep) = reads[*node].get(*next) {
            *next += 1;
            if !std::mem::replace(&mut seen[dep], true) {
                stack.push((dep, 0));
            }
        } else {
            let node = *node;
            stack.pop();
            order.push(node);
        }
    }
}

/// Place each state after its inputs. Only members of the same cycle
/// retain forward reads for the type checker to diagnose.
pub(crate) fn order_states(c: &mut Component) {
    if c.states.len() < 2 {
        return;
    }
    // Look for a forward read before building the graph. The first
    // declaration of a duplicate must stay first for its diagnostic.
    let mut index = HashMap::with_capacity(c.states.len());
    let mut forward = false;
    for (i, state) in c.states.iter().enumerate().rev() {
        if !forward && !index.is_empty() {
            let mut later = |name: &str| index.contains_key(name);
            forward = first_free(&state.expr, &|_, _| false, &mut later).is_some();
        }
        index.insert(state.name.as_str(), i);
    }
    if !forward {
        return;
    }

    let graph = BindingDependencies::resolve(&c.states, &index);
    let mut order = Vec::with_capacity(c.states.len());
    graph.groups(|group| {
        group.sort_unstable();
        order.extend(group.iter().rev().copied());
    });
    order.reverse();
    let mut states: Vec<_> = std::mem::take(&mut c.states)
        .into_iter()
        .map(Some)
        .collect();
    c.states = order
        .into_iter()
        .map(|i| states[i].take().unwrap())
        .collect();
}
