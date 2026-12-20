//! Input-keyed receipts (LLP 1172.025 B1).
use crate::tree::{digest, LinkTargets};
use crate::under;
use crate::units::{control, file_unit, Unit, Units, SETTINGS};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::ops::Bound;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Instant;

pub(crate) mod history;

// Bump when a passing receipt could mean something different under the new
// input projection or execution rules. Revision checks use their own cache.
const GATE_VERSION: &str = "unit-inputs-v21";
// Receipt compatibility unit-inputs-v21 244ba0bd032a593494dc847759f9ec09a35cfbc362efd24a4122ca5b5a524695
// A v21 receipt records a run in the scrubbed blocking environment, keyed by Cargo's active
// caller configuration, blocking package-directory ignored files, and tracked/unignored/ignored
// symlink targets, under the completion rules: shell-wrapped steps, checkout-relative manifests,
// run headers read by Cargo metadata, every named harness, each run's own summary, and
// step-delimited Bun summaries.

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Key {
    pub hash: String,
    gate_version: String,
    pub(crate) command: String,
    tools: String,
    budget: String,
    inputs: String,
}

impl Key {
    pub(crate) fn inputs_changed(&self, previous: Option<&Self>) -> bool {
        previous.is_none_or(|previous| self.inputs != previous.inputs)
    }

    pub(crate) fn differences(&self, previous: &Self) -> Vec<&'static str> {
        let fields = [
            (&self.gate_version, &previous.gate_version, "gate version"),
            (&self.command, &previous.command, "command"),
            (&self.tools, &previous.tools, "tools"),
            (&self.budget, &previous.budget, "budget"),
            (&self.inputs, &previous.inputs, "inputs"),
        ];
        fields.into_iter().filter_map(|(a, b, name)| (a != b).then_some(name)).collect()
    }
}

pub(crate) type ToolDigests = BTreeMap<String, String>;

pub(crate) fn component(value: &str) -> String {
    digest([value.as_bytes()])
}

fn feed(hash: &mut Sha256, bytes: &[u8]) {
    hash.update((bytes.len() as u64).to_le_bytes());
    hash.update(bytes);
}

struct CargoManifestCache {
    prefix: String,
    members: BTreeSet<String>,
    excluded: BTreeSet<String>,
    deps: Option<toml::map::Map<String, toml::Value>>,
}

impl CargoManifestCache {
    fn from_value(value: &toml::Value) -> Self {
        let mut globals = value.as_table().cloned().unwrap_or_default();
        let mut ws =
            globals.remove("workspace").and_then(|v| v.as_table().cloned()).unwrap_or_default();
        let names = |v: Option<toml::Value>| -> BTreeSet<String> {
            v.and_then(|v| v.as_array().cloned())
                .into_iter()
                .flatten()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect()
        };
        let (members, excluded) = (names(ws.remove("members")), names(ws.remove("exclude")));
        ws.remove("default-members");
        let deps =
            (!members.iter().chain(&excluded).any(|p| p.contains(['*', '?', '[']))).then(|| {
                ws.remove("dependencies").and_then(|v| v.as_table().cloned()).unwrap_or_default()
            });
        Self { prefix: format!("{globals:?}{ws:?}"), members, excluded, deps }
    }

    fn project(&self, units: &Units, unit: &Unit) -> Option<String> {
        let deps_map = self.deps.as_ref()?;
        let packages = units.command_packages(unit);
        let membership: Vec<_> = packages
            .iter()
            .filter_map(|&p| {
                let v = units.packages.get(p)?;
                Some((
                    p,
                    self.members.contains(&v.directory) && !self.excluded.contains(&v.directory),
                ))
            })
            .collect();
        let keys: BTreeSet<_> = packages
            .iter()
            .flat_map(|p| units.closure(p).iter().map(String::as_str))
            .chain(packages.iter().copied())
            .filter_map(|p| units.packages.get(p))
            .flat_map(|p| p.workspace_keys.iter().map(String::as_str))
            .collect();
        let deps: Vec<_> = deps_map.iter().filter(|(k, _)| keys.contains(k.as_str())).collect();
        Some(format!("{}{membership:?}{deps:?}", self.prefix))
    }
}

