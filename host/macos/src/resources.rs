//! App-local files declared in `host.macos.resources`.
use serde::Deserialize;
use std::{
    borrow::Cow,
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
};

const FIELD: &str = "host.macos.resources";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Mapping {
    from: String,
    to: String,
}

#[derive(Default)]
pub(crate) struct Resources {
    app: PathBuf,
    rows: Vec<(Mapping, Tree)>,
}

pub(crate) fn plan(app_dir: &Path) -> Result<Resources, String> {
    let path = app_dir.join("app.json");
    let bytes = match fs::read(&path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Resources::default()),
        Err(e) => return Err(format!("read {}: {e}", path.display())),
    };
    let manifest: serde_json::Value =
        serde_json::from_slice(&bytes).map_err(|e| format!("parse {}: {e}", path.display()))?;
    let Some(value) = manifest.pointer("/host/macos/resources") else {
        return Ok(Resources::default());
    };
    let rows = value
        .as_array()
        .ok_or_else(|| format!("{FIELD} must be an array of from/to objects"))?;
    if rows.is_empty() {
        return Ok(Resources::default());
    }
    let app = app_dir
        .canonicalize()
        .map_err(|e| format!("resolve {}: {e}", app_dir.display()))?;
    let mut result = Resources {
        app,
        rows: Vec::with_capacity(rows.len()),
    };
    let mut destinations = BTreeMap::new();
    for (index, row) in rows.iter().enumerate() {
        let field = format!("{FIELD}[{index}]");
        if !row.is_object() {
            return Err(format!("{field} must be an object with from and to paths"));
        }
        let mapping = Mapping::deserialize(row).map_err(|e| format!("{field}: {e}"))?;
        for name in mapping.from.split('/') {
            source_name(name).map_err(|e| format!("{field}.from {:?}: {e}", mapping.from))?;
        }
        reserve(&mapping.to, &mut destinations)
            .map_err(|e| format!("{field}.to {:?}: {e}", mapping.to))?;
        let tree = Tree::read(&result.app, &mapping.from)
            .map_err(|e| format!("{field}.from {:?}: {e}", mapping.from))?;
        result.rows.push((mapping, tree));
    }
    Ok(result)
}

// Compare names the same way as static route outputs, including on case-sensitive volumes.
fn folded(name: &str) -> Cow<'_, str> {
    if name.is_ascii() {
        return match name.bytes().any(|b| b.is_ascii_uppercase()) {
            true => Cow::Owned(name.to_ascii_lowercase()),
            false => Cow::Borrowed(name),
        };
    }
    let nfd = icu_normalizer::DecomposingNormalizerBorrowed::new_nfd();
    let fold = icu_casemap::CaseMapper::new();
    Cow::Owned(
        nfd.normalize(&fold.fold_string(&nfd.normalize(name)))
            .into_owned(),
    )
}

fn component(name: &str) -> Result<(), &'static str> {
    if name.is_empty()
        || name.ends_with('.')
        || name.starts_with('~')
        || name.trim() != name
        || name.contains(['\\', ':'])
        || name.contains(char::is_control)
    {
        return Err("use a relative path of unambiguous names separated by /");
    }
    Ok(())
}

fn source_name(name: &str) -> Result<(), &'static str> {
    component(name)?;
    let key = folded(name);
    if matches!(
        key.as_ref(),
        ".exact"
            | ".git"
            | ".git-credentials"
            | ".ssh"
            | ".aws"
            | ".netrc"
            | ".npmrc"
            | ".env"
            | ".secrets"
            | "secrets"
            | "secrets.json"
            | "secrets.slot0.json"
            | "secrets.slot1.json"
            | "credentials.json"
            | "app.json"
    ) || key.starts_with(".env.")
        || key.starts_with(".secrets.")
        || matches!(
            key.rsplit_once('.'),
            Some((_, "key" | "pem" | "p8" | "p12" | "pfx"))
        )
    {
        return Err(
            "keep build state, private configuration and signing keys outside resource trees",
        );
    }
    Ok(())
}

