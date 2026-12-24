use crate::delivery::ASSET;
use crate::sdk::{run, Sdk};
use crate::{Product, Result, Sizes, LIBRARY, MIN_SDK, PAGE, PLAN, TARGET_SDK};
use std::collections::HashSet;
use std::io::{Cursor, Read, Seek, SeekFrom, Write};
use std::{
    fs,
    path::{Path, PathBuf},
};

/// `delivery` says the build stored a validated `delivery.json`; only then is that entry allowed.
pub(crate) fn verify(
    bytes: &[u8],
    product: Product,
    ceiling: Sizes,
    delivery: bool,
    inspect: impl FnOnce() -> Result<(String, String)>,
) -> Result<Sizes> {
    let sizes = measure(bytes, product, delivery)?;
    sizes.check(ceiling)?;
    let (badge, tree) = inspect()?;
    badging(&badge, product)?;
    native_extraction(&tree)?;
    Ok(sizes)
}

pub(crate) fn native_extraction(tree: &str) -> Result<()> {
    // The pinned aapt2 indents direct children of the manifest six spaces.
    let element = "      E: application ";
    if attribute(tree, element, "extractNativeLibs(0x010104ea)") != Some(vec!["false"]) {
        return Err("android:extractNativeLibs must be explicitly false on application; rebuild the manifest".into());
    }
    Ok(())
}

pub(crate) fn quoted(value: &str) -> Option<&str> {
    value.strip_prefix('"')?.split_once('"').map(|(v, _)| v)
}

/// The values of the platform attribute `name` (with its resource identifier) among the
/// attributes of the sole `element` line of the pinned aapt2's manifest tree, its
/// indentation included, or none when there is no such element or more than one.
pub(crate) fn attribute<'a>(tree: &'a str, element: &str, name: &str) -> Option<Vec<&'a str>> {
    let depth = element.len() - element.trim_start().len() + 2;
    let attributes = format!("{:depth$}A: ", "");
    let value = format!("{attributes}http://schemas.android.com/apk/res/android:{name}=");
    let mut lines = tree.lines().peekable();
    lines.find(|line| line.starts_with(element))?;
    let mut found = Vec::new();
    while let Some(line) = lines.next_if(|line| line.starts_with(&attributes)) {
        found.extend(line.strip_prefix(&value));
    }
    (!lines.any(|line| line.starts_with(element))).then_some(found)
}

fn badging(output: &str, product: Product) -> Result<()> {
    let package = product.package();
    let activity = format!("{package}.MainActivity");
    launchable(output, package, MIN_SDK, TARGET_SDK, &activity)
}

/// Checks the badging names `package`, its least API, the API it targets and the one
/// launchable `activity`, and is not debuggable.
pub(crate) fn launchable(
    output: &str,
    package: &str,
    min: u32,
    target: u32,
    activity: &str,
) -> Result<()> {
    for (prefix, value, name) in [
        ("package: name=", package.to_owned(), "package"),
        ("minSdkVersion:", min.to_string(), "minSdk"),
        ("targetSdkVersion:", target.to_string(), "targetSdk"),
        (
            "launchable-activity: name=",
            activity.into(),
            "launchable Activity",
        ),
    ] {
        let mut actual = output.lines().filter_map(|line| line.strip_prefix(prefix));
        let first = actual
            .next()
            .and_then(|line| line.strip_prefix('\'')?.split_once('\''));
        if first.map(|(v, _)| v) != Some(value.as_str()) || actual.next().is_some() {
            bail!("{name} must be {value}; rebuild the manifest");
        }
    }
    if output.lines().any(|line| line == "application-debuggable") {
        return Err("release APK is debuggable; rebuild the release manifest".into());
    }
    Ok(())
}

