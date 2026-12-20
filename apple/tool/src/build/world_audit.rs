//! Release admission parity audits for Apple embedded worlds (LLP 1225.002 D1-D3).
//!
//! Hostlessly testable on Linux and macOS:
//! - Mechanical export extraction from `apple/world/include/exact_world.h` (`P15`).
//! - Pre-isolation demangled & mangled symbol audit refusing `naga` and development hooks
//!   while permitting only the five `LLP 1183.012 V12` delivery refusal guards.
//! - Object byte scanning for raw WGSL and development command markers outside verified
//!   embedded `.shaders` slices.
//! - Generalized renderer policy resolution, build-owned `.shaders` filenames, and
//!   `CARGO_ENCODED_RUSTFLAGS` / `RUSTFLAGS` merging (`'\u{1f}'`).

use crate::Result;
use std::collections::BTreeSet;
use std::fs;
use std::ops::Range;
use std::path::{Path, PathBuf};

/// Delivery-mode refusal guards in `exact_game_core::development` (LLP 1183.012 V12)
/// intentionally retained in release worlds to reject `exact.dev/` commands.
const V12_DELIVERY_GUARDS_DEMANGLED: [&str; 5] = [
    "exact_game_core::development::topic_reserved",
    "exact_game_core::development::reserved",
    "exact_game_core::development::capsule_input",
    "exact_game_core::development::delivery",
    "exact_game_core::development::recording",
];

const V12_DELIVERY_GUARDS_MANGLED: [&str; 5] = [
    "15exact_game_core11development14topic_reserved",
    "15exact_game_core11development8reserved",
    "15exact_game_core11development13capsule_input",
    "15exact_game_core11development8delivery",
    "15exact_game_core11development9recording",
];

const FORBIDDEN_SYMBOL_PATTERNS: [&str; 9] = [
    "naga::",
    "4naga",
    "libnaga",
    "::development::",
    "_development::",
    "11development",
    "agent_driver",
    "dev_driver",
    "exact_session::test_driver",
];

const FORBIDDEN_WGSL_MARKERS: [&[u8]; 16] = [
    b"@vertex",
    b"@fragment",
    b"@compute",
    b"@workgroup_size",
    b"fn vs_main",
    b"fn fs_main",
    b"@group(",
    b"@binding(",
    b"var<uniform>",
    b"var<storage",
    b"fn exact_cloud_transmittance",
    b"fn fx_translucency",
    b"fn exact_road_elevation",
    b"fn particle_picture",
    b"fn sdf_box",
    b"lit_payloads[",
];

/// Explicit shader-baking policy declared by or resolved from a world crate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum WorldRendererPolicy {
    /// World renders GPU shaders and MUST bake + verify a Metal shader bundle via `bake_shaders`.
    Baked,
    /// World renders no GPU shaders (e.g. pure HUD/simulation world) and embeds no shader bundle.
    None,
}

/// Maps a supported Apple Rust target triple to `exact-game-bake`'s target name,
/// failing closed on any unsupported target triple (LLP 1225.002 D1).
pub(super) fn bake_target_name(target: &str) -> Result<&'static str> {
    match target {
        "aarch64-apple-ios-sim" => Ok("ios-sim"),
        "aarch64-apple-ios" => Ok("ios"),
        "aarch64-apple-darwin" => Ok("macos"),
        other => Err(format!(
            "unsupported Apple target triple for world baking: {other:?}; supported: aarch64-apple-ios-sim, aarch64-apple-ios, aarch64-apple-darwin"
        )
        .into()),
    }
}

/// Build-owned shader bundle filename strictly decoupled from raw surface strings
/// so hostile labels like `../evil` can never escape the crate directory (LLP 1225.002 D1).
pub(super) fn shader_bundle_filename(index: usize) -> String {
    format!("world-{index}.shaders")
}

/// Build-owned asset bundle filename decoupled from raw surface strings (LLP 1226.001 D3).
pub(super) fn asset_bundle_filename(index: usize) -> String {
    format!("world-{index}.assets")
}

