//! The paint order of a projected tree and the inputs that can change it (LLP 1172.023.000 R15).
use crate::{PaintOrder, Side, Tables};
use exact_schema::paint_order::{contribution, decide, rank, Child, Own, Potentials};
use std::collections::BTreeMap;

#[derive(Default)]
pub struct Stacking(Vec<(Own, Potentials)>);

/// The row's contribution to its parent's stacking and whether its children are items.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Inputs(pub Own, pub bool);

impl Inputs {
    pub fn has_effect(self) -> bool {
        self.0 != Own::default()
    }

    pub fn own_eq(self, other: Self) -> bool {
        self.0 == other.0
    }
}

impl Stacking {
    pub fn with_capacity(cap: usize) -> Self {
        Self(Vec::with_capacity(cap))
    }

    pub fn visit(&mut self, inputs: Inputs) {
        self.0.push((inputs.0, Potentials::default()));
    }

    /// Install the sparse ranks and return the number of child comparisons.
    pub fn publish(mut self, tables: &mut Tables) -> u64 {
        let mut comparisons = 0;
        let rows = PaintOrder::of_mut(&mut tables.sides);
        rows.clear();
        debug_assert_eq!(self.0.len(), tables.items.len());
        // In reverse preorder, each finished subtree leaves one record at the
        // front of the processed suffix. The next parent's children are contiguous
        // in sibling order, even when their host numbers are sparse or reused.
        let mut first = self.0.len();
        for (index, item) in tables.items.iter().enumerate().rev() {
            if item.children.is_empty() {
                first -= 1;
                self.0[first] = self.0[index];
                continue;
            }
            let end = first + item.children.len();
            let children = &self.0[first..end];
            let mut pot = Potentials::default();
            for ((&node, &(own, potentials)), isolated) in
                item.children.iter().zip(children).zip(decide(children))
            {
                let rank = rank(&own, isolated);
                if rank != 0 || isolated || own.policy {
                    let row = PaintOrder::new(node, rank, isolated.into(), own.policy.into());
                    rows.insert(row.key(), (row, String::new()));
                }
                let exports = contribution(&Child { own, isolated, potentials });
                pot.z |= exports.z;
                pot.level0 |= exports.level0;
            }
            first = end - 1;
            self.0[first] = (self.0[index].0, pot);
            comparisons += 2 * item.children.len() as u64;
        }
        comparisons
    }
}

/// Count retained inputs written or copied in development builds.
#[cfg(debug_assertions)]
pub type Written = std::rc::Rc<std::cell::Cell<u64>>;
#[cfg(not(debug_assertions))]
pub type Written = ();

/// The stacking inputs a projection retains for rows whose declarations can change them.
/// Each entry inserted, and each entry a clone of the map copies, is counted as written.
#[derive(PartialEq)]
pub struct Retained<K> {
    inputs: BTreeMap<K, Inputs>,
    written: Written,
}

impl<K: Ord> Retained<K> {
    pub fn new(written: &Written) -> Self {
        Self { inputs: BTreeMap::new(), written: written.clone() }
    }

    pub fn insert(&mut self, id: K, inputs: Inputs) {
        self.count(1);
        self.inputs.insert(id, inputs);
    }

    pub fn remove(&mut self, id: &K) {
        self.inputs.remove(id);
    }

    pub fn get(&self, id: &K) -> Option<&Inputs> {
        self.inputs.get(id)
    }

    pub fn len(&self) -> usize {
        self.inputs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.inputs.is_empty()
    }

    #[cfg_attr(not(debug_assertions), allow(unused_variables))]
    fn count(&self, entries: u64) {
        #[cfg(debug_assertions)]
        self.written.set(self.written.get() + entries);
    }
}

impl<K: Ord + Clone> Clone for Retained<K> {
    fn clone(&self) -> Self {
        self.count(self.inputs.len() as u64);
        Self { inputs: self.inputs.clone(), written: self.written.clone() }
    }
}
