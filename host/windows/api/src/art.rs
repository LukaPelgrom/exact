//! The pictures, symbols and drawings a package carries (LLP 1271.003).
use crate::Refusal;
use exact_core_plan::AdmissionSite;
use exact_plan::{BindingKind, NodesId, Plan};
use exact_schema::{NodeType, PropId};
use exact_vector::record::{self, Cap, Join, Paint};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

const MIB: usize = 1 << 20;

/// Encoded pictures by source, and compiled drawings by symbol name or by node.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Art {
    pub pictures: BTreeMap<String, Vec<u8>>,
    pub symbols: BTreeMap<String, Vec<u8>>,
    pub vectors: BTreeMap<u32, Vec<u8>>,
}

/// The length of each part, in the order that the bytes follow the plan.
#[derive(Debug, Default, Deserialize, PartialEq, Serialize)]
pub(crate) struct Index {
    pictures: Vec<(String, usize)>,
    symbols: Vec<(String, usize)>,
    vectors: Vec<(u32, usize)>,
}

fn lengths<K: Clone>(parts: &BTreeMap<K, Vec<u8>>) -> Vec<(K, usize)> {
    parts.iter().map(|(k, v)| (k.clone(), v.len())).collect()
}

fn split<K: Ord>(index: Vec<(K, usize)>, body: &mut &[u8]) -> Option<BTreeMap<K, Vec<u8>>> {
    let part = |(key, len)| {
        let (bytes, rest) = body.split_at_checked(len)?;
        *body = rest;
        Some((key, bytes.to_vec()))
    };
    index.into_iter().map(part).collect()
}

impl Art {
    pub(crate) fn index(&self) -> Index {
        Index {
            pictures: lengths(&self.pictures),
            symbols: lengths(&self.symbols),
            vectors: lengths(&self.vectors),
        }
    }

    pub(crate) fn write(&self, out: &mut Vec<u8>) {
        let pictures = self.pictures.values().chain(self.symbols.values());
        for bytes in pictures.chain(self.vectors.values()) {
            out.extend_from_slice(bytes);
        }
    }

    pub(crate) fn read(index: Index, mut body: &[u8]) -> Option<Self> {
        let art = Self {
            pictures: split(index.pictures, &mut body)?,
            symbols: split(index.symbols, &mut body)?,
            vectors: split(index.vectors, &mut body)?,
        };
        body.is_empty().then_some(art)
    }

    /// Read every file and compile every drawing the plan names, or say what is wrong and where.
    pub fn collect(root: &Path, plan: &Plan) -> Result<Self, Vec<Refusal>> {
        let mut art = Self::default();
        let mut refusals = Vec::new();
        let mut left = 16 * MIB;
        for (index, node) in plan.nodes.iter().enumerate() {
            for id in node.bindings.iter() {
                let binding = plan.binding(id);
                if binding.kind != BindingKind::Prop || binding.id != PropId::ImageSource as u16 {
                    continue;
                }
                for source in
                    exact_linux_api::image_sources(plan, &node, &binding).unwrap_or_default()
                {
                    if let Err(message) = art.add(root, &source, &mut left) {
                        refusals.push(Refusal {
                            message: format!("`{source}`: {message}"),
                            sites: vec![AdmissionSite::NodeBinding(NodesId(index as u32), id)],
                        });
                    }
                }
            }
        }
        if plan
            .nodes
            .iter()
            .any(|n| n.node_type == NodeType::Svg as u8)
        {
            let desktop = exact_vector::Catalogue::Desktop;
            let (records, errors) = exact_vector::lower::lower_catalogue(plan, None, desktop);
            for error in errors {
                let node = NodesId(error.site);
                refusals.push(Refusal {
                    message: format!("{}. {}", error.what, error.fix),
                    sites: vec![match error.binding {
                        Some(binding) => AdmissionSite::NodeBinding(node, binding),
                        None => AdmissionSite::Node(node),
                    }],
                });
            }
            for item in records {
                match record::try_encode(&item.record) {
                    Ok(bytes) => {
                        art.vectors.insert(item.site, bytes);
                    }
                    Err(message) => refusals.push(Refusal {
                        message,
                        sites: vec![AdmissionSite::Node(NodesId(item.site))],
                    }),
                }
            }
        }
        match refusals.is_empty() {
            true => Ok(art),
            false => Err(refusals),
        }
    }

    fn add(&mut self, root: &Path, source: &str, left: &mut usize) -> Result<(), String> {
        if let Some(name) = source.strip_prefix("symbol:") {
            if !self.symbols.contains_key(name) {
                self.symbols.insert(name.into(), symbol(name)?);
            }
            return Ok(());
        }
        if source.is_empty()
            || exact_linux_api::read_url(source)
            || self.pictures.contains_key(source)
        {
            return Ok(());
        }
        if !source.starts_with("assets/") {
            return Err(
                "Windows shows a picture from the app's assets folder, or by HTTPS or numeric loopback HTTP."
                    .into(),
            );
        }
        // A link must not bring a file from outside the project into the package.
        let root = root.canonicalize().map_err(|e| e.to_string())?;
        let file = source.split('/').fold(root.clone(), |path, s| path.join(s));
        let real = file
            .canonicalize()
            .map_err(|e| format!("cannot read this picture: {e}"))?;
        if real != file {
            return Err("write the picture's exact path below the project folder.".into());
        }
        let bytes = std::fs::read(&real).map_err(|e| e.to_string())?;
        exact_linux_api::raster(&bytes)
            .map_err(|e| format!("Windows cannot show this picture: {e}."))?;
        *left = left
            .checked_sub(bytes.len())
            .ok_or("the app's pictures exceed 16 MiB.")?;
        self.pictures.insert(source.into(), bytes);
        Ok(())
    }
}

/// A symbol in this platform's shape where the table has one.
fn symbol(name: &str) -> Result<Vec<u8>, String> {
    let art = exact_schema::symbol_path_in(name, exact_schema::SymbolSet::Fluent)
        .ok_or("no portable drawing has this symbol name.")?;
    let mut glyph = exact_vector::lower::template(art.view_box, art.d, art.even_odd)?;
    if !art.filled {
        for shape in glyph.nodes.iter_mut().filter_map(|n| n.shape.as_mut()) {
            shape.fill = Paint::None;
            shape.stroke = Paint::Current;
            shape.width = 2.0;
            shape.cap = Cap::Round;
            shape.join = Join::Round;
        }
    }
    record::try_encode(&glyph)
}
