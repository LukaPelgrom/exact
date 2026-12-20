//! Exact release body membership (LLP 1172.008.002 D1).
use alloc::{collections::BTreeSet, vec::Vec};

fn offset(data: &[u8]) -> Result<u32, &'static str> {
    u32::try_from(data.len()).map_err(|_| "linked body index exceeds 4 GiB")
}

fn key(wire: &[u8]) -> [u8; 16] {
    crate::sha256(wire)[..16].try_into().unwrap()
}

fn number(bytes: &mut &[u8]) -> usize {
    u32::from_le_bytes(bytes.split_off(..4).unwrap().try_into().unwrap()) as usize
}

pub struct Index {
    pub directory: Vec<[u32; 2]>,
    pub data: Vec<u8>,
    pub hashed: bool,
}

/// Equal-length bodies often vary only in one operand. Store that window
/// directly when it is no wider than a digest. Keep the common ends once.
pub fn encode(bodies: &BTreeSet<impl core::borrow::Borrow<[u8]>>) -> Result<Index, &'static str> {
    // A stable sort keeps the binary-search order within each length.
    let mut sorted: Vec<_> = bodies.iter().map(|body| body.borrow()).collect();
    sorted.sort_by_key(|w| w.len());
    let mut hashed = false;
    let mut directory = Vec::new();
    let mut data = Vec::new();
    for group in sorted.chunk_by_mut(|a, b| a.len() == b.len()) {
        let first = group[0];
        directory.push([offset(first)?, offset(&data)?]);
        if group.len() == 1 {
            data.extend_from_slice(first);
            continue;
        }
        let mut lo = first.len();
        let mut hi = 0;
        for wire in &group[1..] {
            let mut pairs = first.iter().zip(*wire);
            lo = lo.min(pairs.position(|(a, b)| a != b).unwrap());
            hi = hi.max(first.iter().zip(*wire).rposition(|(a, b)| a != b).unwrap() + 1);
            if lo == 0 && hi == first.len() {
                break;
            }
        }
        let width = hi - lo;
        if width > 16 {
            let start = data.len();
            data.extend_from_slice(&u32::MAX.to_le_bytes());
            // Both formats have an eight-byte header. Compare the actual payloads.
            let literal = (first.len() - width).saturating_add(width.saturating_mul(group.len()));
            if indexed(group, &mut data, literal)? {
                hashed = true;
                continue;
            }
            data.truncate(start);
        }
        data.extend_from_slice(&(lo as u32).to_le_bytes());
        data.extend_from_slice(&(hi as u32).to_le_bytes());
        data.extend_from_slice(&first[..lo]);
        data.extend_from_slice(&first[hi..]);
        for wire in group {
            data.extend_from_slice(&wire[lo..hi]);
        }
    }
    offset(&data)?;
    Ok(Index {
        directory,
        data,
        hashed,
    })
}

// A digest selects a row. Even a colliding candidate must match every byte.
// A row stores a template offset and the runs where it differs from that template.
fn indexed(group: &mut [&[u8]], data: &mut Vec<u8>, literal: usize) -> Result<bool, &'static str> {
    let count = u32::try_from(group.len()).map_err(|_| "too many linked bodies")?;
    data.extend_from_slice(&count.to_le_bytes());

    let start = data.len();
    let (mut rows, templates) = template_rows(group, data, usize::MAX)?;
    // Each row also needs a four-byte offset and a 16-byte key.
    if (data.len() - start).saturating_add(group.len().saturating_mul(4 + 16)) >= literal {
        return Ok(false);
    }
    // Leading operands can separate wires with a common tail. Only literal
    // lookup needs the group in wire order, so we can sort it in place here.
    if templates > 1 {
        group.sort_unstable_by(|a, b| a.iter().rev().cmp(b.iter().rev()));
        let end = data.len();
        let forward = data.split_off(start);
        match template_rows(group, data, end) {
            Ok((candidate, _)) if data.len() - start < forward.len() => rows = candidate,
            _ => {
                data.truncate(start);
                data.extend_from_slice(&forward);
            }
        }
    }
    let mut rows: Vec<_> = rows.into_iter().map(|(wire, at)| (key(wire), at)).collect();
    rows.sort_unstable();
    for (_, at) in &rows {
        data.extend_from_slice(&at.to_le_bytes());
    }
    for (digest, _) in rows {
        data.extend_from_slice(&digest);
    }
    Ok(true)
}

