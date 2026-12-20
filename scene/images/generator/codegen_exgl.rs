//! Generates the fail-closed `EXGL` v1-v3 wire codecs for Rust, Swift, and Kotlin
//! from `scene/tables/exgl.json` (LLP 1236.000 D2, P11, P15).
use serde_json::Value;
use std::fmt::Write;

struct ExglSpec {
    magic_ascii: String,
    magic_bytes: [u8; 4],
    tail_magic_le: u32,
    min_version: u16,
    max_version: u16,
    flag_rtl: u16,
    deco_underline: u8,
    deco_line_through: u8,
    header_base_bytes: usize,
    line_bytes: usize,
    run_v1_bytes: usize,
    run_v3_bytes: usize,
    glyph_v1_bytes: usize,
    glyph_v2_bytes: usize,
}

fn field_width(ty: &str) -> usize {
    match ty {
        "u8" => 1,
        "u16" => 2,
        "u32" | "f32" | "u8[4]" => 4,
        "utf8" => 0,
        other => panic!("unknown exgl field type {other}"),
    }
}

fn sum_fields_for_version(section: &Value, version: u16) -> usize {
    section["fields"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|f| f[2].as_u64().unwrap() as u16 <= version)
        .map(|f| field_width(f[1].as_str().unwrap()))
        .sum()
}

