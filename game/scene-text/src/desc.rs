//! The authoring description as the checker reads it (LLP 1183.004 K14): decoded
//! once, its digest checked, and its types found by the names a scene writes.

use crate::near::{nearest, some_of, Near};
use crate::{Fault, Seed, Seeds, TYPE_PATH, TYPE_SEGMENTS, VALUE_NESTING, WORD};
use exact_game_core::authoring::{Column, Description, Member, Node, Role, Sort, FORMAT};
use exact_game_core::data::{decode, Hasher};
use std::borrow::Borrow;
use std::collections::HashMap;
use std::hash::Hash;
use std::rc::Rc;

/// A description read and checked: its value, its digest, and the indexes a
/// lookup reads, built once here so that no lookup scans the description.
pub struct Desc {
    pub description: Description,
    pub digest: u64,
    /// Each component's column, by its Rust name.
    components: HashMap<String, Vec<u32>>,
    /// The types listed as parameter records and as row types, each Rust path
    /// once, and their indexes.
    listed: [Listed; 3],
}

/// The types listed in one role: each one's Rust name, path and node; and each
/// found by its name, by any `::`-joined ending of its path, and by its path.
#[derive(Default)]
struct Listed {
    types: Vec<(String, Rc<str>, u32)>,
    by_short: HashMap<String, Vec<u32>>,
    by_ending: HashMap<Ending, Vec<u32>>,
    by_path: HashMap<Rc<str>, u32>,
}

/// An ending of a listed path: the path, shared, and where the ending starts in
/// it. It hashes and compares as the text it ends with, so a written name finds
/// it, and no ending's text is copied.
struct Ending(Rc<str>, usize);

impl Borrow<str> for Ending {
    fn borrow(&self) -> &str {
        &self.0[self.1..]
    }
}

impl Hash for Ending {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        <Self as Borrow<str>>::borrow(self).hash(state);
    }
}

impl PartialEq for Ending {
    fn eq(&self, other: &Self) -> bool {
        self.0[self.1..] == other.0[other.1..]
    }
}

impl Eq for Ending {}

impl Listed {
    /// Indexes a listed type; `read` counts the bytes of its path the index
    /// reads, each ending once, or under the seed copies.
    fn add(&mut self, short: &str, path: &str, node: u32, read: &mut u64, seeds: Seeds) {
        if self.by_path.contains_key(path) {
            return;
        }
        let at = self.types.len() as u32;
        let path: Rc<str> = path.into();
        self.types.push((short.into(), path.clone(), node));
        self.by_path.insert(path.clone(), at);
        self.by_short.entry(short.into()).or_default().push(at);
        let mut from = 0;
        while let Some(next) = path[from..].find("::") {
            *read += (path.len() - from) as u64;
            let ending = match seeds.has(Seed::EndingsCopied) {
                true => Ending(path[from..].into(), 0),
                false => Ending(path.clone(), from),
            };
            self.by_ending.entry(ending).or_default().push(at);
            from += next + 2;
        }
    }
}

fn schema(message: &str) -> Fault {
    let fix = "export the description again with the game's build (`exact_game_core::authoring`)";
    let fault = Fault::new("K-schema", message.into(), fix.into());
    fault.expected(format!(
        "a description of format {FORMAT}, with a tick rate"
    ))
}

/// Whether every node a description names is one written before the node that
/// names it, and each variant a record: so the nodes hold no cycle, and a lookup
/// indexes them without a check. The export writes a child before its parent.
fn well_formed(d: &Description) -> bool {
    let n = d.nodes.len() as u32;
    let columns = d.columns.iter().all(|c| c.node.is_none_or(|i| i < n));
    let tools = d.tools.iter().all(|t| t.node < n);
    let record = |i: u32| matches!(d.nodes.get(i as usize), Some(Node::Record(..)));
    let nodes = (0..).zip(&d.nodes).all(|(at, node): (u32, _)| match node {
        Node::Hint { node, .. } => {
            *node < at && !matches!(d.nodes[*node as usize], Node::Hint { .. })
        }
        Node::Leaf(k) => *k <= 10,
        Node::Str(_) => true,
        Node::Seq { item, .. } | Node::Array { item, .. } | Node::Option(item) => *item < at,
        Node::Record(_, names, _, members) => {
            names.len() == 2 && members.iter().all(|m| m.node < at)
        }
        Node::Enum(_, names, variants) => {
            names.len() == 2 && variants.iter().all(|v| v.node < at && record(v.node))
        }
    });
    let lists = d.columns.iter().all(|c| (c.list as usize) < d.lists.len());
    columns && tools && nodes && lists
}

