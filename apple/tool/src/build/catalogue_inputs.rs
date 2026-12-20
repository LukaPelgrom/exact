use super::*;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::{cell::RefCell, ffi::OsStr, io, os::unix::fs::MetadataExt};

type Hash = [u8; 32];
const MANIFESTS: &str = ":(glob)**/Cargo.toml";

// Files read across package boundaries that are not implied by the Rust dependency
// graph. Cargo target paths below also cover the sibling image and scene source trees.
fn declared_sources(package: &str) -> &'static [&'static str] {
    const SCHEMA: &str = "kernel/tables/schema.json";
    match package {
        "exact-apple-session" => &[
            "apple/canvas/commands.rs",
            "apple/canvas/session.rs",
            "apple/inset_readers.rs",
        ],
        "exact-apple-inputs" | "exact-apple-shown" => &[
            "apple/link_table.rs",
            "apple/transport/carrier.rs",
            "apple/transport/tests/bridge.rs",
        ],
        "exact-apple-transport" => &["apple/link_table.rs", "apple/transport/tests/bridge.rs"],
        "exact-apple-images" | "exact-apple-images-shown" | "exact-apple-vectors" => &[
            "apple/src/image_sizes.rs",
            "apple/src/observation.rs",
            "apple/src/revision.rs",
            "apple/src/snapshot.rs",
        ],
        "exact-core-plan" => &["modules/packages/clipboard/src/identity.rs"],
        "exact-image-api" => &["engine/api/src/images.rs"],
        "exact-schema" => &[SCHEMA, "kernel/tables/scale-measured.md"],
        "contract-lower" => &[SCHEMA],
        "exact-scene" | "exact-scene-images" => &[SCHEMA, "scene/images/generator"],
        "contract" => &[
            "canvas/types.d.ts",
            "contract/lib/content.contract",
            "contract/lib/motion.contract",
            "contract/reference/docs/contract-grammar.md",
            "contract/reference/docs/recipes",
            "contract/reference/operations.txt",
            SCHEMA,
            "data/storage.d.ts",
        ],
        _ => &[],
    }
}

#[derive(Deserialize)]
struct Metadata {
    packages: Vec<Package>,
    resolve: Resolve,
    workspace_members: BTreeSet<String>,
}

#[derive(Deserialize)]
struct Package {
    id: String,
    name: String,
    version: String,
    source: Option<String>,
    manifest_path: PathBuf,
    targets: Vec<Target>,
}

#[derive(Deserialize)]
struct Target {
    kind: Vec<String>,
    src_path: PathBuf,
}

#[derive(Deserialize)]
struct Resolve {
    nodes: Vec<Node>,
}

#[derive(Deserialize)]
struct Node {
    id: String,
    deps: Vec<Dependency>,
    features: Vec<String>,
}

#[derive(Deserialize)]
struct Dependency {
    name: String,
    pkg: String,
    dep_kinds: Vec<Kind>,
}

#[derive(Deserialize)]
struct Kind {
    kind: Option<String>,
    target: Option<String>,
}

fn locked_packages(
    workspace: &Path,
    bytes: &[u8],
    metadata: &Metadata,
    used: &BTreeSet<&str>,
) -> Result<(Hash, BTreeMap<String, Hash>)> {
    let mut lock: toml::Table = std::str::from_utf8(bytes)
        .map_err(|error| error.to_string())?
        .parse()
        .map_err(|error| format!("read archive Cargo.lock: {error}"))?;
    let Some(toml::Value::Array(mut records)) = lock.remove("package") else {
        return Err("archive Cargo.lock lacks its package records".into());
    };
    // An unused patch is outside Cargo's resolved graph. Keep the format and any
    // other lockfile-wide fields until their effects are known.
    if let Some(toml::Value::Table(patch)) = lock.get_mut("patch") {
        patch.remove("unused");
        if patch.is_empty() {
            lock.remove("patch");
        }
    }
    let common = Sha256::digest(toml::to_string(&lock).map_err(|error| error.to_string())?);
    fn field<'a>(record: &'a toml::Table, name: &str) -> Result<&'a str> {
        match record.get(name) {
            Some(toml::Value::String(value)) => Ok(value.as_str()),
            None if name == "source" => Ok(""),
            _ => Err(format!("archive Cargo.lock package lacks a valid {name}").into()),
        }
    }
    let mut locked = HashMap::with_capacity(records.len());
    for record in &mut records {
        // Metadata supplies resolved edges. Cargo.lock does not distinguish dev edges.
        let table = record.as_table_mut().ok_or("invalid Cargo.lock package")?;
        table.remove("dependencies");
        let key = (
            field(table, "name")?,
            field(table, "version")?,
            field(table, "source")?,
        );
        if locked.insert(key, &*table).is_some() {
            return Err("archive Cargo.lock repeats a package identity".into());
        }
    }
    let mut identities = HashMap::with_capacity(used.len());
    let (mut buf, mut serialized) = (toml::ser::Buffer::new(), String::with_capacity(256));
    for pkg in &metadata.packages {
        if !used.contains(pkg.id.as_str()) {
            continue;
        }
        let key = (
            pkg.name.as_str(),
            pkg.version.as_str(),
            pkg.source.as_deref().unwrap_or(""),
        );
        let name = &pkg.name;
        let record = locked
            .get(&key)
            .ok_or_else(|| format!("resolved archive package {name} differs from Cargo.lock"))?;
        buf.clear();
        record
            .serialize(toml::Serializer::new(&mut buf))
            .map_err(|e| e.to_string())?;
        serialized.clear();
        let _ = std::fmt::Write::write_fmt(&mut serialized, format_args!("{buf}"));
        let mut hash = Sha256::new();
        frame(&mut hash, serialized.as_bytes());
        hash.update([u8::from(metadata.workspace_members.contains(&pkg.id))]);
        if pkg.source.is_none() {
            let path = pkg
                .manifest_path
                .strip_prefix(workspace)
                .unwrap_or(&pkg.manifest_path);
            frame(&mut hash, path.as_os_str().as_encoded_bytes());
        }
        identities.insert(pkg.id.as_str(), Hash::from(hash.finalize()));
    }
    let mut out = BTreeMap::new();
    let (mut features, mut edges) = (Vec::new(), Vec::new());
    for node in &metadata.resolve.nodes {
        if !used.contains(node.id.as_str()) {
            continue;
        }
        let mut hash = Sha256::new();
        let id_hash = |id| {
            identities
                .get(id)
                .ok_or("resolved archive dependency lacks an identity")
        };
        hash.update(id_hash(node.id.as_str())?);
        features.clear();
        features.extend(node.features.iter().map(String::as_str));
        features.sort_unstable();
        features.dedup();
        hash.update((features.len() as u64).to_le_bytes());
        for &feature in &features {
            frame(&mut hash, feature.as_bytes());
        }
        edges.clear();
        for dep in &node.deps {
            for kind in dep
                .dep_kinds
                .iter()
                .filter(|k| k.kind.as_deref() != Some("dev"))
            {
                edges.push((
                    dep.name.as_str(),
                    id_hash(dep.pkg.as_str())?,
                    kind.kind.as_deref(),
                    kind.target.as_deref(),
                ));
            }
        }
        edges.sort_unstable();
        edges.dedup();
        for &(name, package, kind, target) in &edges {
            hash.update(package);
            frame(&mut hash, name.as_bytes());
            frame(&mut hash, kind.unwrap_or("").as_bytes());
            frame(&mut hash, target.unwrap_or("").as_bytes());
        }
        out.insert(node.id.clone(), Hash::from(hash.finalize()));
    }
    Ok((common.into(), out))
}