fn parse_spec(table: &Value) -> ExglSpec {
    let magic_ascii = table["magic_ascii"].as_str().unwrap().to_owned();
    assert_eq!(magic_ascii.len(), 4, "exgl magic must be 4 ASCII bytes");
    let raw_bytes: Vec<u8> = table["magic_bytes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_u64().unwrap() as u8)
        .collect();
    assert_eq!(raw_bytes.as_slice(), magic_ascii.as_bytes());
    let magic_bytes: [u8; 4] = raw_bytes.try_into().unwrap();
    let magic_le = u32::from_le_bytes(magic_bytes);
    assert_eq!(table["magic_le"].as_u64().unwrap() as u32, magic_le);
    let tail_magic_le = table["tail_magic_le"].as_u64().unwrap() as u32;
    let versions: Vec<u16> =
        table["versions"].as_array().unwrap().iter().map(|v| v.as_u64().unwrap() as u16).collect();
    let min_version = table["min_version"].as_u64().unwrap() as u16;
    let max_version = table["max_version"].as_u64().unwrap() as u16;
    assert_eq!(versions, (min_version..=max_version).collect::<Vec<_>>());
    let flag_rtl = table["flags"]["rtl"].as_u64().unwrap() as u16;
    let deco_underline = table["decorations"]["underline"].as_u64().unwrap() as u8;
    let deco_line_through = table["decorations"]["line_through"].as_u64().unwrap() as u8;

    let header_base_bytes = table["header"]["base_bytes"].as_u64().unwrap() as usize;
    let line_bytes = table["line"]["bytes"].as_u64().unwrap() as usize;
    let run_v1_bytes = table["run"]["v1_bytes"].as_u64().unwrap() as usize;
    let run_v3_bytes = table["run"]["v3_bytes"].as_u64().unwrap() as usize;
    let glyph_v1_bytes = table["glyph"]["v1_bytes"].as_u64().unwrap() as usize;
    let glyph_v2_bytes = table["glyph"]["v2_bytes"].as_u64().unwrap() as usize;

    assert_eq!(sum_fields_for_version(&table["header"], 1), header_base_bytes);
    assert_eq!(sum_fields_for_version(&table["line"], 1), line_bytes);
    assert_eq!(sum_fields_for_version(&table["run"], 1), run_v1_bytes);
    assert_eq!(sum_fields_for_version(&table["run"], 2), run_v1_bytes);
    assert_eq!(sum_fields_for_version(&table["run"], 3), run_v3_bytes);
    assert_eq!(sum_fields_for_version(&table["glyph"], 1), glyph_v1_bytes);
    assert_eq!(sum_fields_for_version(&table["glyph"], 2), glyph_v2_bytes);
    assert_eq!(sum_fields_for_version(&table["glyph"], 3), glyph_v2_bytes);

    ExglSpec {
        magic_ascii,
        magic_bytes,
        tail_magic_le,
        min_version,
        max_version,
        flag_rtl,
        deco_underline,
        deco_line_through,
        header_base_bytes,
        line_bytes,
        run_v1_bytes,
        run_v3_bytes,
        glyph_v1_bytes,
        glyph_v2_bytes,
    }
}

pub(super) fn generate(table: &Value) -> (String, String, String) {
    let spec = parse_spec(table);
    (generate_rust(&spec), generate_swift(&spec), generate_kotlin(&spec))
}

fn generate_rust(spec: &ExglSpec) -> String {
    let [m0, m1, m2, m3] = spec.magic_bytes;
    let mut out = String::new();
    writeln!(
        out,
        r#"// Generated from scene/tables/exgl.json (LLP 1236.000 D2). Do not edit directly.
use alloc::{{string::String, vec::Vec}};

pub const EXGL_MAGIC: [u8; 4] = [{m0}, {m1}, {m2}, {m3}];
pub const GLYPH_TAIL_MAGIC: u32 = 0x{tail_magic:08X};
pub const FLAG_RTL: u16 = {flag_rtl};
pub const DECO_UNDERLINE: u8 = {deco_underline};
pub const DECO_LINE_THROUGH: u8 = {deco_line_through};
pub const MIN_VERSION: u16 = {min_ver};
pub const MAX_VERSION: u16 = {max_ver};
pub const HEADER_BASE_BYTES: usize = {header_base};
pub const LINE_BYTES: usize = {line_bytes};
pub const RUN_V1_BYTES: usize = {run_v1};
pub const RUN_V3_BYTES: usize = {run_v3};
pub const GLYPH_V1_BYTES: usize = {glyph_v1};
pub const GLYPH_V2_BYTES: usize = {glyph_v2};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ExglGlyph {{
    pub gid: u16,
    pub x: f32,
    pub y: f32,
    pub advance: f32,
    pub source_start: u32,
    pub source_end: u32,
}}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ExglRun {{
    pub face_index: u32,
    pub size_bits: u32,
    pub color_rgba: u32,
    pub decorations: u8,
    pub glyphs: Vec<ExglGlyph>,
}}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ExglLine {{
    pub origin_x: f32,
    pub origin_y: f32,
    pub baseline: f32,
    pub used: f32,
    pub height: f32,
    pub runs: Vec<ExglRun>,
}}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ExglDocument {{
    pub version: u16,
    pub rtl: bool,
    pub source_text: String,
    pub lines: Vec<ExglLine>,
}}

/// Encode a document into raw little-endian EXGL v3 bytes.
pub fn encode_v3(doc: &ExglDocument) -> Vec<u8> {{
    let text_bytes = doc.source_text.as_bytes();
    let total_runs: usize = doc.lines.iter().map(|l| l.runs.len()).sum();
    let total_glyphs: usize = doc
        .lines
        .iter()
        .flat_map(|l| l.runs.iter())
        .map(|r| r.glyphs.len())
        .sum();
    let mut out = Vec::with_capacity(
        HEADER_BASE_BYTES
            + 4
            + text_bytes.len()
            + doc.lines.len() * LINE_BYTES
            + total_runs * RUN_V3_BYTES
            + total_glyphs * GLYPH_V2_BYTES,
    );
    out.extend_from_slice(&EXGL_MAGIC);
    out.extend_from_slice(&MAX_VERSION.to_le_bytes());
    let flags: u16 = if doc.rtl {{ FLAG_RTL }} else {{ 0 }};
    out.extend_from_slice(&flags.to_le_bytes());
    out.extend_from_slice(&(doc.lines.len() as u32).to_le_bytes());
    out.extend_from_slice(&(text_bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(text_bytes);
    for line in &doc.lines {{
        out.extend_from_slice(&line.origin_x.to_le_bytes());
        out.extend_from_slice(&line.origin_y.to_le_bytes());
        out.extend_from_slice(&line.baseline.to_le_bytes());
        out.extend_from_slice(&line.used.to_le_bytes());
        out.extend_from_slice(&line.height.to_le_bytes());
        out.extend_from_slice(&(line.runs.len() as u32).to_le_bytes());
        for run in &line.runs {{
            out.extend_from_slice(&run.face_index.to_le_bytes());
            out.extend_from_slice(&run.size_bits.to_le_bytes());
            out.extend_from_slice(&run.color_rgba.to_le_bytes());
            out.push(run.decorations);
            out.extend_from_slice(&(run.glyphs.len() as u32).to_le_bytes());
            for g in &run.glyphs {{
                out.extend_from_slice(&g.gid.to_le_bytes());
                out.extend_from_slice(&g.x.to_le_bytes());
                out.extend_from_slice(&g.y.to_le_bytes());
                out.extend_from_slice(&g.advance.to_le_bytes());
                out.extend_from_slice(&g.source_start.to_le_bytes());
                out.extend_from_slice(&g.source_end.to_le_bytes());
            }}
        }}
    }}
    out
}}

/// Encode a document into raw little-endian EXGL v2 bytes (rich glyphs, no color/decoration).
pub fn encode_v2(doc: &ExglDocument) -> Vec<u8> {{
    let text_bytes = doc.source_text.as_bytes();
    let total_runs: usize = doc.lines.iter().map(|l| l.runs.len()).sum();
    let total_glyphs: usize = doc
        .lines
        .iter()
        .flat_map(|l| l.runs.iter())
        .map(|r| r.glyphs.len())
        .sum();
    let mut out = Vec::with_capacity(
        HEADER_BASE_BYTES
            + 4
            + text_bytes.len()
            + doc.lines.len() * LINE_BYTES
            + total_runs * RUN_V1_BYTES
            + total_glyphs * GLYPH_V2_BYTES,
    );
    out.extend_from_slice(&EXGL_MAGIC);
    out.extend_from_slice(&2u16.to_le_bytes());
    let flags: u16 = if doc.rtl {{ FLAG_RTL }} else {{ 0 }};
    out.extend_from_slice(&flags.to_le_bytes());
    out.extend_from_slice(&(doc.lines.len() as u32).to_le_bytes());
    out.extend_from_slice(&(text_bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(text_bytes);
    for line in &doc.lines {{
        out.extend_from_slice(&line.origin_x.to_le_bytes());
        out.extend_from_slice(&line.origin_y.to_le_bytes());
        out.extend_from_slice(&line.baseline.to_le_bytes());
        out.extend_from_slice(&line.used.to_le_bytes());
        out.extend_from_slice(&line.height.to_le_bytes());
        out.extend_from_slice(&(line.runs.len() as u32).to_le_bytes());
        for run in &line.runs {{
            out.extend_from_slice(&run.face_index.to_le_bytes());
            out.extend_from_slice(&run.size_bits.to_le_bytes());
            out.extend_from_slice(&(run.glyphs.len() as u32).to_le_bytes());
            for g in &run.glyphs {{
                out.extend_from_slice(&g.gid.to_le_bytes());
                out.extend_from_slice(&g.x.to_le_bytes());
                out.extend_from_slice(&g.y.to_le_bytes());
                out.extend_from_slice(&g.advance.to_le_bytes());
                out.extend_from_slice(&g.source_start.to_le_bytes());
                out.extend_from_slice(&g.source_end.to_le_bytes());
            }}
        }}
    }}
    out
}}

/// Append raw little-endian EXGL v1 bytes (fast glyph-only path) into `out`.
pub fn encode_v1(lines: &[ExglLine], out: &mut Vec<u8>) {{
    let total_runs: usize = lines.iter().map(|l| l.runs.len()).sum();
    let total_glyphs: usize = lines
        .iter()
        .flat_map(|l| l.runs.iter())
        .map(|r| r.glyphs.len())
        .sum();
    out.reserve(
        HEADER_BASE_BYTES
            + lines.len() * LINE_BYTES
            + total_runs * RUN_V1_BYTES
            + total_glyphs * GLYPH_V1_BYTES,
    );
    out.extend_from_slice(&EXGL_MAGIC);
    out.extend_from_slice(&MIN_VERSION.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&(lines.len() as u32).to_le_bytes());
    for line in lines {{
        out.extend_from_slice(&line.origin_x.to_le_bytes());
        out.extend_from_slice(&line.origin_y.to_le_bytes());
        out.extend_from_slice(&line.baseline.to_le_bytes());
        out.extend_from_slice(&line.used.to_le_bytes());
        out.extend_from_slice(&line.height.to_le_bytes());
        out.extend_from_slice(&(line.runs.len() as u32).to_le_bytes());
        for run in &line.runs {{
            out.extend_from_slice(&run.face_index.to_le_bytes());
            out.extend_from_slice(&run.size_bits.to_le_bytes());
            out.extend_from_slice(&(run.glyphs.len() as u32).to_le_bytes());
            for g in &run.glyphs {{
                out.extend_from_slice(&g.gid.to_le_bytes());
                out.extend_from_slice(&g.x.to_le_bytes());
                out.extend_from_slice(&g.y.to_le_bytes());
            }}
        }}
    }}
}}

/// Encode arbitrary bytes as standard RFC 4648 base64 without line breaks.
pub fn encode_base64(input: &[u8]) -> String {{
    const TABLE: &[u8; 64] =
        b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = Vec::with_capacity(input.len().div_ceil(3) * 4);
    let mut chunks = input.chunks_exact(3);
    for chunk in &mut chunks {{
        let n = (u32::from(chunk[0]) << 16) | (u32::from(chunk[1]) << 8) | u32::from(chunk[2]);
        out.extend_from_slice(&[
            TABLE[((n >> 18) & 63) as usize],
            TABLE[((n >> 12) & 63) as usize],
            TABLE[((n >> 6) & 63) as usize],
            TABLE[(n & 63) as usize],
        ]);
    }}
    match chunks.remainder() {{
        [a] => {{
            let n = u32::from(*a) << 16;
            out.extend_from_slice(&[
                TABLE[((n >> 18) & 63) as usize],
                TABLE[((n >> 12) & 63) as usize],
                b'=',
                b'=',
            ]);
        }}
        [a, b] => {{
            let n = (u32::from(*a) << 16) | (u32::from(*b) << 8);
            out.extend_from_slice(&[
                TABLE[((n >> 18) & 63) as usize],
                TABLE[((n >> 12) & 63) as usize],
                TABLE[((n >> 6) & 63) as usize],
                b'=',
            ]);
        }}
        _ => {{}}
    }}
    String::from_utf8(out).expect("ASCII base64 is valid UTF-8")
}}

const B64_INVALID: u8 = 0xFF;

const B64_LUT: [u8; 256] = {{
    let mut t = [B64_INVALID; 256];
    let mut i = 0usize;
    while i < 26 {{
        t[b'A' as usize + i] = i as u8;
        t[b'a' as usize + i] = (i + 26) as u8;
        i += 1;
    }}
    let mut d = 0usize;
    while d < 10 {{
        t[b'0' as usize + d] = (d + 52) as u8;
        d += 1;
    }}
    t[b'+' as usize] = 62;
    t[b'/' as usize] = 63;
    t
}};

#[inline]
fn invalid_b64_quartet(chunk: &[u8]) -> &'static str {{
    if B64_LUT[chunk[0] as usize] < 64 && B64_LUT[chunk[1] as usize] < 64
        && (chunk[2] == b'=' || (B64_LUT[chunk[2] as usize] < 64 && chunk[3] == b'='))
    {{
        return "invalid base64 padding";
    }}
    "invalid base64 digit"
}}

#[inline]
fn decode_last_quartet(chunk: &[u8], out: &mut [u8; 3]) -> Result<usize, &'static str> {{
    let a = B64_LUT[chunk[0] as usize];
    let b = B64_LUT[chunk[1] as usize];
    if (a | b) >= 64 {{
        return Err("invalid base64 digit");
    }}
    if chunk[2] == b'=' {{
        if chunk[3] != b'=' || (b & 0x0F) != 0 {{
            return Err("invalid base64 padding");
        }}
        out[0] = (a << 2) | (b >> 4);
        Ok(1)
    }} else {{
        let c = B64_LUT[chunk[2] as usize];
        if c >= 64 {{
            return Err("invalid base64 digit");
        }}
        if chunk[3] == b'=' {{
            if (c & 0x03) != 0 {{
                return Err("invalid base64 padding");
            }}
            out[0] = (a << 2) | (b >> 4);
            out[1] = (b << 4) | (c >> 2);
            Ok(2)
        }} else {{
            let d = B64_LUT[chunk[3] as usize];
            if d >= 64 {{
                return Err("invalid base64 digit");
            }}
            out[0] = (a << 2) | (b >> 4);
            out[1] = (b << 4) | (c >> 2);
            out[2] = (c << 6) | d;
            Ok(3)
        }}
    }}
}}

#[inline]
fn decode_triplet(chunk: &[u8]) -> Result<[u8; 3], &'static str> {{
    let a = B64_LUT[chunk[0] as usize];
    let b = B64_LUT[chunk[1] as usize];
    let c = B64_LUT[chunk[2] as usize];
    let d = B64_LUT[chunk[3] as usize];
    if (a | b | c | d) >= 64 {{
        return Err(invalid_b64_quartet(chunk));
    }}
    Ok([(a << 2) | (b >> 4), (b << 4) | (c >> 2), (c << 6) | d])
}}

fn base64_bytes(input: &str) -> Result<&[u8], &'static str> {{
    if input.is_empty() || input.len() % 4 != 0 {{
        return Err("invalid base64 length");
    }}
    Ok(input.as_bytes())
}}