/// Whether every name the description holds is at most [`WORD`] bytes, and
/// whether every path is at most [`TYPE_PATH`]: what a scene can write, so what
/// a refusal copies of either is bounded.
fn names_within(d: &Description) -> [bool; 2] {
    let name = |s: &String| s.len() <= WORD;
    let path = |s: &String| s.len() <= TYPE_PATH;
    let nodes = d.nodes.iter().all(|node| match node {
        Node::Record(_, names, _, members) | Node::Enum(_, names, members) => {
            names.iter().all(name) && members.iter().all(|m| name(&m.name) && name(&m.unit))
        }
        _ => true,
    });
    let columns = d.columns.iter().all(|c| name(&c.short));
    let paths = d.lists.iter().all(|l| path(&l.path)) && d.tools.iter().all(|t| path(&t.path));
    [nodes && columns, paths]
}

/// The deepest node's nesting, in the brackets a value of it is written in: a
/// record, a variant's payload, an option, a sequence and an array each one.
fn deepest(d: &Description) -> u32 {
    let mut depth: Vec<u32> = Vec::with_capacity(d.nodes.len());
    for node in &d.nodes {
        let below = |i: &u32| depth[*i as usize];
        let here = match node {
            Node::Hint { node, .. } => below(node),
            Node::Leaf(_) | Node::Str(_) => 0,
            Node::Seq { item, .. } | Node::Array { item, .. } | Node::Option(item) => {
                1 + below(item)
            }
            Node::Record(_, _, _, members) => {
                1 + members.iter().map(|m| below(&m.node)).max().unwrap_or(0)
            }
            Node::Enum(_, _, variants) => {
                variants.iter().map(|v| below(&v.node)).max().unwrap_or(0)
            }
        };
        depth.push(here);
    }
    depth.into_iter().max().unwrap_or(0)
}

impl Desc {
    /// Reads what [`Description::export`] wrote, refusing a damaged one, one of
    /// another format, one with no tick rate, and one with a shape nested past
    /// [`VALUE_NESTING`], which no value could be written in (`K-schema`).
    pub fn read(bytes: &[u8]) -> Result<Desc, Fault> {
        Desc::reading(bytes, Seeds::default(), &mut 0)
    }

    /// [`Desc::read`], and the bytes of listed paths its index read.
    #[doc(hidden)]
    pub fn read_counted(bytes: &[u8]) -> (Result<Desc, Fault>, u64) {
        let mut read = 0;
        (Desc::reading(bytes, Seeds::default(), &mut read), read)
    }

    /// [`Desc::read_counted`] with a seeded failure.
    #[cfg(debug_assertions)]
    #[doc(hidden)]
    pub fn read_seeded(bytes: &[u8], seed: Seed) -> (Result<Desc, Fault>, u64) {
        let mut read = 0;
        (Desc::reading(bytes, Seeds(Some(seed)), &mut read), read)
    }

