//! Every byte of a bundle is attributed to a group (LLP 1172.006 E9): a Rust crate, the Swift
//! module, a generated source location, the system imports, the linker's own, a resource, or
//! the headers and link edit that no symbol owns. `apple/ledger.toml` caps each device group.
use crate::Result;
use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;
use std::{fs, path::Path};

mod v0;

pub type Ledger = BTreeMap<String, u64>;

/// What the link map's symbols do not cover in the stripped executable.
pub const UNOWNED: &str = "headers-alignment-and-linkedit";
/// Remapped generated source locations are stable under the named code ceiling.
pub const BUILD_PATHS: &str = "build-source-paths";
const RESOURCE: &str = "resource:";

/// The executable's groups, from the link map written before stripping, and each other file of
/// the bundle as a resource.
pub fn of_bundle(map: &Path, bundle: &Path, executable: &Path) -> Result<Ledger> {
    // The linker writes literal-string bytes into the map without UTF-8 escaping.
    let bytes = fs::read(map).map_err(|e| format!("read {}: {e}", map.display()))?;
    let size = fs::metadata(executable).map_err(|e| e.to_string())?.len();
    let app_module = bundle_scene_module(bundle);
    let mut ledger = of_link_map_for_module(&bytes, size, app_module.as_deref())?;
    resources(bundle, bundle, executable, &mut ledger)?;
    Ok(ledger)
}

fn bundle_scene_module(bundle: &Path) -> Option<String> {
    let plist = fs::read_to_string(bundle.join("Info.plist")).ok()?;
    let after = plist.split_once("<key>UISceneDelegateClassName</key>")?.1;
    let start = after.find("<string>")? + "<string>".len();
    let value = after[start..].split_once("</string>")?.0.trim();
    let (module, _) = value.rsplit_once('.')?;
    (!module.is_empty()).then(|| module.to_owned())
}

fn resources(
    directory: &Path,
    bundle: &Path,
    executable: &Path,
    ledger: &mut Ledger,
) -> Result<()> {
    for entry in fs::read_dir(directory).map_err(|e| e.to_string())? {
        let path = entry.map_err(|e| e.to_string())?.path();
        if path.is_dir() {
            resources(&path, bundle, executable, ledger)?;
        } else if path != executable {
            let name = path.strip_prefix(bundle).map_err(|e| e.to_string())?;
            let bytes = fs::metadata(&path).map_err(|e| e.to_string())?.len();
            ledger.insert(format!("{RESOURCE}{}", name.display()), bytes);
        }
    }
    Ok(())
}

/// The crate a Rust symbol's path starts in, from either mangling.
pub fn rust_crate(name: &str) -> Option<&str> {
    rust_crate_bytes(name.as_bytes())
}

fn rust_crate_bytes(name: &[u8]) -> Option<&str> {
    if let Some(rest) = name.strip_prefix(b"__ZN") {
        return identifier_tail(rest).map(|(n, _)| n);
    }
    let rest = name.strip_prefix(b"__R")?;
    // A crate root is `C`, an optional `s<base62>_` disambiguator, then a length-prefixed name.
    rest.iter()
        .enumerate()
        .filter(|(_, b)| **b == b'C')
        .find_map(|(i, _)| {
            let tail = &rest[i + 1..];
            let id = match tail.strip_prefix(b"s") {
                Some(after) => split_byte(after, b'_')?.1,
                None => tail,
            };
            identifier_tail(id).map(|(name, _)| name)
        })
}

fn identifier_tail(text: &[u8]) -> Option<(&str, &[u8])> {
    let digits = text.iter().take_while(|b| b.is_ascii_digit()).count();
    let length = usize::try_from(number(&text[..digits], 10)?).ok()?;
    let (name, tail) = text[digits..].split_at_checked(length)?;
    let (&first, rest) = name.split_first()?;
    if !(first.is_ascii_alphabetic() || first == b'_')
        || !rest.iter().all(|b| b.is_ascii_alphanumeric() || *b == b'_')
    {
        return None;
    }
    Some((std::str::from_utf8(name).ok()?, tail))
}