fn reserve(to: &str, names: &mut BTreeMap<String, (String, bool)>) -> Result<(), &'static str> {
    let tail = to
        .strip_prefix("Resources/")
        .ok_or("choose a path under Resources/")?;
    let root = folded(tail.split('/').next().unwrap());
    if matches!(
        root.as_ref(),
        "plan.bin"
            | "origin.plan"
            | "app.ibc"
            | "vectors.bin"
            | "font-stacks.json"
            | "assets"
            | "webviews"
            | "delivery.json"
            | "delivery-assets.json"
            | "info.plist"
            | "infoplist.strings"
            | "coderesources"
            | "_codesignature"
    ) || root.ends_with(".lproj")
    {
        return Err("choose a name outside the host's reserved bundle resources");
    }
    tail.split('/').try_for_each(component)?;
    for path in Path::new(tail)
        .ancestors()
        .filter(|p| p.file_name().is_some())
    {
        let prefix = path.to_str().unwrap();
        let leaf = prefix == tail;
        let key = folded(prefix);
        if let Some((other, was_leaf)) = names.get(key.as_ref()) {
            if *was_leaf || leaf || other != prefix {
                return Err(
                    "choose distinct, non-overlapping destinations with consistent spelling",
                );
            }
        } else {
            names.insert(key.into_owned(), (prefix.to_owned(), leaf));
        }
    }
    Ok(())
}

impl Resources {
    pub(crate) fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    #[cfg(not(unix))]
    pub(crate) fn check_output(&self, _: &Path) -> Result<(), String> {
        // Non-Unix admission refuses every non-empty declaration.
        Ok(())
    }

    pub(crate) fn stage(&self, contents_dir: &Path) -> Result<(), String> {
        self.check_output(contents_dir)?;
        if self.is_empty() {
            return Ok(());
        }
        #[cfg(unix)]
        {
            self.copy_into(contents_dir)
                .map_err(|e| format!("stage {FIELD}: {e}"))
        }
        #[cfg(not(unix))]
        Err(format!("{FIELD} requires a Unix build host"))
    }
}

#[cfg(not(unix))]
struct Tree;

#[cfg(not(unix))]
impl Tree {
    fn read(_: &Path, _: &str) -> io::Result<Self> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "check bundle resources on a Unix host",
        ))
    }
}

#[cfg(unix)]
use files::Tree;

#[cfg(unix)]
mod files {
    use super::*;
    use rustix::fs::{mkdirat, open, openat, statat, AtFlags, Dir, FileType, Mode, OFlags};
    use std::{
        collections::BTreeSet,
        fs::File,
        os::unix::fs::{MetadataExt, PermissionsExt},
    };

    const READ: OFlags = OFlags::RDONLY
        .union(OFlags::NOFOLLOW)
        .union(OFlags::CLOEXEC);
    const DIR: OFlags = READ.union(OFlags::DIRECTORY);

    // Resolve one name at a time relative to pinned directories on both passes.
    fn source(parent: &File, name: &str) -> io::Result<File> {
        let stat = statat(parent, name, AtFlags::SYMLINK_NOFOLLOW)?;
        match FileType::from_raw_mode(stat.st_mode) {
            FileType::Directory => Ok(openat(parent, name, DIR, Mode::empty())?.into()),
            FileType::RegularFile if stat.st_nlink == 1 => {
                Ok(openat(parent, name, READ | OFlags::NONBLOCK, Mode::empty())?.into())
            }
            _ => Err(io::Error::other(format!(
                "use a regular file or directory instead of a link or special file at {name:?}"
            ))),
        }
    }

    fn resolve(app: &Path, from: &str) -> io::Result<File> {
        let mut file = File::from(open(app, DIR, Mode::empty())?);
        for name in from.split('/') {
            file = source(&file, name)?;
        }
        Ok(file)
    }

    fn directory(parent: &File, name: &str, create: bool) -> io::Result<File> {
        if create {
            mkdirat(parent, name, Mode::from_raw_mode(0o755))?;
        }
        Ok(openat(parent, name, DIR, Mode::empty())?.into())
    }

    fn names(dir: &File) -> io::Result<BTreeMap<String, String>> {
        let mut names = BTreeMap::new();
        for entry in Dir::read_from(dir)? {
            let entry = entry?;
            let name = entry.file_name().to_str().map_err(io::Error::other)?;
            if matches!(name, "." | "..") {
                continue;
            }
            let key = folded(name).into_owned();
            if names.insert(key, name.to_owned()).is_some() {
                return Err(io::Error::other(format!(
                    "rename colliding resource {name:?}"
                )));
            }
        }
        Ok(names)
    }

    #[derive(PartialEq)]
    struct Identity {
        file: (u64, u64),
        changed: (i64, i64),
        size: u64,
    }

    fn identity(m: &fs::Metadata) -> Identity {
        Identity {
            file: (m.dev(), m.ino()),
            changed: (m.ctime(), m.ctime_nsec()),
            size: m.len(),
        }
    }