// Both readers validate the same records. Only collecting readers build a document.
trait Wire {{
    const COLLECT: bool;
    fn remaining(&self) -> usize;
    fn take(&mut self, n: usize) -> Result<&[u8], &'static str>;
    fn text(&mut self, len: usize) -> Result<String, &'static str>;
    fn skip_validated(&mut self, n: usize) -> Result<bool, &'static str>;
}}

impl Wire for &[u8] {{
    const COLLECT: bool = true;
    fn skip_validated(&mut self, _: usize) -> Result<bool, &'static str> {{
        Ok(false)
    }}
    fn remaining(&self) -> usize {{
        self.len()
    }}
    fn take(&mut self, n: usize) -> Result<&[u8], &'static str> {{
        self.split_off(..n).ok_or("truncated u32")
    }}
    fn text(&mut self, len: usize) -> Result<String, &'static str> {{
        let bytes = self.split_off(..len).ok_or("truncated source_text")?;
        core::str::from_utf8(bytes).map(String::from).map_err(|_| "invalid utf-8 source_text")
    }}
}}

struct Base64Cursor<'a, const COLLECT: bool> {{
    encoded: &'a [u8],
    replay: bool,
    remaining: usize,
    buf: [u8; 768],
    pos: usize,
    end: usize,
}}

