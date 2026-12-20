use super::SourceMap;
use contract_syntax::Span;
use std::path::Path;

/// Byte ranges for compiled uses, sharing one public path per source file.
#[derive(Default)]
pub struct ComponentLocations {
    paths: Vec<std::path::PathBuf>,
    ranges: Vec<UseLocation>,
}

type FileRange = (u32, [u32; 2]);

struct UseLocation {
    call: FileRange,
    enclosing: Option<Box<[FileRange]>>,
}

impl ComponentLocations {
    /// Read the public path and byte offsets of a compiled use.
    pub fn get(&self, id: exact_plan::ComponentUsesId) -> Option<(&Path, [u32; 2])> {
        let (file, range) = self.ranges.get(id.0 as usize)?.call;
        Some((&self.paths[file as usize], range))
    }

    /// The authored extent of each compiled use, in use order.
    pub fn calls(&self) -> impl Iterator<Item = (&Path, [u32; 2])> {
        self.ranges.iter().map(|use_site| {
            let (file, range) = use_site.call;
            (self.paths[file as usize].as_path(), range)
        })
    }

    /// The enclosing callers, innermost first, when the call has one authored expansion.
    pub fn enclosing(
        &self,
        id: exact_plan::ComponentUsesId,
    ) -> Option<impl Iterator<Item = (&Path, [u32; 2])>> {
        let enclosing = self.ranges.get(id.0 as usize)?.enclosing.as_deref()?;
        Some(
            enclosing
                .iter()
                .map(|&(file, range)| (self.paths[file as usize].as_path(), range)),
        )
    }
}

impl SourceMap {
    /// Whether lowering enabled caller capture, even when the plan has no uses.
    pub fn captures_callers(&self) -> bool {
        self.sites.captures_callers()
    }

    /// The number of caller extents captured during lowering.
    pub fn component_use_count(&self) -> usize {
        self.sites.component_uses.len()
    }

    /// The total caller records in the inline expansion and compiled use tables.
    pub fn caller_record_count(&self) -> usize {
        self.component_use_count()
            + self
                .sites
                .instances
                .iter()
                .filter(|instance| instance.parent.is_some() && instance.span.is_some())
                .count()
    }

    /// Translate caller extents before the compiler's sources are dropped.
    pub fn component_locations(&self) -> Result<ComponentLocations, String> {
        let mut table = ComponentLocations::default();
        if self.sites.component_uses.is_empty() {
            return Ok(table);
        }
        let instances = &self.sites.instances;
        let mut expansions = std::collections::BTreeMap::new();
        let mut callers = std::collections::HashMap::new();
        for (index, instance) in instances.iter().enumerate() {
            if instance.parent.is_some() {
                callers
                    .entry(instance.component.as_str())
                    .and_modify(|caller| *caller = None)
                    .or_insert(Some(index as u32));
            }
            if let Some(span) = instance.span {
                expansions
                    .entry(span)
                    .and_modify(|parent| *parent = None)
                    .or_insert(instance.parent);
            }
        }
        let mut files = std::collections::HashMap::new();
        let mut lines = Default::default();
        let mut location = |span: Span, end: Span| -> Result<FileRange, String> {
            let file = match files.entry(span.source_id) {
                std::collections::hash_map::Entry::Occupied(entry) => *entry.get(),
                std::collections::hash_map::Entry::Vacant(entry) => {
                    let path = self.public_name(span)?;
                    let index = table.paths.len() as u32;
                    table.paths.push(path.into());
                    *entry.insert(index)
                }
            };
            let range = self.source_range(span, end, &mut lines)?;
            Ok((file, range))
        };
        for &(span, _) in &self.sites.component_uses {
            let call = location(span, self.end(span))?;
            let enclosing = (|| {
                let mut parent = expansions.get(&span).copied().flatten()?;
                let mut enclosing = Vec::new();
                // Only the app root ends the chain. A shared body's root joins
                // its caller when exactly one instance mounts that component.
                while parent != 0 {
                    if enclosing.len() >= instances.len() {
                        return None;
                    }
                    let mut instance = &instances[parent as usize];
                    if instance.parent.is_none() {
                        let caller = callers
                            .get(instance.component.as_str())
                            .copied()
                            .flatten()?;
                        instance = &instances[caller as usize];
                    }
                    let span = instance.span?;
                    enclosing.push(location(span, self.end(span)).ok()?);
                    parent = instance.parent?;
                }
                Some(enclosing.into_boxed_slice())
            })();
            table.ranges.push(UseLocation { call, enclosing });
        }
        Ok(table)
    }
}
