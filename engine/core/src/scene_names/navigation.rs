//! Route-local identifier lookup for hosts that draw navigation chrome.
use super::HostRow;
use crate::scene_delta::{Properties, StringProperty};
use crate::CoreFault;
use alloc::{collections::BTreeMap, string::String, vec::Vec};

#[derive(Clone)]
struct Node {
    facts: u32,
    children: Vec<u32>,
    name: Option<String>,
    start: usize,
    end: usize,
}

#[derive(Clone)]
pub struct ChromeRoute {
    pub node: u32,
    pub key: Option<u64>,
    pub back: Option<String>,
    pub mode: u32,
    pub scroll: u32,
}

#[derive(Default, Clone)]
pub struct Navigation {
    nodes: BTreeMap<u32, Node>,
    order: Vec<u32>,
    names: BTreeMap<String, Vec<(usize, u32, bool)>>,
    parents: BTreeMap<u32, u32>,
    named_nodes: BTreeMap<String, BTreeMap<u32, bool>>,
    routes: Vec<(ChromeRoute, Option<String>)>,
}
impl Navigation {
    fn route(host: &HostRow) -> Result<Option<(ChromeRoute, Option<String>)>, CoreFault> {
        let props = &host.row.properties;
        let key = props.with_string(StringProperty::NavigationKey, |s| s.parse().ok());
        let mode = props
            .with_string(StringProperty::NavigationBar, Properties::navigation_mode)
            .transpose()?;
        let scroll = props.owned(StringProperty::NavigationScroll)?;
        if key.is_none() && mode.is_none() && scroll.is_none() {
            return Ok(None);
        }
        let route = ChromeRoute {
            node: host.node,
            key: key.flatten(),
            back: props.owned(StringProperty::NavigationBack)?,
            mode: mode.unwrap_or(0),
            scroll: 0,
        };
        Ok(Some((route, scroll)))
    }

    fn insert_node(
        &mut self,
        host: &HostRow,
        facts: u32,
        scrolls: bool,
        name: Option<String>,
        rank: Option<usize>,
    ) {
        let id = host.node;
        if let Some(name) = &name {
            if let Some(start) = rank {
                let row = (start, id, scrolls);
                if let Some(entries) = self.names.get_mut(name) {
                    entries.push(row);
                } else {
                    self.names.insert(name.clone(), alloc::vec![row]);
                }
            }
            if let Some(entries) = self.named_nodes.get_mut(name) {
                entries.insert(id, scrolls);
            } else {
                self.named_nodes
                    .insert(name.clone(), BTreeMap::from([(id, scrolls)]));
            }
        }
        for &child in &host.children {
            self.parents.insert(child, id);
        }
        let node = Node {
            facts,
            children: host.children.clone(),
            name,
            start: rank.unwrap_or(0),
            end: rank.map_or(0, |index| index + 1),
        };
        self.nodes.insert(id, node);
    }

    /// Add one row from the mounted reader in preorder.
    pub fn visit(&mut self, host: &HostRow, facts: u32, scrolls: bool) -> Result<(), CoreFault> {
        let name = host.row.properties.owned(StringProperty::Id)?;
        if self.nodes.contains_key(&host.node) {
            return Err(CoreFault::StaleBase);
        }
        if let Some(route) = Self::route(host)? {
            self.routes.push(route);
        }
        let start = self.order.len();
        self.order.push(host.node);
        self.insert_node(host, facts, scrolls, name, Some(start));
        Ok(())
    }

    /// Forget a removed node from the incremental navigation tree.
    pub fn remove(&mut self, node: u32) {
        if let Some(old) = self.nodes.remove(&node) {
            if let Some(id) = &old.name {
                if let Some(entries) = self.named_nodes.get_mut(id) {
                    entries.remove(&node);
                    if entries.is_empty() {
                        self.named_nodes.remove(id);
                    }
                }
            }
            for child in old.children {
                if self.parents.get(&child) == Some(&node) {
                    self.parents.remove(&child);
                }
            }
        }
        self.parents.remove(&node);
        self.routes.retain(|(r, _)| r.node != node);
    }

    /// Insert or replace one node in the incremental navigation tree without walking the scene.
    pub fn upsert(&mut self, host: &HostRow, facts: u32, scrolls: bool) -> Result<(), CoreFault> {
        let name = host.row.properties.owned(StringProperty::Id)?;
        let route = Self::route(host)?;
        let existing_parent = self.parents.get(&host.node).copied();
        self.remove(host.node);
        if let Some(parent) = existing_parent {
            self.parents.insert(host.node, parent);
        }
        if let Some(route) = route {
            self.routes.push(route);
        }
        self.insert_node(host, facts, scrolls, name, None);
        Ok(())
    }