    fn reading(bytes: &[u8], seeds: Seeds, read: &mut u64) -> Result<Desc, Fault> {
        let Some(split) = bytes.len().checked_sub(8) else {
            return Err(schema("this is not an authoring description"));
        };
        let (body, tail) = bytes.split_at(split);
        let mut eight = [0; 8];
        eight.copy_from_slice(tail);
        let digest = u64::from_le_bytes(eight);
        let mut h = Hasher::new();
        h.bytes(body);
        if h.finish() != digest {
            return Err(schema(
                "the description's digest is not the hash of its bytes",
            ));
        }
        let description: Description =
            decode(body).map_err(|e| schema(&format!("the description does not decode ({e})")))?;
        if description.format != FORMAT {
            let found = description.format;
            return Err(schema(&format!(
                "the description is of format {found}; this checker reads format {FORMAT}"
            )));
        }
        if description.hz == 0 {
            return Err(schema("the description has no tick rate"));
        }
        if !well_formed(&description) {
            return Err(schema(
                "the description names a node it does not hold before it, or a variant that is not a record",
            ));
        }
        let depth = deepest(&description);
        if depth > VALUE_NESTING {
            return Err(schema(&format!(
                "a shape in the description nests {depth} deep; a value nests at most {VALUE_NESTING}, the ceiling of a value's nesting"
            )));
        }
        let mut components: HashMap<String, Vec<u32>> = HashMap::new();
        for (c, i) in description.columns.iter().zip(0..) {
            if !matches!(c.sort, Sort::Resource | Sort::Content) {
                components.entry(c.short.clone()).or_default().push(i);
            }
        }
        let mut listed = [Listed::default(), Listed::default(), Listed::default()];
        for t in &description.tools {
            let Some(role) = [Role::Params, Role::Row, Role::Look]
                .iter()
                .position(|r| *r == t.role)
            else {
                continue;
            };
            let past = t.path.match_indices("::").nth(TYPE_SEGMENTS as usize - 1);
            *read += past.map_or(t.path.len(), |(at, _)| at + 2) as u64;
            if past.is_some() && !seeds.has(Seed::EndingsCopied) {
                return Err(schema(&format!(
                    "the listed type `{}…` has more than {TYPE_SEGMENTS} segments in its path, the ceiling of a type's path",
                    &t.path[..past.map_or(0, |(at, _)| at)]
                )));
            }
            if let Node::Record(_, names, ..) = &description.nodes[t.node as usize] {
                listed[role].add(&names[0], &t.path, t.node, read, seeds);
            }
        }
        description
            .check_command_extents()
            .map_err(|e| schema(&e))?;
        let [names, paths] = names_within(&description);
        if !names && !seeds.has(Seed::LongNamesRead) {
            return Err(schema(&format!(
                "a name in the description is longer than {WORD} bytes, which no scene can write"
            )));
        }
        if !paths && !seeds.has(Seed::LongNamesRead) {
            return Err(schema(&format!(
                "a path in the description is longer than {TYPE_PATH} bytes, which no scene can write"
            )));
        }
        Ok(Desc {
            description,
            digest,
            components,
            listed,
        })
    }

    pub fn node(&self, i: u32) -> &Node {
        match &self.description.nodes[i as usize] {
            Node::Hint { node, .. } => self.node(*node),
            node => node,
        }
    }

    pub fn hz(&self) -> u32 {
        self.description.hz
    }

    /// The component a scene names: by its Rust name, or by its list's module
    /// path and its name where two lists share it. One probe of the index; the
    /// columns it holds under that name are compared with the path.
    pub(crate) fn component(&self, written: &str, near: &Near) -> Result<&Column, Fault> {
        let (path, short) = written.rsplit_once("::").unwrap_or(("", written));
        let (lists, columns) = (&self.description.lists, &self.description.columns);
        let named = self.components.get(short).map_or(&[][..], Vec::as_slice);
        near.probe(1 + named.len() as u64);
        let found: Vec<&Column> = named
            .iter()
            .map(|i| &columns[*i as usize])
            .filter(|c| path.is_empty() || lists[c.list as usize].path == path)
            .collect();
        match found[..] {
            [one] => Ok(one),
            [] => {
                let all = self.components.keys().map(String::as_str);
                let near = nearest(written, all, near);
                let fault = Fault::new(
                    "K-type-unknown",
                    format!("no registered list has a component `{written}`"),
                    "register the list that declares it, or write a component it has".into(),
                );
                Err(fault
                    .expected("a component of a registered list")
                    .nearest(near))
            }
            _ => {
                let paths: Vec<String> = found
                    .iter()
                    .take(8)
                    .map(|c| format!("`{}::{short}`", lists[c.list as usize].path))
                    .collect();
                let fault = Fault::new(
                    "K-type-ambiguous",
                    format!("`{short}` is a component of {} lists", found.len()),
                    format!("write {}", paths.join(" or ")),
                );
                Err(fault.expected(some_of(paths.into_iter(), found.len())))
            }
        }
    }