#[derive(Default)]
pub(super) struct Snapshot {
    files: BTreeMap<PathBuf, Option<FileState>>,
    library_directories: BTreeMap<PathBuf, BTreeSet<PathBuf>>,
    listing: Option<(Vec<String>, String)>,
    manifests: BTreeSet<String>,
}

#[derive(PartialEq, Eq)]
struct FileState {
    identity: (u64, u64),
    changed: (i64, i64),
    modified: (i64, i64),
    size: u64,
    link: (u64, u64, i64, i64),
    #[cfg(target_os = "linux")]
    digest: Option<Hash>,
}

// Linux can stamp two writes with the same ctime tick. Only inputs still
// inside the timestamp window at watch time need a content comparison.
// Keep that choice through verification even if the build takes minutes.
#[cfg(target_os = "linux")]
fn recent_digest(
    path: &Path,
    meta: &fs::Metadata,
    before: Option<&FileState>,
) -> io::Result<Option<Hash>> {
    if !meta.is_file() {
        return Ok(None);
    }
    let compare = before.map_or_else(
        || {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default();
            meta.ctime() >= now.as_secs() as i64 - 1
        },
        |state| state.digest.is_some(),
    );
    if !compare {
        return Ok(None);
    }
    let mut hash = Sha256::new();
    io::copy(&mut fs::File::open(path)?, &mut hash)?;
    Ok(Some(hash.finalize().into()))
}

fn file_state(path: &Path, _before: Option<&FileState>) -> io::Result<Option<FileState>> {
    let metadata = fs::symlink_metadata(path).and_then(|entry| {
        let target = entry.is_symlink().then(|| fs::metadata(path)).transpose()?;
        Ok((entry, target))
    });
    let (entry, target) = match metadata {
        Ok(pair) => pair,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let meta = target.as_ref().unwrap_or(&entry);
    Ok(Some(FileState {
        identity: (meta.dev(), meta.ino()),
        changed: (meta.ctime(), meta.ctime_nsec()),
        modified: (meta.mtime(), meta.mtime_nsec()),
        size: meta.len(),
        link: (entry.dev(), entry.ino(), entry.ctime(), entry.ctime_nsec()),
        #[cfg(target_os = "linux")]
        digest: recent_digest(path, meta, _before)?,
    }))
}

impl Snapshot {
    pub(super) fn watch(&mut self, path: &Path) -> io::Result<()> {
        if !self.files.contains_key(path) {
            self.files.insert(path.to_owned(), file_state(path, None)?);
        }
        Ok(())
    }

    pub(super) fn verify(&self) -> Result<()> {
        if let Some((args, before)) = &self.listing {
            let after = run("git", args)?;
            self.verify_manifests(&after)?;
            if after != *before {
                return Err("the archive source list changed; rerun its publisher".into());
            }
        }
        self.verify_library_directories(self.library_directories.keys())?;
        self.verify_files(self.files.keys())
    }

    fn verify_library_directories<'a>(
        &self,
        dirs: impl IntoIterator<Item = &'a PathBuf>,
    ) -> Result<()> {
        for dir in dirs {
            let after = library_paths(dir).map_err(|e| format!("{e}; rerun its publisher"))?;
            if after != self.library_directories[dir] {
                let path = dir.display();
                return Err(
                    format!("Rust library directory {path} changed; rerun its publisher").into(),
                );
            }
        }
        Ok(())
    }

    fn verify_manifests(&self, listing: &str) -> Result<()> {
        let mut seen = HashSet::with_capacity(self.manifests.len());
        let same = listed_manifests(listing).all(|m| {
            seen.insert(m);
            self.manifests.contains(m)
        });
        if !same || seen.len() != self.manifests.len() {
            return Err("the archive manifest list changed; rerun its publisher".into());
        }
        Ok(())
    }

    fn verify_files<'a>(&self, files: impl IntoIterator<Item = &'a PathBuf>) -> Result<()> {
        if let Some(file) = self.changed(files)? {
            let path = file.display();
            return Err(format!("archive input {path} changed; rerun its publisher").into());
        }
        Ok(())
    }

    /// Find the first changed input, including same-size rewrites with restored modification times.
    fn changed<'a>(
        &self,
        files: impl IntoIterator<Item = &'a PathBuf>,
    ) -> Result<Option<&'a PathBuf>> {
        for file in files {
            let after = file_state(file, self.files[file].as_ref())
                .map_err(|error| format!("check archive input {}: {error}", file.display()))?;
            if after != self.files[file] {
                return Ok(Some(file));
            }
        }
        Ok(None)
    }

    pub(super) fn first_changed(&self) -> Result<Option<PathBuf>> {
        Ok(self.changed(self.files.keys())?.cloned())
    }

    /// The watched files that were present when watched.
    pub(super) fn present(&self) -> impl Iterator<Item = &Path> {
        (self.files.iter()).filter_map(|(path, state)| state.as_ref().map(|_| path.as_path()))
    }

    #[cfg(test)]
    pub(super) fn watched(&self) -> usize {
        self.files.len()
    }
}

pub(super) struct Settings {
    pub(super) hash: Hash,
    pub(super) bypass: Option<&'static str>,
    wrapper: Vec<u8>,
    sysroot: PathBuf,
    host: String,
}