#[derive(Serialize, Deserialize)]
pub(crate) struct Qualification {
    pub(crate) base: String,
    pub(crate) tree: String,
    pub(crate) keys: BTreeMap<String, Key>,
    pub(crate) tools: ToolDigests,
    #[serde(rename = "processor_confirmations", default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) processor_misses: Vec<crate::gate::BudgetMiss>,
}

pub(crate) fn qualification_path(cache: &Path, revision: &str) -> PathBuf {
    cache.join("qualification-inputs").join(format!("{revision}.json"))
}

pub(crate) fn rerun(
    prior: Option<&Qualification>,
    unit: &Unit,
    integrated: &Key,
    tools: &[String],
) -> crate::gate::Rerun {
    let qualified = prior.and_then(|q| {
        let mut m = q.keys.values().filter(|k| k.command == integrated.command);
        match (m.next(), m.next()) {
            (Some(k), None) => Some(k),
            _ => q.keys.get(&unit.id),
        }
    });
    let component = match qualified.map(|k| integrated.differences(k)).as_deref() {
        None => "no matching qualification".into(),
        Some([]) => "receipt missing".into(),
        Some(parts) => parts.join(", "),
    };
    let changed_tools = if qualified.is_some_and(|k| k.tools != integrated.tools) {
        tools.to_vec()
    } else {
        vec![]
    };
    crate::gate::Rerun {
        unit: unit.id.clone(),
        changed_tools,
        reason: format!("re-run: {component}"),
        qualified: qualified.cloned(),
        integrated: integrated.clone(),
        causes: Vec::new(),
    }
}

pub(crate) fn changed_tools(prior: &ToolDigests, current: &ToolDigests) -> Vec<String> {
    let keys: BTreeSet<_> = prior.keys().chain(current.keys()).collect();
    keys.into_iter().filter(|k| prior.get(*k) != current.get(*k)).cloned().collect()
}

#[derive(Default)]
pub(crate) struct Inputs {
    entries: BTreeMap<String, [Rc<str>; 6]>,
    ignored: BTreeSet<String>,
    ignored_links: LinkTargets,
    tables: BTreeMap<Rc<str>, toml::Value>,
    common: std::sync::OnceLock<BTreeSet<String>>,
    locks: BTreeMap<String, crate::lock::Graph>,
    cargo_manifests: BTreeMap<String, CargoManifestCache>,
}

impl Inputs {
    pub(crate) fn load_with(
        root: &Path,
        trees: (&str, &str),
        ignored: &BTreeSet<String>,
        ignored_links: &LinkTargets,
        deadline: Instant,
        base: &str,
        work: &crate::work::Work,
    ) -> Result<Self, String> {
        let (absent, m644): (Rc<str>, Rc<str>) = (Rc::from("absent"), Rc::from("100644"));
        let mut inputs = Self {
            ignored: ignored.clone(),
            ignored_links: ignored_links.clone(),
            ..Self::default()
        };
        for (side, tree) in [trees.0, trees.1, base].into_iter().enumerate() {
            let listing: Rc<str> = if side == 2 {
                work.add(|c| c.object_id_lookups += 1);
                let mut args = vec!["git", "ls-tree", "-r", "-z", tree, "--", "copied"];
                args.extend(CONTROL_PATHS);
                work.capture(root, &args, &[], Some(deadline))?.into()
            } else {
                work.listing(root, tree, Some(deadline))?
            };
            for entry in listing.split('\0').filter(|e| !e.is_empty()) {
                let (header, path) = entry.split_once('\t').ok_or("invalid git ls-tree entry")?;
                if side == 2 && !partial(path) {
                    continue;
                }
                let mut cols = header.split_whitespace();
                let (Some(mode), Some(_), Some(oid), None) =
                    (cols.next(), cols.next(), cols.next(), cols.next())
                else {
                    return Err("invalid git ls-tree header".into());
                };
                inputs.load_control(root, path, oid, deadline, work)?;
                let slot = if let Some(s) = inputs.entries.get_mut(path) {
                    s
                } else {
                    inputs
                        .entries
                        .entry(path.to_string())
                        .or_insert_with(|| std::array::from_fn(|_| absent.clone()))
                };
                slot[side * 2] =
                    if side > 0 && &*slot[0] == oid { slot[0].clone() } else { Rc::from(oid) };
                slot[side * 2 + 1] = if mode == "100644" { m644.clone() } else { Rc::from(mode) };
            }
        }
        Ok(inputs)
    }

