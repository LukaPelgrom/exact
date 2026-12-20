//! Attribute a changed receipt input to the main revision that supplied it.
use super::{Inputs, Qualification};
use crate::units::{Unit, Units};
use crate::work::Work;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Cause {
    pub commit: String,
    pub path: String,
}

#[derive(Default)]
pub(crate) struct History(Vec<Change>);

struct Change {
    cause: Cause,
    old: [String; 2],
    new: [String; 2],
}

impl History {
    pub(crate) fn load(
        root: &Path,
        (qualification, base, tree): (&Qualification, &str, &str),
        inputs: &mut Inputs,
        work: &Work,
        diagnostics: &mut Vec<String>,
    ) -> Result<Self, String> {
        let deadline = Instant::now() + Duration::from_secs(1);
        let git = |args: &[&str]| {
            work.add(|c| c.main_history_calls += 1);
            work.capture(root, args, &[], Some(deadline))
        };
        let diff = git(&[
            "git",
            "diff-tree",
            "--no-commit-id",
            "--no-abbrev",
            "--no-renames",
            "-r",
            "--raw",
            "-z",
            &qualification.tree,
            tree,
            "--",
        ])?;
        let mut changes = BTreeMap::new();
        let mut fields = diff.split_terminator('\0');
        while let Some(header) = fields.next() {
            let path = fields.next().ok_or("missing changed input path")?;
            let fields: Vec<_> = header.trim_start_matches(':').split_ascii_whitespace().collect();
            let [old_mode, new_mode, old, new, _] = fields.as_slice() else {
                return Err("invalid changed input entry".into());
            };
            let entry = |oid: &str, mode: &str| -> [String; 2] {
                if mode == "000000" {
                    ["absent".into(), "absent".into()]
                } else {
                    [oid.into(), mode.into()]
                }
            };
            changes.insert(path, (entry(old, old_mode), entry(new, new_mode)));
        }
        let range = format!("{}..{base}", qualification.base);
        let log = git(&[
            "git",
            "log",
            "--first-parent",
            "--diff-merges=first-parent",
            "--no-renames",
            "--format=%x00%H",
            "--name-only",
            "-z",
            &range,
            "--",
        ])?;
        let mut matches = BTreeMap::new();
        for revision in log.strip_prefix('\0').unwrap_or(&log).split("\0\0") {
            let Some((commit, paths)) = revision.split_once("\0\n") else { continue };
            for path in paths.split_terminator('\0') {
                let Some((old, new)) = changes.remove(path) else { continue };
                inputs.load_control(root, path, &old[0], deadline, work)?;
                matches.insert(
                    path,
                    Change { cause: Cause { commit: commit.into(), path: path.into() }, old, new },
                );
            }
            if changes.is_empty() {
                break;
            }
        }
        diagnostics.extend(changes.into_keys().map(|path| format!("cause not found: {path}")));
        Ok(Self(matches.into_values().collect()))
    }

    pub(crate) fn causes(
        &self,
        inputs: &Inputs,
        units: &Units,
        unit: &Unit,
        prose: &impl Fn(&str) -> bool,
        work: &Work,
    ) -> Vec<Cause> {
        work.add(|c| c.changed_input_projections += 2 * self.0.len() as u64);
        self.0
            .iter()
            .filter(|change| {
                let read = |entry: &[String; 2]| {
                    inputs.reading(units, unit, &change.cause.path, [&entry[0], &entry[1]], prose)
                };
                read(&change.old) != read(&change.new)
            })
            .map(|change| change.cause.clone())
            .collect()
    }
}
