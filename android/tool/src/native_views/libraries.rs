mod approvals;
use super::resources::Resources;
use crate::Result;
use approvals::{Approvals, APP};
use exact_module_schema::{local, BundleContribution, ModuleSchema};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::path::Path;

#[derive(Deserialize)]
pub(super) struct Pin {
    key: String,
    version: Option<String>,
    pub(super) digest: String,
    pub(super) via: String,
}

#[derive(Deserialize, Serialize)]
struct Artifact {
    path: String,
    module: Option<String>,
    version: Option<String>,
    digest: String,
    via: String,
    jars: BTreeMap<String, String>,
}

// Keep every import path, even when several providers share one physical JAR.
#[derive(Default, Deserialize, Serialize)]
struct Runtime {
    artifacts: Vec<Artifact>,
    classes: BTreeMap<String, Vec<String>>,
}

impl Runtime {
    fn validate(
        &self,
        selected: &BTreeSet<BundleContribution>,
        errors: &mut Vec<String>,
    ) -> String {
        let mut seen = BTreeSet::new();
        let mut owners = BTreeMap::new();
        for artifact in &self.artifacts {
            for (member, digest) in &artifact.jars {
                if !seen.insert(digest) {
                    continue;
                }
                for class in &self.classes[digest] {
                    if let Some((first, path)) = owners.insert(class, (&artifact.via, member)) {
                        errors.push(format!("duplicate Android class {class} in {first} ({path}) and {} ({member}). Use one shared JAR or mark the host runtime compileOnly.", artifact.via));
                    }
                }
            }
        }
        let mut keep = String::new();
        for item in selected {
            if let BundleContribution::AndroidActivity { name, .. } = item {
                if !owners.contains_key(name) {
                    errors.push(format!("Missing Android activity {name}. Supply its class in a selected library or remove its declaration."));
                }
                keep.push_str(&format!("-keep class {name} {{ public <init>(); }}\n"));
            }
        }
        keep
    }
}

#[derive(Default, Deserialize)]
struct Contribution {
    runtime: Runtime,
    manifests: Vec<Manifest>,
    refusals: Vec<String>,
    pins: Vec<Pin>,
    notices: Vec<String>,
}

#[derive(Default)]
pub(super) struct Libraries {
    approvals: Approvals,
    runtime: Runtime,
    pins: BTreeMap<String, Pin>,
    seen_notices: BTreeSet<String>,
    pub(super) notices: Vec<u8>,
    pub(super) resources: Resources,
    pub(super) refusals: Vec<String>,
}

impl Libraries {
    fn merge(&mut self, package: &str, mut pin: Pin) -> Result<()> {
        let key = &pin.key;
        pin.via = format!("{package} -> {}", pin.via);
        // Maven coordinates pin a version and digest. A resource namespace pins only the archive.
        let (pins, subject) = if let Some(version) = &pin.version {
            pin.via
                .push_str(&format!(" ({version} sha256 {})", pin.digest));
            (&mut self.pins, format!("SDK pins for {key}:"))
        } else {
            (&mut self.resources.0, format!("namespace {key} in"))
        };
        if let Some(first) = pins.get(key) {
            if first.version != pin.version || first.digest != pin.digest {
                let (a, b) = (&first.via, &pin.via);
                bail!("conflicting Android {subject} {a} and {b}");
            }
        } else {
            pins.insert(key.clone(), pin);
        }
        Ok(())
    }

    pub(super) fn check(&mut self) -> Result<()> {
        self.approvals.check(&mut self.refusals);
        self.refusals
            .is_empty()
            .then_some(())
            .ok_or_else(|| self.refusals.join("\n"))
    }

    pub(super) fn for_app(app: &Path) -> Result<Self> {
        let mut libs = Self::default();
        if let Some(xml) = local::android_manifest(app)? {
            let mut requests = Requests::new();
            manifest(
                (APP.into(), xml, None),
                0,
                &mut requests,
                &mut libs.refusals,
                &mut libs.approvals,
            );
            match local::approved_android_permissions(app, "app", &requests) {
                Ok(names) => libs.approvals.selected.extend(
                    names
                        .into_iter()
                        .map(|name| BundleContribution::AndroidPermission { name }),
                ),
                Err(error) => libs.refusals.push(error),
            }
        }
        Ok(libs)
    }