    fn load_control(
        &mut self,
        root: &Path,
        path: &str,
        oid: &str,
        deadline: Instant,
        work: &crate::work::Work,
    ) -> Result<(), String> {
        if !partial(path) || oid == "absent" || self.tables.contains_key(oid) {
            return Ok(());
        }
        let text = work.capture(root, &["git", "cat-file", "blob", oid], &[], Some(deadline))?;
        if path == "Cargo.lock" {
            self.locks.extend(crate::lock::graph(&text).map(|g| (oid.to_string(), g)));
        }
        let table = toml::from_str(&text).unwrap_or(toml::Value::String(text));
        if path == "Cargo.toml" && table.is_table() {
            self.cargo_manifests.insert(oid.to_string(), CargoManifestCache::from_value(&table));
        }
        self.tables.insert(Rc::from(oid), table);
        Ok(())
    }

    pub(crate) fn key(
        &self,
        units: &Units,
        unit: &Unit,
        command: &str,
        tools: &str,
        prose: &impl Fn(&str) -> bool,
    ) -> Result<Key, String> {
        let budget = unit.budget_ms.unwrap().to_string();
        let (hash, inputs) = key_hash(self, units, unit, command, tools, &budget, prose)?;
        Ok(Key {
            hash,
            gate_version: component(GATE_VERSION),
            command: component(command),
            tools: component(tools),
            budget: component(&budget),
            inputs,
        })
    }