fn read_world_manifest(crate_dir: &Path, package: &str) -> Result<toml::Value> {
    let manifest_path = crate_dir.join("Cargo.toml");
    let text = fs::read_to_string(&manifest_path).map_err(|e| {
        format!(
            "cannot read world manifest {} for {package}: {e}",
            manifest_path.display()
        )
    })?;
    toml::from_str(&text).map_err(|e| {
        format!(
            "cannot parse world manifest {} for {package}: {e}",
            manifest_path.display()
        )
        .into()
    })
}

/// Resolves whether a world package opts into build-owned multi-family asset
/// packaging (`[package.metadata.exact.world] assets = true`, LLP 1226.001 D3).
/// Worlds without it add zero asset bytes.
pub(super) fn world_requires_assets(crate_dir: &Path, package: &str) -> Result<bool> {
    let doc = read_world_manifest(crate_dir, package)?;
    let flag = doc
        .get("package")
        .and_then(|p| p.get("metadata"))
        .and_then(|m| m.get("exact"))
        .and_then(|e| e.get("world"))
        .and_then(|w| w.get("assets"));
    match flag {
        None => Ok(false),
        Some(toml::Value::Boolean(b)) => Ok(*b),
        Some(other) => Err(format!(
            "world {package} has invalid [package.metadata.exact.world].assets = {other}; expected boolean"
        )
        .into()),
    }
}

/// Validates minimal `EXASBND1` asset bundle framing before `include_bytes!`.
pub(super) fn verify_asset_bundle_magic(bytes: &[u8], package: &str, path: &Path) -> Result<()> {
    if bytes.len() < 13 || !bytes.starts_with(b"EXASBND1") || bytes[8] == 0 {
        return Err(format!(
            "pre-embed asset bundle verification failed for {package} at {} (expected EXASBND1)",
            path.display()
        )
        .into());
    }
    Ok(())
}

/// Merges parent `CARGO_ENCODED_RUSTFLAGS` or plain `RUSTFLAGS` with `extra` flags
/// using Cargo's required `'\u{1f}'` unit separator (LLP 1225.002 D1).
pub(super) fn merged_encoded_rustflags(
    encoded_env: Option<&str>,
    rustflags_env: Option<&str>,
    extra: &[&str],
) -> String {
    const SEP: &str = "\u{1f}";
    let mut parts: Vec<&str> = Vec::new();
    if let Some(encoded) = encoded_env.filter(|s| !s.is_empty()) {
        parts.extend(encoded.split(SEP).filter(|s| !s.is_empty()));
    } else if let Some(plain) = rustflags_env.filter(|s| !s.trim().is_empty()) {
        parts.extend(plain.split_ascii_whitespace());
    }
    parts.extend(extra.iter().copied().filter(|s| !s.is_empty()));
    parts.join(SEP)
}

/// Resolves whether a world package requires two-phase Metal shader baking (`Baked`)
/// or renders no GPU shaders (`None`), refusing any rendered crate lacking a
/// `bake_shaders` example (LLP 1225.002 D1).
pub(super) fn resolve_renderer_policy(
    crate_dir: &Path,
    package: &str,
) -> Result<WorldRendererPolicy> {
    let doc = read_world_manifest(crate_dir, package)?;

    let has_bake_example = crate_dir.join("examples/bake_shaders.rs").is_file()
        || doc
            .get("example")
            .and_then(|v| v.as_array())
            .into_iter()
            .flatten()
            .any(|ex| ex.get("name").and_then(|n| n.as_str()) == Some("bake_shaders"));

    let links_renderer = doc
        .get("dependencies")
        .and_then(|d| d.as_table())
        .is_some_and(|deps| {
            deps.contains_key("exact-game-render-core") || deps.contains_key("exact-game-hosted")
        });

    let explicit = doc
        .get("package")
        .and_then(|p| p.get("metadata"))
        .and_then(|m| m.get("exact"))
        .and_then(|e| e.get("world"))
        .and_then(|w| w.get("renderer"))
        .and_then(|r| r.as_str());

    match explicit {
        Some("baked") => {
            if !has_bake_example {
                return Err(format!(
                    "world {package} declares renderer = \"baked\" but has no examples/bake_shaders.rs; fix: add a bake_shaders example using exact-game-bake"
                )
                .into());
            }
            Ok(WorldRendererPolicy::Baked)
        }
        Some("none") => {
            if links_renderer {
                return Err(format!(
                    "world {package} declares renderer = \"none\" but links exact-game-render-core/exact-game-hosted; fix: declare renderer = \"baked\" and provide bake_shaders"
                )
                .into());
            }
            Ok(WorldRendererPolicy::None)
        }
        Some(other) => Err(format!(
            "world {package} has unknown [package.metadata.exact.world].renderer = {other:?}; expected \"baked\" or \"none\""
        )
        .into()),
        None => {
            if has_bake_example {
                Ok(WorldRendererPolicy::Baked)
            } else if links_renderer {
                Err(format!(
                    "world {package} links rendered graphics crates without a shader bake specification; fix: add [package.metadata.exact.world] renderer = \"baked\" and examples/bake_shaders.rs"
                )
                .into())
            } else {
                Ok(WorldRendererPolicy::None)
            }
        }
    }
}

