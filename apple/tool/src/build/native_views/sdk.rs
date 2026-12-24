//! Resolve one static SwiftPM graph and one set of resources per Apple app.
use super::local::Build;
use crate::strings;
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

pub(super) fn run(program: &str, args: &[String]) -> crate::Result<String> {
    crate::run_in(Path::new("."), program, args)
}

#[derive(Clone, Default)]
pub(super) struct Graph {
    packages: BTreeMap<String, PathBuf>,
    frameworks: BTreeMap<String, PathBuf>,
    bundles: BTreeMap<String, PathBuf>,
}

pub(super) fn entries(dir: &Path) -> Result<Vec<PathBuf>, String> {
    reject_if!(dir.is_symlink() => "{} may not be a symlink", dir.display());
    return_if!(!dir.try_exists().map_err(|e| e.to_string())? => Ok(Vec::new()));
    let mut result = Vec::new();
    for entry in fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))? {
        let path = entry.map_err(|e| e.to_string())?.path();
        if path.file_name().unwrap().to_string_lossy().starts_with('.') {
            continue;
        }
        reject_if!(path.is_symlink() => "{} may not be a symlink", path.display());
        result.push(path);
    }
    result.sort();
    Ok(result)
}

fn unique(map: &mut BTreeMap<String, PathBuf>, path: &Path, kind: &str) -> Result<(), String> {
    let name = path
        .file_stem()
        .and_then(|s| s.to_str())
        .ok_or("Swift SDK inputs must use UTF-8 names")?;
    let key = name.to_ascii_lowercase();
    if let Some(other) = map.get(&key) {
        return Err(format!(
            "duplicate {kind} {name}: {} and {}",
            other.display(),
            path.display()
        ));
    }
    map.insert(key, path.to_owned());
    Ok(())
}

impl Graph {
    pub(super) fn has_packages(&self) -> bool {
        !self.packages.is_empty()
    }

    pub(super) fn select(&mut self, provider: &Path) -> Result<(), String> {
        for package in entries(&provider.join("SDK"))? {
            let manifest = package.join("Package.swift");
            let name = package.file_name().unwrap().to_string_lossy();
            reject_if!(!manifest.is_file()
                || manifest.is_symlink()
                || !name
                    .chars()
                    .all(|ch| ch.is_ascii_alphanumeric() || ch == '_') =>
                format!("{} needs SDK/<LibraryName>/Package.swift", provider.display()));
            unique(&mut self.packages, &package, "Swift package")?;
        }
        self.resources(&provider.join("Resources"))
    }

    fn resources(&mut self, dir: &Path) -> Result<(), String> {
        for path in entries(dir)? {
            if path.is_dir() && path.extension().is_some_and(|e| e == "bundle") {
                unique(&mut self.bundles, &path, "resource bundle")?;
            }
        }
        Ok(())
    }

    pub(super) fn frameworks(&mut self, provider: &Path, sdk: &str) -> Result<(), String> {
        let directory = provider.join("Frameworks");
        reject_if!(directory.is_symlink() => "{} may not be a symlink", directory.display());
        for path in entries(&directory.join(sdk))? {
            if path.extension().is_some_and(|ext| ext == "framework") {
                unique(&mut self.frameworks, &path, "framework")?;
            }
        }
        Ok(())
    }

    pub(super) fn link(
        &mut self,
        bundle: &Path,
        triple: &str,
        args: &mut Vec<String>,
    ) -> Result<(), String> {
        for archive in super::frameworks::embed(&self.frameworks, bundle, triple, args)? {
            self.resources(&archive)?;
        }
        let mut roots = BTreeSet::new();
        for path in self.frameworks.values() {
            roots.insert(path.parent().unwrap());
        }
        for root in roots {
            args.extend(["-F".into(), root.display().to_string()]);
        }
        if !self.frameworks.is_empty() {
            args.extend(strings(&["-Xlinker", "-ObjC"]));
        }
        for path in self.frameworks.values() {
            args.extend([
                "-framework".into(),
                path.file_stem().unwrap().to_string_lossy().into_owned(),
            ]);
        }
        for source in self.bundles.values() {
            let target = bundle.join(source.file_name().unwrap());
            reject_if!(target.is_symlink() => "resource bundle destination is a symlink");
            if target.is_dir() {
                fs::remove_dir_all(&target).map_err(|e| e.to_string())?;
            }
            super::super::resident::copy_dir(source, &target, false)?;
        }
        Ok(())
    }

