//! Build-time vector catalogue. Hosts receive bounded records.
pub mod lower;
pub mod record;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Catalogue {
    Desktop,
    Android,
    Uikit,
}

/// GTK needs a literal name and fixed geometry.
pub fn bake(plan: &exact_plan::Plan) -> Result<Vec<u8>, String> {
    bake_catalogue(plan, Catalogue::Desktop)
}

/// Android reads the name from the scene and draws fixed geometry.
pub fn bake_android(plan: &exact_plan::Plan) -> Result<Vec<u8>, String> {
    bake_catalogue(plan, Catalogue::Android)
}

/// UIKit and AppKit also read bound names and update retained shape layers from the scene.
pub fn bake_uikit(plan: &exact_plan::Plan) -> Result<Vec<u8>, String> {
    bake_catalogue(plan, Catalogue::Uikit)
}

/// App-owned catalogue: entry count, then (site, byte count, bytes).
/// A zero byte count names an earlier site instead. Paint row sites are relative to the root.
/// Refusals are collected before any bytes are published.
fn bake_catalogue(plan: &exact_plan::Plan, catalogue: Catalogue) -> Result<Vec<u8>, String> {
    use std::hash::BuildHasher;
    let (records, refused) = lower::lower_catalogue_inner::<false>(plan, None, catalogue);
    if !refused.is_empty() {
        return Err(refused
            .iter()
            .map(|r| format!("svg plan node {}: {}; {}", r.site, r.what, r.fix))
            .collect::<Vec<_>>()
            .join("\n"));
    }
    let count = u32::try_from(records.len())
        .map_err(|_| "vector catalogue has more than u32::MAX records; split the app".to_owned())?;
    let mut bytes = Vec::with_capacity(4 + records.len() * 64);
    bytes.extend_from_slice(&count.to_le_bytes());
    let mut scratch = Vec::new();
    let mut chain: Vec<(usize, usize, u32, usize)> = Vec::with_capacity(records.len());
    let mut buckets = std::collections::HashMap::<u64, usize>::with_capacity(records.len());
    for mut r in records {
        for row in &mut r.record.rows {
            row.site -= r.site;
        }
        record::try_encode_into(&r.record, &mut scratch)
            .map_err(|error| format!("svg plan node {}: {error}", r.site))?;
        bytes.extend_from_slice(&r.site.to_le_bytes());
        let hash = buckets.hasher().hash_one(&scratch);
        let mut idx = buckets.get(&hash).copied().unwrap_or(usize::MAX);
        let found = std::iter::from_fn(|| {
            let &(off, len, site, next) = chain.get(idx)?;
            idx = next;
            Some((off, len, site))
        })
        .find_map(|(off, len, site)| (&bytes[off..off + len] == scratch.as_slice()).then_some(site));
        if let Some(site) = found {
            bytes.extend_from_slice(&0u32.to_le_bytes());
            bytes.extend_from_slice(&site.to_le_bytes());
        } else {
            let len = u32::try_from(scratch.len()).map_err(|_| {
                format!("svg plan node {}: encoded record exceeds u32::MAX bytes; simplify the svg", r.site)
            })?;
            bytes.extend_from_slice(&len.to_le_bytes());
            let off = bytes.len();
            bytes.extend_from_slice(&scratch);
            chain.push((off, scratch.len(), r.site, buckets.insert(hash, chain.len()).unwrap_or(usize::MAX)));
        }
    }
    Ok(bytes)
}