impl<'a, const COLLECT: bool> Base64Cursor<'a, COLLECT> {{
    fn new(input: &'a str) -> Result<Self, &'static str> {{
        let encoded = base64_bytes(input)?;
        let pad = match encoded {{
            [.., b'=', b'='] => 2,
            [.., b'='] => 1,
            _ => 0,
        }};
        Ok(Self {{
            encoded,
            replay: false,
            remaining: encoded.len() / 4 * 3 - pad,
            buf: [0; 768],
            pos: 0,
            end: 0,
        }})
    }}

    fn refill(&mut self, n: usize) -> Result<(), &'static str> {{
        self.buf.copy_within(self.pos..self.end, 0);
        self.end -= self.pos;
        self.pos = 0;
        // During replay the next field can be followed by a large span of skipped glyphs.
        let room = if self.replay {{
            (n - self.end).div_ceil(3)
        }} else {{
            (self.buf.len() - self.end) / 3
        }};
        let count = room.min(self.encoded.len() / 4 - 1);
        let (body, rest) = self.encoded.split_at(count * 4);
        for (src, dst) in body.chunks_exact(4).zip(self.buf[self.end..].chunks_exact_mut(3)) {{
            dst.copy_from_slice(&decode_triplet(src)?);
        }}
        self.end += count * 3;
        self.encoded = rest;
        if count < room {{
            let mut tail = [0; 3];
            let n = decode_last_quartet(rest, &mut tail)?;
            self.buf[self.end..self.end + n].copy_from_slice(&tail[..n]);
            self.end += n;
            self.encoded = &[];
        }}
        Ok(())
    }}
}}

impl<const COLLECT: bool> Wire for Base64Cursor<'_, COLLECT> {{
    const COLLECT: bool = COLLECT;
    fn skip_validated(&mut self, n: usize) -> Result<bool, &'static str> {{
        if !self.replay {{
            return Ok(false);
        }}
        let buffered = n.min(self.end - self.pos);
        self.pos += buffered;
        let rest = n - buffered;
        self.encoded = &self.encoded[rest / 3 * 4..];
        self.remaining -= n - rest % 3;
        self.take(rest % 3)?;
        Ok(true)
    }}
    fn remaining(&self) -> usize {{
        self.remaining
    }}
    #[inline]
    fn take(&mut self, n: usize) -> Result<&[u8], &'static str> {{
        if n > self.remaining {{
            return Err("truncated u32");
        }}
        if self.end - self.pos < n {{
            self.refill(n)?;
        }}
        let start = self.pos;
        self.pos += n;
        self.remaining -= n;
        Ok(&self.buf[start..self.pos])
    }}
    fn text(&mut self, mut len: usize) -> Result<String, &'static str> {{
        if len > self.remaining {{
            return Err("truncated source_text");
        }}
        if self.skip_validated(len)? {{
            return Ok(String::new());
        }}
        if COLLECT {{
            if len == 0 {{
                return Ok(String::new());
            }}
            let mut bytes = Vec::with_capacity(len);
            while len > 0 {{
                let n = len.min(512);
                bytes.extend_from_slice(self.take(n)?);
                len -= n;
            }}
            return String::from_utf8(bytes).map_err(|_| "invalid utf-8 source_text");
        }}
        while len > 0 {{
            let n = len.min(512);
            if let Err(err) = core::str::from_utf8(self.take(n)?) {{
                if err.error_len().is_some() || n == len {{
                    return Err("invalid utf-8 source_text");
                }}
                // An incomplete scalar spans the boundary. Read it with the next chunk.
                let carry = n - err.valid_up_to();
                self.pos -= carry;
                self.remaining += carry;
                len += carry;
            }}
            len -= n;
        }}
        Ok(String::new())
    }}
}}

// Field widths are checked against each complete record by the generator.
struct Fields<'a>(&'a [u8]);

impl Fields<'_> {{
    fn bytes<const N: usize>(&mut self) -> [u8; N] {{
        let (field, rest) = self.0.split_first_chunk::<N>().unwrap();
        self.0 = rest;
        *field
    }}
    fn u16(&mut self) -> u16 {{
        u16::from_le_bytes(self.bytes())
    }}
    fn u32(&mut self) -> u32 {{
        u32::from_le_bytes(self.bytes())
    }}
    fn float(&mut self) -> Result<f32, &'static str> {{
        let value = f32::from_bits(self.u32());
        value.is_finite().then_some(value).ok_or("non-finite exgl float")
    }}
}}

