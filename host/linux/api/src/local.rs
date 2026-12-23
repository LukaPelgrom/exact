//! Rows an app ships as a seed, which its installed copy can edit (LLP 1231.000 D4).
use exact_plan::Plan;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{collections::BTreeSet, path::Path};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Binding {
    pub version: u32,
    pub url: String,
    pub rows: Vec<Row>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Row {
    pub id: u32,
    pub title: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Source {
    version: u32,
    url: String,
    seed: String,
}

impl Binding {
    /// Read the `local` object of one host from app.json, with its seed.
    pub fn read(root: &Path, declared: &serde_json::Value) -> Result<Self, String> {
        let Source { version, url, seed } = serde_json::from_value(declared.clone())
            .map_err(|e| format!("local data binding: {e}"))?;
        let file = root
            .join(seed)
            .canonicalize()
            .map_err(|e| format!("local seed: {e}"))?;
        if !file.starts_with(root.canonicalize().map_err(|e| e.to_string())?) || !file.is_file() {
            return Err("local seed must be an app file".into());
        }
        let rows = serde_json::from_slice(&std::fs::read(file).map_err(|e| e.to_string())?)
            .map_err(|e| format!("local seed: {e}"))?;
        Ok(Self { version, url, rows })
    }

    /// Check that the plan makes the three requests this data answers. `slots`
    /// holds the sources that something else answers.
    pub fn covers(&self, p: &Plan, mut slots: BTreeSet<usize>) -> Result<(), String> {
        let url = self.url.as_str();
        let item = format!("{url}/{{id}}");
        let mut expected = vec![
            ("GET", url, ""),
            ("GET", item.as_str(), ""),
            ("PATCH", item.as_str(), "json"),
        ];
        let mut ids = std::collections::BTreeSet::new();
        if self.version != 1
            || !url.starts_with("https://")
            || url.ends_with('/')
            || p.sources.len() != slots.len() + 3
            || self.rows.is_empty()
            || self
                .rows
                .iter()
                .any(|r| r.id == 0 || r.title.contains(['\0', '\n', '\r']) || !ids.insert(r.id))
        {
            return Err(
                "local v1 requires a nonempty list with distinct positive ids and three sources"
                    .into(),
            );
        }
        for f in p.fetches.iter() {
            if f.source.0 as usize >= p.sources.len() || !slots.insert(f.source.0 as usize) {
                return Err("unbound local source".into());
            }
            let op = (p.str(f.method), p.str(f.url), p.str(f.body));
            let index = expected
                .iter()
                .position(|r| *r == op)
                .ok_or("unbound local request")?;
            let parameters: Vec<_> = f
                .params
                .iter()
                .map(|id| p.str(p.fetch_part(id).name))
                .collect();
            let names: &[&str] = if op.0 == "PATCH" {
                &["id", "title"]
            } else if op.1 == url {
                &[]
            } else {
                &["id"]
            };
            if !f.headers.is_empty() || parameters != names {
                return Err("unexpected local request options".into());
            }
            expected.remove(index);
        }
        if !expected.is_empty() {
            return Err("missing local request".into());
        }
        Ok(())
    }

    pub fn fingerprint(&self) -> String {
        let ids = self.rows.iter().map(|r| r.id).collect::<Vec<_>>();
        format!(
            "{:x}",
            Sha256::digest(format!(
                "v{}/id:u32/title:string/{}/{ids:?}",
                self.version, self.url
            ))
        )
    }
}
