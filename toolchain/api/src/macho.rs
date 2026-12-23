//! Universal Mach-O containers and the iOS host template rule (LLP 1214.002 D2, LLP 1242 D3).

use crate::invalid_payload as bad;
use std::path::{Component, Path, PathBuf};

pub const CPU_TYPE_ARM64: u32 = 0x0100_000c;

fn magic(bytes: &[u8]) -> Option<u32> {
    bytes.first_chunk().copied().map(u32::from_be_bytes)
}

pub fn has_native_magic(bytes: &[u8]) -> bool {
    bytes.starts_with(b"\x7fELF")
        || bytes.starts_with(b"!<arch>\n")
        || matches!(magic(bytes), Some(0xfeed_facf | 0xcffa_edfe))
        || fat_format(bytes).is_some()
}

/// A device link may list sibling frameworks. A reusable template lists no nested code.
pub fn reserved_ios_entry(name: &std::ffi::OsStr) -> bool {
    let name = name.to_string_lossy().to_ascii_lowercase();
    matches!(
        name.as_str(),
        "_codesignature" | "coderesources" | "embedded.mobileprovision"
    ) || [".app", ".appex", ".xpc", ".dylib", ".plugin", ".framework"]
        .iter()
        .any(|s| name.ends_with(s))
}

/// The names a relative path descends through, or `None` if it can leave its root.
/// Whoever reads a host manifest reads its paths through this.
pub fn confined(rel: &Path) -> Option<PathBuf> {
    let names = rel.components().filter(|part| *part != Component::CurDir);
    names
        .map(|part| matches!(part, Component::Normal(_)).then(|| part.as_os_str()))
        .collect()
}

/// A directory suffix can disappear when reading the path but fail on output.
pub fn names_file(path: &Path) -> bool {
    let raw = path.as_os_str().as_encoded_bytes();
    path.file_name().is_some() && !raw.ends_with(b"/") && !raw.ends_with(b"/.")
}

/// A flat iOS bundle holds its resources at the root. A top-level Resources
/// directory makes codesign look for nested code among the other files.
fn ios_bundle_path(inside: &Path, directory: bool) -> &Path {
    let mut parts = inside.iter();
    let first = parts.next().unwrap_or_default();
    let rest = parts.as_path();
    if first.eq_ignore_ascii_case("Resources") && (directory || rest.file_name().is_some()) {
        rest
    } else {
        inside
    }
}

/// Apple file system decomposition preserves these starters, including U+212B.
/// Combining marks in the same ranges still reorder with adjacent marks.
pub fn ios_signing_name(name: &str) -> String {
    let classes = icu_normalizer::properties::CanonicalCombiningClassMapBorrowed::new();
    let keep = |c: char| match c as u32 {
        0x2000..=0x2fff => classes.get_u8(c) == 0,
        0xf900..=0xfaff | 0x105c9 | 0x105e4 | 0x2f800..=0x2faff => true,
        // Core Foundation treats these ICU combining marks as starters.
        0x5c8..=0x5c9 | 0x1ade..=0x1adf | 0x1aec..=0x1af0 => true,
        0x10ecb..=0x10ecf | 0x10ef0..=0x10ef9 | 0x1d127..=0x1d128 => true,
        0x1d250..=0x1d252 | 0x1d25b..=0x1d25c | 0x1d25f | 0x1d280..=0x1d281 => true,
        _ => false,
    };
    let nfd = icu_normalizer::DecomposingNormalizerBorrowed::new_nfd();
    let mut out = String::with_capacity(name.len());
    for part in name.split_inclusive(keep) {
        let plain = part.trim_end_matches(keep);
        out.push_str(&nfd.normalize(plain));
        out.push_str(&part[plain.len()..]);
    }
    out
}