fn link_map_rows(map: &[u8]) -> impl Iterator<Item = (&[u8], &[u8])> {
    let mut section: &[u8] = b"";
    map.split(|&b| b == b'\n').filter_map(move |line| {
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        if let Some(h) = line.strip_prefix(b"# ") {
            if h.ends_with(b":") {
                section = h;
            }
            return None;
        }
        Some((section, line))
    })
}

#[inline]
fn split_byte(raw: &[u8], delim: u8) -> Option<(&[u8], &[u8])> {
    let i = raw.iter().position(|&b| b == delim)?;
    Some((&raw[..i], &raw[i + 1..]))
}

#[inline]
fn number(bytes: &[u8], radix: u32) -> Option<u64> {
    let digits = bytes.strip_prefix(b"+").unwrap_or(bytes);
    if digits.is_empty() {
        return None;
    }
    digits.iter().try_fold(0u64, |value, &b| {
        value
            .checked_mul(radix.into())?
            .checked_add((b as char).to_digit(radix)?.into())
    })
}

fn hex_u64(raw: &[u8]) -> Option<u64> {
    let s = raw.trim_ascii();
    number(s.strip_prefix(b"0x").unwrap_or(s), 16)
}

fn indexed(row: &[u8]) -> Option<(Option<u32>, &[u8])> {
    let (index, value) = split_byte(row.strip_prefix(b"[")?, b']')?;
    let id = number(index.trim_ascii(), 10).and_then(|i| u32::try_from(i).ok());
    Some((id, value.trim_ascii()))
}

type GroupKey<'a> = (&'static str, &'a str);

fn classify_object<'a>(object: &'a str, swift: Option<&'a str>) -> (bool, GroupKey<'a>) {
    if object == "linker synthesized" {
        (false, ("", "linker-synthesized"))
    } else if object.ends_with(".tbd")
        || object.ends_with(".dylib")
        || object.contains(".framework/")
    {
        (false, ("", "system-imports"))
    } else if let Some(module) = swift {
        (false, ("swift:", module))
    } else if object.contains("compiler_builtins") {
        (false, ("", "rust:compiler_builtins"))
    } else if object.contains(".a(") {
        let label = if object.contains("libExactTransport.a(") {
            "swift:ExactTransport"
        } else if object.contains("libExactVectors.a(") {
            "swift:ExactVectors"
        } else {
            "rust-unnamed-data"
        };
        (true, ("", label))
    } else if stem_matches_module(Path::new(object), "ExactHello") {
        (false, ("", "swift:ExactHello"))
    } else {
        let file = Path::new(object)
            .file_name()
            .and_then(|f| f.to_str())
            .unwrap_or(object);
        (false, ("object:", file))
    }
}

#[derive(Default)]
struct Object<'a> {
    path: Cow<'a, str>,
    archive: bool,
    swift_object: bool,
    host: bool,
    module: Option<&'a str>,
    fallback: Option<&'a str>,
    bytes: Option<u64>,
}

impl<'a> Object<'a> {
    fn new(path: &'a [u8], app: Option<&'a str>) -> Self {
        let path = String::from_utf8_lossy(path);
        let swift_object = path.ends_with(".o") && !path.contains(".a(");
        let host = swift_object && Path::new(path.as_ref()).ends_with("ExactHost.o");
        Self {
            archive: classify_object(&path, None).0,
            path,
            swift_object,
            host,
            module: app.filter(|_| host),
            ..Self::default()
        }
    }

    // A late Swift symbol can identify the module for all earlier bytes of the object.
    fn observe(&mut self, name: &'a [u8], app: Option<&'a str>) {
        if !self.swift_object || self.module.is_some() {
            return;
        }
        let path = Path::new(self.path.as_ref());
        let swift =
            name.starts_with(b"_$s") || name.starts_with(b"$s") || name.starts_with(b"l_$s");
        if swift && app.is_some_and(|m| stem_matches_module(path, m)) {
            self.module = app;
            return;
        }
        if let Some((module, tail)) = name.strip_prefix(b"_$s").and_then(identifier_tail) {
            if stem_matches_module(path, module)
                || self.host
                    && (tail.starts_with(b"11AppDelegate") || tail.starts_with(b"13SceneDelegate"))
            {
                self.module = Some(module);
            } else if self.host {
                self.fallback.get_or_insert(module);
            }
        }
    }
}