    pub(super) fn publish(&mut self, dir: &Path) -> Result<Vec<BundleContribution>> {
        let keep = self
            .runtime
            .validate(&self.approvals.selected, &mut self.refusals);
        self.check()?;
        if !keep.is_empty() {
            super::write(dir, "activities.pro", &keep)?;
        }
        if !self.runtime.artifacts.is_empty() {
            let bytes = serde_json::to_vec(&self.runtime).map_err(|e| e.to_string())?;
            std::fs::write(dir.join("ExactLibraries.json"), bytes).map_err(|e| e.to_string())?;
        }
        Ok(std::mem::take(&mut self.approvals.selected)
            .into_iter()
            .collect())
    }

    /// With no output directory, read only manifests already supplied by the app.
    pub(super) fn inspect(
        &mut self,
        app: &Path,
        module: &Path,
        out: Option<&Path>,
        schema: &mut ModuleSchema,
        min_sdk: u32,
    ) -> Result<Vec<String>> {
        let id = &schema.package_id;
        let android = module.join("android");
        let sdk = android.join("SDK");
        let inputs = local::inputs(app, id)?;
        let artifact = |ext: &std::ffi::OsStr| ext != "kt" && (out.is_some() || ext != "jar");
        let artifacts: Vec<_> = inputs
            .iter()
            .filter(|p| p.parent() == Some(&android) && p.extension().is_some_and(artifact))
            .collect();
        let has_sdk = inputs.iter().any(|p| p.starts_with(&sdk));
        self.approvals.pending_sdk |= has_sdk && out.is_none();
        let has_binary = has_sdk
            || artifacts
                .iter()
                .any(|p| !p.ends_with("AndroidManifest.xml"));
        let mut result = Contribution::default();
        if let Some(dir) = out.filter(|_| has_binary) {
            let scratch = tempfile::tempdir_in(dir).map_err(|e| e.to_string())?;
            if has_sdk {
                super::gradle::resolve(&sdk, &inputs, scratch.path())
                    .map_err(|e| format!("{id}: {e}"))?;
            }
            let mut stage = std::process::Command::new("python3");
            stage
                .args(["-I", "-c", STAGE])
                .arg(scratch.path())
                .arg(KOTLIN)
                .arg(self.pins.get(KOTLIN).map_or("", |p| &p.digest))
                .args(artifacts);
            let bytes = super::output(&mut stage, id)?;
            result = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
            for digest in result.notices {
                let entry = scratch.path().join(&digest);
                if self.seen_notices.insert(digest) {
                    std::fs::File::open(entry)
                        .and_then(|mut file| file.read_to_end(&mut self.notices))
                        .map_err(|e| format!("{id} license text: {e}"))?;
                }
            }
        } else {
            for path in artifacts {
                let name = path.file_name().unwrap().to_string_lossy();
                let data = std::fs::read(path).map_err(|e| format!("{id} -> {name}: {e}"))?;
                if name.ends_with(".aar") {
                    let source = format!("{name}!/AndroidManifest.xml");
                    match crate::verify::aar_manifest(&data) {
                        Ok(xml) => result.manifests.push((
                            source,
                            xml,
                            Some(format!("{:x}", Sha256::digest(&data))),
                        )),
                        Err(e) => result.refusals.push(format!("{name}: {e}")),
                    }
                } else {
                    result.manifests.push((name.into_owned(), data, None));
                }
            }
        }
        let mut requests = Requests::new();
        for input in result.manifests {
            manifest(
                input,
                min_sdk,
                &mut requests,
                &mut result.refusals,
                &mut self.approvals,
            );
        }
        self.refusals
            .extend(result.refusals.into_iter().map(|r| format!("{id} -> {r}")));
        self.runtime.classes.extend(result.runtime.classes);
        for mut artifact in result.runtime.artifacts {
            let owner = if artifact.via == "KOTLIN_STDLIB" {
                "host"
            } else {
                id
            };
            if let Some(key) = &artifact.module {
                let pin = Pin {
                    key: key.clone(),
                    version: artifact.version.clone(),
                    digest: artifact.digest.clone(),
                    via: artifact.via.clone(),
                };
                if let Err(e) = self.merge(owner, pin) {
                    self.refusals.push(format!("{e}. Align the locked versions and checksums or use compileOnly for the host runtime."));
                }
            }
            artifact.via = format!("{owner} -> {}", artifact.via);
            self.runtime.artifacts.push(artifact);
        }
        for pin in result.pins {
            if let Err(e) = self.merge(id, pin) {
                self.refusals.push(e);
            }
        }
        local::android_permissions(app, schema, &requests)
    }
}