    pub(super) fn build(
        &mut self,
        ctx: &Build<'_>,
        lock: &Path,
        links: &mut Vec<String>,
    ) -> Result<Vec<String>, String> {
        return_if!(self.packages.is_empty() => Ok(vec![]));
        let root = ctx.out.join("AppSDK");
        let sources = root.join("Sources/ExactAppSDK");
        fs::create_dir_all(&sources).map_err(|e| e.to_string())?;
        let mut dependencies = Vec::new();
        let mut products = Vec::new();
        for dir in self.packages.values() {
            let name = dir.file_name().unwrap().to_str().unwrap();
            let abs = dir.canonicalize().map_err(|e| e.to_string())?;
            let path = abs.to_str().ok_or("Swift package path must be UTF-8")?;
            dependencies.push(format!(".package(path: {path:?})"));
            products.push(format!(".product(name: {name:?}, package: {name:?})"));
        }
        let os = ctx
            .triple
            .split("-apple-")
            .nth(1)
            .ok_or("invalid Apple triple")?;
        let (platform, version) = if let Some(ios) = os.strip_prefix("ios") {
            ("iOS", ios.strip_suffix("-simulator").unwrap_or(ios))
        } else {
            (
                "macOS",
                os.strip_prefix("macos").ok_or("unsupported Apple target")?,
            )
        };
        let manifest = format!(
            r#"// swift-tools-version: 6.0
import PackageDescription
let package = Package(
  name: "ExactAppSDK", platforms: [.{platform}({version:?})],
  products: [.library(name: "ExactAppSDK", type: .static, targets: ["ExactAppSDK"])],
  dependencies: [{}],
  targets: [.target(name: "ExactAppSDK", dependencies: [{}])]
)
"#,
            dependencies.join(", "),
            products.join(", ")
        );
        for (path, bytes) in [
            (root.join("Package.swift"), manifest.as_str()),
            (sources.join("Anchor.swift"), "enum ExactAppSDK {}\n"),
        ] {
            if fs::read_to_string(&path).as_deref().ok() != Some(bytes) {
                fs::write(path, bytes).map_err(|e| e.to_string())?;
            }
        }
        let copied = root.join("Package.resolved");
        reject_if!(lock.is_symlink() => "{} may not be a symlink", lock.display());
        if lock.is_file() {
            fs::copy(lock, &copied).map_err(|e| e.to_string())?;
        } else if copied.is_file() {
            fs::remove_file(copied).map_err(|e| e.to_string())?;
        }
        let mut args = strings(&[
            "swift",
            "build",
            "--package-path",
            &root.display().to_string(),
            "--configuration",
            "release",
            "--disable-automatic-resolution",
            "--product",
            "ExactAppSDK",
            "--triple",
            ctx.triple,
            "--sdk",
            ctx.sdk,
        ]);
        let swift_build = run("xcrun", &strings(&["swift", "build", "--help"]))
            .map_err(|e| format!("{e:?}"))?
            .contains("swiftbuild");
        if swift_build {
            args.extend(strings(&["--build-system", "swiftbuild"]));
        }
        run("xcrun", &args).map_err(|e| {
            format!("Swift SDK graph for {} failed. Check modules/Package.resolved and the library products. {e:?}", ctx.triple)
        })?;
        args.push("--show-bin-path".into());
        let bin = PathBuf::from(run("xcrun", &args).map_err(|e| format!("{e:?}"))?);
        let archive = bin.join("libExactAppSDK.a");
        reject_if!(!archive.is_file() => "missing SwiftPM archive {}", archive.display());
        links.push(archive.display().to_string());
        // The static archive does not carry SwiftPM’s linker settings for C++ targets.
        links.extend(strings(&["-l", "c++"]));
        self.resources(&bin)?;
        let mut search = vec!["-I".into(), bin.display().to_string()];
        if bin.join("Modules").is_dir() {
            search.extend(["-I".into(), bin.join("Modules").display().to_string()]);
        }
        // Older SwiftPM engines still build Swift products but emit no import graph.
        return_if!(!swift_build => Ok(search));
        let pif = root.join(".build/manifest.pif");
        let manifest = fs::read(&pif).map_err(|e| {
            format!(
                "Swift Build must provide {}. Select an Xcode with Swift Build support. {e}",
                pif.display()
            )
        })?;
        imports(&manifest, ctx.sdk_name, &bin, &mut search, links).map_err(|e| {
            format!(
                "read SwiftPM imports for {} from {}: {e}",
                ctx.triple,
                pif.display()
            )
        })?;
        Ok(search)
    }
}