/// Groups the map's live symbols; what they leave of `total` is `UNOWNED`.
pub fn of_link_map(bytes: &[u8], total: u64) -> Result<Ledger> {
    of_link_map_for_module(bytes, total, None)
}

/// Groups the map's live symbols using an explicit app Swift module when known
/// (such as from `Info.plist`), falling back to link-map inference otherwise.
pub fn of_link_map_for_module(
    bytes: &[u8],
    total: u64,
    app_module: Option<&str>,
) -> Result<Ledger> {
    let mut dense = Vec::with_capacity(256);
    let mut sparse = HashMap::new();
    // Mach-O zero-fill sections occupy virtual memory but no bytes in the file.
    let mut zero_fill = Vec::new();
    let mut counts = HashMap::<GroupKey, u64>::with_capacity(64);
    let mut last_rust = ("", 0u64);
    let mut live = 0u64;
    for (section, raw) in link_map_rows(bytes) {
        if section == b"Object files:" {
            if let Some((Some(index), path)) = indexed(raw) {
                let obj = Object::new(path, app_module);
                if index < 65_536 {
                    if index as usize >= dense.len() {
                        dense.resize_with(index as usize + 1, || None);
                    }
                    dense[index as usize] = Some(obj);
                } else {
                    sparse.insert(index, obj);
                }
            }
            continue;
        }
        if section == b"Sections:" {
            let mut fields = raw.split(u8::is_ascii_whitespace).filter(|f| !f.is_empty());
            let start = fields.next().and_then(hex_u64);
            let size = fields.next().and_then(hex_u64);
            if fields.next() == Some(b"__DATA")
                && matches!(
                    fields.next(),
                    Some(b"__bss" | b"__common" | b"__thread_bss")
                )
            {
                if let (Some(start), Some(size)) = (start, size) {
                    zero_fill.push(start..start.saturating_add(size));
                }
            }
            continue;
        }
        if section != b"Symbols:" {
            continue;
        }
        let Some((addr, fields)) = split_byte(raw, b'\t') else {
            continue;
        };
        let Some((size, rest)) = split_byte(fields, b'\t') else {
            continue;
        };
        if !zero_fill.is_empty()
            && hex_u64(addr).is_some_and(|a| zero_fill.iter().any(|r| r.contains(&a)))
        {
            continue;
        }
        let Some((size, (id, name_b))) = hex_u64(size).zip(indexed(rest)) else {
            continue;
        };
        let Some(obj) = id.and_then(|i| {
            dense
                .get_mut(i as usize)
                .and_then(Option::as_mut)
                .or_else(|| sparse.get_mut(&i))
        }) else {
            let line = String::from_utf8_lossy(raw);
            return Err(format!("link map names no object file for {line}").into());
        };
        live += size;
        if let Some(krate) = rust_crate_bytes(name_b) {
            if krate == last_rust.0 {
                last_rust.1 += size;
            } else {
                if !last_rust.0.is_empty() {
                    *counts.entry(("rust:", last_rust.0)).or_insert(0) += last_rust.1;
                }
                last_rust = (krate, size);
            }
        } else if obj.archive
            && name_b.starts_with(b"literal string: exact3/generated/")
            && name_b.ends_with(b".rs")
        {
            *counts.entry(("", BUILD_PATHS)).or_default() += size;
        } else {
            obj.observe(name_b, app_module);
            *obj.bytes.get_or_insert(0) += size;
        }
    }
    if live > total {
        return Err(format!("link-map symbols {live} exceed executable bytes {total}").into());
    }
    if !last_rust.0.is_empty() {
        *counts.entry(("rust:", last_rust.0)).or_insert(0) += last_rust.1;
    }
    for obj in dense.iter().flatten().chain(sparse.values()) {
        if let Some(size) = obj.bytes {
            let key = classify_object(&obj.path, obj.module.or(obj.fallback)).1;
            *counts.entry(key).or_default() += size;
        }
    }
    let mut ledger = Ledger::new();
    // An object fallback and a mangled symbol can name the same group.
    for ((prefix, name), size) in counts {
        *ledger.entry(format!("{prefix}{name}")).or_default() += size;
    }
    ledger.insert(UNOWNED.into(), total - live);
    Ok(ledger)
}