#[derive(Default)]
pub(super) struct Inputs {
    common: Hash,
    pub(super) bypass: Option<&'static str>,
    pub(super) snapshot: Snapshot,
    pub(super) loader: Vec<PathBuf>,
    pub(super) wrapper: Vec<u8>,
    packages: BTreeMap<String, ArchiveInputs>,
    covered: BTreeMap<PathBuf, BTreeSet<PathBuf>>,
    common_files: BTreeSet<PathBuf>,
    shared_watch: Vec<PathBuf>,
    exempt: Vec<PathBuf>,
    host_library_directory: Option<PathBuf>,
    targets: BTreeMap<String, (Hash, Option<PathBuf>)>,
    source_roots: BTreeSet<PathBuf>,
    source_owners: BTreeSet<PathBuf>,
}

#[derive(Default)]
struct ArchiveInputs {
    hash: Hash,
    roots: BTreeSet<PathBuf>,
    watch: Vec<PathBuf>,
    listing: Option<(Vec<String>, Hash)>,
}

fn cargo_metadata(recipe: &[String], loader: &[PathBuf]) -> Result<Metadata> {
    let mut args = strings(&["metadata", "--locked", "--offline", "--format-version", "1"]);
    if let Some(manifest) = flag(recipe, "--manifest-path") {
        args.extend(strings(&["--manifest-path", manifest]));
    }
    // The release config is checked to contain only compiler and profile settings.
    for config in resolution_configs(recipe).filter(|config| *config != RELEASE_CONFIG) {
        args.extend(strings(&["--config", config]));
    }
    let mut metadata: Metadata = serde_json::from_str(&run_catalogue_tool("cargo", &args, loader)?)
        .map_err(|error| error.to_string())?;
    for package in &mut metadata.packages {
        for target in &mut package.targets {
            let path = &target.src_path;
            let normalized = audit::normalize(path);
            if path != &normalized && path.canonicalize().ok() == normalized.canonicalize().ok() {
                target.src_path = normalized;
            }
        }
    }
    Ok(metadata)
}

fn local_path<'a>(workspace: &Path, file: &'a Path) -> Option<&'a Path> {
    let relative = file.strip_prefix(workspace).ok()?;
    if relative
        .components()
        .any(|p| p == std::path::Component::ParentDir)
    {
        return None;
    }
    file.canonicalize()
        .ok()?
        .starts_with(workspace)
        .then_some(relative)
}

impl Inputs {
    #[cfg(test)]
    pub(super) fn fixture(package: &str, target: &str, files: &[&Path]) -> Self {
        let mut inputs = Self::default();
        for &file in files {
            inputs.snapshot.watch(file).unwrap();
            inputs.common_files.insert(file.to_owned());
            inputs.shared_watch.push(file.to_owned());
        }
        inputs
            .packages
            .insert(package.into(), ArchiveInputs::default());
        inputs.targets.insert(target.into(), ([0; 32], None));
        inputs
    }

    pub(super) fn load(
        sdk: &str,
        packages: &BTreeSet<&str>,
        targets: &BTreeSet<&str>,
        recipes: &[Vec<String>],
        read: impl Fn(&Path) -> std::io::Result<Vec<u8>>,
    ) -> Result<Self> {
        Self::load_from(
            &root(),
            sdk,
            packages,
            targets,
            recipes,
            read,
            cargo_metadata,
        )
    }