    fn input_parts(
        &self,
        units: &Units,
        unit: &Unit,
        prose: &impl Fn(&str) -> bool,
        full_hash: &mut Sha256,
        inputs_hash: &mut Sha256,
    ) -> Result<(), String> {
        let common = self.common.get_or_init(|| {
            self.entries
                .keys()
                .filter(|p| control(p) || partial(p) || units.undeclared(p, prose))
                .cloned()
                .collect()
        });
        let packages: BTreeSet<_> = units.selection_packages(unit).collect();
        let declared: Vec<_> = units.receipt_paths(unit).collect();
        let mut names: BTreeSet<&str> = common.iter().map(String::as_str).collect();
        let prefixes = declared
            .iter()
            .map(|p| p.as_str())
            .chain(
                packages
                    .iter()
                    .filter_map(|p| units.packages.get(*p))
                    .map(|p| p.directory.as_str()),
            )
            .chain(unit.source.as_deref());
        let mut dir_buf = String::new();
        for prefix in prefixes {
            if prefix == "." {
                names.extend(self.entries.keys().map(String::as_str));
                continue;
            }
            if let Some((k, _)) = self.entries.get_key_value(prefix) {
                names.insert(k.as_str());
            }
            dir_buf.clear();
            dir_buf.push_str(prefix);
            dir_buf.push('/');
            names.extend(
                self.entries
                    .range::<str, _>((Bound::Included(dir_buf.as_str()), Bound::Unbounded))
                    .map_while(|(p, _)| p.starts_with(dir_buf.as_str()).then_some(p.as_str())),
            );
        }
        if unit.whole_tables {
            names
                .extend(self.entries.keys().filter(|p| file_unit(p).is_some()).map(String::as_str));
        }
        let (mut links, mut fingerprinted, mut part_buf) =
            (Vec::new(), BTreeSet::new(), String::with_capacity(256));
        for path in names {
            let entries = &self.entries[path];
            let first_some = if partial(path) {
                let (e0, e1) = ([&*entries[0], &*entries[1]], [&*entries[2], &*entries[3]]);
                let value = self.reading(units, unit, path, e0, prose);
                let index = if e0 == e1 {
                    value.clone()
                } else {
                    self.reading(units, unit, path, e1, prose)
                };
                let values = [value, index];
                if values.iter().any(Option::is_some) {
                    part_buf.clear();
                    write!(part_buf, "{path}{values:?}").unwrap();
                    values[0].is_some()
                } else {
                    continue;
                }
            } else {
                let reads = if file_unit(path).is_some() {
                    unit.reads_unit_file(path)
                } else if crate::hourly::timings::is_data(path) {
                    declares_timing_input(unit, path)
                } else {
                    common.contains(path)
                        || declared.iter().any(|p| {
                            if p.as_str() == "." {
                                !self.ignored.contains(path)
                                    && !["pieces.toml", "owners.toml"].contains(&path)
                            } else {
                                under(path, p)
                            }
                        })
                        || units.owner(path).is_some_and(|o| packages.contains(o))
                };
                if !reads {
                    continue;
                }
                part_buf.clear();
                // Git modes and object IDs contain only ASCII digits and hex letters.
                write!(
                    part_buf,
                    r#"{path}[Some("[\"{}\", \"{}\"]"), Some("[\"{}\", \"{}\"]")]"#,
                    entries[0], entries[1], entries[2], entries[3]
                )
                .unwrap();
                true
            };
            feed(full_hash, part_buf.as_bytes());
            feed(inputs_hash, part_buf.as_bytes());
            if !self.ignored_links.is_empty() {
                if let Some(target) = self.ignored_links.get(path) {
                    links.push((path, target.as_deref().map_err(Clone::clone)?));
                }
                if entries[1].starts_with("100") && first_some {
                    fingerprinted.insert(path);
                }
            }
        }
        for (link, target) in links {
            if !fingerprinted.contains(target) {
                return Err(format!("{link}: link target {target:?} is not a fingerprinted file for {}; declare the target as an input or materialize the link", unit.id));
            }
            // A command following a link reads the target's full bytes, including for a projected table.
            part_buf.clear();
            write!(part_buf, "link target {link:?} {target:?} {}", self.entries[target][0])
                .unwrap();
            feed(full_hash, part_buf.as_bytes());
            feed(inputs_hash, part_buf.as_bytes());
        }
        Ok(())
    }

    fn reading(
        &self,
        units: &Units,
        unit: &Unit,
        path: &str,
        entry: [&str; 2],
        prose: &impl Fn(&str) -> bool,
    ) -> Option<String> {
        let [oid, mode] = entry;
        if path == "Cargo.lock" && !unit.whole_tables && !unit.cargo_inputs {
            if let Some(graph) = self.locks.get(oid) {
                return crate::lock::project(graph, &units.command_packages(unit))
                    .map(|v| format!("{mode}{v}"));
            }
        }
        if path == "Cargo.toml" && !unit.whole_tables && !unit.cargo_inputs {
            if let Some(v) = self.cargo_manifests.get(oid).and_then(|c| c.project(units, unit)) {
                return Some(format!("{mode}{v}"));
            }
        }
        if partial(path) {
            return self
                .tables
                .get(oid)
                .and_then(|t| units.reads(unit, path, Some(t)))
                .map(|v| format!("{mode}{v}"));
        }
        (control(path) || units.reads(unit, path, None).is_some() || units.undeclared(path, prose))
            .then(|| format!("{entry:?}"))
    }