fn stem_matches_module(path: &Path, module: &str) -> bool {
    path.file_stem()
        .and_then(|s| s.to_str())
        .is_some_and(|stem| {
            stem == module
                || stem
                    .strip_prefix(module)
                    .is_some_and(|r| r.starts_with('-'))
        })
}

/// What a release link of a product on the incremental core must not hold (LLP 1190 C8),
/// by group and crate: the parsers a shipped plan does not need, the symbolizer the
/// standard panic hook keeps, URL and routing tables, motion, the standard library, and
/// the copied engine with the adapter that enters it. A name ending `_` is a prefix.
pub const FORBIDDEN: &[(&str, &[&str])] = &[
    ("css-parser", &["cssparser"]),
    ("json-parser", &["serde_json"]),
    (
        "symbolizer",
        &["gimli", "rustc_demangle", "addr2line", "object"],
    ),
    (
        "routing",
        &[
            "url",
            "idna",
            "icu_",
            "percent_encoding",
            "utf8_iter",
            "zerovec",
        ],
    ),
    ("motion", &["exact_motion"]),
    ("std", &["std"]),
    ("copied-engine", &["exact_kernel", "exact_runner", "taffy"]),
];

/// Entry points whose presence among a link's live symbols shows a forbidden group is
/// reachable, each a fragment of a symbol's name: the current engine's link registry and
/// its rows, the panic hook that keeps the symbolizer, and the parsers' entries.
pub const SENTINELS: &[(&str, &str)] = &[
    ("copied-engine", "_exact_links_"),
    ("symbolizer", "3std9panicking12default_hook"),
    ("json-parser", "10serde_json2de"),
    ("css-parser", "9cssparser6parser"),
    ("routing", "3url6parser"),
];

/// The forbidden group and crate a crate name belongs to.
fn forbidden_crate(name: &str) -> Option<(&'static str, &'static str)> {
    if name == "core" || name == "alloc" {
        return None;
    }
    FORBIDDEN.iter().find_map(|&(group, crates)| {
        crates
            .iter()
            .copied()
            .find(|&c| {
                if c.ends_with('_') {
                    name.starts_with(c)
                } else {
                    name == c
                }
            })
            .map(|c| (group, c))
    })
}

/// The crate of a link input, from an archive member or object named `<crate>-<hash>.…`.
fn object_crate(path: &str) -> Option<&str> {
    let file = path.rsplit('/').next()?;
    let member = file.split_once('(').map_or(file, |(_, m)| m);
    let (name, hash) = member.split_once('-')?;
    let hash = hash.split('.').next()?;
    (hash.len() == 16 && hash.bytes().all(|b| b.is_ascii_hexdigit())).then_some(name)
}

/// What one forbidden crate holds of a link's live bytes, by what the map can say of them.
#[derive(Clone, Debug, PartialEq)]
pub struct Held {
    pub group: &'static str,
    /// The crate, or the prefix its crates share.
    pub name: &'static str,
    /// Bytes of the symbols the crate defines.
    pub owned: u64,
    /// Bytes of other crates' symbols instantiated over the crate's functions or closures.
    pub inlined: u64,
    /// Bytes of other crates' symbols that name only the crate's types. Not charged.
    pub named: u64,
}