fn read_document<R: Wire>(
    mut input: R,
    visit: &mut dyn FnMut(u32, u32),
) -> Result<ExglDocument, &'static str> {{
    if input.remaining() < HEADER_BASE_BYTES {{
        return Err("truncated exgl header");
    }}
    let mut header = Fields(input.take(HEADER_BASE_BYTES)?);
    if header.bytes::<4>() != EXGL_MAGIC {{
        return Err("bad exgl magic");
    }}
    let version = header.u16();
    if !(MIN_VERSION..=MAX_VERSION).contains(&version) {{
        return Err("unsupported exgl version");
    }}
    let rtl = header.u16() & FLAG_RTL != 0;
    let line_count = usize::try_from(header.u32()).map_err(|_| "line_count overflow")?;
    let has_rich = version >= 2;
    let has_v3 = version >= 3;
    let text_len = if has_rich {{ Fields(input.take(4)?).u32() }} else {{ 0 }};
    let source_text = input.text(usize::try_from(text_len).map_err(|_| "text_len overflow")?)?;
    let min_lines_bytes = line_count.checked_mul(LINE_BYTES).ok_or("line_count overflow")?;
    if input.remaining() < min_lines_bytes {{
        return Err("truncated exgl lines");
    }}
    let mut lines = Vec::with_capacity(if R::COLLECT {{ line_count }} else {{ 0 }});
    let run_bytes = if has_v3 {{ RUN_V3_BYTES }} else {{ RUN_V1_BYTES }};
    let glyph_bytes = if has_rich {{ GLYPH_V2_BYTES }} else {{ GLYPH_V1_BYTES }};
    for _ in 0..line_count {{
        let mut line = Fields(input.take(LINE_BYTES)?);
        let origin_x = line.float()?;
        let origin_y = line.float()?;
        let baseline = line.float()?;
        let used = line.float()?;
        let height = line.float()?;
        let run_count = usize::try_from(line.u32()).map_err(|_| "run_count overflow")?;
        let min_runs_bytes = run_count.checked_mul(run_bytes).ok_or("run_count overflow")?;
        if input.remaining() < min_runs_bytes {{
            return Err("truncated exgl runs");
        }}
        let mut runs = Vec::with_capacity(if R::COLLECT {{ run_count }} else {{ 0 }});
        for _ in 0..run_count {{
            let mut run = Fields(input.take(run_bytes)?);
            let face_index = run.u32();
            let size_bits = run.u32();
            if !f32::from_bits(size_bits).is_finite() {{
                return Err("non-finite exgl font size");
            }}
            let (color_rgba, decorations) = if has_v3 {{
                (run.u32(), run.bytes::<1>()[0])
            }} else {{
                (0, 0)
            }};
            let glyph_count = usize::try_from(run.u32()).map_err(|_| "glyph_count overflow")?;
            let needed = glyph_count.checked_mul(glyph_bytes).ok_or("glyph_count overflow")?;
            if input.remaining() < needed {{
                return Err("truncated exgl glyphs");
            }}
            if input.skip_validated(needed)? {{
                visit(face_index, size_bits);
                continue;
            }}
            let mut glyphs = Vec::with_capacity(if R::COLLECT {{ glyph_count }} else {{ 0 }});
            for _ in 0..glyph_count {{
                let mut glyph = Fields(input.take(glyph_bytes)?);
                let gid = glyph.u16();
                let x = glyph.float()?;
                let y = glyph.float()?;
                let (advance, source_start, source_end) = if has_rich {{
                    let adv = glyph.float()?;
                    let s0 = glyph.u32();
                    let s1 = glyph.u32();
                    if s0 > s1 || s1 > text_len {{
                        return Err("invalid exgl glyph source range");
                    }}
                    (adv, s0, s1)
                }} else {{
                    (0.0, 0, 0)
                }};
                if R::COLLECT {{
                    glyphs.push(ExglGlyph {{ gid, x, y, advance, source_start, source_end }});
                }}
            }}
            if R::COLLECT {{
                runs.push(ExglRun {{ face_index, size_bits, color_rgba, decorations, glyphs }});
            }} else {{
                visit(face_index, size_bits);
            }}
        }}
        if R::COLLECT {{
            lines.push(ExglLine {{ origin_x, origin_y, baseline, used, height, runs }});
        }}
    }}
    if input.remaining() != 0 {{
        return Err("trailing exgl bytes");
    }}
    Ok(ExglDocument {{ version, rtl, source_text, lines }})
}}

/// Visit each run only after the complete wire validates, without heap storage.
pub fn visit_run_fonts_base64(
    wire: &str,
    mut visit: impl FnMut(u32, u32),
) -> Result<(), &'static str> {{
    let mut fonts = [(0, 0); 32];
    let mut count = 0;
    read_document(Base64Cursor::<false>::new(wire)?, &mut |face, size| {{
        if let Some(slot) = fonts.get_mut(count) {{
            *slot = (face, size);
        }}
        count += 1;
    }})?;
    if count > fonts.len() {{
        // Replay unusually long documents from the same immutable input.
        let mut replay = Base64Cursor::<false>::new(wire)?;
        replay.replay = true;
        read_document(replay, &mut visit)?;
    }} else {{
        for &(face, size) in &fonts[..count] {{
            visit(face, size);
        }}
    }}
    Ok(())
}}

/// Strictly fail-closed EXGL v1-v3 binary decoder.
pub fn decode_raw(raw: &[u8]) -> Result<ExglDocument, &'static str> {{
    read_document(raw, &mut |_, _| {{}})
}}

/// Strictly fail-closed Base64 + EXGL v1-v3 decoder (streams through the stack cursor).
pub fn decode_base64(wire: &str) -> Result<ExglDocument, &'static str> {{
    read_document(Base64Cursor::<true>::new(wire)?, &mut |_, _| {{}})
}}
"#,
        tail_magic = spec.tail_magic_le,
        flag_rtl = spec.flag_rtl,
        deco_underline = spec.deco_underline,
        deco_line_through = spec.deco_line_through,
        min_ver = spec.min_version,
        max_ver = spec.max_version,
        header_base = spec.header_base_bytes,
        line_bytes = spec.line_bytes,
        run_v1 = spec.run_v1_bytes,
        run_v3 = spec.run_v3_bytes,
        glyph_v1 = spec.glyph_v1_bytes,
        glyph_v2 = spec.glyph_v2_bytes,
    )
    .unwrap();
    out
}

