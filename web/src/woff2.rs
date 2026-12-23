//! Encode one declared face as [WOFF2](https://www.w3.org/TR/WOFF2/).
//! Transforming `glyf` and `loca` (§5.1, §5.3) saved about 6% on two variable
//! faces. We keep `hmtx` intact since its transform saved at most another 1.2%.

use std::io::Write as _;

/// The table tags a directory entry names by index (§4.1). Index 63 precedes an explicit tag.
const KNOWN: [&[u8; 4]; 63] = [
    b"cmap", b"head", b"hhea", b"hmtx", b"maxp", b"name", b"OS/2", b"post", b"cvt ", b"fpgm",
    b"glyf", b"loca", b"prep", b"CFF ", b"VORG", b"EBDT", b"EBLC", b"gasp", b"hdmx", b"kern",
    b"LTSH", b"PCLT", b"VDMX", b"vhea", b"vmtx", b"BASE", b"GDEF", b"GPOS", b"GSUB", b"EBSC",
    b"JSTF", b"MATH", b"CBDT", b"CBLC", b"COLR", b"CPAL", b"SVG ", b"sbix", b"acnt", b"avar",
    b"bdat", b"bloc", b"bsln", b"cvar", b"fdsc", b"feat", b"fmtx", b"fvar", b"gvar", b"hsty",
    b"just", b"lcar", b"mort", b"morx", b"opbd", b"prop", b"trak", b"Zapf", b"Silf", b"Glat",
    b"Gloc", b"Feat", b"Sill",
];

struct Cursor<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Cursor<'a> {
    fn take(&mut self, len: usize) -> Option<&'a [u8]> {
        let taken = self.bytes.get(self.at..self.at.checked_add(len)?)?;
        self.at += len;
        Some(taken)
    }
    fn u8(&mut self) -> Option<u8> {
        self.take(1).map(|b| b[0])
    }
    fn u16(&mut self) -> Option<u16> {
        self.take(2).map(|b| u16::from_be_bytes([b[0], b[1]]))
    }
}

fn u16_at(bytes: &[u8], at: usize) -> Option<u16> {
    Cursor { bytes, at }.u16()
}

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    let b = bytes.get(at..at.checked_add(4)?)?;
    Some(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
}