/// The forbidden-object reading of one release link (LLP 1190 C8).
#[derive(Debug, Default, PartialEq)]
pub struct Forbidden {
    /// Each link input of a forbidden crate.
    pub objects: Vec<String>,
    /// Each forbidden crate the live symbols define, are instantiated over or name.
    pub crates: Vec<Held>,
    /// Each sentinel entry point a live symbol reaches.
    pub sentinels: Vec<String>,
    /// Live Rust symbols whose names the gate could not read: how many, their bytes and
    /// the first. An unread name could be any crate's, so it refuses the link.
    pub unread: Option<(usize, u64, String)>,
}

impl Forbidden {
    fn findings_for(&self, group_filter: Option<&str>) -> Vec<String> {
        let keeps = |line: &str, kind: &str| {
            group_filter.is_none_or(|g| {
                line.strip_prefix(kind)
                    .and_then(|rest| rest.strip_prefix(g))
                    .is_some_and(|rest| rest.starts_with(':'))
            })
        };
        let objects = self.objects.iter().filter(|o| keeps(o, "object of "));
        let own = self
            .crates
            .iter()
            .filter(|c| c.owned > 0 && group_filter.is_none_or(|g| c.group == g))
            .map(|c| {
                format!(
                    "contribution of {}: {} holds {} B",
                    c.group, c.name, c.owned
                )
            });
        let inlined = self
            .crates
            .iter()
            .filter(|c| c.inlined > 0 && group_filter.is_none_or(|g| c.group == g))
            .map(|c| {
                format!(
                    "contribution of {}: symbols instantiated over {}'s functions hold {} B",
                    c.group, c.name, c.inlined
                )
            });
        let sentinels = self.sentinels.iter().filter(|s| keeps(s, "sentinel of "));
        let unread = self.unread.iter().map(|(n, b, first)| {
            format!("unread: {n} Rust symbols holding {b} B have names the gate cannot read, the first {first}")
        });
        objects
            .cloned()
            .chain(own)
            .chain(inlined)
            .chain(sentinels.cloned())
            .chain(unread)
            .collect()
    }

    /// What refuses the link, one row a finding; a link that passes has none.
    pub fn findings(&self) -> Vec<String> {
        self.findings_for(None)
    }

    /// Scoped copied-engine findings for `std` Core products (LLP 1237.000 D3): refuses
    /// any `exact_kernel`, `exact_runner`, or `taffy` object/contribution/sentinel plus
    /// unread Rust symbols while allowing `std` and `serde_json`.
    pub fn copied_engine_findings(&self) -> Vec<String> {
        self.findings_for(Some("copied-engine"))
    }

    /// What the link holds that only names a forbidden crate's types: reported beside
    /// the findings, and charged to no one.
    pub fn named_only(&self) -> Vec<String> {
        let named = self.crates.iter().filter(|c| c.named > 0);
        named
            .map(|c| {
                let (group, name, bytes) = (c.group, c.name, c.named);
                format!(
                    "named only, not charged, {group}: symbols naming {name}'s types hold {bytes} B"
                )
            })
            .collect()
    }

    /// The reading as a table: a row a crate, then the totals.
    pub fn table(&self) -> String {
        let mut out = String::with_capacity((self.crates.len() + 2) * 52);
        let _ = writeln!(
            out,
            "{:<16} {:>10} {:>10} {:>10}",
            "crate", "owned", "inlined", "named only"
        );
        let mut total = [0u64; 3];
        let mut row = |name: &str, [owned, inlined, named]: [u64; 3]| {
            writeln!(out, "{name:<16} {owned:>10} {inlined:>10} {named:>10}").unwrap();
        };
        for c in &self.crates {
            let values = [c.owned, c.inlined, c.named];
            row(c.name, values);
            for (sum, bytes) in total.iter_mut().zip(values) {
                *sum += bytes;
            }
        }
        row("total", total);
        out
    }
}

/// A legacy-mangled Rust symbol: `__ZN…17h<16 hex digits>E`, with any vendor suffix.
fn legacy_rust(name: &str) -> bool {
    let Some(hash) = name.rfind("17h").and_then(|at| name.get(at + 3..)) else {
        return false;
    };
    let digit = |b: &u8| matches!(b, b'0'..=b'9' | b'a'..=b'f');
    let digits = hash.bytes().take_while(digit).count();
    let rest = &hash[digits..];
    name.starts_with("__ZN") && digits == 16 && (rest == "E" || rest.starts_with("E."))
}