    fn load_from(
        workspace: &Path,
        sdk: &str,
        packages: &BTreeSet<&str>,
        targets: &BTreeSet<&str>,
        recipes: &[Vec<String>],
        read: impl Fn(&Path) -> io::Result<Vec<u8>>,
        resolve: impl FnOnce(&[String], &[PathBuf]) -> Result<Metadata>,
    ) -> Result<Self> {
        let snapshot = RefCell::new(Snapshot::default());
        let watch = |path: &Path| snapshot.borrow_mut().watch(path);
        let read_file = |path: &Path| {
            watch(path)?;
            read(path)
        };
        let cargo_home = cargo_home(workspace);
        let loader = compiler_loader();
        let representative = recipes.first().ok_or("Apple catalogue has no recipes")?;
        let lockfile = workspace.join("Cargo.lock");
        // A recipe setting takes precedence over the environment and Cargo files.
        // recipes_bypass checks its exact value and agreement across recipes.
        let pinned =
            recipe_configs(representative).any(|c| c.starts_with("resolver.lockfile-path="));
        let Settings {
            hash: common,
            mut bypass,
            wrapper,
            sysroot,
            host,
        } = settings(
            workspace,
            sdk,
            &read_file,
            cargo_home.clone(),
            &loader,
            (!pinned).then_some(lockfile.as_path()),
        )?;
        // The resolver watches the root manifest, but the key only includes its projection.
        let root_manifest = workspace.join("Cargo.toml");
        let common_files = snapshot
            .borrow()
            .present()
            .filter(|&path| path != root_manifest)
            .map(Path::to_owned)
            .collect();
        let exempt = std::iter::once(sysroot.clone())
            .chain(cargo_home.map(|home| home.join("registry/src")))
            .filter_map(|directory| directory.canonicalize().ok())
            .collect();
        bypass = bypass.or_else(|| recipes_bypass(recipes, &lockfile));
        // Watch the resolver's lockfile for races. A compiler record that reads
        // the whole lockfile keeps that archive local.
        let lock = read_file(&lockfile).map_err(|e| format!("read Cargo.lock: {e}"))?;
        let mut shared_watch: Vec<_> = snapshot.borrow().files.keys().cloned().collect();
        if bypass.is_some() {
            return Ok(Self {
                common,
                bypass,
                snapshot: snapshot.into_inner(),
                loader,
                wrapper,
                common_files,
                shared_watch,
                exempt,
                ..Self::default()
            });
        }
        // Resolution can read an unreached member's manifest as well as the
        // manifests in any one archive's closure.
        let manifests = run("git", &source_args(workspace, [Path::new(MANIFESTS)]))?;
        let manifests: BTreeSet<_> = listed_manifests(&manifests).map(str::to_owned).collect();
        let mut resolver_files: Vec<_> = manifests.iter().map(|n| workspace.join(n)).collect();
        resolver_files.push(lockfile);
        for path in &resolver_files {
            watch(path)
                .map_err(|error| format!("watch archive input {}: {error}", path.display()))?;
        }
        shared_watch.extend(resolver_files.iter().cloned());
        shared_watch.sort();
        shared_watch.dedup();
        snapshot.borrow_mut().manifests = manifests;
        let metadata = resolve(representative, &loader)?;
        let nodes: HashMap<_, _> = metadata
            .resolve
            .nodes
            .iter()
            .map(|n| (n.id.as_str(), &n.deps))
            .collect();
        let mut roots = BTreeSet::new();
        let mut outside = BTreeSet::new();
        let mut local = BTreeMap::new();
        for package in metadata
            .packages
            .iter()
            .filter(|package| package.source.is_none())
        {
            match local_path(workspace, &package.manifest_path).and_then(Path::parent) {
                Some(directory) => {
                    if !snapshot.borrow().files.contains_key(&package.manifest_path) {
                        bypass = bypass.or(Some("Cargo manifest absent from resolution snapshot"));
                    }
                    local.insert(directory, package);
                }
                None => {
                    outside.insert(package.id.as_str());
                }
            }
        }
        let owners: BTreeSet<_> = local.keys().map(|path| path.to_path_buf()).collect();
        let mut paths = BTreeMap::new();
        let mut required = BTreeMap::new();
        for (&owner, package) in &local {
            let mut inputs = BTreeSet::from([owner]);
            let mut files = vec![package.manifest_path.as_path()];
            inputs.extend(declared_sources(&package.name).iter().map(Path::new));
            // Vectors and image scene targets are declared in one crate and written in another.
            for target in &package.targets {
                if !target.kind.iter().any(|k| {
                    matches!(
                        k.as_str(),
                        "lib" | "rlib" | "staticlib" | "custom-build" | "proc-macro"
                    )
                }) {
                    continue;
                }
                let Some(path) = local_path(workspace, &target.src_path) else {
                    outside.insert(package.id.as_str());
                    continue;
                };
                files.push(&target.src_path);
                if !path.starts_with(owner) {
                    let parent = path.parent().unwrap();
                    let dir = parent
                        .ancestors()
                        .find(|d| owners.contains(*d))
                        .unwrap_or(parent);
                    inputs.insert(dir);
                }
            }
            paths.insert(package.id.as_str(), inputs);
            required.insert(package.id.as_str(), files);
        }
        let registry: HashMap<_, _> = metadata
            .packages
            .iter()
            .filter(|p| p.source.is_some())
            .map(|p| (p.id.as_str(), p.manifest_path.parent().unwrap()))
            .collect();
        let mut registry_inputs = BTreeMap::new();
        let covered = RefCell::new(BTreeMap::<PathBuf, BTreeSet<PathBuf>>::new());
        let registry_directories = RefCell::new(BTreeMap::new());
        let mut closures = BTreeMap::new();
        for package in packages {
            let id = metadata
                .packages
                .iter()
                .find(|p| p.name == *package && p.source.is_none())
                .ok_or_else(|| format!("missing archive package {package}"))?
                .id
                .as_str();
            let (mut pending, mut selected, mut inputs) =
                (vec![id], BTreeSet::new(), BTreeSet::new());
            while let Some(id) = pending.pop() {
                if !selected.insert(id) {
                    continue;
                }
                if outside.contains(id) {
                    bypass = bypass.or(Some("Cargo dependency or target outside the workspace"));
                }
                if let Some(paths) = paths.get(id) {
                    inputs.extend(paths.iter().copied());
                } else if !outside.contains(id) && !registry_inputs.contains_key(id) {
                    let dir = registry.get(id).ok_or("archive dependency lacks sources")?;
                    let read = |path: &Path| {
                        let data = read_file(path)?;
                        covered
                            .borrow_mut()
                            .entry(path.to_owned())
                            .or_default()
                            .insert(dir.to_path_buf());
                        Ok(data)
                    };
                    let watch_dir = |path: &Path| {
                        watch(path)?;
                        registry_directories
                            .borrow_mut()
                            .insert(path.to_path_buf(), dir.to_path_buf());
                        Ok(())
                    };
                    registry_inputs.insert(id, external_sources(dir, &read, &watch_dir)?);
                }
                for dep in *nodes.get(id).ok_or("missing archive dependency node")? {
                    if dep
                        .dep_kinds
                        .iter()
                        .any(|k| k.kind.as_deref() != Some("dev"))
                    {
                        pending.push(dep.pkg.as_str());
                    }
                }
            }
            roots.extend(inputs.iter().map(|path| path.to_path_buf()));
            closures.insert(package.to_string(), (selected, inputs));
        }
        let used: BTreeSet<&str> = closures
            .values()
            .flat_map(|(s, _)| s.iter().copied())
            .collect();
        let (lock_format, locked) = locked_packages(workspace, &lock, &metadata, &used)?;
        let listing = source_list(workspace, &roots)?;
        let (inputs, grouped) =
            hash_sources(workspace, &roots, &owners, &listing.1, &read_file, &covered)?;
        let mut snapshot = snapshot.into_inner();
        snapshot.verify_manifests(&listing.1)?;
        snapshot.verify_files(&resolver_files)?;
        let covered = covered.into_inner();
        let reg_dirs = registry_directories.into_inner();
        let mut watched_by_root = HashMap::<&Path, Vec<&Path>>::new();
        for (path, dir) in &reg_dirs {
            watched_by_root.entry(dir).or_default().push(path);
        }
        for (path, groups) in &covered {
            for group in groups {
                watched_by_root.entry(group).or_default().push(path);
            }
        }
        if used
            .iter()
            .filter_map(|id| required.get(id))
            .flatten()
            .any(|file| {
                !covered.contains_key(*file)
                    || !snapshot.files.get(*file).is_some_and(Option::is_some)
            })
        {
            bypass = bypass.or(Some("Cargo dependency or target absent from keyed sources"));
        }
        let packages = closures
            .into_iter()
            .map(|(package, (selected, paths))| {
                let mut hash = Sha256::new();
                let mut covered_roots = BTreeSet::new();
                let mut resolved = BTreeSet::new();
                for id in selected {
                    resolved.insert(locked[id]);
                    if let Some(digest) = registry_inputs.get(id) {
                        frame(&mut hash, id.as_bytes());
                        hash.update(digest);
                        covered_roots.insert(registry[id].to_owned());
                    }
                }
                for record in resolved {
                    hash.update(record);
                }
                for &path in &paths {
                    frame(&mut hash, path.as_os_str().as_encoded_bytes());
                    hash.update(inputs[path]);
                    covered_roots.insert(path.to_owned());
                }
                let mut watch: Vec<&Path> = covered_roots
                    .iter()
                    .filter_map(|root| watched_by_root.get(root.as_path()))
                    .flatten()
                    .copied()
                    .collect();
                watch.sort_unstable();
                watch.dedup();
                let watch = watch.into_iter().map(Path::to_owned).collect();
                let listing = (!paths.is_empty()).then(|| {
                    let roots_iter = paths.iter().copied().chain([Path::new(MANIFESTS)]);
                    (
                        source_args(workspace, roots_iter),
                        scope_grouped(&grouped, &covered_roots),
                    )
                });
                let inputs = ArchiveInputs {
                    hash: hash.finalize().into(),
                    roots: covered_roots,
                    watch,
                    listing,
                };
                (package, inputs)
            })
            .collect();
        snapshot.listing = Some(listing);
        let libraries = |target: &str, snapshot: &mut Snapshot| -> Result<_> {
            let path = sysroot.join("lib/rustlib").join(target).join("lib");
            let hash = target_libraries(&path, snapshot)
                .map_err(|e| format!("read Rust libraries for {target}: {e}"))?;
            Ok((hash, path))
        };
        let (host_libraries, host_library_directory) = libraries(&host, &mut snapshot)?;
        let mut targets_map = BTreeMap::new();
        for &target in targets {
            let digest = if target == host {
                (host_libraries, None)
            } else {
                let (h, dir) = libraries(target, &mut snapshot)?;
                (h, Some(dir))
            };
            targets_map.insert(target.into(), digest);
        }
        let targets = targets_map;
        let mut hash = Sha256::new();
        hash.update(common);
        hash.update(lock_format);
        hash.update(host_libraries);
        Ok(Self {
            common: hash.finalize().into(),
            bypass,
            snapshot,
            loader,
            wrapper,
            packages,
            covered,
            common_files,
            shared_watch,
            exempt,
            host_library_directory: Some(host_library_directory),
            targets,
            source_roots: roots,
            source_owners: owners,
        })
    }