/// Skips whitespace and C `/* ... */` / `// ...` comments starting at `pos`.
fn skip_ws_and_c_comments(bytes: &[u8], mut pos: usize) -> usize {
    loop {
        let rest = &bytes[pos..];
        match rest {
            [b'/', b'*', body @ ..] => {
                let Some(end) = body.windows(2).position(|w| w == b"*/") else {
                    return bytes.len();
                };
                pos += end + 4;
            }
            [b'/', b'/', ..] => pos += rest.iter().position(|&b| b == b'\n').unwrap_or(rest.len()),
            [b, ..] if b.is_ascii_whitespace() => pos += 1,
            _ => break,
        }
    }
    pos
}

/// Mechanically derives the exact required Mach-O `_exact_world_*` export set
/// from `apple/world/include/exact_world.h` (LLP 1225.002 D3, P15).
pub(super) fn expected_world_exports(header_source: &str) -> Result<BTreeSet<String>> {
    let bytes = header_source.as_bytes();
    let mut exports = BTreeSet::new();
    let ident = |b: &u8| b.is_ascii_alphanumeric() || *b == b'_';
    let mut i = 0;
    while i < bytes.len() {
        i = skip_ws_and_c_comments(bytes, i);
        let len = bytes[i..].iter().take_while(|b| ident(b)).count();
        if len == 0 {
            i += 1;
            continue;
        }
        let name = &header_source[i..i + len];
        i = skip_ws_and_c_comments(bytes, i + len);
        if name.starts_with("exact_world_") && name != "exact_world_" && bytes.get(i) == Some(&b'(')
        {
            exports.insert(format!("_{name}"));
        }
    }
    if !exports.contains("_exact_world_mount") || !exports.contains("_exact_world_close") {
        return Err(
            "failed to derive exact_world_* exports from apple/world/include/exact_world.h".into(),
        );
    }
    Ok(exports)
}

/// Both isolation methods must expose exactly the selected headers (LLP 1225.002 D3).
pub(super) fn verify_isolated_exports(
    found: &BTreeSet<String>,
    expected: &BTreeSet<String>,
) -> Result<()> {
    if found.is_empty() {
        return Err(
            "isolated world object exported zero global symbols; refusing empty symbol table"
                .into(),
        );
    }
    let missing: Vec<&str> = expected.difference(found).map(String::as_str).collect();
    if !missing.is_empty() {
        return Err(format!(
            "isolated world object is missing required exact_world.h exports: {}",
            missing.join(", ")
        )
        .into());
    }
    let leaked: Vec<&str> = found.difference(expected).map(String::as_str).collect();
    if !leaked.is_empty() {
        return Err(format!(
            "isolated world object exported unexpected global symbols: {}. Check world isolation and the selected headers.",
            leaked.join(", ")
        )
        .into());
    }
    Ok(())
}

fn is_v12_delivery_guard(symbol: &str) -> bool {
    V12_DELIVERY_GUARDS_DEMANGLED
        .iter()
        .any(|guard| symbol.contains(guard))
        || V12_DELIVERY_GUARDS_MANGLED
            .iter()
            .any(|guard| symbol.contains(guard))
}