#[inline]
fn has_bytes(hay: &[u8], needle: &[u8], anchor: usize) -> bool {
    if hay.len() < needle.len() {
        return false;
    }
    let end = hay.len() - needle.len() + 1;
    hay[anchor..end + anchor]
        .iter()
        .enumerate()
        .any(|(i, &b)| b == needle[anchor] && hay[i..].starts_with(needle))
}

/// The forbidden-object gate of LLP 1190 C8 over a release link's map, written before
/// stripping. It charges a forbidden crate with:
///
/// - each link input that is the crate's object or archive member;
/// - the bytes of each live symbol the crate defines: the root of the symbol's path, or of
///   the impl that holds it, read by the mangling's grammar, apart from the crate that
///   instantiated a generic;
/// - the bytes of each other live symbol instantiated over one of the crate's functions
///   or closures, as a generic argument or a self type. This is the evidence of inlining a
///   link map holds: such an instance exists only where that function or closure is used
///   and is its body wherever the optimizer inlined it. The map does not say how many of
///   the symbol's bytes those are, so the whole symbol is charged;
/// - a sentinel entry point reached by a live symbol.
///
/// A symbol of another crate that names only the crate's types (glue for a value, a
/// collection of it, a function merged under such a name) is reported and not charged:
/// its instructions are its own crate's. What the map cannot show is code inlined into a
/// function that is not instantiated over it: that leaves no name, in a symbol that
/// names the crate's types or in one that names nothing of it. A Rust symbol the gate
/// cannot read refuses the link. Dead-stripped symbols are not in the link and are not
/// read.
pub fn forbidden(map: &[u8]) -> Forbidden {
    const ANCHORS: [usize; SENTINELS.len()] = [10, 24, 8, 10, 4];
    let mut out = Forbidden::default();
    let mut held: BTreeMap<(&str, &str), [u64; 3]> = BTreeMap::new();
    let mut reached = [0usize; SENTINELS.len()];
    for (section, raw) in link_map_rows(map) {
        if section == b"Object files:" {
            let path = split_byte(raw, b']').map_or(&[][..], |(_, p)| p.trim_ascii());
            let path = String::from_utf8_lossy(path);
            if let Some((group, name)) = object_crate(&path).and_then(forbidden_crate) {
                out.objects
                    .push(format!("object of {group}: {name} in {path}"));
            }
            continue;
        }
        if section != b"Symbols:" {
            continue;
        }
        let Some((size_b, rest)) = split_byte(raw, b'\t').and_then(|(_, r)| split_byte(r, b'\t'))
        else {
            continue;
        };
        let name_b = split_byte(rest, b']').map_or(rest, |(_, n)| n).trim_ascii();
        if name_b.len() >= 11 {
            for (i, (&(_, frag), &anchor)) in SENTINELS.iter().zip(&ANCHORS).enumerate() {
                reached[i] += usize::from(has_bytes(name_b, frag.as_bytes(), anchor));
            }
        }
        let (is_v0, is_legacy) = (name_b.starts_with(b"__R"), name_b.starts_with(b"__ZN"));
        if !is_v0 && !is_legacy {
            continue;
        }
        let size = hex_u64(size_b).unwrap_or(0);
        let row = String::from_utf8_lossy(name_b);
        let name = row.trim();
        let classified = if is_v0 {
            v0::classify(name, forbidden_crate)
        } else {
            match rust_crate(name) {
                Some(defined) => Some(forbidden_crate(defined).map(|k| (0, k))),
                None if legacy_rust(name) => None,
                None => continue,
            }
        };
        let Some(hit) = classified else {
            let (count, bytes, _) = out.unread.get_or_insert_with(|| (0, 0, name.to_owned()));
            *count += 1;
            *bytes += size;
            continue;
        };
        if let Some((at, key)) = hit {
            held.entry(key).or_insert([0; 3])[at] += size;
        }
    }
    out.crates = held
        .into_iter()
        .map(|((group, name), [owned, inlined, named])| Held {
            group,
            name,
            owned,
            inlined,
            named,
        })
        .collect();
    let reached = reached.iter().zip(SENTINELS).filter(|(&n, _)| n > 0);
    out.sentinels = reached
        .map(|(n, (group, fragment))| {
            format!("sentinel of {group}: {fragment} in {n} live symbols")
        })
        .collect();
    out
}