    pub(super) fn key(&self, package: &str, target: &str, args: &[String]) -> String {
        if self.bypass.is_some() {
            return archive_key(&self.common, &[0; 32], args);
        }
        let mut hash = Sha256::new();
        hash.update(self.packages[package].hash);
        hash.update(self.targets[target].0);
        archive_key(&self.common, &hash.finalize().into(), args)
    }

    pub(super) fn covers(&self, package: &str, path: &Path) -> bool {
        self.common_files.contains(path)
            || self.covered.get(path).is_some_and(|roots| {
                !roots.is_disjoint(&self.packages[package].roots)
                    && self.snapshot.files.get(path).is_some_and(Option::is_some)
            })
            || self.exempt.iter().any(|root| {
                path.starts_with(root)
                    && path.canonicalize().is_ok_and(|path| path.starts_with(root))
            })
    }

    pub(super) fn verify_archive(&self, package: &str, target: &str) -> Result<()> {
        let pkg = &self.packages[package];
        if let Some((args, before)) = &pkg.listing {
            let files = run("git", args)?;
            self.snapshot.verify_manifests(&files)?;
            if scope_sources(&files, &self.source_roots, &self.source_owners, &pkg.roots) != *before
            {
                return Err("the archive source list changed; rerun its publisher".into());
            }
        }
        let libs = self
            .host_library_directory
            .iter()
            .chain(self.targets[target].1.iter());
        self.snapshot.verify_library_directories(libs.clone())?;
        let lib_files = libs.flat_map(|dir| &self.snapshot.library_directories[dir]);
        self.snapshot
            .verify_files(self.shared_watch.iter().chain(lib_files).chain(&pkg.watch))
    }
}

pub(super) fn archive_key(common: &Hash, sources: &Hash, args: &[String]) -> String {
    let mut hash = Sha256::new();
    hash.update(common);
    hash.update(sources);
    for argument in args {
        frame(&mut hash, argument.as_bytes());
    }
    format!("{:x}", hash.finalize())
}

fn source_args<'a>(workspace: &Path, roots: impl IntoIterator<Item = &'a Path>) -> Vec<String> {
    let mut args = strings(&[
        "-C",
        &workspace.to_string_lossy(),
        "ls-files",
        "--cached",
        "--others",
        "--exclude-standard",
        "-z",
        "--",
    ]);
    args.extend(roots.into_iter().map(|p| p.display().to_string()));
    args
}

fn source_list(workspace: &Path, roots: &BTreeSet<PathBuf>) -> Result<(Vec<String>, String)> {
    let args = source_args(
        workspace,
        roots
            .iter()
            .map(PathBuf::as_path)
            .chain([Path::new(MANIFESTS)]),
    );
    let out = run("git", &args)?;
    Ok((args, out))
}

fn listed_manifests(listing: &str) -> impl Iterator<Item = &str> {
    listing
        .split_terminator('\0')
        .filter(|name| Path::new(name).file_name() == Some(OsStr::new("Cargo.toml")))
}

fn source_groups<'a>(
    name: &'a str,
    roots: &HashMap<&Path, usize>,
    owners: &HashSet<&Path>,
    cache: &mut Option<(&'a [u8], Option<&'a Path>, bool)>,
) -> [usize; 2] {
    let path = Path::new(name);
    let find = |p: &'a Path| {
        p.ancestors()
            .find(|a| owners.contains(a) || roots.contains_key(a))
    };
    let excluded = |s: &OsStr| matches!(s.to_str(), Some("tests" | "benches" | "target"));
    let (owner, dir_excl) = if owners.contains(path) || roots.contains_key(path) {
        (roots.contains_key(path).then_some(path), false)
    } else {
        let dir = path.parent().unwrap_or_else(|| Path::new(""));
        let key = dir.as_os_str().as_encoded_bytes();
        match *cache {
            Some((k, o, e)) if k == key => (o, e),
            _ => {
                let o = find(dir).filter(|o| roots.contains_key(o));
                let e = dir.components().any(|c| excluded(c.as_os_str()));
                *cache = Some((key, o, e));
                (o, e)
            }
        }
    };
    let primary = owner.filter(|o| {
        (*o != Path::new("apple")
            || path.starts_with("apple/src")
            || matches!(name, "apple/Cargo.toml" | "apple/link_table.rs"))
            && (*o == path
                || (!dir_excl
                    && !path.file_name().is_some_and(excluded)
                    && !name.ends_with("_tests.rs")))
    });
    let parent = primary
        .filter(|o| *o == path)
        .and_then(Path::parent)
        .and_then(find)
        .filter(|p| roots.contains_key(p));
    let id = |p: Option<&Path>| p.and_then(|p| roots.get(p).copied()).unwrap_or(usize::MAX);
    [id(primary), id(parent)]
}