    fn is_descendant(&self, ancestor: u32, mut node: u32) -> bool {
        if node == ancestor {
            return true;
        }
        let mut steps = 0;
        while let Some(&parent) = self.parents.get(&node) {
            if parent == ancestor {
                return true;
            }
            node = parent;
            steps += 1;
            if steps > self.nodes.len() {
                break;
            }
        }
        false
    }

    /// Resolve every route's `navigationScroll` target against `named_nodes` and `parents`
    /// without walking untouched subtrees.
    pub fn resolve_incremental(&mut self) -> Result<(), String> {
        // Resolve every target before changing any route. Most stacks fit inline.
        let mut inline = [0u32; 16];
        let mut overflow;
        let resolved = if self.routes.len() <= inline.len() {
            &mut inline[..self.routes.len()]
        } else {
            overflow = alloc::vec![0; self.routes.len()];
            &mut overflow[..]
        };
        for ((route, selector), scroll_id) in self.routes.iter().zip(resolved.iter_mut()) {
            if let Some(name) = selector {
                if let Some(ids) = self.named_nodes.get(name) {
                    let mut found = ids
                        .iter()
                        .filter(|(&id, _)| self.is_descendant(route.node, id));
                    if let Some((&id, &scrolls)) = found.next() {
                        if found.next().is_some() {
                            return Err(alloc::format!("navigationScroll `{name}` names multiple nodes in its route; give exactly one scroll node that id"));
                        }
                        if !scrolls {
                            return Err(alloc::format!(
                                "navigationScroll `{name}` is not a scroll node; name a scroll"
                            ));
                        }
                        *scroll_id = id;
                    }
                }
            }
        }
        for ((route, _), &scroll_id) in self.routes.iter_mut().zip(resolved.iter()) {
            route.scroll = scroll_id;
        }
        Ok(())
    }

    /// Preorder makes descendants one interval. A lookup visits at most two
    /// matches after the binary search, even when other routes reuse the name.
    pub fn resolve(self) -> Result<Self, String> {
        self.resolve_by(|| {}, |ids, rank| lower_bound(ids, rank, || {}))
    }
    fn resolve_by(
        mut self,
        mut visit_row: impl FnMut(),
        mut start_at: impl FnMut(&[(usize, u32, bool)], usize) -> usize,
    ) -> Result<Self, String> {
        for id in self.order.iter().rev() {
            visit_row();
            if let Some(last) = self.nodes[id].children.last() {
                let child = self
                    .nodes
                    .get(last)
                    .filter(|n| n.start > self.nodes[id].start)
                    .ok_or("navigation tree expects descendants after their parent")?;
                let end = child.end;
                self.nodes.get_mut(id).unwrap().end = end;
            }
        }
        for (route, selector) in &mut self.routes {
            let Some(name) = selector else { continue };
            let Some(ids) = self.names.get(name) else {
                continue;
            };
            let node = &self.nodes[&route.node];
            let at = start_at(ids, node.start);
            let mut found = ids[at..].iter().take_while(|(rank, _, _)| *rank < node.end);
            if let Some((_, id, scrolls)) = found.next() {
                if found.next().is_some() {
                    return Err(alloc::format!("navigationScroll `{name}` names multiple nodes in its route; give exactly one scroll node that id"));
                }
                if !scrolls {
                    return Err(alloc::format!(
                        "navigationScroll `{name}` is not a scroll node; name a scroll"
                    ));
                }
                route.scroll = *id;
            }
        }
        Ok(self)
    }
    pub fn routes(&self) -> impl Iterator<Item = &ChromeRoute> {
        self.routes.iter().map(|(r, _)| r)
    }
    pub fn children(&self, id: u32) -> &[u32] {
        &self.nodes[&id].children
    }
    pub fn facts(&self, id: u32, back: Option<&str>, back_bit: u32) -> u32 {
        let node = &self.nodes[&id];
        node.facts
            | if back.is_some() && back == node.name.as_deref() {
                back_bit
            } else {
                0
            }
    }
}

fn lower_bound(ids: &[(usize, u32, bool)], rank: usize, mut visit: impl FnMut()) -> usize {
    ids.partition_point(|&(at, _, _)| {
        visit();
        at < rank
    })
}
#[cfg(test)]
mod tests;