fn generate_swift(spec: &ExglSpec) -> String {
    let [m0, m1, m2, m3] = spec.magic_bytes;
    let tail_hi = (spec.tail_magic_le >> 16) & 0xFFFF;
    let tail_lo = spec.tail_magic_le & 0xFFFF;
    let mut out = String::new();
    writeln!(
        out,
        r#"// Generated from scene/tables/exgl.json (LLP 1236.000 D2). Do not edit directly.
import CoreGraphics
import Foundation

enum ExglWire {{
  static let magicASCII = "{magic_ascii}"
  static let tailMagic: UInt32 = 0x{tail_hi:04X}_{tail_lo:04X}
  static let flagRTL: UInt16 = {flag_rtl}
  static let decoUnderline: UInt8 = {deco_underline}
  static let decoLineThrough: UInt8 = {deco_line_through}
  static let minVersion: UInt16 = {min_ver}
  static let maxVersion: UInt16 = {max_ver}

  struct GlyphRun {{
    let faceIndex: UInt32
    let sizeBits: UInt32
    let colorRgba: UInt32
    let decorations: UInt8
    let glyphs: [CGGlyph]
    let positions: [CGPoint]
    let advances: [CGFloat]
    let sourceStarts: [Int]
    let sourceEnds: [Int]
  }}

  struct DecodedLine {{
    let originX: CGFloat
    let originY: CGFloat
    let baseline: CGFloat
    let used: CGFloat
    let height: CGFloat
    let runs: [GlyphRun]
  }}

  struct DecodedDocument {{
    let version: UInt16
    let lines: [DecodedLine]
    let sourceText: String
    let isRTL: Bool
  }}

  static func decodeRaw(
    _ buf: UnsafeRawBufferPointer,
    start: Int,
    length: Int
  ) -> DecodedDocument? {{
    guard start >= 0, length >= {header_base} else {{ return nil }}
    let (endLimit, overflow) = start.addingReportingOverflow(length)
    guard !overflow, endLimit <= buf.count else {{ return nil }}
    guard
      buf[start] == {m0},
      buf[start + 1] == {m1},
      buf[start + 2] == {m2},
      buf[start + 3] == {m3}
    else {{
      return nil
    }}
    var at = start + 4

    func readU8() -> UInt8? {{
      guard at < endLimit else {{ return nil }}
      let v = buf[at]
      at += 1
      return v
    }}

    func readU16() -> UInt16? {{
      guard endLimit - at >= 2 else {{ return nil }}
      let v = UInt16(littleEndian: buf.loadUnaligned(fromByteOffset: at, as: UInt16.self))
      at += 2
      return v
    }}

    func readU32() -> UInt32? {{
      guard endLimit - at >= 4 else {{ return nil }}
      let v = UInt32(littleEndian: buf.loadUnaligned(fromByteOffset: at, as: UInt32.self))
      at += 4
      return v
    }}

    func readFiniteF32() -> CGFloat? {{
      guard let bits = readU32() else {{ return nil }}
      let value = Float(bitPattern: bits)
      guard value.isFinite else {{ return nil }}
      return CGFloat(value)
    }}

    guard
      let version = readU16(),
      version >= minVersion && version <= maxVersion,
      let flags = readU16(),
      let lineCountU32 = readU32()
    else {{
      return nil
    }}
    let isRTL = (flags & flagRTL) != 0
    let hasRichGlyphs = version >= 2
    let hasV3 = version >= 3
    var sourceText = ""
    var textByteLen = 0
    if hasRichGlyphs {{
      guard let textLenU32 = readU32() else {{ return nil }}
      let n = Int(textLenU32)
      guard n >= 0, endLimit - at >= n else {{ return nil }}
      if n > 0 {{
        let slice = UnsafeBufferPointer(
          start: buf.baseAddress!.advanced(by: at).assumingMemoryBound(to: UInt8.self),
          count: n)
        guard let decoded = String(bytes: slice, encoding: .utf8) else {{ return nil }}
        sourceText = decoded
      }}
      textByteLen = n
      at += n
    }}

    let lineCount = Int(lineCountU32)
    let (minLineBytes, lineMulOverflow) = lineCount.multipliedReportingOverflow(by: {line_bytes})
    guard !lineMulOverflow, endLimit - at >= minLineBytes else {{ return nil }}

    let runHeaderBytes = hasV3 ? {run_v3} : {run_v1}
    let glyphBytes = hasRichGlyphs ? {glyph_v2} : {glyph_v1}
    var lines: [DecodedLine] = []
    lines.reserveCapacity(lineCount)
    for _ in 0..<lineCount {{
      guard
        let originX = readFiniteF32(),
        let originY = readFiniteF32(),
        let baseline = readFiniteF32(),
        let used = readFiniteF32(),
        let height = readFiniteF32(),
        let runCountU32 = readU32()
      else {{
        return nil
      }}
      let runCount = Int(runCountU32)
      let (minRunBytes, runMulOverflow) = runCount.multipliedReportingOverflow(by: runHeaderBytes)
      guard !runMulOverflow, endLimit - at >= minRunBytes else {{ return nil }}

      var runs: [GlyphRun] = []
      runs.reserveCapacity(runCount)
      for _ in 0..<runCount {{
        guard
          let faceIndex = readU32(),
          let sizeBits = readU32(),
          Float(bitPattern: sizeBits).isFinite
        else {{
          return nil
        }}
        let colorRgba: UInt32
        let decorations: UInt8
        if hasV3 {{
          guard let c = readU32(), let d = readU8() else {{ return nil }}
          colorRgba = c
          decorations = d
        }} else {{
          colorRgba = 0
          decorations = 0
        }}
        guard let glyphCountU32 = readU32() else {{ return nil }}
        let count = Int(glyphCountU32)
        let (neededGlyphBytes, glyphMulOverflow) = count.multipliedReportingOverflow(by: glyphBytes)
        guard !glyphMulOverflow, endLimit - at >= neededGlyphBytes else {{ return nil }}

        let glyphs: [CGGlyph]
        let positions: [CGPoint]
        var advances: [CGFloat] = []
        var sourceStarts: [Int] = []
        var sourceEnds: [Int] = []
        if count == 0 {{
          glyphs = []
          positions = []
        }} else {{
          let runBase = buf.baseAddress!.advanced(by: at)
          var ok = true
          var off = 0
          var gArr: [CGGlyph] = []
          var pArr: [CGPoint] = []
          if hasRichGlyphs {{
            gArr = [CGGlyph](unsafeUninitializedCapacity: count) {{ gb, gc in
              pArr = [CGPoint](unsafeUninitializedCapacity: count) {{ pb, pc in
                advances = [CGFloat](unsafeUninitializedCapacity: count) {{ ab, ac in
                  sourceStarts = [Int](unsafeUninitializedCapacity: count) {{ sb, sc in
                    sourceEnds = [Int](unsafeUninitializedCapacity: count) {{ eb, ec in
                      var written = 0
                      while written < count {{
                        let gid = UInt16(
                          littleEndian: runBase.loadUnaligned(fromByteOffset: off, as: UInt16.self))
                        let xf = Float(
                          bitPattern: UInt32(
                            littleEndian: runBase.loadUnaligned(
                              fromByteOffset: off + 2, as: UInt32.self)))
                        let yf = Float(
                          bitPattern: UInt32(
                            littleEndian: runBase.loadUnaligned(
                              fromByteOffset: off + 6, as: UInt32.self)))
                        let af = Float(
                          bitPattern: UInt32(
                            littleEndian: runBase.loadUnaligned(
                              fromByteOffset: off + 10, as: UInt32.self)))
                        let s0 = Int(
                          UInt32(
                            littleEndian: runBase.loadUnaligned(
                              fromByteOffset: off + 14, as: UInt32.self)))
                        let s1 = Int(
                          UInt32(
                            littleEndian: runBase.loadUnaligned(
                              fromByteOffset: off + 18, as: UInt32.self)))
                        if !xf.isFinite || !yf.isFinite || !af.isFinite
                          || s0 < 0 || s0 > s1 || s1 > textByteLen
                        {{
                          ok = false
                          break
                        }}
                        gb[written] = CGGlyph(gid)
                        pb[written] = CGPoint(x: CGFloat(xf), y: CGFloat(yf))
                        ab[written] = CGFloat(af)
                        sb[written] = s0
                        eb[written] = s1
                        off += {glyph_v2}
                        written += 1
                      }}
                      gc = written
                      pc = written
                      ac = written
                      sc = written
                      ec = written
                    }}
                  }}
                }}
              }}
            }}
          }} else {{
            gArr = [CGGlyph](unsafeUninitializedCapacity: count) {{ gb, gc in
              pArr = [CGPoint](unsafeUninitializedCapacity: count) {{ pb, pc in
                var written = 0
                while written < count {{
                  let gid = UInt16(
                    littleEndian: runBase.loadUnaligned(fromByteOffset: off, as: UInt16.self))
                  let xf = Float(
                    bitPattern: UInt32(
                      littleEndian: runBase.loadUnaligned(
                        fromByteOffset: off + 2, as: UInt32.self)))
                  let yf = Float(
                    bitPattern: UInt32(
                      littleEndian: runBase.loadUnaligned(
                        fromByteOffset: off + 6, as: UInt32.self)))
                  if !xf.isFinite || !yf.isFinite {{
                    ok = false
                    break
                  }}
                  gb[written] = CGGlyph(gid)
                  pb[written] = CGPoint(x: CGFloat(xf), y: CGFloat(yf))
                  off += {glyph_v1}
                  written += 1
                }}
                gc = written
                pc = written
              }}
            }}
          }}
          guard ok else {{ return nil }}
          at += neededGlyphBytes
          glyphs = gArr
          positions = pArr
        }}
        runs.append(
          GlyphRun(
            faceIndex: faceIndex,
            sizeBits: sizeBits,
            colorRgba: colorRgba,
            decorations: decorations,
            glyphs: glyphs,
            positions: positions,
            advances: advances,
            sourceStarts: sourceStarts,
            sourceEnds: sourceEnds
          ))
      }}
      lines.append(
        DecodedLine(
          originX: originX,
          originY: originY,
          baseline: baseline,
          used: used,
          height: height,
          runs: runs
        ))
    }}
    guard at == endLimit else {{ return nil }}
    return DecodedDocument(version: version, lines: lines, sourceText: sourceText, isRTL: isRTL)
  }}

  private static let b64Table: [UInt8] = {{
    var t = [UInt8](repeating: 0xFF, count: 256)
    for i in 0..<26 {{
      t[65 + i] = UInt8(i)
      t[97 + i] = UInt8(i + 26)
    }}
    for d in 0..<10 {{
      t[48 + d] = UInt8(d + 52)
    }}
    t[43] = 62
    t[47] = 63
    return t
  }}()

  static func decodeWire(_ wire: String) -> DecodedDocument? {{
    let decodeUTF8: (UnsafeBufferPointer<UInt8>) -> DecodedDocument? = {{ src in
      let n = src.count
      guard n >= 4, (n & 3) == 0 else {{ return nil }}
      let pad: Int
      if src[n - 1] == 61 {{
        pad = src[n - 2] == 61 ? 2 : 1
      }} else {{
        pad = 0
      }}
      let outLen = (n >> 2) * 3 - pad
      var ok = true
      let raw = [UInt8](unsafeUninitializedCapacity: outLen) {{ dst, initCount in
        let lut = b64Table
        let bodyEnd = n - 4
        var si = 0
        var di = 0
        while si < bodyEnd {{
          let a = lut[Int(src[si])]
          let b = lut[Int(src[si + 1])]
          let c = lut[Int(src[si + 2])]
          let d = lut[Int(src[si + 3])]
          if (a | b | c | d) >= 64 {{
            ok = false
            break
          }}
          dst[di] = (a << 2) | (b >> 4)
          dst[di + 1] = (b << 4) | (c >> 2)
          dst[di + 2] = (c << 6) | d
          si += 4
          di += 3
        }}
        if ok {{
          let a = lut[Int(src[bodyEnd])]
          let b = lut[Int(src[bodyEnd + 1])]
          if (a | b) >= 64 {{
            ok = false
          }} else if pad == 2 {{
            if (b & 0x0F) != 0 {{
              ok = false
            }} else {{
              dst[di] = (a << 2) | (b >> 4)
              di += 1
            }}
          }} else {{
            let c = lut[Int(src[bodyEnd + 2])]
            if c >= 64 {{
              ok = false
            }} else if pad == 1 {{
              if (c & 0x03) != 0 {{
                ok = false
              }} else {{
                dst[di] = (a << 2) | (b >> 4)
                dst[di + 1] = (b << 4) | (c >> 2)
                di += 2
              }}
            }} else {{
              let d = lut[Int(src[bodyEnd + 3])]
              if d >= 64 {{
                ok = false
              }} else {{
                dst[di] = (a << 2) | (b >> 4)
                dst[di + 1] = (b << 4) | (c >> 2)
                dst[di + 2] = (c << 6) | d
                di += 3
              }}
            }}
          }}
        }}
        initCount = di
      }}
      guard ok else {{ return nil }}
      return raw.withUnsafeBytes {{ decodeRaw($0, start: 0, length: $0.count) }}
    }}
    var copy = wire
    return copy.withUTF8(decodeUTF8)
  }}
}}"#,
        magic_ascii = spec.magic_ascii,
        flag_rtl = spec.flag_rtl,
        deco_underline = spec.deco_underline,
        deco_line_through = spec.deco_line_through,
        min_ver = spec.min_version,
        max_ver = spec.max_version,
        header_base = spec.header_base_bytes,
        line_bytes = spec.line_bytes,
        run_v1 = spec.run_v1_bytes,
        run_v3 = spec.run_v3_bytes,
        glyph_v1 = spec.glyph_v1_bytes,
        glyph_v2 = spec.glyph_v2_bytes,
    )
    .unwrap();
    out
}