/// The WOFF2 file for `sfnt`, a TrueType or OpenType font, or why it cannot be read.
pub(crate) fn encode(sfnt: &[u8]) -> Result<Vec<u8>, String> {
    let truncated = || "its table directory is truncated".to_string();
    let flavor = u32_at(sfnt, 0).ok_or_else(truncated)?;
    if flavor == u32::from_be_bytes(*b"ttcf") {
        return Err("it is a font collection, not one face".into());
    }
    if !matches!(&flavor.to_be_bytes(), b"\0\x01\0\0" | b"true" | b"OTTO") {
        return Err("its signature is unknown".into());
    }
    let count = usize::from(u16_at(sfnt, 4).ok_or_else(truncated)?);
    let mut tables = Vec::new();
    let mut ranges = Vec::new();
    for i in 0..count {
        let record = 12 + i * 16;
        let tag: [u8; 4] = sfnt
            .get(record..record + 4)
            .ok_or_else(truncated)?
            .try_into()
            .unwrap();
        let offset = u32_at(sfnt, record + 8).ok_or_else(truncated)? as usize;
        let length = u32_at(sfnt, record + 12).ok_or_else(truncated)? as usize;
        let data = offset
            .checked_add(length)
            .and_then(|end| sfnt.get(offset..end))
            .ok_or_else(|| {
                format!(
                    "its `{}` table runs past the file",
                    String::from_utf8_lossy(&tag)
                )
            })?;
        if length > 0 {
            ranges.push((offset, offset + length));
        }
        // A signature cannot survive re-encoding, so the encoder drops it (§5).
        if &tag != b"DSIG" {
            tables.push((tag, data));
        }
    }
    ranges.sort_unstable();
    let mut end = 12 + count * 16;
    for (start, next) in ranges {
        if start < end {
            return Err("its tables overlap".into());
        }
        end = next;
    }
    tables.sort_by_key(|(tag, _)| *tag);
    if tables.windows(2).any(|pair| pair[0].0 == pair[1].0) {
        return Err("its directory repeats a table tag".into());
    }
    let table = |name: &[u8; 4]| {
        tables
            .iter()
            .find(|(tag, _)| tag == name)
            .map(|(_, data)| *data)
    };
    let glyphs = table(b"maxp")
        .and_then(|maxp| u16_at(maxp, 4))
        .filter(|&n| n > 0)
        .ok_or("its `maxp` table gives no glyph count")?;
    let head = table(b"head")
        .filter(|head| head.len() >= 54)
        .ok_or("its `head` table is missing or truncated")?;
    let outlines = match (table(b"glyf"), table(b"loca")) {
        (Some(glyf), Some(loca)) => {
            let long = match u16_at(head, 50) {
                Some(0) => false,
                Some(1) => true,
                _ => return Err("its `loca` format is invalid".into()),
            };
            let glyf = transform_glyf(glyf, loca, glyphs, long)?;
            // Its header names the `loca` format a decoder rebuilds (§5.1).
            let loca_len = (usize::from(glyphs) + 1) * if glyf[7] == 1 { 4 } else { 2 };
            Some((glyf, loca_len))
        }
        (None, None) => None,
        _ => return Err("it has a `glyf` table without `loca`, or `loca` without `glyf`".into()),
    };
    let mut directory = Vec::new();
    let mut stream = Vec::new();
    for (tag, data) in &tables {
        match (tag, &outlines) {
            // `loca` is rebuilt from `glyf`, and its entry follows it (§4.1).
            (b"loca", Some(_)) => continue,
            (b"glyf", Some((glyf, loca_len))) => {
                entry(&mut directory, b"glyf", data.len(), Some(glyf.len()));
                entry(&mut directory, b"loca", *loca_len, Some(0));
                stream.extend_from_slice(glyf);
            }
            _ => {
                entry(&mut directory, tag, data.len(), None);
                let at = stream.len();
                stream.extend_from_slice(data);
                // Bit 11 marks a lossless modifying transform (§5).
                if tag == b"head" {
                    stream[at + 16] |= 0x08;
                    // `head` names the same `loca` format.
                    if let Some((glyf, _)) = &outlines {
                        stream[at + 51] = glyf[7];
                    }
                }
            }
        }
    }
    let encoder = brotlic::BrotliEncoderOptions::new()
        .quality(brotlic::Quality::best())
        .mode(brotlic::CompressionMode::Font)
        .size_hint(stream.len() as u32)
        .build()
        .map_err(|e| format!("Brotli rejected its settings: {e}"))?;
    let mut writer = brotlic::CompressorWriter::with_encoder(encoder, Vec::new());
    writer
        .write_all(&stream)
        .map_err(|e| format!("Brotli failed: {e}"))?;
    let compressed = writer
        .into_inner()
        .map_err(|e| format!("Brotli failed: {e}"))?;
    let padded = |len: usize| len.next_multiple_of(4);
    let sfnt_size = 12
        + 16 * tables.len()
        + tables
            .iter()
            .map(|(_, data)| padded(data.len()))
            .sum::<usize>();
    // Chrome refuses a file whose length is not padded to 4 bytes (§3).
    let length = padded(48 + directory.len() + compressed.len());
    let mut out = Vec::with_capacity(length);
    out.extend_from_slice(b"wOF2");
    out.extend_from_slice(&flavor.to_be_bytes());
    out.extend_from_slice(&(length as u32).to_be_bytes());
    out.extend_from_slice(&(tables.len() as u16).to_be_bytes());
    out.extend_from_slice(&[0, 0]);
    out.extend_from_slice(&(sfnt_size as u32).to_be_bytes());
    out.extend_from_slice(&(compressed.len() as u32).to_be_bytes());
    // Version 1.0, and no metadata or private blocks.
    out.extend_from_slice(&[0, 1, 0, 0]);
    out.extend_from_slice(&[0; 20]);
    out.extend_from_slice(&directory);
    out.extend_from_slice(&compressed);
    out.resize(length, 0);
    Ok(out)
}

/// A table directory entry (§4.1). Transform version 0 is the null transform
/// for every table except `glyf` and `loca`, where it is the transform.
fn entry(directory: &mut Vec<u8>, tag: &[u8; 4], original: usize, transformed: Option<usize>) {
    match KNOWN.iter().position(|known| *known == tag) {
        Some(index) => directory.push(index as u8),
        None => {
            directory.push(63);
            directory.extend_from_slice(tag);
        }
    }
    base128(directory, original as u32);
    if let Some(transformed) = transformed {
        base128(directory, transformed as u32);
    }
}

/// UIntBase128, shortest form (§3.1).
fn base128(out: &mut Vec<u8>, value: u32) {
    let groups = (32 - value.leading_zeros()).div_ceil(7).max(1);
    for group in (0..groups).rev() {
        let bits = (value >> (7 * group)) as u8 & 0x7f;
        out.push(if group > 0 { bits | 0x80 } else { bits });
    }
}

/// 255UInt16, shortest form (§3.1).
fn u255(out: &mut Vec<u8>, value: u16) {
    match value {
        0..253 => out.push(value as u8),
        253..506 => out.extend([255, (value - 253) as u8]),
        506..762 => out.extend([254, (value - 506) as u8]),
        _ => out.extend([253, (value >> 8) as u8, value as u8]),
    }
}