fn measure(bytes: &[u8], product: Product, delivery: bool) -> Result<Sizes> {
    let invalid = "APK ZIP directory is malformed; rebuild the APK";
    let dir = directory(bytes).ok_or(invalid)?;
    let block = dir.signature(bytes).ok_or(
        "APK signature block is missing or malformed; sign the aligned APK with apksigner",
    )?;
    let mut seen = HashSet::with_capacity(dir.count);
    let mut bootstrap = 0;
    let mut sizes = Sizes {
        apk: bytes.len() as u64,
        signature: block as u64,
        ..Sizes::default()
    };
    let descriptor = "APK ZIP data descriptors are unsupported; rebuild with the SDK pipeline";
    for entry in dir.entries(bytes, Some((block, descriptor)), invalid) {
        let entry = entry?;
        if !seen.insert(entry.name) {
            bail!("duplicate APK entry {}; rebuild the APK", entry.name);
        }
        let len = entry.data.len() as u64;
        match entry.name {
            LIBRARY if matches!(product, Product::Hello) => {
                if entry.method != 0 {
                    return Err("native library must be stored; pack it with zip -0".into());
                }
                elf(entry.data)?;
                sizes.library = len;
            }
            PLAN if matches!(product, Product::Hello) => sizes.plan = len,
            ASSET if delivery && matches!(product, Product::Hello) => bootstrap = len,
            "classes.dex" => sizes.dex = len,
            "AndroidManifest.xml" => sizes.resources += len,
            "resources.arsc" if entry.method == 0 => sizes.resources += len,
            name => {
                bail!("unexpected APK entry {name}; rebuild the product package");
            }
        }
    }
    if !seen.contains("AndroidManifest.xml")
        || !seen.contains("resources.arsc")
        || sizes.dex == 0
        || matches!(product, Product::Hello) && (sizes.library == 0 || sizes.plan == 0)
        || delivery && !seen.contains(ASSET)
    {
        return Err("APK entries are missing; rebuild the product package".into());
    }
    // The delivery bootstrap is an app asset like the plan and is counted with it.
    sizes.plan += bootstrap;
    sizes.zip_overhead = sizes
        .apk
        .checked_sub(sizes.library + sizes.dex + sizes.resources + sizes.plan + sizes.signature)
        .ok_or(invalid)?;
    Ok(sizes)
}

pub(crate) struct Entry<'a> {
    pub(crate) name: &'a str,
    pub(crate) method: u16,
    pub(crate) crc: u32,
    pub(crate) uncompressed_len: usize,
    pub(crate) data: &'a [u8],
}

impl<'a> Entry<'a> {
    pub(crate) fn extract(&self, out: &mut impl Write) -> Result<()> {
        let mut writer = flate2::CrcWriter::new(out);
        if self.method == 8 {
            let mut data =
                flate2::read::DeflateDecoder::new(self.data).take(self.uncompressed_len as u64 + 1);
            std::io::copy(&mut data, &mut writer).map(drop)
        } else {
            writer.write_all(self.data)
        }
        .map_err(|e| format!("{}: {e}.", self.name))?;
        let crc = writer.crc();
        if crc.sum() != self.crc || crc.amount() as usize != self.uncompressed_len {
            bail!("Bad CRC-32 for file '{}'.", self.name);
        }
        Ok(())
    }

    pub(crate) fn require_stored(&self, command: &str) -> Result<()> {
        if self.method != 0 {
            bail!("{} must be stored uncompressed ({command})", self.name);
        }
        Ok(())
    }

    pub(crate) fn stored_asset(&self, command: &str) -> Result<&'a [u8]> {
        self.require_stored(command)?;
        if self.data.is_empty() || self.uncompressed_len == 0 {
            bail!("{} is empty", self.name);
        }
        Ok(self.data)
    }
}

// The SDK pipeline produces single-disk ZIP32 APKs without archive comments. Hello stores
// at most six entries: manifest, resources, dex, library, plan and a delivery bootstrap; the
// game package six: manifest, resources, dex, library and two shader bundles.
pub(crate) fn directory(bytes: &[u8]) -> Option<Directory> {
    directory_in_range(bytes, 3, 6)
}

pub(crate) fn directory_in_range(bytes: &[u8], min: usize, max: usize) -> Option<Directory> {
    zip_directory(Cursor::new(bytes)).filter(|dir| (min..=max).contains(&dir.count))
}

pub(crate) fn zip_directory(mut apk: impl Read + Seek) -> Option<Directory> {
    let record = &mut [0; 22];
    let end = apk.seek(SeekFrom::End(-(record.len() as i64))).ok()?;
    let end = usize::try_from(end).ok()?;
    apk.read_exact(record).ok()?;
    directory_record(record, end, false)
}