    pub(crate) fn changed_readers(&self, units: &Units) -> BTreeMap<String, Vec<bool>> {
        self.entries
            .iter()
            .filter(|(p, _)| partial(p))
            .map(|(path, e)| {
                let (e0, e2) = ([&*e[0], &*e[1]], [&*e[4], &*e[5]]);
                let flags = units
                    .units
                    .iter()
                    .map(|u| {
                        e0 != e2
                            && self.reading(units, u, path, e0, &|_| false)
                                != self.reading(units, u, path, e2, &|_| false)
                    })
                    .collect();
                (path.clone(), flags)
            })
            .collect()
    }
}

fn key_hash(
    inputs: &Inputs,
    units: &Units,
    unit: &Unit,
    command: &str,
    tools: &str,
    budget: &str,
    prose: &impl Fn(&str) -> bool,
) -> Result<(String, String), String> {
    let mut full = Sha256::new();
    for part in [GATE_VERSION, command, tools, budget] {
        feed(&mut full, part.as_bytes());
    }
    let mut only_inputs = Sha256::new();
    inputs.input_parts(units, unit, prose, &mut full, &mut only_inputs)?;
    Ok((format!("{:x}", full.finalize()), format!("{:x}", only_inputs.finalize())))
}

const CONTROL_PATHS: [&str; 3] = ["Cargo.toml", "Cargo.lock", SETTINGS];

pub(crate) fn partial(path: &str) -> bool {
    CONTROL_PATHS.contains(&path) || path.starts_with("copied/") && path.ends_with(".toml")
}

/// Package names from `-p`/`--package` options of Cargo subcommands in a shell command.
fn cargo_packages(command: &str) -> Vec<&str> {
    fn flush<'a>(words: &mut Vec<&'a str>, out: &mut Vec<&'a str>) {
        let mut rest = words.as_slice();
        while let Some((_, tail)) =
            rest.split_first().filter(|(&w, _)| w == "env" || w.contains('='))
        {
            rest = tail;
        }
        if rest.first().is_some_and(|&p| p == "cargo" || p.ends_with("/cargo")) {
            let sep = rest.iter().position(|w| *w == "--").unwrap_or(rest.len());
            out.extend(
                crate::hourly::artifacts::option_values(&rest[1..sep], "--package", "-p")
                    .into_iter()
                    .filter_map(|p| {
                        p.trim_matches(['\'', '"']).split('@').next().filter(|n| !n.is_empty())
                    }),
            );
        }
        words.clear();
    }
    let mut packages = Vec::new();
    let (bytes, mut i, mut words) = (command.as_bytes(), 0, Vec::new());
    while i < bytes.len() {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        if bytes[i..].starts_with(b"&&") || bytes[i..].starts_with(b"||") {
            flush(&mut words, &mut packages);
            i += 2;
        } else if matches!(bytes[i], b';' | b'|') {
            flush(&mut words, &mut packages);
            i += 1;
        } else {
            let (start, mut quote) = (i, 0u8);
            while i < bytes.len() {
                let b = bytes[i];
                if quote == 0
                    && (b.is_ascii_whitespace()
                        || matches!(b, b';' | b'|')
                        || bytes[i..].starts_with(b"&&"))
                {
                    break;
                }
                if quote == 0 && matches!(b, b'\'' | b'"') {
                    quote = b;
                } else if b == quote {
                    quote = 0;
                } else if b == b'\\' && quote != b'\'' && i + 1 < bytes.len() {
                    i += command[i + 1..].chars().next().map_or(0, char::len_utf8);
                }
                i += 1;
            }
            words.push(&command[start..i]);
        }
    }
    flush(&mut words, &mut packages);
    packages
}

pub(crate) fn declares_timing_input(unit: &Unit, path: &str) -> bool {
    unit.paths.iter().any(|input| input == path)
}