    /// The record listed for tools in `role` that a scene names, and its Rust
    /// path: by its Rust name, or by its Rust path, or by an ending of its path
    /// where two listed records share a name (`other::Row`). A type is known by
    /// its role and path, never by its node: two types of one shape are two. A
    /// path written whole names that type, though another's path ends with it.
    pub(crate) fn tool(
        &self,
        role: Role,
        written: &str,
        near: &Near,
    ) -> Result<(u32, &str), Fault> {
        let listed = &self.listed[role as usize - Role::Params as usize];
        let types = &listed.types;
        let exact = listed
            .by_path
            .get(written)
            .filter(|_| !near.has(Seed::EndingBeforePath));
        let found: &[u32] = match (written.contains("::"), exact) {
            (true, Some(at)) => std::slice::from_ref(at),
            (true, None) => listed.by_ending.get(written).map_or(&[], Vec::as_slice),
            (false, _) => listed.by_short.get(written).map_or(&[], Vec::as_slice),
        };
        near.probe(1 + found.len() as u64);
        #[cfg(debug_assertions)]
        let seeded = match (near.has(Seed::ListedByNode), near.has(Seed::ListRebuilt)) {
            (true, _) => by_node(types, found.to_vec()),
            (_, true) => scanned(types, written, near),
            _ => found.to_vec(),
        };
        #[cfg(debug_assertions)]
        let found = &seeded[..];
        let what = [
            "a parameter record",
            "a table's row type",
            "a look row type",
        ][role as usize - Role::Params as usize];
        let one = |at: u32| {
            let (_, path, node) = &types[at as usize];
            Ok((*node, &**path))
        };
        match *found {
            [first, ..] if near.has(Seed::FirstListed) => one(first),
            [at] => one(at),
            [] => {
                let other = match role {
                    Role::Row => Some(Role::Look),
                    Role::Look => Some(Role::Row),
                    _ => None,
                };
                if let Some(other) = other {
                    let other = &self.listed[other as usize - Role::Params as usize];
                    if let Some((_, path, _)) = other.types.iter().find(|(short, path, _)| {
                        short == written
                            || &**path == written
                            || path.ends_with(&format!("::{written}"))
                    }) {
                        return Err(Fault::new("K-type-unknown", format!("`{written}` is listed at `{path}` as a {} row", if role == Role::Look { "table" } else { "look" }), format!("write it in its declared block, or change its authored listing to {what}")));
                    }
                }
                let fault = Fault::new(
                    "K-type-unknown",
                    format!("`{written}` is not listed for tools as {what}"),
                    format!("list it as {what} in the game's `authoring::Authored`, or write one listed"),
                );
                let shorts = types.iter().map(|(n, ..)| n.as_str());
                let near = nearest(written, shorts, near);
                let all = types.iter().map(|(n, ..)| format!("`{n}`"));
                Err(fault.expected(some_of(all, types.len())).nearest(near))
            }
            _ => {
                let paths: Vec<String> = found
                    .iter()
                    .take(8)
                    .map(|at| format!("`{}`", types[*at as usize].1))
                    .collect();
                let fault = Fault::new(
                    "K-type-ambiguous",
                    format!("`{written}` names {} types listed as {what}", found.len()),
                    format!(
                        "write {}, or the end of one that names it alone",
                        paths.join(" or ")
                    ),
                );
                Err(fault.expected(some_of(paths.into_iter(), found.len())))
            }
        }
    }

    /// A record's or an enum's Rust name; another node's type.
    pub fn short(&self, node: u32) -> &str {
        match self.node(node) {
            Node::Record(_, names, ..) | Node::Enum(_, names, _) => &names[0],
            _ => "",
        }
    }