fn directory_record(record: &[u8], end: usize, aar: bool) -> Option<Directory> {
    let offset = word(record, 16) as usize;
    let size = word(record, 12) as usize;
    let count = half(record, 10) as usize;
    (record.starts_with(b"PK\x05\x06\0\0\0\0")
        && half(record, 8) as usize == count
        && half(record, 20) as usize == record.len() - 22
        && offset.checked_add(size)? == end
        // Each central directory entry needs at least its 46-byte fixed header.
        && count * 46 <= size)
        .then_some(Directory {
            end,
            offset,
            count,
            aar,
        })
}

pub(crate) struct Directory {
    aar: bool,
    end: usize,
    offset: usize,
    pub(crate) count: usize,
}

impl Directory {
    pub(crate) fn signature(&self, bytes: &[u8]) -> Option<usize> {
        let directory = self.offset;
        let footer = directory.checked_sub(24)?;
        let len = usize::try_from(wide(bytes, footer)).ok()?.checked_add(8)?;
        let start = directory.checked_sub(len)?;
        (len >= 32
            && &bytes[footer + 8..directory] == b"APK Sig Block 42"
            && wide(bytes, start) == (len - 8) as u64)
            .then_some(len)
    }

    /// A signed APK ends its payload before the signature block and forbids data
    /// descriptors. The caller supplies its block size and descriptor diagnostic.
    /// After the declared entries, report any leftover directory bytes. Callers
    /// must see errors in the last entry before an error in the count.
    pub(crate) fn entries<'a>(
        &self,
        bytes: &'a [u8],
        signed: Option<(usize, &'static str)>,
        invalid: &'static str,
    ) -> impl Iterator<Item = Result<Entry<'a>>> {
        let mut index = self.offset;
        let (end, count, aar) = (self.end, self.count, self.aar);
        let (signature, descriptor_error) = signed.unzip();
        let payload = &bytes[..self.offset - signature.unwrap_or_default()];
        (0..=count).map_while(move |number| {
            if number == count {
                return (index != end).then(|| Err(invalid.into()));
            }
            let Some(row) = bytes
                .get(index..end)
                .filter(|row| row.len() >= 46 && row.starts_with(b"PK\x01\x02"))
            else {
                return Some(Err(invalid.into()));
            };
            if let Some(error) = descriptor_error.filter(|_| half(row, 8) & 8 != 0) {
                return Some(Err(error.into()));
            }
            let Some((item, length)) = entry(payload, row, aar) else {
                return Some(Err(invalid.into()));
            };
            index += length;
            Some(Ok(item))
        })
    }
}

fn entry<'a>(bytes: &'a [u8], central: &'a [u8], aar: bool) -> Option<(Entry<'a>, usize)> {
    let name_len = half(central, 28) as usize;
    let name_end = 46 + name_len;
    let next = name_end + half(central, 30) as usize + half(central, 32) as usize;
    let local = bytes.get(word(central, 42) as usize..)?;
    if local.len() < 30 || !local.starts_with(b"PK\x03\x04") || next > central.len() {
        return None;
    }
    let method = half(central, 10);
    let flags = half(central, 8);
    let name = central.get(46..name_end)?;
    let len = word(central, 20) as usize;
    let uncompressed_len = word(central, 24) as usize;
    if flags & 1 != 0
        || !matches!(method, 0 | 8)
        || method == 0 && len != uncompressed_len
        || half(local, 6) != flags
        || half(local, 8) != method
        || !(aar && flags & 8 != 0) && local[14..26] != central[16..28]
        || half(local, 26) as usize != name_len
        || local.get(30..30 + name_len)? != name
    {
        return None;
    }
    let start = 30 + name_len + half(local, 28) as usize;
    Some((
        Entry {
            name: std::str::from_utf8(name).ok()?,
            method,
            crc: word(central, 16),
            uncompressed_len,
            data: local.get(start..start.checked_add(len)?)?,
        },
        next,
    ))
}