/// Check the confined executable path as codesign will see it. Its temporary
/// sibling adds ".cstemp" to the leaf. A component that fits on Linux must
/// still fit after decomposition, even when packing on a Mac.
pub fn ios_executable_path(inside: &Path, entry: &str) -> crate::Result<String> {
    let raw = ios_bundle_path(inside, false).to_string_lossy();
    if raw.len() <= 248 && raw.is_ascii() {
        return Ok(raw.into_owned());
    }
    let output = ios_signing_name(&raw);
    for (i, (src, dst)) in raw.rsplit('/').zip(output.rsplit('/')).enumerate() {
        let fix = match (i, dst.encode_utf16().count()) {
            (0, 249..) => "shorten the executable to 248 UTF-16 units after decomposition",
            (_, 256..) => "shorten the directory to 255 UTF-16 units after decomposition",
            _ if src.len() <= 255 && dst.len() > 255 => {
                "shorten the component to 255 UTF-8 bytes after decomposition for Linux"
            }
            _ => continue,
        };
        let detail = format!("component {src:?} is too long");
        return Err(bad(entry, detail, fix));
    }
    Ok(output)
}

/// Check each entry before copying. A resource lifted to the root must have
/// its own name there, distinct from the executable and the files we stamp.
pub fn ios_template_source<'a>(
    src: &Path,
    inside: &'a Path,
    directory: bool,
    device: bool,
) -> Option<&'a Path> {
    let output = ios_bundle_path(inside, directory);
    let lifted = output != inside;
    if lifted && output.parent() == Some(Path::new("")) {
        let root = src.ancestors().nth(2)?;
        let name = output.as_os_str();
        let mut entries = std::fs::read_dir(root).ok()?;
        let free = entries.all(|e| e.is_ok_and(|e| !e.file_name().eq_ignore_ascii_case(name)));
        // A volume may also treat two Unicode spellings as the same entry.
        if !free || root.join(name).symlink_metadata().is_ok() {
            return None;
        }
    }
    allowed(output, directory, device, lifted).then_some(output)
}

/// Check a path in the assembled bundle before signing it.
pub fn ios_template_entry(inside: &Path, directory: bool, device: bool) -> bool {
    allowed(inside, directory, device, false)
}

// A device build signs each entry of Frameworks as a framework. Only a per-app link supplies them.
fn allowed(inside: &Path, directory: bool, device: bool, lifted: bool) -> bool {
    let mut names = inside.iter().map(|name| name.to_string_lossy());
    let first = names.next().unwrap_or_default().to_ascii_lowercase();
    let nested = names.next().is_some();
    let stamped = matches!(
        first.as_str(),
        "info.plist"
            | "privacyinfo.xcprivacy"
            | "hello.plan"
            | "hello.sites"
            | "hello.selections"
            | "font-stacks.json"
            | "vectors.bin"
            | "exact-cohort.json"
    );
    !(directory && first == "resources")
        && !inside.file_name().is_some_and(reserved_ios_entry)
        && !((directory || lifted) && !nested && stamped)
        && !(device && first == "frameworks" && (nested || !directory))
}

#[cfg(unix)]
pub fn executable_bit(meta: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::PermissionsExt;
    meta.permissions().mode() & 0o111 != 0
}

#[cfg(not(unix))]
pub fn executable_bit(_: &std::fs::Metadata) -> bool {
    false
}

/// The caller supplies at least the first eight bytes, or the whole file if shorter.
pub fn ios_resource(bytes: &[u8], executable: bool) -> bool {
    !executable
        && !has_native_magic(bytes)
        && !matches!(magic(bytes), Some(0xfeed_face | 0xcefa_edfe))
        && !bytes.starts_with(b"#!")
}

// Entry width and field readers for each architecture table format.
type FatFormat = (usize, fn([u8; 4]) -> u32, fn([u8; 8]) -> u64);

fn fat_format(bytes: &[u8]) -> Option<FatFormat> {
    match magic(bytes)? {
        0xcafe_babe => Some((20, u32::from_be_bytes, u64::from_be_bytes)),
        0xbeba_feca => Some((20, u32::from_le_bytes, u64::from_le_bytes)),
        0xcafe_babf => Some((32, u32::from_be_bytes, u64::from_be_bytes)),
        0xbfba_feca => Some((32, u32::from_le_bytes, u64::from_le_bytes)),
        _ => None,
    }
}