    pub(super) struct Tree {
        id: Identity,
        children: Vec<(String, Tree)>,
    }

    impl Tree {
        pub(super) fn read(app: &Path, from: &str) -> io::Result<Self> {
            Self::inspect(resolve(app, from)?)
        }

        fn inspect(file: File) -> io::Result<Self> {
            let metadata = file.metadata()?;
            let mut children = Vec::new();
            if metadata.is_dir() {
                for name in names(&file)?.into_values() {
                    source_name(&name).map_err(|e| io::Error::other(format!("{name:?}: {e}")))?;
                    let child = Self::inspect(source(&file, &name)?)?;
                    children.push((name, child));
                }
            } else if !metadata.is_file() || metadata.nlink() != 1 {
                return Err(io::Error::other("use ordinary files without hard links"));
            }
            Ok(Self {
                id: identity(&metadata),
                children,
            })
        }

        fn copy(&self, mut input: File, parent: &File, name: &str) -> io::Result<()> {
            let current = input.metadata()?;
            let changed = || {
                io::Error::other(format!(
                    "source changed for {name:?}, rebuild with stable inputs"
                ))
            };
            if identity(&current) != self.id {
                return Err(changed());
            }
            if current.is_dir() {
                let out = directory(parent, name, true)?;
                for (child, tree) in &self.children {
                    tree.copy(source(&input, child)?, &out, child)?;
                }
            } else {
                let flags = OFlags::WRONLY
                    | OFlags::CREATE
                    | OFlags::EXCL
                    | OFlags::NOFOLLOW
                    | OFlags::CLOEXEC;
                let mut out = File::from(openat(parent, name, flags, Mode::RUSR | Mode::WUSR)?);
                if io::copy(&mut input, &mut out)? != current.len() {
                    return Err(changed());
                }
                out.set_permissions(fs::Permissions::from_mode(current.mode() & 0o777))?;
            }
            if identity(&input.metadata()?) != self.id {
                return Err(changed());
            }
            Ok(())
        }
    }

    impl Resources {
        pub(crate) fn check_output(&self, out_dir: &Path) -> Result<(), String> {
            if self.is_empty() {
                return Ok(());
            }
            // Compare directory identities so aliases of a source count as the same output.
            // The builder may not have created the last few components yet.
            let mut path = std::path::absolute(out_dir).map_err(|e| e.to_string())?;
            let resolve = |e| format!("resolve output {}: {e}", out_dir.display());
            while !path.try_exists().map_err(resolve)? {
                if path.file_name().is_none() || path.is_symlink() || !path.pop() {
                    return Err(format!(
                        "choose an unambiguous build output instead of {}",
                        out_dir.display()
                    ));
                }
            }
            for dir in path.canonicalize().map_err(resolve)?.ancestors() {
                let m = dir.metadata().map_err(resolve)?;
                if let Some((row, _)) = self
                    .rows
                    .iter()
                    .find(|(_, tree)| tree.id.file == (m.dev(), m.ino()))
                {
                    return Err(format!(
                        "choose a build output outside {FIELD} source {:?}",
                        row.from
                    ));
                }
            }
            Ok(())
        }

        pub(super) fn copy_into(&self, contents: &Path) -> io::Result<()> {
            let contents = File::from(open(contents, DIR, Mode::empty())?);
            let resources = directory(&contents, "Resources", false)?;
            let existing = names(&resources)?;
            for (row, _) in &self.rows {
                let root = row.to.split('/').nth(1).unwrap();
                if existing.contains_key(folded(root).as_ref()) {
                    return Err(io::Error::other(format!(
                        "choose a new destination, Resources/{root} already exists"
                    )));
                }
            }
            let mut parents = BTreeSet::new();
            for (row, tree) in &self.rows {
                let (prefix, name) = row.to.rsplit_once('/').unwrap();
                let mut parent = resources.try_clone()?;
                let mut path = PathBuf::new();
                for dir in prefix.split('/').skip(1) {
                    path.push(dir);
                    let create = !parents.contains(&path) && parents.insert(path.clone());
                    parent = directory(&parent, dir, create)?;
                }
                tree.copy(resolve(&self.app, &row.from)?, &parent, name)
                    .map_err(|e| io::Error::other(format!("{} to {}: {e}", row.from, row.to)))?;
            }
            Ok(())
        }
    }
}

#[cfg(all(test, unix))]
#[path = "resources_tests.rs"]
mod tests;