type Requests = BTreeSet<(String, String)>;

type Manifest = (String, Vec<u8>, Option<String>);

const ANDROID: &str = "http://schemas.android.com/apk/res/android";

fn manifest(
    input: Manifest,
    api: u32,
    requests: &mut Requests,
    errors: &mut Vec<String>,
    approvals: &mut Approvals,
) {
    let (source, data, archive) = input;
    let mut refuse = |message: &str| {
        let line = format!("{source}: {message}");
        let unsafe_text = line.contains(char::is_control);
        errors.push(if unsafe_text {
            format!("{line:?}")
        } else {
            line
        });
    };
    let utf16 = |decode: fn([u8; 2]) -> u16| {
        let (units, tail) = data.as_chunks::<2>();
        let units = units.iter().copied().map(decode).collect::<Vec<_>>();
        String::from_utf16(&units).ok().filter(|_| tail.is_empty())
    };
    let text = match data.as_slice() {
        [0xff, 0xfe, ..] | [b'<', 0, ..] => utf16(u16::from_le_bytes),
        [0xfe, 0xff, ..] | [0, b'<', ..] => utf16(u16::from_be_bytes),
        _ => String::from_utf8(data).ok(),
    };
    let Some(text) = text else {
        return refuse("Invalid text encoding. Supply a valid Android manifest.");
    };
    let mut options = roxmltree::ParsingOptions::default();
    options.allow_dtd = true;
    let doc = match roxmltree::Document::parse_with_options(&text, options) {
        Ok(doc) => doc,
        Err(e) => return refuse(&format!("{e}. Supply a valid Android manifest.")),
    };
    let root = doc.root_element();
    if root.tag_name() != "manifest".into() {
        return refuse("expected a manifest root element. Supply a valid Android manifest.");
    }
    for attr in root.attributes() {
        let key = match (attr.namespace(), attr.name()) {
            (None, "package") | (Some(ANDROID), "versionCode" | "versionName") => continue,
            (Some(ns), name) => format!("{{{ns}}}{name}"),
            (None, name) => name.into(),
        };
        refuse(&format!(
            "unsupported Android manifest attribute {key}. Remove the attribute."
        ));
    }
    let mut check = |parent: &str, node: roxmltree::Node| {
        if source == "AndroidManifest.xml" && !node.has_tag_name("uses-permission") {
            let name = node.attribute((ANDROID, "name")).unwrap_or("");
            return Err(format!("unsupported Android contribution {parent}{:?} {name}. Remove this element from the module manifest (LLP 1172.008.003 D2–D3).", node.tag_name()));
        }
        approvals.element(&source, archive.as_deref(), parent, node, requests)
    };
    for node in root.children().filter(roxmltree::Node::is_element) {
        let tag = node.tag_name();
        let attrs = node.attributes().len();
        let empty = node.first_element_child().is_none();
        match (tag.namespace(), tag.name()) {
            (None, "uses-sdk") if source != APP => {
                let min = node.attribute((ANDROID, "minSdkVersion"));
                let library = source.ends_with("!/AndroidManifest.xml");
                let target = library && node.has_attribute((ANDROID, "targetSdkVersion"));
                if !empty || attrs != usize::from(min.is_some()) + usize::from(target) {
                    refuse(if library {
                        "unsupported uses-sdk declaration. Keep only android:minSdkVersion and android:targetSdkVersion."
                    } else {
                        "unsupported uses-sdk declaration. Keep only android:minSdkVersion."
                    });
                }
                let raw = min.unwrap_or("1");
                let value = raw.trim();
                let digits = value.trim_start_matches(['+', '-']);
                let number = value
                    .replace('_', "")
                    .parse::<i64>()
                    .ok()
                    .filter(|_| digits.split('_').all(|part| !part.is_empty()));
                match number {
                    None => refuse(&format!("invalid minSdkVersion {raw}. Use a literal API level.")),
                    Some(n) if n > i64::from(api) => refuse(&format!("requires API {n} but the app selects API {api}. Choose a compatible library or raise host.android.minSdkVersion if supported.")),
                    _ => {}
                }
            }
            (None, "application" | "queries") => {
                let parent = if tag.name() == "application" {
                    "application/"
                } else {
                    "queries/"
                };
                for attr in node.attributes() {
                    refuse(&format!("unsupported Android contribution {tag:?}/{}. Remove this container attribute.", attr.name()));
                }
                if parent == "queries/" && empty {
                    refuse("Remove the empty queries element.");
                }
                for child in node.children().filter(roxmltree::Node::is_element) {
                    if let Err(error) = check(parent, child) {
                        refuse(&error);
                    }
                }
            }
            _ => {
                if let Err(error) = check("", node) {
                    refuse(&error);
                }
            }
        }
    }
}

