//! Lock changes select the reverse dependency closure in both resolutions.
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet, HashMap};

#[derive(Deserialize)]
struct Lock {
    version: u32,
    package: Vec<Entry>,
}
#[derive(Deserialize)]
struct Entry {
    name: String,
    version: String,
    source: Option<String>,
    #[serde(default)]
    dependencies: Vec<String>,
}
#[derive(Default)]
pub(crate) struct Graph {
    roots: BTreeMap<String, Vec<usize>>,
    edges: Vec<Vec<usize>>,
    rows: Vec<String>,
}

pub(crate) fn graph(text: &str) -> Option<Graph> {
    let lock = toml::from_str::<Lock>(text).ok().filter(|lock| matches!(lock.version, 3 | 4))?;
    let mut rows = BTreeMap::new();
    for row in lock.package {
        let key = match &row.source {
            Some(s) => format!("{} {} ({s})", row.name, row.version),
            None => format!("{} {}", row.name, row.version),
        };
        if rows.insert(key, row).is_some() {
            return None;
        }
    }
    // Sorted indices preserve the receipt order for both packages and dependencies.
    let keys: Vec<_> = rows.keys().map(String::as_str).collect();
    // A lock reference may stop at any space, provided it identifies one row.
    let mut references = HashMap::with_capacity(keys.len() * 2);
    for (index, &key) in keys.iter().enumerate() {
        for end in key.match_indices(' ').map(|(end, _)| end).chain([key.len()]) {
            references.entry(&key[..end]).and_modify(|slot| *slot = None).or_insert(Some(index));
        }
    }
    let mut graph = Graph::default();
    for (index, (key, row)) in rows.iter().enumerate() {
        graph.roots.entry(row.name.clone()).or_default().push(index);
        let mut edges = BTreeSet::new();
        for name in &row.dependencies {
            edges.insert(references.get(name.as_str()).copied().flatten()?);
        }
        let dependencies: BTreeSet<_> = edges.iter().map(|&i| keys[i]).collect();
        graph.rows.push(format!("{:?}", (key, dependencies)));
        graph.edges.push(edges.into_iter().collect());
    }
    Some(graph)
}

pub(crate) fn projection(text: &str, names: &BTreeSet<&str>) -> Option<String> {
    project(&graph(text)?, names)
}

pub(crate) fn project(graph: &Graph, names: &BTreeSet<&str>) -> Option<String> {
    let (mut selected, mut pending, mut bytes) = (vec![false; graph.rows.len()], Vec::new(), 2);
    for roots in names.iter().filter_map(|name| graph.roots.get(*name)) {
        pending.extend_from_slice(roots);
    }
    while let Some(index) = pending.pop() {
        if !std::mem::replace(&mut selected[index], true) {
            bytes += graph.rows[index].len() + 2;
            pending.extend_from_slice(&graph.edges[index]);
        }
    }
    let mut out = String::with_capacity(bytes);
    out.push('[');
    for row in selected.into_iter().zip(&graph.rows).filter_map(|(ok, r)| ok.then_some(r.as_str()))
    {
        if out.len() > 1 {
            out.push_str(", ");
        }
        out.push_str(row);
    }
    out.push(']');
    Some(out)
}