fn template_rows<'a>(
    group: &[&'a [u8]],
    data: &mut Vec<u8>,
    end: usize,
) -> Result<(Vec<(&'a [u8], u32)>, usize), &'static str> {
    let mut rows = Vec::with_capacity(group.len());
    let mut templates = 0;
    let mut template = &[][..];
    let mut base = 0u32;
    for &wire in group {
        if data.len() >= end {
            return Err("template rows reached the forward encoding size");
        }
        let at = offset(data)?;
        data.extend_from_slice(&base.to_le_bytes());
        let mut i = 0;
        while i < template.len() {
            let same = wire[i..]
                .iter()
                .zip(&template[i..])
                .take_while(|(a, b)| a == b)
                .count();
            i += same;
            let diff = wire[i..]
                .iter()
                .zip(&template[i..])
                .take_while(|(a, b)| a != b)
                .count();
            put(data, same);
            put(data, diff);
            data.extend_from_slice(&wire[i..i + diff]);
            i += diff;
        }
        if template.is_empty() || data.len() - at as usize >= wire.len() / 2 {
            data.truncate(at as usize);
            base = at.checked_add(4).ok_or("linked body index exceeds 4 GiB")?;
            template = wire;
            templates += 1;
            data.extend_from_slice(&base.to_le_bytes());
            data.extend_from_slice(wire);
        }
        rows.push((wire, at));
    }
    Ok((rows, templates))
}

fn put(data: &mut Vec<u8>, n: usize) {
    if n < 255 {
        data.push(n as u8);
    } else {
        data.push(255);
        data.extend_from_slice(&(n as u32).to_le_bytes());
    }
}

fn size(bytes: &mut &[u8]) -> usize {
    match *bytes.split_off_first().unwrap() {
        255 => number(bytes),
        n => n as usize,
    }
}

fn matches(data: &[u8], at: usize, mut wire: &[u8]) -> bool {
    let mut row = &data[at..];
    let base = number(&mut row);
    let mut template = &data[base..][..wire.len()];
    if base == at + 4 {
        return template == wire;
    }
    while !wire.is_empty() {
        let same = size(&mut row);
        let diff = size(&mut row);
        if wire[..same] != template[..same]
            || &wire[same..same + diff] != row.split_off(..diff).unwrap()
        {
            return false;
        }
        wire = &wire[same + diff..];
        template = &template[same + diff..];
    }
    true
}

// All offsets and lengths come from the linked index. Only the wire is untrusted.
pub fn contains<const HASHED: bool>(groups: &[[u32; 2]], data: &[u8], wire: &[u8]) -> bool {
    let Ok(i) = groups.binary_search_by_key(&wire.len(), |g| g[0] as usize) else {
        return false;
    };
    let end = groups.get(i + 1).map_or(data.len(), |g| g[1] as usize);
    let mut bytes = &data[groups[i][1] as usize..end];
    if bytes.len() == wire.len() {
        return bytes == wire;
    }
    let lo = number(&mut bytes);
    if lo == u32::MAX as usize {
        if !HASHED {
            return false;
        }
        let count = number(&mut bytes);
        let (rows, keys) = bytes.split_at(bytes.len() - count * 16);
        let offsets = &rows[rows.len() - count * 4..];
        let (keys, _) = keys.as_chunks::<16>();
        let digest = key(wire);
        let first = keys.partition_point(|k| k < &digest);
        return keys[first..]
            .iter()
            .take_while(|k| **k == digest)
            .enumerate()
            .any(|(i, _)| {
                let at = number(&mut &offsets[(first + i) * 4..]);
                matches(data, at, wire)
            });
    }
    let hi = number(&mut bytes);
    if !wire.starts_with(bytes.split_off(..lo).unwrap())
        || !wire.ends_with(bytes.split_off(..wire.len() - hi).unwrap())
    {
        return false;
    }
    let width = hi - lo;

    let mut start = 0;
    let mut end = bytes.len() / width;
    while start < end {
        let mid = (start + end) / 2;
        match bytes[mid * width..][..width].cmp(&wire[lo..hi]) {
            core::cmp::Ordering::Less => start = mid + 1,
            core::cmp::Ordering::Greater => end = mid,
            core::cmp::Ordering::Equal => return true,
        }
    }
    false
}

#[cfg(test)]
mod tests;