/// Audits pre-isolation archive symbol output (`llvm-nm --defined-only --demangle`
/// or `nm -U`) requiring at least one defined symbol and refusing `naga` and
/// development hooks while permitting only the five `LLP 1183.012 V12` refusal
/// guards (LLP 1225.002 D2).
pub(super) fn audit_archive_symbols(nm_output: &str) -> Result<usize> {
    let mut parsed_count = 0usize;
    let mut forbidden = Vec::new();
    for line in nm_output.lines() {
        let trimmed = line.trim();
        // Only an archive heading ends in a colon without an address and type.
        let symbol = extract_nm_symbol(trimmed);
        if symbol.is_empty() || (symbol == trimmed && trimmed.ends_with(':')) {
            continue;
        }
        parsed_count += 1;
        if forbidden.len() >= 8 {
            continue;
        }
        // Every entry in FORBIDDEN_SYMBOL_PATTERNS contains one of these three anchors.
        if !(symbol.contains("naga") || symbol.contains("development") || symbol.contains("driver"))
        {
            continue;
        }
        if is_v12_delivery_guard(symbol) {
            continue;
        }
        for pat in FORBIDDEN_SYMBOL_PATTERNS {
            if symbol.contains(pat) {
                forbidden.push(format!("{pat} in {symbol}"));
                break;
            }
        }
    }
    if parsed_count == 0 {
        return Err(
            "pre-link world archive symbol audit parsed zero defined symbols; refusing empty or heading-only nm output"
                .into(),
        );
    }
    if !forbidden.is_empty() {
        return Err(format!(
            "pre-link world archive contains forbidden symbols (LLP 1225.002 D2): {}",
            forbidden.join("; ")
        )
        .into());
    }
    Ok(parsed_count)
}

fn extract_nm_symbol(line: &str) -> &str {
    // Handle `0000000000001234 t exact_game_core::development::event` (preserving spaces inside demangled Rust symbols).
    let bytes = line.as_bytes();
    let Some(ws1) = bytes.iter().position(u8::is_ascii_whitespace) else {
        return line;
    };
    let first = &line[..ws1];
    let rest1 = line[ws1..].trim_ascii_start();
    if first.bytes().all(|b| b.is_ascii_hexdigit()) {
        let rbytes = rest1.as_bytes();
        if rbytes.len() >= 2 && rbytes[0].is_ascii_alphabetic() && rbytes[1].is_ascii_whitespace() {
            return rest1[1..].trim_ascii_start();
        }
    } else if first.len() == 1 && first.as_bytes()[0].is_ascii_alphabetic() {
        return rest1;
    }
    line
}

/// Finds all exact byte ranges of verified embedded `.shaders` blobs inside an
/// object/archive buffer so pre-embed/post-embed WGSL scans never false-positive
/// on verified shader manifest bytes while still checking all other code and rodata.
pub(super) fn find_embedded_ranges(haystack: &[u8], blobs: &[Vec<u8>]) -> Vec<Range<usize>> {
    let mut ranges = Vec::new();
    for blob in blobs {
        let n = blob.len();
        if n == 0 || n > haystack.len() {
            continue;
        }
        let last = n - 1;
        let mut shift = [n; 256];
        for (i, &b) in blob[..last].iter().enumerate() {
            shift[b as usize] = last - i;
        }
        let mut start = 0;
        while start + n <= haystack.len() {
            let tail = haystack[start + last];
            if tail == blob[last]
                && haystack[start] == blob[0]
                && haystack[start..start + n] == blob[..]
            {
                ranges.push(start..start + n);
                start += n;
            } else {
                start += shift[tail as usize];
            }
        }
    }
    ranges
}