type Grouped<'a> = (HashMap<&'a Path, usize>, Vec<(&'a str, [usize; 2])>);

fn group_sources<'a>(
    files: &'a str,
    roots: &'a BTreeSet<PathBuf>,
    owners: &BTreeSet<PathBuf>,
) -> Grouped<'a> {
    let owners: HashSet<&Path> = owners.iter().map(PathBuf::as_path).collect();
    let root_ids: HashMap<&'a Path, usize> = roots
        .iter()
        .enumerate()
        .map(|(i, p)| (p.as_path(), i))
        .collect();
    let mut names: Vec<&str> = files.split_terminator('\0').collect();
    names.sort_unstable();
    names.dedup();
    let mut cache = None;
    let entries = names
        .into_iter()
        .filter_map(|name| {
            let groups = source_groups(name, &root_ids, &owners, &mut cache);
            (groups != [usize::MAX; 2]).then_some((name, groups))
        })
        .collect();
    (root_ids, entries)
}

fn scope_grouped((root_ids, entries): &Grouped<'_>, scope: &BTreeSet<PathBuf>) -> Hash {
    let mut in_scope = vec![false; root_ids.len()];
    for id in scope.iter().filter_map(|p| root_ids.get(p.as_path())) {
        in_scope[*id] = true;
    }
    let mut hash = Sha256::new();
    for &(name, groups) in entries {
        if groups.into_iter().any(|id| in_scope.get(id) == Some(&true)) {
            frame(&mut hash, name.as_bytes());
        }
    }
    hash.finalize().into()
}

fn scope_sources(
    files: &str,
    roots: &BTreeSet<PathBuf>,
    owners: &BTreeSet<PathBuf>,
    scope: &BTreeSet<PathBuf>,
) -> Hash {
    scope_grouped(&group_sources(files, roots, owners), scope)
}

fn hash_sources<'a>(
    workspace: &Path,
    roots: &'a BTreeSet<PathBuf>,
    owners: &BTreeSet<PathBuf>,
    files: &'a str,
    read: &impl Fn(&Path) -> io::Result<Vec<u8>>,
    covered: &RefCell<BTreeMap<PathBuf, BTreeSet<PathBuf>>>,
) -> Result<(BTreeMap<PathBuf, Hash>, Grouped<'a>)> {
    let grouped = group_sources(files, roots, owners);
    let root_paths: Vec<&Path> = roots.iter().map(PathBuf::as_path).collect();
    let mut hashes = vec![Sha256::new(); roots.len()];
    for &(name, groups) in &grouped.1 {
        let file = workspace.join(name);
        let result = read(&file);
        // Track absent files too. Restoring one need not change the Git listing.
        let mut covered = covered.borrow_mut();
        let watched = covered.entry(file).or_default();
        let bytes = match result {
            Ok(bytes) => Some(bytes),
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => return Err(format!("read archive input {name}: {e}").into()),
        };
        for gid in groups.into_iter().filter(|&g| g != usize::MAX) {
            watched.insert(root_paths[gid].to_owned());
            if let Some(bytes) = &bytes {
                let hash = &mut hashes[gid];
                frame(hash, name.as_bytes());
                frame(hash, bytes);
            }
        }
    }
    let hashed = roots
        .iter()
        .zip(hashes)
        .map(|(p, h)| (p.clone(), h.finalize().into()))
        .collect();
    Ok((hashed, grouped))
}

fn external_sources(
    directory: &Path,
    read: &impl Fn(&Path) -> io::Result<Vec<u8>>,
    watch: &impl Fn(&Path) -> io::Result<()>,
) -> Result<Hash> {
    fn visit(
        root: &Path,
        dir: &Path,
        files: &mut Vec<PathBuf>,
        watch: &impl Fn(&Path) -> io::Result<()>,
    ) -> io::Result<()> {
        watch(dir)?;
        for entry in dir.read_dir()? {
            let entry = entry?;
            if matches!(
                entry.file_name().to_str(),
                Some(".git" | ".cargo-ok" | "target")
            ) {
                continue;
            }
            let path = entry.path();
            if entry.file_type()?.is_dir() {
                visit(root, &path, files, watch)?;
            } else {
                files.push(path.strip_prefix(root).unwrap().to_path_buf());
            }
        }
        Ok(())
    }
    let mut paths = Vec::new();
    visit(directory, directory, &mut paths, watch)
        .map_err(|e| format!("list archive dependencies: {e}"))?;
    paths.sort_unstable();
    let mut hash = Sha256::new();
    for file in paths {
        frame(&mut hash, file.as_os_str().as_encoded_bytes());
        let bytes = read(&directory.join(&file))
            .map_err(|e| format!("read archive dependency {}: {e}", file.display()))?;
        frame(&mut hash, &bytes);
    }
    Ok(hash.finalize().into())
}