    /// A node as Rust writes its type: `u16`, `Str<8>`, `Seq<Str<2>, 1>`, `Vec3`.
    pub fn type_name(&self, node: u32) -> String {
        const LEAVES: [&str; 11] = [
            "bool", "u8", "u16", "u32", "u64", "i8", "i16", "i32", "i64", "f32", "f64",
        ];
        match self.node(node) {
            Node::Hint { .. } => unreachable!("node unwraps hints"),
            Node::Leaf(k) => LEAVES[*k as usize].into(),
            Node::Str(Some(n)) => format!("Str<{n}>"),
            Node::Str(None) => "String".into(),
            Node::Seq { item, cap: Some(n) } => format!("Seq<{}, {n}>", self.type_name(*item)),
            Node::Seq { item, cap: None } => format!("Vec<{}>", self.type_name(*item)),
            Node::Array { item, n } => format!("[{}; {n}]", self.type_name(*item)),
            Node::Option(item) => format!("Option<{}>", self.type_name(*item)),
            Node::Record(_, names, ..) | Node::Enum(_, names, _) => names[0].clone(),
        }
    }

    /// Fields as an expectation lists them: `` `fuel` (u16, ticks) ``.
    pub fn members(&self, members: &[Member]) -> String {
        let one = |m: &Member| {
            let unit = if m.unit.is_empty() {
                String::new()
            } else {
                format!(", {}", m.unit)
            };
            format!("`{}` ({}{unit})", m.name, self.type_name(m.node))
        };
        match members {
            [] => "no fields".into(),
            [m] => one(m),
            _ => some_of(members.iter().map(one), members.len()),
        }
    }

    /// Whether a parameter of node `param` may fill a place of node `place`: the
    /// same shape, and at every string and sequence a capacity no larger. A
    /// hint is no part of the shape (LLP 1183.012 V3).
    pub fn fills(&self, param: u32, place: u32) -> bool {
        let bare = |i: u32| match self.description.nodes[i as usize] {
            Node::Hint { node, .. } => node,
            _ => i,
        };
        let (param, place) = (bare(param), bare(place));
        if param == place {
            return true;
        }
        let within = |a: &Option<u32>, b: &Option<u32>| match (a, b) {
            (_, None) => true,
            (Some(a), Some(b)) => a <= b,
            (None, Some(_)) => false,
        };
        match (self.node(param), self.node(place)) {
            (Node::Str(a), Node::Str(b)) => within(a, b),
            (Node::Seq { item: i, cap: a }, Node::Seq { item: j, cap: b }) => {
                within(a, b) && self.fills(*i, *j)
            }
            (Node::Array { item: i, n }, Node::Array { item: j, n: m }) => {
                n == m && self.fills(*i, *j)
            }
            (Node::Option(i), Node::Option(j)) => self.fills(*i, *j),
            _ => false,
        }
    }
}

/// Under the seed, the listed types found kept one to a node.
#[cfg(debug_assertions)]
fn by_node(types: &[(String, Rc<str>, u32)], found: Vec<u32>) -> Vec<u32> {
    let mut kept: Vec<u32> = Vec::new();
    for at in found {
        if !kept
            .iter()
            .any(|k| types[*k as usize].2 == types[at as usize].2)
        {
            kept.push(at);
        }
    }
    kept
}

/// Under the seed, the listed types a name names found by a scan of them all at
/// each lookup, a probe each.
#[cfg(debug_assertions)]
fn scanned(types: &[(String, Rc<str>, u32)], written: &str, near: &Near) -> Vec<u32> {
    near.probe(types.len() as u64);
    let tail = format!("::{written}");
    let hit = |(short, path, _): &(String, Rc<str>, u32)| match written.contains("::") {
        true => &**path == written || path.ends_with(&tail),
        false => short == written,
    };
    (0..)
        .zip(types)
        .filter(|(_, t)| hit(t))
        .map(|(i, _)| i)
        .collect()
}
