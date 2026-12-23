//! The clone-and-validate apply used as the equivalence and measurement reference.
use super::*;
use crate::sides::ApplyClone;

impl Snapshot {
    /// Apply a revision entirely or not at all: a change whose base is the held revision, or
    /// a whole snapshot newer than it.
    pub(super) fn apply_reference<const COUNT: bool, const SKIP_EMPTY: bool>(
        &mut self,
        r: &Revision,
    ) -> Refusal {
        let (h, held, whole) = (&r.header, &self.header, r.header.whole != 0);
        if h.schema != SCHEMA {
            return Err(format!("schema {} is not {SCHEMA}; rebuild the host's readers", h.schema));
        }
        if held.revision == 0 && !whole {
            return Err("a change before any whole snapshot; publish whole first".into());
        }
        if held.revision != 0 && (h.session, h.generation) != (held.session, held.generation) {
            return Err("another session or generation's revision; restart this consumer".into());
        }
        if !(whole || h.base == held.revision) || h.revision <= held.revision {
            let (n, b, at) = (h.revision, h.base, held.revision);
            return Err(format!("revision {n} on base {b} does not follow the held {at}; publish against the last acknowledged"));
        }
        if whole && !r.removals.is_empty() {
            return Err("a whole snapshot removes nothing; send removals in a change".into());
        }
        if let Some(x) = r.removals.iter().find(|x| Table::of(x.table).is_none()) {
            return Err(format!("removes {} from table {}, which the scene does not name; rebuild the host's readers", x.key, x.table));
        }
        let empty_delta = !whole
            && h.roots as usize == self.roots.len()
            && r.children == self.roots
            && r.size() == size_of::<Header>() + size_of_val(r.children.as_slice());
        if SKIP_EMPTY && empty_delta {
            self.header = *h;
            return Ok(());
        }
        let (roots, items, mut rows) = decode(r)?;
        rows.track_work(&self.work);
        let gone = self.removed(&r.removals)?;
        self.generations(&items, &gone, whole)?;
        let empty = Snapshot::default();
        let base = if whole { &empty } else { &*self };
        let parents = base.reference_tree(&roots, &items, &gone)?;
        let ids: Ids = items.iter().map(|i| i.node.node).collect();
        let after =
            |n: u32| ids.contains(&n) || (base.items.contains_key(&n) && !gone.contains(&n));
        let (mut held, removals, gone, rows, after) = (
            if COUNT { base.sides.clone() } else { base.sides.clone_rows() },
            &r.removals,
            &gone,
            &rows,
            &after,
        );
        let mut apply =
            ApplyClone::<COUNT> { held: &mut held, rows, removals, gone, after, result: Ok(()) };
        each_side(&mut apply);
        apply.result?;
        let unbound = |(e, _): &&(Entry, String)| {
            if COUNT {
                self.work.count(|work| work.entry_reads += 1);
            }
            [e.node, e.outlet].iter().any(|&n| n != 0 && !after(n))
        };
        if let Some((e, _)) = held.entries.values().find(unbound) {
            return Err(format!("entry {} names a node with no record; publish it", e.visit));
        }
        if whole {
            *self = Snapshot { work: self.work.clone(), ..Snapshot::default() };
        }
        for g in gone {
            self.remove_item(g);
            self.parents.remove(g);
        }
        for item in items {
            self.put_item(item);
        }
        self.parents.extend(parents);
        roots.iter().for_each(|r| _ = self.parents.remove(r));
        (self.roots, self.sides, self.header) = (roots, held, *h);
        self.sides.track_work(&self.work);
        self.modals.clear();
        self.collect_coverage::<COUNT>(self.authored_inert != 0);
        Ok(())
    }

    /// Whether these records leave one tree once applied: every node that exists is listed
    /// exactly once, by a parent or as a root, and reaches a root. Only the nodes whose
    /// listing can change are visited. Each listed node's new parent, if so.
    fn reference_tree(
        &self,
        roots: &[u32],
        items: &[Item],
        gone: &Ids,
    ) -> Refused<BTreeMap<u32, u32>> {
        let mut upserts = BTreeMap::new();
        if let Some(i) = items.iter().find(|i| upserts.insert(i.node.node, *i).is_some()) {
            return Err(format!("node {} has two records in one revision", i.node.node));
        }
        let after =
            |n| upserts.contains_key(&n) || (self.items.contains_key(&n) && !gone.contains(&n));
        let mut listed: BTreeMap<u32, Vec<Option<u32>>> = BTreeMap::new();
        for (&p, i) in &upserts {
            i.children.iter().for_each(|&c| listed.entry(c).or_default().push(Some(p)));
        }
        roots.iter().for_each(|&r| listed.entry(r).or_default().push(None));
        let held = |n: &u32| self.items.get(n).map(|i| i.children.clone()).unwrap_or_default();
        let changed = upserts.keys().chain(gone);
        let touched: Ids = (changed.clone().flat_map(held).chain(changed.copied()))
            .chain(self.roots.iter().chain(listed.keys()).copied())
            .collect();
        let mut parents = BTreeMap::new();
        for &c in &touched {
            let mut by = listed.remove(&c).unwrap_or_default();
            let unchanged = |p: &&u32| !upserts.contains_key(p) && !gone.contains(p);
            by.extend(self.parents.get(&c).filter(unchanged).map(|&p| Some(p)));
            let held =
                self.items.contains_key(&c) && !gone.contains(&c) && !upserts.contains_key(&c);
            let fix = match (after(c), by.as_slice()) {
                (true, [p]) if held && self.parents.get(&c) != p.as_ref() => {
                    "moved to another parent without its record; publish every moved node"
                }
                (true, [Some(p)]) => {
                    parents.insert(c, *p);
                    continue;
                }
                (true, [None]) | (false, []) => continue,
                (true, []) => "has no parent and is not a root; publish every moved node",
                (true, _) => "is listed more than once; publish its old parent and list it once",
                (false, _) => "is listed but has no record; publish it or its parent",
            };
            return Err(format!("node {c} {fix}"));
        }
        let parent = |n| if touched.contains(&n) { parents.get(&n) } else { self.parents.get(&n) };
        for &c in touched.iter().filter(|&&c| after(c)) {
            let (mut at, mut steps) = (c, 0);
            while let Some(&p) = parent(at) {
                (at, steps) = (p, steps + 1);
                if steps > self.items.len() + upserts.len() {
                    return Err(format!("node {c} is its own ancestor; publish one tree"));
                }
            }
        }
        Ok(parents)
    }
}

#[test]
fn another_tabs_modal_leaves_the_selected_stack_in_reach_of_both_passes() {
    let sheet = Entry::new(1, 2, 1, 0, Presentation::Sheet as u32, 1, 1, 0);
    let mut shown = Entry::new(2, 3, 1, 1, Presentation::Push as u32, 2, 0, 0);
    shown.presented_stack = 1;
    let mut scene = Snapshot::default();
    for entry in [sheet, shown] {
        scene.sides.entries.insert(entry.visit, (entry, String::new()));
    }
    for pass in [Snapshot::cover, Snapshot::cover_reference] {
        pass(&mut scene);
        assert!(scene.covered.contains(&2) && !scene.covered.contains(&3));
    }
}