pub(crate) fn aar_manifest(bytes: &[u8]) -> Result<Vec<u8>> {
    let invalid = "File is not a zip file. Supply a valid JAR or AAR.";
    let missing = "expected unique Android library entries and manifest. Supply a valid AAR with AndroidManifest.xml.";
    // Unlike the SDK's APKs, library ZIPs can carry a comment and data descriptors.
    let end = bytes
        .windows(22)
        .rposition(|r| r.starts_with(b"PK\x05\x06"))
        .ok_or(invalid)?;
    let dir = directory_record(&bytes[end..], end, true).ok_or(invalid)?;
    let entries = dir
        .entries(bytes, None, invalid)
        .map(|item| item.map(|e| (e.name, e)))
        .collect::<Result<std::collections::HashMap<_, _>>>()?;
    let entry = entries
        .get("AndroidManifest.xml")
        .filter(|_| entries.len() == dir.count)
        .ok_or(missing)?;
    let mut data = Vec::new();
    entry
        .extract(&mut data)
        .map_err(|e| format!("{e} Supply a valid AAR."))?;
    Ok(data)
}

/// Return the checked program header table for callers that also need ELF notes.
pub(crate) fn elf(bytes: &[u8]) -> Result<&[u8]> {
    let invalid = "native library must be an ELF64 AArch64 shared object; rebuild with NDK clang";
    if bytes.len() < 64
        || !bytes.starts_with(b"\x7fELF\x02\x01\x01")
        || half(bytes, 16) != 3
        || half(bytes, 18) != 183
        || half(bytes, 54) != 56
    {
        return Err(invalid.into());
    }
    let count = half(bytes, 56) as usize;
    let offset = usize::try_from(wide(bytes, 32)).map_err(|_| invalid)?;
    let end = offset.checked_add(count * 56).ok_or(invalid)?;
    let headers = bytes.get(offset..end).ok_or(invalid)?;
    let mut loads = 0;
    for (index, header) in headers.chunks_exact(56).enumerate() {
        if word(header, 0) != 1 {
            continue;
        }
        loads += 1;
        let (offset, address, file, memory, alignment) = (
            wide(header, 8),
            wide(header, 16),
            wide(header, 32),
            wide(header, 40),
            wide(header, 48),
        );
        if alignment < PAGE
            || !alignment.is_power_of_two()
            || offset % alignment != address % alignment
            || file > memory
            || offset.saturating_add(file) > bytes.len() as u64
        {
            bail!(
                "PT_LOAD #{index} has invalid bounds or 16 KiB alignment; relink with -Wl,-z,max-page-size={PAGE}"
            );
        }
    }
    if loads == 0 {
        return Err("native library has no PT_LOAD segments; rebuild the shared object".into());
    }
    Ok(headers)
}

fn half(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes(bytes[at..at + 2].try_into().unwrap())
}

pub(crate) fn take_word(input: &mut &[u8]) -> Option<u32> {
    Some(u32::from_le_bytes(input.split_off(..4)?.try_into().ok()?))
}

pub(crate) fn word(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
}

pub(crate) fn wide(bytes: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap())
}

pub(crate) fn no_driver(symbols: &str) -> Result<()> {
    if symbols.trim().is_empty() {
        return Err(
            "native symbol table is empty; inspect the release library before stripping".into(),
        );
    }
    for line in symbols.lines() {
        let name = line.to_ascii_lowercase();
        if [
            "_development::",
            "::development::",
            "read_development",
            "agent_driver",
            "agentdriver",
            "dev_driver",
            "devdriver",
            "exactdrive",
            "exact_runner::agent::handle",
            "exact_runner::runner::modules::agent::",
            "exact_session::test_driver::run",
            "exact_session::cli::authored_test",
            "exact_session::serve",
        ]
        .iter()
        .any(|word| name.contains(word))
        {
            bail!("development or agent driver symbol {line}; link only the release session");
        }
    }
    Ok(())
}

/// The first field of each POSIX nm row names the export.
pub(crate) fn export_names(symbols: &str) -> impl Iterator<Item = &str> {
    symbols
        .lines()
        .filter_map(|line| line.split_whitespace().next())
}

