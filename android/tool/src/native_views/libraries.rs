use super::resources::Resources;
use crate::Result;
use exact_module_schema::{local, ModuleSchema};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

#[derive(Deserialize)]
pub(super) struct Pin {
    key: String,
    version: Option<String>,
    pub(super) digest: String,
    pub(super) via: String,
}

#[derive(Default, Deserialize)]
struct Contribution {
    manifests: Vec<Manifest>,
    refusals: Vec<String>,
    pins: Vec<Pin>,
}

#[derive(Default)]
pub(super) struct Libraries {
    pins: BTreeMap<String, Pin>,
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

    pub(super) fn check(&self) -> Result<()> {
        self.refusals
            .is_empty()
            .then_some(())
            .ok_or_else(|| self.refusals.join("\n"))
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
        let mut result = Contribution::default();
        if let Some(dir) = out.filter(|_| has_sdk || !artifacts.is_empty()) {
            let scratch = tempfile::tempdir_in(dir).map_err(|e| e.to_string())?;
            if has_sdk {
                super::gradle::resolve(&sdk, &inputs, scratch.path())
                    .map_err(|e| format!("{id}: {e}"))?;
            }
            let mut stage = std::process::Command::new("python3");
            stage
                .args(["-I", "-c", STAGE])
                .arg(scratch.path())
                .args(artifacts);
            let bytes = super::output(&mut stage, id)?;
            result = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
        } else {
            for path in artifacts {
                let name = path.file_name().unwrap().to_string_lossy();
                let data = std::fs::read(path).map_err(|e| format!("{id} -> {name}: {e}"))?;
                if name.ends_with(".aar") {
                    let source = format!("{name}!/AndroidManifest.xml");
                    match crate::verify::aar_manifest(&data) {
                        Ok(xml) => result.manifests.push((source, xml)),
                        Err(e) => result.refusals.push(format!("{name}: {e}")),
                    }
                } else {
                    result.manifests.push((name.into_owned(), data));
                }
            }
        }
        let mut requests = Requests::new();
        for input in result.manifests {
            manifest(input, min_sdk, &mut requests, &mut result.refusals);
        }
        self.refusals
            .extend(result.refusals.into_iter().map(|r| format!("{id} -> {r}")));
        for pin in result.pins {
            if let Err(e) = self.merge(id, pin) {
                self.refusals.push(e);
            }
        }
        local::android_permissions(app, schema, &requests)
    }
}

type Requests = BTreeSet<(String, String)>;

type Manifest = (String, Vec<u8>);