const KOTLIN: &str = "org.jetbrains.kotlin:kotlin-stdlib";

const STAGE: &str = r#"
from pathlib import Path
import hashlib, io, json, os, re, sys, zipfile
import xml.etree.ElementTree as ET

scratch = Path(sys.argv[1])
out = scratch.parent
manifests = []
refusals = []
pins = []
artifacts = []
classes = {}
kotlin, host = sys.argv[2:4]
notices = []

def refuse(source, problem, remedy):
    line = f'{source}: {problem}. {remedy}.'
    refusals.append(line if line.isprintable() else repr(line))

def notice(source, text):
    digest = hashlib.sha256(text).hexdigest()
    entry = scratch / digest
    if not entry.exists():
        notices.append(digest)
        with entry.open('xb') as f:
            f.writelines((source.encode(), b'\n', text, b'\n'))

def resources(z, source, digest, xml):
    entries = [e for e in z.infolist() if e.filename.startswith('res/') and not e.is_dir()]
    if not entries:
        return
    try:
        namespace = ET.fromstring(xml).get('package', '')
    except (ET.ParseError, ValueError, LookupError):
        return
    if not re.fullmatch(r'[a-zA-Z_][a-zA-Z0-9_]*(?:[.][a-zA-Z_][a-zA-Z0-9_]*)+',namespace):
        refuse(source + '!/AndroidManifest.xml', 'expected an Android library package', 'Set a qualified package name')
    pins.append(dict(key=namespace, digest=digest, via=source))
    base = out / '.resources' / digest
    extract = not base.exists() and not refusals
    for e in entries:
        name = e.filename
        if not (re.fullmatch(r'res/(?:values|anim|animator|color|drawable|font|interpolator|layout|menu|mipmap|navigation|raw|transition|xml)(?:-[a-zA-Z0-9_+-]+)?/[a-zA-Z0-9_+-]+(?:[.]9)?[.](?:xml|png|jpg|jpeg|webp|gif|ttf|otf|json|txt|ogg|wav|mp3)', name)
                or re.fullmatch(r'res/raw(?:-[a-zA-Z0-9_+-]+)?/[a-zA-Z0-9_]+(?:[.]binarypb)?', name)):
            refuse(source + '!/' + name, 'unsupported Android resource path', 'Use a library with supported resource paths')
            continue
        if not extract:
            continue
        target = base / name
        target.parent.mkdir(parents=True, exist_ok=True)
        with target.open('xb') as f:
            f.write(z.read(e))

def library(source, data, via, module=None, version=None, digest=None, product=False):
    jars = {}
    digest = digest or hashlib.sha256(data).hexdigest()
    artifacts.append(dict(path=source, module=module, version=version, via=via,
                          digest=digest, jars=jars))
    stage(source, data, jars, digest, product)