pub(super) fn settings(
    workspace: &Path,
    sdk: &str,
    read: &impl Fn(&Path) -> std::io::Result<Vec<u8>>,
    cargo_home: Option<PathBuf>,
    loader: &[PathBuf],
    mut inherited_lock: Option<&Path>,
) -> Result<Settings> {
    let mut hash = Sha256::new();
    frame(&mut hash, b"apple-archive-v6");
    let (mut release, mut wrapper) = (Vec::new(), Vec::new());
    for file in [
        "Cargo.toml",
        "rust-toolchain.toml",
        RELEASE_CONFIG,
        REMAP_WRAPPER,
    ] {
        frame(&mut hash, file.as_bytes());
        let bytes = read(&workspace.join(file)).map_err(|e| format!("read {file}: {e}"))?;
        if file == "Cargo.toml" {
            // Reached packages carry workspace membership. The audit rejects direct reads.
            frame(&mut hash, root_manifest_input(&bytes)?.as_bytes());
        } else {
            frame(&mut hash, &bytes);
        }
        if file == RELEASE_CONFIG {
            release = bytes;
        } else if file == REMAP_WRAPPER {
            wrapper = bytes;
        }
    }
    let xcrun = |args: &[&str]| sdk_tool("xcrun", &strings(args));
    let tool = |bin, args: &[&str]| run_catalogue_tool(bin, &strings(args), loader);
    let sdk_path = xcrun(&["--sdk", sdk, "--show-sdk-path"])?;
    let sysroot = tool("rustc", &["--print", "sysroot"])?;
    let rustc = tool("rustc", &["-vV"])?;
    let host = rustc
        .lines()
        .find_map(|l| l.strip_prefix("host: "))
        .ok_or("rustc did not report its host target")?
        .to_owned();
    let tool_roots = [Path::new(&sysroot), Path::new(&sdk_path)];
    let mut bypass = config_bypass(&release, tool_roots, true, None);
    for identity in [
        tool("cargo", &["-V", "-v"])?,
        rustc,
        sysroot.clone(),
        xcrun(&["--sdk", sdk, "--show-sdk-build-version"])?,
        xcrun(&["--sdk", sdk, "clang", "--version"])?,
        sdk_path.clone(),
    ] {
        frame(&mut hash, identity.as_bytes());
    }
    let sdk_settings = Path::new(&sdk_path).join("SDKSettings.json");
    frame(&mut hash, &read(&sdk_settings).map_err(|e| e.to_string())?);
    let mut vars: Vec<_> = std::env::vars_os().collect();
    vars.sort_unstable();
    for (name, value) in vars {
        bypass = bypass.or_else(|| environment_bypass(&name, &value, tool_roots, inherited_lock));
        if name == "CARGO_RESOLVER_LOCKFILE_PATH" {
            inherited_lock = None;
        }
        if name == LOADER {
            let lib = Path::new(&sysroot).join("lib");
            // Cargo adds these two directories to its test processes.
            let host_lib = lib.join("rustlib").join(&host).join("lib");
            let toolchain = [lib, host_lib];
            for path in loader.iter().filter(|p| !toolchain.contains(p)) {
                frame(&mut hash, name.as_encoded_bytes());
                frame(&mut hash, path.as_os_str().as_encoded_bytes());
                // A caller's library can affect the compiler and can change in place.
                bypass = bypass.or(Some("external dynamic loader directory"));
            }
        } else if build_environment(&name) {
            frame(&mut hash, name.as_encoded_bytes());
            frame(&mut hash, value.as_encoded_bytes());
            let selected = Path::new(&value);
            if bypass.is_none() && selected.is_absolute() && selected.is_file() {
                let data = read(selected).map_err(|e| format!("read compiler input: {e}"))?;
                frame(&mut hash, &data);
            }
        }
    }
    for (depth, dir) in workspace
        .ancestors()
        .enumerate()
        .map(|(d, p)| (Some(d), p.join(".cargo")))
        .filter(|(_, p)| Some(p) != cargo_home.as_ref())
        .chain(cargo_home.clone().map(|p| (None, p)))
    {
        for file in ["config", "config.toml"] {
            match read(&dir.join(file)) {
                Ok(bytes) => {
                    match depth {
                        Some(d) => frame(&mut hash, &(d as u64).to_le_bytes()),
                        None => frame(&mut hash, b"user"),
                    }
                    frame(&mut hash, file.as_bytes());
                    frame(&mut hash, &bytes);
                    bypass =
                        bypass.or_else(|| config_bypass(&bytes, tool_roots, false, inherited_lock));
                }
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => return Err(format!("read Cargo configuration: {e}").into()),
            }
        }
    }
    if let Some(reason) = bypass {
        frame(&mut hash, reason.as_bytes());
        frame(&mut hash, workspace.as_os_str().as_encoded_bytes());
    }
    Ok(Settings {
        hash: hash.finalize().into(),
        bypass,
        wrapper,
        sysroot: sysroot.into(),
        host,
    })
}

fn only_rustflags(config: &str) -> bool {
    if !config.starts_with("build.rustflags=") {
        return false;
    }
    config.parse::<toml::Table>().is_ok_and(|table| {
        table.len() == 1
            && table
                .get("build")
                .and_then(toml::Value::as_table)
                .is_some_and(|build| build.len() == 1 && build.contains_key("rustflags"))
    })
}

fn response_file_flags(value: &str) -> bool {
    value
        .split(|ch: char| {
            ch.is_whitespace() || matches!(ch, '\u{1f}' | '\'' | '"' | '[' | ']' | ',' | '=')
        })
        .any(|argument| argument.starts_with('@') && argument.len() > 1)
}

fn flags_bypass(value: &str) -> Option<&'static str> {
    response_file_flags(value)
        .then_some("response file flags")
        .or_else(|| profile_flags(value).then_some("profile-guided flags"))
}

pub(super) fn lockfile_config(path: &Path) -> String {
    format!(
        "resolver.lockfile-path={}",
        toml::Value::String(path.display().to_string())
    )
}

// Inline Rust flags select code after dependency resolution.
fn resolution_configs(args: &[String]) -> impl Iterator<Item = &str> {
    recipe_configs(args).filter(|config| !only_rustflags(config))
}

pub(super) fn recipes_bypass(recipes: &[Vec<String>], lock: &Path) -> Option<&'static str> {
    let first: Vec<_> = resolution_configs(recipes.first()?).collect();
    for recipe in recipes {
        if let Some(reason) = recipe.iter().find_map(|arg| flags_bypass(arg)) {
            return Some(reason);
        }
        if recipe_configs(recipe).any(|c| c.starts_with("build.build-dir=")) {
            return Some("external Cargo build directory");
        }
        if resolution_configs(recipe).ne(first.iter().copied()) {
            return Some("unkeyed recipe Cargo configuration");
        }
    }
    first
        .iter()
        .any(|&c| c != RELEASE_CONFIG && c != lockfile_config(lock))
        .then_some("unkeyed recipe Cargo configuration")
}

fn profile_flags(value: &str) -> bool {
    [
        "profile-use",
        "profile-generate",
        "profile-instr-use",
        "profile-instr-generate",
        "profile-sample-use",
        "sample-profile",
        "auto-profile",
        "llvm-profdata",
    ]
    .iter()
    .any(|flag| value.contains(flag))
}

fn outside_toolchain(value: &OsStr, tool_roots: [&Path; 2]) -> bool {
    let path = Path::new(value);
    !path.is_absolute()
        || !path
            .canonicalize()
            .is_ok_and(|canonical| tool_roots.iter().any(|root| canonical.starts_with(root)))
}

pub(super) fn environment_bypass(
    name: &OsStr,
    value: &OsStr,
    tool_roots: [&Path; 2],
    lock: Option<&Path>,
) -> Option<&'static str> {
    let name = name.to_str()?;
    match name {
        "RUSTC_WRAPPER"
        | "RUSTC_WORKSPACE_WRAPPER"
        | "CARGO_BUILD_RUSTC_WRAPPER"
        | "CARGO_BUILD_RUSTC_WORKSPACE_WRAPPER" => Some("compiler wrapper"),
        "RUSTC" | "CARGO_BUILD_RUSTC" if outside_toolchain(value, tool_roots) => {
            Some("compiler outside the toolchain or SDK")
        }
        name if name.starts_with("CARGO_TARGET_")
            && name.ends_with("_LINKER")
            && outside_toolchain(value, tool_roots) =>
        {
            Some("linker outside the toolchain or SDK")
        }
        "ICU4X_DATA_DIR" => Some("external ICU data directory"),
        "CARGO_BUILD_BUILD_DIR" => Some("external Cargo build directory"),
        "CARGO_RESOLVER_LOCKFILE_PATH" if lock.is_some_and(|p| p.as_os_str() != value) => {
            Some("external Cargo lockfile")
        }
        _ if build_environment(OsStr::new(name)) => flags_bypass(&value.to_string_lossy()),
        _ => None,
    }
}