fn generate_kotlin(spec: &ExglSpec) -> String {
    let [m0, m1, m2, m3] = spec.magic_bytes;
    let mut out = String::new();
    writeln!(
        out,
        r#"// Generated from scene/tables/exgl.json (LLP 1236.000 D2). Do not edit directly.
package exact.android

import android.util.Base64
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.nio.charset.CharacterCodingException
import java.nio.charset.CodingErrorAction

object ExglWire {{
    const val MAGIC_ASCII: String = "{magic_ascii}"
    const val TAIL_MAGIC: Int = 0x{tail_magic:08X}
    const val FLAG_RTL: Int = {flag_rtl}
    const val DECO_UNDERLINE: Int = {deco_underline}
    const val DECO_LINE_THROUGH: Int = {deco_line_through}
    const val MIN_VERSION: Int = {min_ver}
    const val MAX_VERSION: Int = {max_ver}

    class GlyphRun(
        val faceIndex: Int,
        val sizeBits: Int,
        val colorRgba: Int,
        val decorations: Int,
        val glyphIds: IntArray,
        val positions: FloatArray,
        val advances: FloatArray,
        val sourceStarts: IntArray,
        val sourceEnds: IntArray,
    )

    class DecodedLine(
        val originX: Float,
        val originY: Float,
        val baseline: Float,
        val used: Float,
        val height: Float,
        val runs: List<GlyphRun>,
    )

    class DecodedDocument(
        val version: Int,
        val lines: List<DecodedLine>,
        val sourceText: String,
        val isRtl: Boolean,
    )

    fun decodeWire(b64: String): DecodedDocument? {{
        if (b64.isEmpty()) return null
        val raw = try {{
            Base64.decode(b64, Base64.DEFAULT)
        }} catch (_: Throwable) {{
            return null
        }}
        return decodeRaw(raw)
    }}

    fun decodeRaw(raw: ByteArray): DecodedDocument? {{
        if (raw.size < {header_base}) return null
        if (raw[0] != {m0}.toByte() || raw[1] != {m1}.toByte() ||
            raw[2] != {m2}.toByte() || raw[3] != {m3}.toByte()
        ) {{
            return null
        }}
        val buf = ByteBuffer.wrap(raw).order(ByteOrder.LITTLE_ENDIAN)
        buf.position(4)
        val version = buf.short.toInt() and 0xFFFF
        if (version !in MIN_VERSION..MAX_VERSION) return null
        val flags = buf.short.toInt() and 0xFFFF
        val isRtl = (flags and FLAG_RTL) != 0
        val lineCount = buf.int
        if (lineCount < 0) return null
        val hasRichGlyphs = version >= 2
        val hasV3 = version >= 3
        var sourceText = ""
        var textByteLen = 0
        if (hasRichGlyphs) {{
            if (buf.remaining() < 4) return null
            val textLen = buf.int
            if (textLen < 0 || textLen > buf.remaining()) return null
            if (textLen > 0) {{
                val slice = buf.slice()
                slice.limit(textLen)
                sourceText = try {{
                    Charsets.UTF_8
                        .newDecoder()
                        .onMalformedInput(CodingErrorAction.REPORT)
                        .onUnmappableCharacter(CodingErrorAction.REPORT)
                        .decode(slice)
                        .toString()
                }} catch (_: CharacterCodingException) {{
                    return null
                }}
                buf.position(buf.position() + textLen)
            }}
            textByteLen = textLen
        }}
        val minLineBytes = lineCount.toLong() * {line_bytes}L
        if (minLineBytes > buf.remaining().toLong()) return null

        val runHeaderBytes = if (hasV3) {run_v3} else {run_v1}
        val glyphBytes = if (hasRichGlyphs) {glyph_v2} else {glyph_v1}
        val lines = ArrayList<DecodedLine>(lineCount)
        for (li in 0 until lineCount) {{
            if (buf.remaining() < {line_bytes}) return null
            val originX = buf.float
            val originY = buf.float
            val baseline = buf.float
            val used = buf.float
            val height = buf.float
            if (!originX.isFinite() || !originY.isFinite() || !baseline.isFinite() ||
                !used.isFinite() || !height.isFinite()
            ) {{
                return null
            }}
            val runCount = buf.int
            if (runCount < 0) return null
            val minRunBytes = runCount.toLong() * runHeaderBytes.toLong()
            if (minRunBytes > buf.remaining().toLong()) return null
            val runs = ArrayList<GlyphRun>(runCount)
            for (ri in 0 until runCount) {{
                if (buf.remaining() < runHeaderBytes) return null
                val faceIndex = buf.int
                val sizeBits = buf.int
                if (!Float.fromBits(sizeBits).isFinite()) return null
                val colorRgba = if (hasV3) buf.int else 0
                val decorations = if (hasV3) (buf.get().toInt() and 0xFF) else 0
                val glyphCount = buf.int
                if (glyphCount < 0) return null
                val neededGlyphBytes = glyphCount.toLong() * glyphBytes.toLong()
                if (neededGlyphBytes > buf.remaining().toLong()) return null
                val gIds = IntArray(glyphCount)
                val pos = FloatArray(glyphCount * 2)
                val adv = if (hasRichGlyphs) FloatArray(glyphCount) else FloatArray(0)
                val s0 = if (hasRichGlyphs) IntArray(glyphCount) else IntArray(0)
                val s1 = if (hasRichGlyphs) IntArray(glyphCount) else IntArray(0)
                for (gi in 0 until glyphCount) {{
                    gIds[gi] = buf.short.toInt() and 0xFFFF
                    val gx = buf.float
                    val gy = buf.float
                    if (!gx.isFinite() || !gy.isFinite()) return null
                    pos[gi * 2] = gx
                    pos[gi * 2 + 1] = gy
                    if (hasRichGlyphs) {{
                        val ga = buf.float
                        if (!ga.isFinite()) return null
                        val startByte = buf.int
                        val endByte = buf.int
                        if (startByte < 0 || startByte > endByte || endByte > textByteLen) {{
                            return null
                        }}
                        adv[gi] = ga
                        s0[gi] = startByte
                        s1[gi] = endByte
                    }}
                }}
                runs.add(GlyphRun(faceIndex, sizeBits, colorRgba, decorations, gIds, pos, adv, s0, s1))
            }}
            lines.add(DecodedLine(originX, originY, baseline, used, height, runs))
        }}
        if (buf.remaining() != 0) return null
        return DecodedDocument(version, lines, sourceText, isRtl)
    }}
}}"#,
        magic_ascii = spec.magic_ascii,
        tail_magic = spec.tail_magic_le,
        flag_rtl = spec.flag_rtl,
        deco_underline = spec.deco_underline,
        deco_line_through = spec.deco_line_through,
        min_ver = spec.min_version,
        max_ver = spec.max_version,
        header_base = spec.header_base_bytes,
        line_bytes = spec.line_bytes,
        run_v1 = spec.run_v1_bytes,
        run_v3 = spec.run_v3_bytes,
        glyph_v1 = spec.glyph_v1_bytes,
        glyph_v2 = spec.glyph_v2_bytes,
    )
    .unwrap();
    out
}
