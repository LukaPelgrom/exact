//! Public build settings shared by Contract and bundled TypeScript (LLP 1218.000 D4).
use super::{name_error, Loader};
use crate::workspace_policy::{read_bounded_under, ActivePolicy};
use crate::CompileError;
use contract_syntax::SourceWord;
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::Path;

const FILES: [&str; 2] = [".env.local", ".env"];

fn declared(manifest: &Value) -> Result<BTreeMap<&str, bool>, String> {
    let mut keys = BTreeMap::new();
    let Some(env) = manifest.get("env") else {
        return Ok(keys);
    };
    for entry in env
        .as_array()
        .ok_or("List public settings in app.json env")?
    {
        let name = entry
            .as_str()
            .or_else(|| entry["name"].as_str())
            .ok_or("Give each app.json env entry a name")?;
        let launch = entry["launch"] == true;
        if !name.starts_with(|c: char| c.is_ascii_uppercase())
            || !name
                .bytes()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
            || (launch && name.starts_with("EXACT_"))
            || keys.insert(name, launch).is_some()
        {
            return Err(format!("Invalid or duplicate app.json env name {name:?}"));
        }
    }
    Ok(keys)
}

fn resolve<'a>(
    app: &Path,
    keys: impl Iterator<Item = &'a str>,
    mut policy: Option<&mut ActivePolicy>,
) -> Result<BTreeMap<String, Option<String>>, String> {
    let mut values = BTreeMap::new();
    for name in keys {
        let value = std::env::var_os(name)
            .map(|v| v.into_string())
            .transpose()
            .map_err(|_| format!("Set {name} to UTF-8 text"))?;
        values.insert(name.to_owned(), value);
    }
    for file in FILES {
        if values.values().all(Option::is_some) {
            break;
        }
        let path = match app.join(file).canonicalize() {
            Ok(path) if path.starts_with(app) && path.is_file() => path,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            _ => return Err(format!("Keep {file} inside the app directory")),
        };
        let text = read_bounded_under(policy.as_deref_mut(), app, &path, false)
            .map_err(|e| format!("Cannot read {file}: {e}"))?;
        for line in text.lines() {
            if let Some((name, value)) = line.split_once('=') {
                if let Some(slot) = values.get_mut(name.trim()) {
                    slot.get_or_insert_with(|| value.trim().trim_matches(['"', '\'']).to_owned());
                }
            }
        }
    }
    Ok(values)
}

impl crate::SourceMap {
    /// Public API bases captured for this plan, before joining endpoint paths.
    pub fn api_bases(&self) -> &BTreeMap<String, String> {
        &self.parts().1.api_bases
    }

    /// Share the API bases captured by Contract with the app's TypeScript bundle.
    pub fn app_settings(&self) -> Result<BTreeMap<String, Option<String>>, String> {
        let fallback;
        let manifest = match self.admitted_manifest() {
            Some((manifest, _)) => manifest,
            None => {
                fallback = crate::Manifest::read(self.compiled_app_root())?;
                &fallback
            }
        };
        let keys = declared(&manifest.json)?;
        let bases = self.api_bases();
        let mut values = resolve(
            self.compiled_app_root(),
            keys.into_keys().filter(|key| !bases.contains_key(*key)),
            None,
        )?;
        values.extend(bases.iter().map(|(k, v)| (k.clone(), Some(v.clone()))));
        Ok(values)
    }
}

fn valid_base(value: &str) -> bool {
    !value.contains(['{', '}', '?', '#', '\\', '"', '<', '>'])
        && value.split('%').skip(1).all(|rest| {
            rest.as_bytes()
                .get(..2)
                .is_some_and(|pair| pair.iter().all(u8::is_ascii_hexdigit))
        })
        && !value.chars().any(|c| c.is_whitespace() || c.is_control())
        && contract_types::normalize_http_origin(value).is_ok()
        && exact_grants::origin_of(value).is_ok()
}

impl Loader<'_, '_> {
    pub(super) fn load_api_bases(&mut self) -> Result<(), Vec<CompileError>> {
        let mut reads = BTreeMap::new();
        for unit in &self.units {
            if let Some(v) = unit.file.vnext() {
                for (key, span) in &v.api_settings {
                    reads.entry(key.as_str()).or_insert(*span);
                }
            }
        }
        let Some((&first, &span)) = reads.first_key_value() else {
            return Ok(());
        };
        let fail = |message: String| {
            vec![name_error(
                "source-line",
                format!("{first}: {message}"),
                span,
            )]
        };
        let root = self.manifest_root;
        let manifest = match &self.sources.manifest {
            Some(m) => m,
            None => {
                let (m, bytes) =
                    crate::Manifest::read_with_source_in(root, self.cx.policy.as_mut())
                        .map_err(fail)?;
                self.sources.manifest_bytes = bytes;
                self.sources.manifest.insert(m)
            }
        };
        let keys = declared(&manifest.json).map_err(fail)?;
        for (&key, &at) in &reads {
            let message = match keys.get(key) {
                Some(false) => continue,
                Some(true) => format!(
                    "Remove launch from {key} in app.json to fix the API base at build time"
                ),
                None => format!("Declare {key} in app.json env"),
            };
            return Err(vec![name_error("source-line", message, at)]);
        }
        if let Some(paths) = &mut self.cx.observed_paths {
            paths.extend(FILES.map(|file| root.join(file)));
        }
        let values = resolve(root, reads.keys().copied(), self.cx.policy.as_mut()).map_err(fail)?;
        for (key, value) in values {
            let Some(value) = value.filter(|s| valid_base(s)) else {
                return Err(vec![name_error(
                    "source-line",
                    format!(
                        "Set {key} to an absolute HTTP(S) API base with an optional path prefix"
                    ),
                    reads[key.as_str()],
                )]);
            };
            self.sources.api_bases.insert(key, value);
        }
        for unit in &mut self.units {
            for line in unit.file.sources.iter_mut().flat_map(|s| &mut s.lines) {
                let (key, path) = match line.words.as_slice() {
                    [SourceWord::ApiBase(key)] => (key, None),
                    [SourceWord::ApiBase(key), SourceWord::Quoted(path)] => {
                        (key, Some(path.as_str()))
                    }
                    _ => continue,
                };
                line.words = vec![SourceWord::api_url(&self.sources.api_bases[key], path)];
            }
        }
        Ok(())
    }
}