/// Encode a point as a flag and coordinate bytes (§5.2).
fn triplet(flags: &mut Vec<u8>, glyph: &mut Vec<u8>, on_curve: bool, dx: i32, dy: i32) {
    let (x, y) = (dx.unsigned_abs(), dy.unsigned_abs());
    let off_curve = if on_curve { 0 } else { 128 };
    let (x_sign, y_sign) = (u8::from(dx >= 0), u8::from(dy >= 0));
    let signs = x_sign + 2 * y_sign;
    let flag = if dx == 0 && y < 1280 {
        glyph.push(y as u8);
        ((y & 0xf00) >> 7) as u8 + y_sign
    } else if dy == 0 && x < 1280 {
        glyph.push(x as u8);
        10 + ((x & 0xf00) >> 7) as u8 + x_sign
    } else if x < 65 && y < 65 {
        glyph.push(((((x - 1) & 0xf) << 4) | ((y - 1) & 0xf)) as u8);
        20 + ((x - 1) & 0x30) as u8 + (((y - 1) & 0x30) >> 2) as u8 + signs
    } else if x < 769 && y < 769 {
        glyph.extend([(x - 1) as u8, (y - 1) as u8]);
        84 + 12 * (((x - 1) & 0x300) >> 8) as u8 + (((y - 1) & 0x300) >> 6) as u8 + signs
    } else if x < 4096 && y < 4096 {
        glyph.extend([(x >> 4) as u8, (((x & 0xf) << 4) | (y >> 8)) as u8, y as u8]);
        120 + signs
    } else {
        glyph.extend([(x >> 8) as u8, x as u8, (y >> 8) as u8, y as u8]);
        124 + signs
    };
    flags.push(off_curve + flag);
}