fn manifest(input: Manifest, api: u32, requests: &mut Requests, errors: &mut Vec<String>) {
    let (source, data) = input;
    const ANDROID: &str = "http://schemas.android.com/apk/res/android";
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
    let label = |node: roxmltree::Node| {
        let tag = node.tag_name();
        let name = node.attribute((ANDROID, "name")).unwrap_or("");
        format!("{tag:?} {name}").trim_end().to_owned()
    };
    for node in root.children().filter(roxmltree::Node::is_element) {
        let tag = node.tag_name();
        let attrs = node.attributes().len();
        let empty = node.first_element_child().is_none();
        let name = node.attribute((ANDROID, "name"));
        match (tag.namespace(), tag.name(), name) {
            (None, "uses-permission", Some(name)) if empty && attrs == 1 => {
                let valid = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.');
                if name.len() > 1
                    && matches!(name.as_bytes()[0], b'a'..=b'z'|b'A'..=b'Z'|b'_')
                    && name.bytes().all(valid)
                {
                    requests.insert((name.into(), source.clone()));
                } else {
                    refuse("invalid uses-permission name. Use a literal permission name.");
                }
            }
            (None, "uses-sdk", _) => {
                let min = node.attribute((ANDROID, "minSdkVersion"));
                if !empty || attrs != usize::from(min.is_some()) {
                    refuse("unsupported uses-sdk declaration. Keep only android:minSdkVersion.");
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
            _ => {
                if tag == "application".into() {
                    for child in node.children().filter(roxmltree::Node::is_element) {
                        let child = label(child);
                        refuse(&format!("unsupported Android contribution application/{child}. Module manifests cannot add children to <application> (LLP 1172.008.003 D2–D3). Remove this element or use a library without it."));
                    }
                    if attrs == 0 {
                        continue;
                    }
                }
                refuse(&format!("unsupported Android contribution {}. Use a library without this manifest declaration.", label(node)));
            }
        }
    }
}

const STAGE: &str = r#"
from pathlib import Path
import hashlib, io, json, os, re, sys, zipfile
import xml.etree.ElementTree as ET

scratch = Path(sys.argv[1])
out = scratch.parent
manifests = []
refusals = []
pins = []

def refuse(source, problem, remedy):
    line = f'{source}: {problem}. {remedy}.'
    refusals.append(line if line.isprintable() else repr(line))

def resources(z, source, data, xml):
    entries = [e for e in z.infolist() if e.filename.startswith('res/') and not e.is_dir()]
    if not entries:
        return
    try:
        namespace = ET.fromstring(xml).get('package', '')
    except (ET.ParseError, ValueError, LookupError):
        return
    if not re.fullmatch(r'[a-zA-Z_][a-zA-Z0-9_]*(?:[.][a-zA-Z_][a-zA-Z0-9_]*)+',namespace):
        refuse(source + '!/AndroidManifest.xml', 'expected an Android library package', 'Set a qualified package name')
    digest = hashlib.sha256(data).hexdigest()
    pins.append(dict(key=namespace, digest=digest, via=source))
    base = out / '.resources' / digest
    extract = not base.exists() and not refusals
    for e in entries:
        name = e.filename
        if not re.fullmatch(r'res/(?:values|anim|animator|color|drawable|font|interpolator|layout|menu|mipmap|navigation|raw|transition|xml)(?:-[a-zA-Z0-9_+-]+)?/[a-zA-Z0-9_+-]+(?:[.]9)?[.](?:xml|png|jpg|jpeg|webp|gif|ttf|otf|json|txt|ogg|wav|mp3)', name):
            refuse(source + '!/' + name, 'unsupported Android resource path', 'Use a library with supported resource paths')
            continue
        if not extract:
            continue
        target = base / name
        target.parent.mkdir(parents=True, exist_ok=True)
        with target.open('xb') as f:
            f.write(z.read(e))

def stage(source, data, product=False, nested=False):
    if source == 'AndroidManifest.xml':
        return manifests.append((source, list(data)))
    if not nested and Path(source).suffix not in ('.jar', '.aar'):
        return refuse(source, 'unsupported Android runtime artifact', 'Supply a JAR or AAR')
    try:
        archive = zipfile.ZipFile(io.BytesIO(data))
    except (zipfile.BadZipFile, ValueError) as error:
        return refuse(source, str(error), 'Supply a valid JAR or AAR')
    with archive as z:
        names = z.namelist()
        if source.endswith('.jar'):
            if not any(n.endswith('.class') for n in names):
                if product and all(n.startswith('META-INF/') for n in names):
                    return
                return refuse(source, 'expected a compiled Android library', 'Supply a JAR with compiled classes')
            target = out / (hashlib.sha256(data).hexdigest()+'.jar')
            if not target.exists():
                target.write_bytes(data)
            return
        if len(names) != len(set(names)) or 'AndroidManifest.xml' not in names:
            refuse(source, 'expected unique Android library entries and manifest', 'Supply a valid AAR with AndroidManifest.xml')
        else:
            xml = z.read('AndroidManifest.xml')
            manifests.append((source + '!/AndroidManifest.xml', list(xml)))
            resources(z, source, data, xml)
        for entry in z.infolist():
            n = entry.filename
            if entry.is_dir() or n.startswith(('META-INF/', 'res/')) or not entry.file_size:
                continue
            if n in ('AndroidManifest.xml', 'R.txt', 'public.txt', 'lint.jar', 'annotations.zip'):
                continue
            member = source + '!/' + n
            if n == 'classes.jar' or n.startswith('libs/') and n.endswith('.jar'):
                stage(member, z.read(entry), nested=True)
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
        pins.append(dict(key=dep['module'], version=dep['version'], digest=digest, via=dep['via']))
        if dep['module'] == 'org.jetbrains.kotlin:kotlin-stdlib':
            runtime = os.environ.get('KOTLIN_STDLIB')
            if not runtime or Path(runtime).read_bytes() != data:
                raise ValueError(dep['via'] + ' conflicts with the app Kotlin runtime. Use compileOnly.')
        else:
            stage(path.name, data)
    product = Path(graph['product'])
    stage(product.name, product.read_bytes(), True)

for path in map(Path, sys.argv[2:]):
    stage(path.name, path.read_bytes())
if (scratch/'graph.json').is_file():
    locked(json.loads((scratch/'graph.json').read_text()))
print(json.dumps(dict(manifests=manifests, refusals=refusals, pins=pins)))
"#;

#[cfg(test)]
mod tests;