impl Units {
    pub(crate) fn receipt_paths<'a>(&'a self, unit: &'a Unit) -> impl Iterator<Item = &'a String> {
        let hourly = (!unit.gate())
            .then(|| self.selection_packages(unit).filter_map(|p| self.inputs.get(p)).flatten());
        unit.paths.iter().chain(hourly.into_iter().flatten())
    }

    pub(crate) fn command_packages<'a>(&'a self, unit: &'a Unit) -> BTreeSet<&'a str> {
        let mut packages: BTreeSet<_> = unit.package.as_deref().into_iter().collect();
        let cmds = [
            Some(unit.check.as_str()),
            unit.prepare.as_deref(),
            unit.build_prepare.as_deref(),
            unit.tool_build.as_deref(),
        ];
        packages.extend(cmds.into_iter().flatten().flat_map(cargo_packages));
        packages.extend(unit.paths.iter().filter_map(|p| self.owner(p)));
        packages
    }
    pub(crate) fn declaration_rows<'a>(
        unit: &'a Unit,
        rows: &'a [(String, toml::Value)],
    ) -> impl Iterator<Item = &'a (String, toml::Value)> {
        rows.iter()
            .filter(move |(_, row)| crate::units::copy_signature(row) == unit.copy_signature())
    }
    // Selection and receipt keys read this projection. Hourly runs every unit
    // without receipts, catching a read wrongly excluded by this narrowing.
    pub(crate) fn reads(
        &self,
        unit: &Unit,
        path: &str,
        table: Option<&toml::Value>,
    ) -> Option<String> {
        if file_unit(path).is_some() {
            return unit.reads_unit_file(path).then(String::new);
        }
        if crate::hourly::timings::is_data(path) {
            return declares_timing_input(unit, path).then(String::new);
        }
        if let Some(value) = table.filter(|_| partial(path)) {
            if unit.whole_tables || unit.cargo_inputs && crate::lockfiles::input(path) {
                return Some(value.to_string());
            }
            if let Some(raw) = value.as_str() {
                return Some(raw.into());
            }
            if path == "Cargo.lock" {
                let packages = self.command_packages(unit);
                return Some(
                    crate::lock::projection(&toml::to_string(value).unwrap(), &packages)
                        .unwrap_or_else(|| value.to_string()),
                );
            }
            if path == "Cargo.toml" {
                return Some(
                    CargoManifestCache::from_value(value)
                        .project(self, unit)
                        .unwrap_or_else(|| value.to_string()),
                );
            }
            if path == SETTINGS {
                let mut global = value.as_table().cloned().unwrap_or_default();
                if unit.gate() {
                    if let Some(s) = global.get_mut("settings").and_then(toml::Value::as_table_mut)
                    {
                        s.retain(|k, _| {
                            k != "simulator_limit"
                                && k != "browser_limit"
                                && !k.starts_with("hourly_")
                        });
                        if s.is_empty() {
                            global.remove("settings");
                        }
                    }
                }
                return (!global.is_empty()).then(|| toml::Value::Table(global).to_string());
            }
            let mut declarations = Vec::new();
            crate::units::visit("", value, &mut declarations);
            let mut rows: Vec<_> =
                Self::declaration_rows(unit, &declarations).map(|(_, r)| r.to_string()).collect();
            rows.sort();
            return (!rows.is_empty()).then(|| format!("{rows:?}"));
        }
        let packages: BTreeSet<_> = self.selection_packages(unit).collect();
        let explicit = self.receipt_paths(unit).any(|p| {
            (p.as_str() != "." || !["pieces.toml", "owners.toml"].contains(&path))
                && (*p == "." || crate::under(path, p))
        });
        (unit.source.as_deref() == Some(path)
            || explicit
            || self.owner(path).is_some_and(|o| packages.contains(o)))
        .then(String::new)
    }
}

#[cfg(test)]
#[path = "tests/key_compatibility.rs"]
mod tests;