def stage(source, data, jars, digest=None, product=False, member=None):
    if not member and Path(source).suffix not in ('.jar', '.aar'):
        return refuse(source, 'unsupported Android runtime artifact', 'Supply a JAR or AAR')
    try:
        archive = zipfile.ZipFile(io.BytesIO(data))
    except (zipfile.BadZipFile, ValueError) as error:
        return refuse(source, str(error), 'Supply a valid JAR or AAR')
    with archive as z:
        names = z.namelist()
        if source.endswith('.jar'):
            definitions = sorted(n[:-6].replace('/', '.') for n in names
                                 if n.endswith('.class') and n != 'module-info.class'
                                 and not n.startswith('META-INF/'))
            if not definitions:
                if product and all(n.startswith('META-INF/') for n in names):
                    return
                return refuse(source, 'expected a compiled Android library', 'Supply a JAR with compiled classes')
            digest = digest or hashlib.sha256(data).hexdigest()
            jars[member or source] = digest
            classes[digest] = definitions
            if digest == host:
                return
            target = out / (digest+'.jar')
            if not target.exists():
                target.write_bytes(data)
            return
        if len(names) != len(set(names)) or 'AndroidManifest.xml' not in names:
            refuse(source, 'expected unique Android library entries and manifest', 'Supply a valid AAR with AndroidManifest.xml')
        else:
            xml = z.read('AndroidManifest.xml')
            manifests.append((source + '!/AndroidManifest.xml', list(xml), digest))
            resources(z, source, digest, xml)
        for entry in z.infolist():
            n = entry.filename
            if entry.is_dir() or n.startswith(('META-INF/', 'res/')) or not entry.file_size:
                continue
            # The JSON file only tells where each license starts in the text.
            if n in ('AndroidManifest.xml', 'R.txt', 'public.txt', 'lint.jar', 'annotations.zip', 'third_party_licenses.json'):
                continue
            member = source + '!/' + n
            if n == 'third_party_licenses.txt':
                notice(source, z.read(entry))
            elif n == 'classes.jar' or n.startswith('libs/') and n.endswith('.jar'):
                stage(member, z.read(entry), jars, member=n)
            else:
                kind = 'consumer shrinker rules' if n == 'proguard.txt' else {
                    'jni': 'native shared objects', 'prefab': 'Prefab files', 'assets': 'embedded assets'
                }.get(n.split('/')[0], 'this entry')
                refuse(member, 'unsupported Android library contribution', 'Use a library without ' + kind)

def locked(graph):
    root = ET.parse(scratch/'SDK/gradle/verification-metadata.xml')
    if root.findtext('{*}configuration/{*}verify-metadata') != 'true' or root.find('{*}configuration/{*}trusted-artifacts/{*}trust') is not None:
        raise ValueError('enable verification of all Android SDK dependency metadata')
    hashes = {}
    metadata = set()
    for c in root.findall('{*}components/{*}component'):
        key = (c.get('group') + ':' + c.get('name'), c.get('version'))
        for artifact in c.findall('{*}artifact'):
            name = artifact.get('name')
            digest = artifact.find('{*}sha256')
            if digest is None:
                continue
            hashes[key, name] = digest.get('value')
            if name.endswith(('.module','.pom')):
                metadata.add(key)
    for dep in graph['dependencies']:
        path = Path(dep['file'])
        data = path.read_bytes()
        digest = hashlib.sha256(data).hexdigest()
        key = (dep['module'], dep['version'])
        if key not in metadata or hashes.get((key, path.name)) != digest:
            raise ValueError('expected locked SHA-256 for metadata and binary of ' + dep['via'])
        if dep['module'] == kotlin and not host:
            raise ValueError(dep['via'] + ' requires KOTLIN_STDLIB. Supply the host runtime.')
        library(path.name, data, dep['via'], *key, digest=digest)
    product = Path(graph['product'])
    library(product.name, product.read_bytes(), 'android/SDK/' + product.name, product=True)

runtime = os.environ.get('KOTLIN_STDLIB')
if runtime and not host:
    if not Path(runtime).is_file():
        sys.exit('Missing kotlin-stdlib.jar. Install Kotlin or set KOTLIN_STDLIB to the host runtime JAR.')
    data = Path(runtime).read_bytes()
    host = hashlib.sha256(data).hexdigest()
    with zipfile.ZipFile(io.BytesIO(data)) as jar:
        manifest = jar.read('META-INF/MANIFEST.MF').decode()
        version = re.search(r'^Implementation-Version: (\S+)', manifest, re.M)
    library('kotlin-stdlib.jar', data, 'KOTLIN_STDLIB', kotlin,
            version.group(1).split('-release-')[0] if version else 'unknown', digest=host)
for path in map(Path, sys.argv[4:]):
    if path.name == 'AndroidManifest.xml':
        manifests.append((path.name, list(path.read_bytes()), None))
    else:
        library(path.name, path.read_bytes(), 'android/' + path.name)
if (scratch/'graph.json').is_file():
    locked(json.loads((scratch/'graph.json').read_text()))
print(json.dumps(dict(manifests=manifests, refusals=refusals, pins=pins, notices=notices,
                      runtime=dict(artifacts=artifacts, classes=classes))))
"#;

#[cfg(test)]
mod tests;