/// Scans compiled object/archive bytes (excluding verified embedded `.shaders`
/// byte ranges) for raw WGSL markers and `LLP 1183.012` development command
/// markers (LLP 1225.002 D2).
pub(super) fn audit_object_bytes(
    bytes: &[u8],
    excluded_ranges: &[Range<usize>],
    dev_markers: &[&str],
) -> Result<()> {
    let wgsl_len = FORBIDDEN_WGSL_MARKERS.len();
    let needles: Vec<_> = FORBIDDEN_WGSL_MARKERS
        .iter()
        .copied()
        .chain(dev_markers.iter().map(|m| m.as_bytes()))
        .collect();
    let mut head = [usize::MAX; 256];
    let mut next = vec![usize::MAX; needles.len()];
    // A possible match must end its shortest prefix on a byte with shift zero.
    let m = needles
        .iter()
        .map(|n| n.len())
        .filter(|&n| n != 0)
        .min()
        .unwrap();
    let mut shift = [m; 256];
    for (p, needle) in needles.iter().enumerate().rev() {
        if let Some(&first) = needle.first() {
            next[p] = std::mem::replace(&mut head[first as usize], p);
            for (j, &byte) in needle[..m].iter().enumerate() {
                let step = &mut shift[byte as usize];
                *step = (*step).min(m - 1 - j);
            }
        }
    }
    let mut sorted: Vec<Range<usize>> = excluded_ranges
        .iter()
        .filter(|r| r.start <= r.end && r.start < bytes.len())
        .map(|r| r.start..r.end.min(bytes.len()))
        .collect();
    sorted.sort_unstable_by_key(|r| (r.start, r.end));
    sorted.push(bytes.len()..bytes.len());
    let (mut best, mut limit, mut gap_start) = (None, usize::MAX, 0usize);
    'gaps: for ex in sorted {
        let gap = &bytes[gap_start.min(ex.start)..ex.start];
        let mut pos = m - 1;
        while pos < gap.len() {
            let s = shift[gap[pos] as usize];
            if s != 0 {
                pos += s;
                continue;
            }
            let start = pos + 1 - m;
            let mut p = head[gap[start] as usize];
            while p < limit {
                if gap[start..].starts_with(needles[p]) {
                    best = Some((p, gap_start + start));
                    limit = p;
                    if p == 0 {
                        break 'gaps;
                    }
                    break;
                }
                p = next[p];
            }
            pos += 1;
        }
        gap_start = gap_start.max(ex.end);
    }
    if let Some((prio, abs)) = best {
        let msg = if prio < wgsl_len {
            format!(
                "release world object contains raw WGSL marker {:?} at byte offset {abs} (LLP 1225.002 D2)",
                String::from_utf8_lossy(FORBIDDEN_WGSL_MARKERS[prio])
            )
        } else {
            format!(
                "release world object contains development command marker {:?} at byte offset {abs} (LLP 1225.002 D2)",
                dev_markers[prio - wgsl_len]
            )
        };
        return Err(msg.into());
    }
    Ok(())
}

/// Extracts source-derived `exact.dev/` development command markers from a
/// world package's `src/` tree (if any) so inlined dev command literals are
/// caught alongside symbols (LLP 1225.002 D2).
pub(super) fn derive_world_dev_markers(world_dirs: &[PathBuf]) -> Vec<String> {
    let mut markers = BTreeSet::new();
    let mut buf = String::new();
    for dir in world_dirs {
        let src = dir.join("src");
        collect_dev_markers_in_dir(&src, &mut buf, &mut markers);
    }
    markers.into_iter().collect()
}

fn collect_dev_markers_in_dir(dir: &Path, buf: &mut String, out: &mut BTreeSet<String>) {
    use std::io::Read;
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_dev_markers_in_dir(&path, buf, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            buf.clear();
            if fs::File::open(&path)
                .and_then(|mut f| f.read_to_string(buf))
                .is_err()
            {
                continue;
            }
            // Find string literals starting with `"exact.dev/` in development-only command definitions.
            let mut offset = 0;
            while let Some(rel) = buf[offset..].find("\"exact.dev/") {
                let start = offset + rel + 1;
                if let Some(end_rel) = buf[start..].find('"') {
                    let topic = &buf[start..start + end_rel];
                    if topic.len() > "exact.dev/".len() && !topic.contains('{') {
                        out.insert(topic.to_string());
                    }
                    offset = start + end_rel + 1;
                } else {
                    break;
                }
            }
        }
    }
}

/// Fails closed when `1225.000`'s shared bundle verifier exits non-zero,
/// preventing unverified shader bundles from reaching `include_bytes!` (LLP 1225.002 D2).
pub(super) fn require_verifier_success(
    ok: bool,
    package: &str,
    bake_target: &str,
    dest: &Path,
) -> Result<()> {
    if ok {
        return Ok(());
    }
    Err(format!(
        "pre-embed Metal shader verification failed for {package} ({bake_target}) at {}",
        dest.display()
    )
    .into())
}

#[cfg(test)]
#[path = "world_audit_tests.rs"]
mod tests;