/// The transformed `glyf` table (§5.1), from the font's `glyf` and `loca`.
/// Short offsets become long when the glyphs a decoder rebuilds need them.
fn transform_glyf(glyf: &[u8], loca: &[u8], glyphs: u16, long: bool) -> Result<Vec<u8>, String> {
    let offset = |i: usize| {
        if long {
            u32_at(loca, 4 * i).map(|o| o as usize)
        } else {
            u16_at(loca, 2 * i).map(|o| 2 * usize::from(o))
        }
    };
    let count = usize::from(glyphs);
    let [mut contours, mut points, mut flags, mut glyph, mut composite, mut bboxes, mut instructions] =
        std::array::from_fn::<Vec<u8>, 7, _>(|_| Vec::new());
    let mut bbox_bitmap = vec![0u8; 4 * count.div_ceil(32)];
    let mut overlap = vec![0u8; count.div_ceil(8)];
    let mut overlaps = false;
    // A decoder writes each glyph its own way and pads it to 4 bytes (§5.1):
    // past 128 KiB, short offsets wrap.
    let mut rebuilt = 0;
    for g in 0..count {
        let bad = || format!("its glyph {g} is malformed");
        let (start, end) = (offset(g).ok_or_else(bad)?, offset(g + 1).ok_or_else(bad)?);
        let data = glyf.get(start..end).ok_or_else(bad)?;
        let bit = (g / 8, 0x80u8 >> (g % 8));
        let mut at = Cursor { bytes: data, at: 0 };
        let Some(header) = at.take(10) else {
            if data.is_empty() {
                contours.extend([0, 0]);
                continue;
            }
            return Err(bad());
        };
        let n = i16::from_be_bytes([header[0], header[1]]);
        let bbox = &header[2..10];
        if n < 0 {
            contours.extend([0xff, 0xff]);
            bbox_bitmap[bit.0] |= bit.1;
            bboxes.extend_from_slice(bbox);
            let mut hinted = false;
            loop {
                let component = u16_at(data, at.at).ok_or_else(bad)?;
                let args = if component & 0x0001 != 0 { 4 } else { 2 };
                let scale = match component {
                    c if c & 0x0008 != 0 => 2,
                    c if c & 0x0040 != 0 => 4,
                    c if c & 0x0080 != 0 => 8,
                    _ => 0,
                };
                composite.extend_from_slice(at.take(4 + args + scale).ok_or_else(bad)?);
                hinted |= component & 0x0100 != 0;
                if component & 0x0020 == 0 {
                    break;
                }
            }
            if hinted {
                let len = at.u16().ok_or_else(bad)?;
                u255(&mut glyph, len);
                instructions.extend_from_slice(at.take(len.into()).ok_or_else(bad)?);
            }
            // A composite glyph is rebuilt as it is stored.
            rebuilt += at.at.next_multiple_of(4);
            continue;
        }
        contours.extend(n.to_be_bytes());
        if n == 0 {
            if bbox.iter().any(|&b| b != 0) {
                return Err(bad());
            }
            continue;
        }
        let mut last = -1i32;
        for _ in 0..n {
            let end = i32::from(at.u16().ok_or_else(bad)?);
            if end <= last || end == i32::from(u16::MAX) {
                return Err(bad());
            }
            u255(&mut points, (end - last) as u16);
            last = end;
        }
        let total = (last + 1) as usize;
        let hints = at.u16().ok_or_else(bad)?;
        let hints = at.take(hints.into()).ok_or_else(bad)?;
        let mut point_flags = Vec::with_capacity(total);
        while point_flags.len() < total {
            let flag = at.u8().ok_or_else(bad)?;
            let repeat = if flag & 0x08 != 0 {
                at.u8().ok_or_else(bad)?
            } else {
                0
            };
            point_flags.extend(std::iter::repeat_n(flag, usize::from(repeat) + 1));
        }
        if point_flags.len() != total {
            return Err(bad());
        }
        // Coordinate deltas, x then y: short (bit 1 or 2) with a sign in bit 4
        // or 5, else the same as the previous (bit 4 or 5) or a full Int16.
        let mut deltas = |short: u8, same: u8| -> Option<Vec<i32>> {
            point_flags
                .iter()
                .map(|&flag| match (flag & short != 0, flag & same != 0) {
                    (true, positive) => at.u8().map(|d| {
                        if positive {
                            i32::from(d)
                        } else {
                            -i32::from(d)
                        }
                    }),
                    (false, true) => Some(0),
                    (false, false) => at.u16().map(|d| i32::from(d as i16)),
                })
                .collect()
        };
        let dx = deltas(0x02, 0x10).ok_or_else(bad)?;
        let dy = deltas(0x04, 0x20).ok_or_else(bad)?;
        let (mut x, mut y) = (0i32, 0i32);
        let mut bounds = [i32::MAX, i32::MAX, i32::MIN, i32::MIN];
        // The decoder's flags, a repeat count after one the next ones share,
        // and its coordinates: none when unchanged, a byte when short.
        let (mut size, mut last, mut repeats) = (12 + 2 * n as usize + hints.len(), 0x100, 0);
        for (i, ((flag, dx), dy)) in point_flags.iter().zip(dx).zip(dy).enumerate() {
            let mut kept = (flag & 0x01) | if i == 0 { flag & 0x40 } else { 0 };
            for (d, short, same) in [(dx, 0x02, 0x10), (dy, 0x04, 0x20)] {
                kept |= match d {
                    0 => same,
                    -255..=255 => short | if d > 0 { same } else { 0 },
                    _ => 0,
                };
                size += usize::from(d != 0) + usize::from(!(-255..=255).contains(&d));
            }
            if u16::from(kept) == last && repeats < 255 {
                repeats += 1;
            } else {
                size += 1 + usize::from(repeats > 0);
                (last, repeats) = (kept.into(), 0);
            }
            triplet(&mut flags, &mut glyph, flag & 0x01 != 0, dx, dy);
            (x, y) = (x + dx, y + dy);
            bounds = [
                bounds[0].min(x),
                bounds[1].min(y),
                bounds[2].max(x),
                bounds[3].max(y),
            ];
        }
        rebuilt += (size + usize::from(repeats > 0)).next_multiple_of(4);
        u255(&mut glyph, hints.len() as u16);
        instructions.extend_from_slice(hints);
        let written: Vec<u8> = bounds
            .iter()
            .flat_map(|&v| (v as i16).to_be_bytes())
            .collect();
        if written != bbox {
            bbox_bitmap[bit.0] |= bit.1;
            bboxes.extend_from_slice(bbox);
        }
        if point_flags[0] & 0x40 != 0 {
            overlap[bit.0] |= bit.1;
            overlaps = true;
        }
    }
    let long = long || rebuilt >= 1 << 17;
    let mut out = vec![0, 0, 0, u8::from(overlaps)];
    out.extend(glyphs.to_be_bytes());
    out.extend([0, u8::from(long)]);
    let bbox_len = bbox_bitmap.len() + bboxes.len();
    for len in [
        contours.len(),
        points.len(),
        flags.len(),
        glyph.len(),
        composite.len(),
        bbox_len,
        instructions.len(),
    ] {
        out.extend((len as u32).to_be_bytes());
    }
    for stream in [
        contours,
        points,
        flags,
        glyph,
        composite,
        bbox_bitmap,
        bboxes,
        instructions,
    ] {
        out.extend(stream);
    }
    if overlaps {
        out.extend(overlap);
    }
    Ok(out)
}

#[cfg(test)]
#[path = "woff2_tests.rs"]
mod tests;