/// Visit every declared slice. A thin file must itself be arm64.
/// The visitor checks the actual Mach-O header against the expected CPU.
pub fn visit_slices<E>(
    bytes: &[u8],
    invalid: impl Fn(&'static str) -> E,
    mut visit: impl FnMut(u32, &[u8]) -> Result<(), E>,
) -> Result<(), E> {
    let Some((width, word, long)) = fat_format(bytes) else {
        return visit(CPU_TYPE_ARM64, bytes);
    };
    let header = bytes
        .get(..8)
        .ok_or_else(|| invalid("truncated fat Mach-O header"))?;
    let count = word(header[4..].try_into().unwrap()) as usize;
    if !(1..=64).contains(&count) {
        return Err(invalid("invalid universal Mach-O slice count"));
    }
    let end = 8 + count * width;
    let table = bytes
        .get(8..end)
        .ok_or_else(|| invalid("universal Mach-O table exceeds file bounds"))?;
    let mut arm64 = false;
    for entry in table.chunks_exact(width) {
        let cpu = word(entry[..4].try_into().unwrap());
        let (offset, size) = if width == 32 {
            (
                long(entry[8..16].try_into().unwrap()),
                long(entry[16..24].try_into().unwrap()),
            )
        } else {
            (
                u64::from(word(entry[8..12].try_into().unwrap())),
                u64::from(word(entry[12..16].try_into().unwrap())),
            )
        };
        let limit = offset
            .checked_add(size)
            .filter(|&n| offset >= end as u64 && n <= bytes.len() as u64)
            .ok_or_else(|| invalid("universal Mach-O slice out of bounds"))?;
        visit(cpu, &bytes[offset as usize..limit as usize])?;
        arm64 |= cpu == CPU_TYPE_ARM64;
    }
    if !arm64 {
        return Err(invalid("universal Mach-O contains no ARM64 slice"));
    }
    Ok(())
}

const MH_OBJECT: u32 = 1;
const MH_EXECUTE: u32 = 2;
const LC_SEGMENT_64: u32 = 0x19;
const LC_CODE_SIGNATURE: u32 = 0x1D;
const LC_VERSION_MIN_MACOSX: u32 = 0x24;
const LC_VERSION_MIN_IPHONEOS: u32 = 0x25;
const LC_BUILD_VERSION: u32 = 0x32;
const PLATFORM_IOS: u32 = 2;
const PLATFORM_IOSSIMULATOR: u32 = 7;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum MachoPolicy {
    MacHost,
    IosArchiveOrBinary,
    IosObject { simulator: bool },
    IosUnsigned { simulator: bool },
    IosTemplate { simulator: bool },
    Stamp,
}

/// Apply the template rule to every slice. The catalogue also checks the ARM64
/// platform, while a direct stamp only needs a reusable executable.
pub fn verify_slice(cpu: u32, bytes: &[u8], path: &str, policy: MachoPolicy) -> crate::Result<()> {
    use MachoPolicy::*;
    let template = matches!(policy, IosTemplate { .. } | Stamp);
    let fix = "rebuild the Mach-O binary for the listed architecture with the matching Apple SDK";
    if bytes.len() < 32 {
        return Err(bad(path, "truncated 64-bit Mach-O header", fix));
    }
    let word = match bytes[..4] {
        [0xcf, 0xfa, 0xed, 0xfe] => u32::from_le_bytes,
        [0xfe, 0xed, 0xfa, 0xcf] if !template => u32::from_be_bytes,
        _ => return Err(bad(path, "not a 64-bit Mach-O binary", fix)),
    };
    let read = |data: &[u8], at: usize| word(data[at..at + 4].try_into().unwrap());
    let cputype = read(bytes, 4);
    if cputype != cpu {
        let detail = format!("Mach-O cputype 0x{cputype:08x} does not match 0x{cpu:08x}");
        return Err(bad(path, detail, fix));
    }
    let mut commands = bytes[32..]
        .get(..read(bytes, 20) as usize)
        .ok_or_else(|| bad(path, "Mach-O load commands exceed file bounds", fix))?;
    let simulator = match policy {
        MacHost => return Ok(()),
        IosArchiveOrBinary | Stamp => false,
        IosObject { simulator } | IosUnsigned { simulator } | IosTemplate { simulator } => {
            simulator
        }
    };
    let object = matches!(policy, IosObject { .. });
    let platform_required = cpu == CPU_TYPE_ARM64 && policy != Stamp;
    if template && read(bytes, 12) != MH_EXECUTE {
        return Err(bad(path, "expected a Mach-O executable", fix));
    }
    if object && read(bytes, 12) != MH_OBJECT {
        return Err(bad(path, "expected a relocatable Mach-O object", fix));
    }
    let rust_device_object = !simulator && object && path == "apple/modules/libExactSession.a";
    let mut found_platform = false;
    for _ in 0..read(bytes, 16) {
        if commands.len() < 8 {
            return Err(bad(path, "truncated Mach-O load command", fix));
        }
        let cmd = read(commands, 0);
        let cmdsize = read(commands, 4) as usize;
        if !(8..=commands.len()).contains(&cmdsize) || (template && !cmdsize.is_multiple_of(8)) {
            return Err(bad(path, "invalid Mach-O load command size", fix));
        }
        let (command, rest) = commands.split_at(cmdsize);
        commands = rest;
        if policy != IosArchiveOrBinary && cmd == LC_CODE_SIGNATURE {
            return Err(bad(
                path,
                "prebuilt iOS host binary carries LC_CODE_SIGNATURE",
                "link prebuilt iOS host binaries unsigned with -no_adhoc_codesign and skip codesign before packing",
            ));
        }
        if template && cmd == LC_SEGMENT_64 {
            // LC_SEGMENT_64 holds 80 bytes per section after its 72-byte header.
            if cmdsize < 72 || read(command, 64).checked_mul(80) != Some((cmdsize - 72) as u32) {
                return Err(bad(path, "invalid Mach-O section table", fix));
            }
            for section in command[72..].chunks_exact(80) {
                if section.starts_with(b"__entitlements\0") || section.starts_with(b"__ents_der\0")
                {
                    let remedy = "link the template without entitlement sections";
                    return Err(bad(path, "embedded host entitlements", remedy));
                }
            }
        }
        if !platform_required {
            continue;
        }
        if cmd == LC_VERSION_MIN_MACOSX {
            return Err(bad(path, "unexpected LC_VERSION_MIN_MACOSX", fix));
        }
        if cmd == LC_VERSION_MIN_IPHONEOS {
            // The Rust device archive includes arm64 objects targeting iOS 10,
            // before LC_BUILD_VERSION. Keep this form out of the executable,
            // the Swift libraries and every simulator input.
            if !rust_device_object
                || found_platform
                || cmdsize != 16
                || !(0x0007_0000..0x000C_0000).contains(&read(command, 8))
            {
                return Err(bad(path, "unexpected LC_VERSION_MIN_IPHONEOS", fix));
            }
            found_platform = true;
        }
        if cmd == LC_BUILD_VERSION {
            if found_platform {
                return Err(bad(path, "multiple Mach-O platform commands", fix));
            }
            if cmdsize < 12 {
                return Err(bad(path, "truncated LC_BUILD_VERSION command", fix));
            }
            let platform = read(command, 8);
            let (expected, remedy) = if simulator {
                (
                    PLATFORM_IOSSIMULATOR,
                    "compile for iphonesimulator (aarch64-apple-ios-sim)",
                )
            } else {
                (PLATFORM_IOS, "compile for iphoneos (aarch64-apple-ios)")
            };
            if platform != expected {
                let detail = format!("LC_BUILD_VERSION platform {platform}, expected {expected}");
                return Err(bad(path, detail, remedy));
            }
            found_platform = true;
        }
    }
    if (template || matches!(policy, IosUnsigned { .. }))
        && (read(bytes, 16) == 0 || !commands.is_empty())
    {
        return Err(bad(path, "invalid Mach-O load command count", fix));
    }
    if platform_required && !found_platform {
        return Err(bad(path, "missing required LC_BUILD_VERSION", fix));
    }
    Ok(())
}