// Swift Build writes one Project Interchange Format graph for all destinations.
// Follow only the dependencies of the anchor. A build tool's dependencies
// (including macro implementations) belong to the build Mac.
#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
enum PifObject {
    Target {
        contents: Target,
    },
    #[serde(other)]
    Other,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Target {
    guid: String,
    product_type_identifier: Option<String>,
    dependencies: Vec<Dependency>,
    build_configurations: Vec<Configuration>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Dependency {
    guid: String,
    platform_filters: Vec<Filter>,
}

#[derive(Deserialize)]
struct Filter {
    platform: String,
    environment: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Configuration {
    name: String,
    imparted_build_properties: Properties,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Properties {
    build_settings: BTreeMap<String, serde_json::Value>,
}

fn imports(
    manifest: &[u8],
    sdk: &str,
    bin: &Path,
    search: &mut Vec<String>,
    links: &mut Vec<String>,
) -> Result<(), String> {
    let (platform, environment, destination) = match sdk {
        "macosx" => ("macos", None, "macos"),
        "iphoneos" => ("ios", None, "ios"),
        "iphonesimulator" => ("ios", Some("simulator"), "ios-simulator"),
        sdk => return Err(format!("unsupported SwiftPM destination {sdk}")),
    };
    let suffix = bin
        .file_name()
        .and_then(|s| s.to_str())
        .and_then(|s| s.strip_prefix("Release"))
        .ok_or("expected SwiftPM Release products")?;
    let generated = bin
        .parent()
        .and_then(Path::parent)
        .ok_or("missing SwiftPM output directory")?
        .join(format!("Intermediates.noindex/GeneratedModuleMaps{suffix}"));
    let mut targets = BTreeMap::new();
    for object in serde_json::from_slice::<Vec<PifObject>>(manifest).map_err(|e| e.to_string())? {
        if let PifObject::Target { contents } = object {
            targets.insert(contents.guid.clone(), contents);
        }
    }
    let mut pending = vec!["PACKAGE-TARGET:ExactAppSDK"];
    let mut seen = BTreeSet::new();
    while let Some(id) = pending.pop() {
        if !seen.insert(id) {
            continue;
        }
        let target = targets
            .get(id)
            .ok_or_else(|| format!("missing SwiftPM target {id}"))?;
        if target.product_type_identifier.as_deref()
            == Some("com.apple.product-type.tool.host-build")
        {
            continue;
        }
        for dep in target.dependencies.iter().rev() {
            if dep.platform_filters.is_empty()
                || dep.platform_filters.iter().any(|filter| {
                    filter.platform == platform && filter.environment.as_deref() == environment
                })
            {
                pending.push(&dep.guid);
            }
        }
        let release = target
            .build_configurations
            .iter()
            .find(|c| c.name == "Release")
            .ok_or_else(|| format!("missing SwiftPM Release settings for {id}"))?;
        for (key, value) in &release.imparted_build_properties.build_settings {
            let mut name = key.as_str();
            if let Some((base, filter)) = key.split_once("[__platform_filter=") {
                let mut destinations = filter.trim_end_matches(']').split(';');
                if !destinations.any(|f| f == destination) {
                    continue;
                }
                name = base;
            }
            if matches!(
                name,
                "HEADER_SEARCH_PATHS" | "OTHER_SWIFT_FLAGS" | "OTHER_LDFLAGS"
            ) {
                let flags =
                    Vec::<&str>::deserialize(value).map_err(|e| format!("{id} {key}: {e}"))?;
                apply_setting(name, flags, &generated, platform == "macos", search, links)?;
            }
        }
    }
    Ok(())
}

fn append_once(args: &mut Vec<String>, group: &[&str]) {
    if !args.windows(group.len()).any(|w| w == group) {
        args.extend(strings(group));
    }
}

fn apply_setting(
    name: &str,
    flags: Vec<&str>,
    generated: &Path,
    mac: bool,
    search: &mut Vec<String>,
    links: &mut Vec<String>,
) -> Result<(), String> {
    let library = |flag: &str| {
        flag.strip_prefix("-l").is_some_and(|name| {
            !name.is_empty()
                && !name.starts_with('-')
                && !flag.starts_with("-load-")
                && name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"_+.-".contains(&b))
        })
    };
    let mut flags = flags.into_iter();
    while let Some(flag) = flags.next() {
        match name {
            "HEADER_SEARCH_PATHS" if Path::new(flag).is_absolute() => {
                append_once(search, &["-Xcc", &format!("-I{flag}")]);
            }
            "OTHER_SWIFT_FLAGS" if flag == "-Xcc" => {
                if let Some(map) = flags
                    .next()
                    .and_then(|s| s.strip_prefix("-fmodule-map-file="))
                {
                    let map =
                        map.replace("$(GENERATED_MODULEMAP_DIR)", &generated.to_string_lossy());
                    reject_if!(!Path::new(&map).is_file() => "missing SwiftPM module map {map}");
                    append_once(search, &["-Xcc", &format!("-fmodule-map-file={map}")]);
                }
            }
            // pkg-config searches the build Mac. Its local directories
            // cannot supply headers or libraries for an iOS destination.
            "OTHER_SWIFT_FLAGS" if mac && flag.starts_with("-I/") => {
                append_once(search, &["-Xcc", flag]);
            }
            "OTHER_LDFLAGS" if mac && flag.starts_with("-L/") => append_once(links, &[flag]),
            "OTHER_LDFLAGS" if matches!(flag, "-framework" | "-weak_framework") => {
                let framework = flags.next().ok_or("missing SwiftPM framework name")?;
                if flag == "-weak_framework" {
                    append_once(links, &["-Xlinker", flag, "-Xlinker", framework]);
                } else {
                    append_once(links, &[flag, framework]);
                }
            }
            "OTHER_LDFLAGS" if library(flag) => {
                // A joined library name can also spell a Swift driver option.
                append_once(links, &["-l", &flag[2..]]);
            }
            _ => {}
        }
    }
    Ok(())
}

#[cfg(test)]
#[test]
fn seeded_swift_imports_exclude_build_tools_and_other_destinations() {
    let pif = br#"[
      {"type":"target","contents":{
        "guid":"PACKAGE-TARGET:ExactAppSDK",
        "dependencies":[{"guid":"macro","platformFilters":[]}],
        "buildConfigurations":[{"name":"Release","impartedBuildProperties":{"buildSettings":{
          "HEADER_SEARCH_PATHS":["$(inherited)", "/package/C API", "/package/C API"],
          "OTHER_SWIFT_FLAGS":["-I/host/include","-I/host/include","-Xcc","-DPRIVATE","-load-plugin-executable","tool"],
          "OTHER_LDFLAGS":["-L/host/lib", "-L/host/lib", "-lsqlite3", "-l-", "-l",
                           "-Xlinker", "-all_load", "-load-plugin-executable"],
          "OTHER_LDFLAGS[__platform_filter=ios;ios-simulator]":[
            "-lfoo-bar", "-lfoo-bar", "-framework", "UIKit", "-framework", "UIKit"
          ],
          "OTHER_LDFLAGS[__platform_filter=macos]":["-weak_framework","AppKit"]
        }}}]
      }},
      {"type":"target","contents":{
        "guid":"macro","productTypeIdentifier":"com.apple.product-type.tool.host-build",
        "dependencies":[{"guid":"host-only","platformFilters":[]}],"buildConfigurations":[]
      }}
    ]"#;
    let bin = Path::new("out/Products/Release-iphoneos");
    let (mut search, mut links) = (vec![], vec![]);
    imports(pif, "iphoneos", bin, &mut search, &mut links).unwrap();
    assert_eq!(search, ["-Xcc", "-I/package/C API"]);
    assert_eq!(
        links,
        ["-l", "sqlite3", "-l", "foo-bar", "-framework", "UIKit"]
    );

    let (mut search, mut links) = (vec![], vec![]);
    imports(
        pif,
        "macosx",
        Path::new("out/Products/Release"),
        &mut search,
        &mut links,
    )
    .unwrap();
    assert_eq!(
        search,
        ["-Xcc", "-I/package/C API", "-Xcc", "-I/host/include"]
    );
    assert_eq!(
        links,
        [
            "-L/host/lib",
            "-l",
            "sqlite3",
            "-Xlinker",
            "-weak_framework",
            "-Xlinker",
            "AppKit"
        ]
    );
}