const DELIVERY_EXPORTS: [&str; 19] = [
    "Java_dev_exact_core_ExactDelivery_nativeAbandon",
    "Java_dev_exact_core_ExactDelivery_nativeActivate",
    "Java_dev_exact_core_ExactDelivery_nativeApplyUpdate",
    "Java_dev_exact_core_ExactDelivery_nativeDestroy",
    "Java_dev_exact_core_ExactDelivery_nativeMarkAbnormalExit",
    "Java_dev_exact_core_ExactDelivery_nativeMarkCleanExit",
    "Java_dev_exact_core_ExactDelivery_nativeMarkCrashMarker",
    "Java_dev_exact_core_ExactDelivery_nativeMarkFirstPixel",
    "Java_dev_exact_core_ExactDelivery_nativeMarkHealthy",
    "Java_dev_exact_core_ExactDelivery_nativeOpen",
    "Java_dev_exact_core_ExactDelivery_nativeOpenApp",
    "Java_dev_exact_core_ExactDelivery_nativeOpenAsset",
    "Java_dev_exact_core_ExactDelivery_nativeOpenBootstrap",
    "Java_dev_exact_core_ExactDelivery_nativeReportUnhealthy",
    "Java_dev_exact_core_ExactDelivery_nativeResume",
    "Java_dev_exact_core_ExactDelivery_nativeStageBlobFile",
    "Java_dev_exact_core_ExactDelivery_nativeStageMetadata",
    "Java_dev_exact_core_ExactDelivery_nativeStatus",
    "Java_dev_exact_core_ExactDelivery_nativeSuspend",
];

/// `delivery` admits the delivery entry points; without it they are refused.
pub(crate) fn exports(symbols: &str, delivery: bool) -> Result<()> {
    let mut expected = vec![
        "Java_dev_exact_core_ExactJni_appCreate",
        "Java_dev_exact_core_ExactJni_appDestroy",
        "Java_dev_exact_core_ExactJni_sessionAcknowledge",
        "Java_dev_exact_core_ExactJni_sessionCreate",
        "Java_dev_exact_core_ExactJni_sessionDestroy",
        "Java_dev_exact_core_ExactJni_sessionDrain",
        "Java_dev_exact_core_ExactJni_sessionPostInput",
        "Java_dev_exact_core_ExactJni_sessionRevisionRange",
        "Java_dev_exact_core_SceneCatalogueJni_fingerprint",
    ];
    if delivery {
        expected.extend(DELIVERY_EXPORTS);
        expected.sort_unstable();
    }
    let mut actual: Vec<_> = export_names(symbols).collect();
    actual.sort_unstable();
    if actual != expected {
        bail!("unexpected release exports {actual:?}; expected only {expected:?}");
    }
    Ok(())
}

pub(crate) fn verify_apk(
    sdk: &Sdk,
    signed: &Path,
    product: Product,
    ceiling: Sizes,
    delivery: bool,
) -> Result<Sizes> {
    let bytes = fs::read(signed).map_err(|error| format!("read signed APK: {error}"))?;
    verify(&bytes, product, ceiling, delivery, || inspect(sdk, signed))
}

pub(crate) struct ApkTools<'a, W> {
    pub sdk: &'a Sdk,
    pub workspace: W,
    pub apk: &'a Path,
    pub scratch: tempfile::TempDir,
}

impl<W> ApkTools<'_, W> {
    pub fn extract(&self, name: &str, bytes: &[u8], step: &str) -> Result<PathBuf> {
        let path = self
            .scratch
            .path()
            .join(name.rsplit('/').next().unwrap_or(name));
        crate::build::io(fs::write(&path, bytes), step)?;
        Ok(path)
    }
}

pub(crate) fn inspect(sdk: &Sdk, signed: &Path) -> Result<(String, String)> {
    let check =
        |tool: &Path, args: &[&str], step| run(sdk.command(tool).args(args).arg(signed), step);
    check(
        &sdk.zipalign,
        &["-c", "-P", "16", "-v", "4"],
        "verify APK ZIP alignment",
    )?;
    let signature = check(
        &sdk.apksigner,
        &["verify", "--verbose", "--Werr"],
        "verify APK signature",
    )?;
    if !signature.lines().any(|line| {
        ["v2", "v3", "v3.1"].iter().any(|scheme| {
            line.starts_with(&format!("Verified using {scheme} scheme")) && line.ends_with(": true")
        })
    }) {
        return Err(
            "APK signature requires v2 or later; sign the aligned APK with apksigner".into(),
        );
    }
    let badge = check(
        &sdk.aapt2,
        &["dump", "badging"],
        "verify Android manifest badging",
    )?;
    let tree = check(
        &sdk.aapt2,
        &["dump", "xmltree", "--file", "AndroidManifest.xml"],
        "read the signed Android manifest",
    )?;
    Ok((badge, tree))
}