fn config_bypass(
    bytes: &[u8],
    tool_roots: [&Path; 2],
    release: bool,
    lock: Option<&Path>,
) -> Option<&'static str> {
    let Some(config) = std::str::from_utf8(bytes)
        .ok()
        .and_then(|text| text.parse::<toml::Table>().ok())
    else {
        return Some("unreadable Cargo configuration");
    };
    if config.contains_key("include") || config.contains_key("env") {
        return Some("Cargo configuration adds files or environment");
    }
    if !release && config.contains_key("paths") {
        return Some("Cargo configuration overrides dependency paths");
    }
    if let Some(path) = config.get("resolver").and_then(|r| r.get("lockfile-path")) {
        if lock.is_some_and(|p| path.as_str().map(OsStr::new) != Some(p.as_os_str())) {
            return Some("external Cargo lockfile");
        }
    }
    let build = config.get("build").and_then(toml::Value::as_table);
    if release && build.is_none() {
        return Some("compiler wrapper");
    }
    if release
        && (config.keys().any(|k| k != "build" && k != "profile")
            || build.is_some_and(|b| b.keys().any(|k| k != "rustflags" && k != "rustc-wrapper")))
    {
        return Some("release configuration may change Cargo metadata");
    }
    let external = |t: &toml::Table, key| {
        t.get(key)
            .and_then(toml::Value::as_str)
            .is_some_and(|v| outside_toolchain(OsStr::new(v), tool_roots))
    };
    if let Some(build) = build {
        if build.contains_key("build-dir") {
            return Some("external Cargo build directory");
        }
        let wrapper = build.get("rustc-wrapper");
        if (release && wrapper.and_then(toml::Value::as_str) != Some("device/remap-rustc"))
            || (!release && wrapper.is_some())
            || build.contains_key("rustc-workspace-wrapper")
        {
            return Some("compiler wrapper");
        }
        if external(build, "rustc") {
            return Some("compiler outside the toolchain or SDK");
        }
    }
    let targets = config
        .get("target")
        .and_then(toml::Value::as_table)
        .into_iter()
        .flat_map(toml::Table::values)
        .filter_map(toml::Value::as_table);
    for section in targets.chain(build) {
        if external(section, "linker") {
            return Some("linker outside the toolchain or SDK");
        }
        if let Some(reason) = section
            .get("rustflags")
            .and_then(|v| flags_bypass(&v.to_string()))
        {
            return Some(reason);
        }
    }
    None
}

fn cargo_home(workspace: &Path) -> Option<PathBuf> {
    std::env::var_os("CARGO_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|path| PathBuf::from(path).join(".cargo")))
        .map(|path| workspace.join(path))
}

pub(super) const LOADER: &str = "DYLD_FALLBACK_LIBRARY_PATH";

pub(super) fn compiler_loader() -> Vec<PathBuf> {
    let Some(value) = std::env::var_os(LOADER) else {
        return Vec::new();
    };
    let workspace = root();
    let target = std::env::var_os("CARGO_TARGET_DIR")
        .or_else(|| std::env::var_os("CARGO_BUILD_TARGET_DIR"))
        .map(|path| workspace.join(path));
    let dispatcher = std::env::var_os("EXACT_HOURLY_GUARD_ROOT").map(|path| Dispatcher {
        target: PathBuf::from(path).join("target"),
        executable: std::env::current_exe().ok(),
    });
    loader_paths(&workspace, target.as_deref(), &value, dispatcher)
}

struct Dispatcher {
    target: PathBuf,
    executable: Option<PathBuf>,
}

fn loader_paths(
    workspace: &Path,
    target: Option<&Path>,
    value: &OsStr,
    dispatcher: Option<Dispatcher>,
) -> Vec<PathBuf> {
    let mut paths: Vec<_> = std::env::split_paths(value).collect();
    if let Some(d) = dispatcher {
        if let Some(first) = paths
            .first()
            .filter(|f| {
                f.starts_with(d.target.join("hourly/prebuilt-artifacts"))
                    || (f.starts_with(&d.target)
                        && d.executable.as_deref().and_then(Path::parent) == Some(f.as_path()))
            })
            .cloned()
        {
            // The dispatcher prepends its dependency directory and joins its inherited value.
            paths.retain(|path| *path != first);
            if paths == [PathBuf::new()] {
                paths.clear();
            }
        }
    }
    if let Some(home) = std::env::var_os("HOME") {
        let defaults = [
            PathBuf::from(home).join("lib"),
            PathBuf::from("/usr/local/lib"),
            PathBuf::from("/usr/lib"),
        ];
        if paths.ends_with(&defaults) {
            paths.truncate(paths.len() - defaults.len());
        }
    }
    let default_target = workspace.join("target");
    paths.retain(|path| {
        let absolute = workspace.join(path);
        !absolute.starts_with(&default_target)
            && !target.is_some_and(|target| absolute.starts_with(target))
    });
    paths
}

pub fn build_environment(name: &OsStr) -> bool {
    // Only the catalogue includes the SDK and dynamic loader in this key.
    super::build_environment(name)
        || name.to_str().is_some_and(|name| {
            ["SDKROOT", "DEVELOPER_DIR", "DYLD_"]
                .iter()
                .any(|prefix| name.starts_with(prefix))
        })
}

fn library_paths(dir: &Path) -> io::Result<BTreeSet<PathBuf>> {
    dir.read_dir()
        .and_then(|entries| entries.map(|e| Ok(e?.path())).collect())
        .map_err(|e| {
            io::Error::new(
                e.kind(),
                format!("list Rust library directory {}: {e}", dir.display()),
            )
        })
}

pub(super) fn target_libraries(directory: &Path, snapshot: &mut Snapshot) -> io::Result<Hash> {
    let files = library_paths(directory)?;
    let mut hash = Sha256::new();
    for file in &files {
        snapshot.watch(file)?;
        let state = snapshot.files[file]
            .as_ref()
            .ok_or_else(|| io::Error::other(format!("{} disappeared", file.display())))?;
        frame(&mut hash, file.file_name().unwrap().as_encoded_bytes());
        hash.update(state.size.to_le_bytes());
        hash.update(state.modified.0.to_le_bytes());
        hash.update(state.modified.1.to_le_bytes());
    }
    snapshot
        .library_directories
        .insert(directory.to_owned(), files);
    Ok(hash.finalize().into())
}

#[cfg(test)]
#[path = "catalogue_metadata_tests.rs"]
mod metadata_tests;