/// The executable's share of a ledger: everything but its resources.
pub fn executable_bytes(ledger: &Ledger) -> u64 {
    ledger
        .iter()
        .filter(|(group, _)| !group.starts_with(RESOURCE))
        .map(|(_, bytes)| bytes)
        .sum()
}

/// Sum the Swift modules into the Swift ceiling while retaining the raw link attribution.
pub fn components(ledger: &Ledger) -> Ledger {
    let mut groups = Ledger::new();
    for (name, bytes) in ledger {
        let group = if name.starts_with("swift:") {
            "swift"
        } else {
            name
        };
        if let Some(slot) = groups.get_mut(group) {
            *slot += bytes;
        } else {
            groups.insert(group.to_owned(), *bytes);
        }
    }
    groups
}

/// Check coarse ceilings and require the measured groups to account for the whole product.
pub fn check(
    app: &str,
    measured: &Ledger,
    recorded: &Ledger,
    executable: u64,
    bundle: u64,
) -> Vec<String> {
    let mut failures = Vec::new();
    for (name, now) in components(measured) {
        match recorded.get(&name) {
            Some(&ceiling) if now > ceiling => failures.push(format!(
                "{app} {name}: measured {now} bytes exceeds ceiling {ceiling} bytes. Remove bytes."
            )),
            None => failures.push(format!(
                "{app} {name}: unrecorded group of {now} bytes. Attribute it in apple/ledger.toml."
            )),
            _ => {}
        }
    }
    let measured_executable = executable_bytes(measured);
    let measured_bundle = measured.values().sum::<u64>();
    if measured_executable != executable || measured_bundle != bundle {
        failures.push(format!(
            "{app}'s measured groups sum to {measured_executable} and {measured_bundle} bytes, expected {executable} and {bundle}. Fix the attribution."
        ));
    }
    failures
}

/// Read the live names, including non-UTF-8 literals, before the dead-stripped section.
pub fn live_symbols(map: &[u8]) -> Result<Vec<&[u8]>> {
    let mut lines = map.split(|&byte| byte == b'\n');
    if !lines.any(|line| line == b"# Symbols:") {
        return Err("link map lacks live symbols. Rebuild the device product.".into());
    }
    let mut names = Vec::with_capacity(map.len() / 96);
    for line in lines
        .filter(|line| !line.iter().all(u8::is_ascii_whitespace))
        .skip_while(|line| line.starts_with(b"# Address"))
        .take_while(|line| !line.starts_with(b"# "))
    {
        let name = line
            .splitn(3, |&byte| byte == b'\t')
            .nth(2)
            .filter(|field| field.starts_with(b"["))
            .and_then(|field| {
                let close = field.iter().position(|&byte| byte == b']')?;
                field[close + 1..].strip_prefix(b" ")
            })
            .filter(|name| !name.is_empty())
            .ok_or_else(|| {
                format!(
                    "invalid live symbol row: {:?}. Rebuild the device product.",
                    String::from_utf8_lossy(line)
                )
            })?;
        names.push(name);
    }
    if names.is_empty() {
        return Err("link map has no live symbols. Rebuild the device product.".into());
    }
    Ok(names)
}

pub fn product_link_map(product: &crate::build::Product) -> Result<Vec<u8>> {
    let directory = product
        .bundle
        .parent()
        .ok_or("product has no build directory")?;
    let path = directory.join("link.map");
    fs::read(&path)
        .map_err(|error| format!("read {}: {error}; rebuild the product", path.display()).into())
}

#[cfg(test)]
#[path = "ledger_tests.rs"]
mod tests;
