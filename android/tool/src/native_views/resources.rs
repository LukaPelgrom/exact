//! AAPT2 resolves Android library resource names and emits the IDs consumed by the final APK.
use crate::{verify, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::process::Command;

#[derive(Default)]
pub(super) struct Resources(pub(super) BTreeMap<String, super::libraries::Pin>);

impl Resources {
    pub(super) fn link(&self, dir: &Path, release: &[u8]) -> Result<Option<Vec<u8>>> {
        if self.0.is_empty() {
            return Ok(None);
        }
        let origins = self.0.values().map(|a| a.via.as_str());
        let names = origins.collect::<Vec<_>>().join(", ");
        self.build(dir, release)
            .map(Some)
            .map_err(|e| format!("Android resources in {names}: {e}"))
    }

    fn build(&self, dir: &Path, release: &[u8]) -> Result<Vec<u8>> {
        let aapt2 = std::env::var_os("EXACT_AAPT2")
            .ok_or("expected the SDK aapt2 from the Android builder")?;
        let android = std::env::var_os("EXACT_ANDROID_JAR").ok_or("missing android.jar")?;
        let package =
            std::env::var("EXACT_ANDROID_PACKAGE").map_err(|_| "missing Android package")?;
        if !package
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_'))
        {
            return Err("invalid Android package".into());
        }
        let tmp = dir.join(".resources");
        let resources = tmp.join("res");
        for (idx, archive) in self.0.values().enumerate() {
            let input = tmp.join(&archive.digest).join("res");
            for kind in fs::read_dir(&input).map_err(io)? {
                let kind = kind.map_err(io)?.file_name();
                let folder = resources.join(&kind);
                fs::create_dir_all(&folder).map_err(io)?;
                for file in fs::read_dir(input.join(&kind)).map_err(io)? {
                    let file = file.map_err(io)?;
                    // Values files contribute symbols, while every other resource uses its filename.
                    let target = if kind.to_string_lossy().starts_with("values") {
                        folder.join(format!("aar_{idx}_{}", file.file_name().to_string_lossy()))
                    } else {
                        folder.join(file.file_name())
                    };
                    if target.exists() {
                        bail!("duplicate resource {}", target.display());
                    }
                    fs::rename(file.path(), target).map_err(io)?;
                }
            }
        }
        let archive = dir.join("resources.zip");
        run(Command::new(&aapt2)
            .args(["compile", "--dir"])
            .arg(&resources)
            .arg("-o")
            .arg(&archive))?;
        let xml = tmp.join("AndroidManifest.xml");
        let manifest = fs::read_to_string(dir.join("AndroidManifest.xml")).map_err(io)?;
        fs::write(&xml, manifest.replace("EXACT_PACKAGE", &package)).map_err(io)?;
        let preview = tmp.join("preview.apk");
        let java = tmp.join("java");
        let packages = self.0.keys().cloned().collect::<Vec<_>>().join(":");
        let mut link = Command::new(aapt2);
        link.args(["link", "-I"])
            .arg(android)
            .arg("--manifest")
            .arg(xml)
            .arg("--java")
            .arg(&java)
            .arg("--extra-packages")
            .arg(packages)
            .arg("--emit-ids")
            .arg(dir.join("resource-ids.txt"))
            .arg("-o")
            .arg(&preview)
            .arg(archive);
        for ext in [".json", ".ttf", ".otf"] {
            link.args(["-0", ext]);
        }
        run(&mut link)?;
        let classes = tmp.join("classes");
        fs::create_dir(&classes).map_err(io)?;
        let mut compiler = Command::new("javac");
        compiler.args(["--release", "8", "-d"]).arg(&classes);
        for package in self.0.keys() {
            compiler.arg(java.join(package.replace('.', "/")).join("R.java"));
        }
        run(&mut compiler)?;
        run(Command::new("jar")
            .arg("cf")
            .arg(dir.join("resources.jar"))
            .arg("-C")
            .arg(classes)
            .arg("."))?;
        let receipt = Receipt::preview(&fs::read(preview).map_err(io)?, release)?;
        let bytes = serde_json::to_vec(&receipt).map_err(|e| e.to_string())?;
        fs::write(dir.join("ExactResources.json"), &bytes).map_err(io)?;
        fs::remove_dir_all(tmp).map_err(io)?;
        Ok(bytes)
    }
}

fn io(e: std::io::Error) -> String {
    e.to_string()
}

fn run(cmd: &mut Command) -> Result<()> {
    super::output(cmd, &format!("{:?}", cmd.get_program())).map(drop)
}

fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

#[derive(Deserialize, Serialize, PartialEq, Eq, Default)]
#[serde(deny_unknown_fields)]
pub(crate) struct Receipt {
    modules: String,
    files: BTreeMap<String, String>,
}

impl Receipt {
    fn preview(bytes: &[u8], release: &[u8]) -> Result<Self> {
        let invalid = "invalid compiled Android resources";
        let dir = verify::directory_in_range(bytes, 2, 512).ok_or(invalid)?;
        let mut receipt = Self {
            modules: digest(release),
            ..Self::default()
        };
        // The compiler preview reads the declared entries only.
        for item in dir.entries(bytes, None, invalid).take(dir.count) {
            let item = item?;
            if item.name != "AndroidManifest.xml" {
                receipt.record(&item)?;
            }
        }
        Ok(receipt)
    }

    pub(crate) fn record(&mut self, item: &verify::Entry<'_>) -> Result<()> {
        const EXTENSIONS: &[&str] = &[
            "png", "jpg", "jpeg", "webp", "gif", "xml", "ttf", "otf", "json", "txt", "ogg", "wav",
            "mp3",
        ];
        if item.name != "resources.arsc"
            && !item.name.strip_prefix("res/").is_some_and(|rest| {
                let Some((folder, file)) = rest.split_once('/') else {
                    return false;
                };
                let raw =
                    folder == "raw" || folder.strip_prefix("raw-").is_some_and(|q| !q.is_empty());
                !folder.is_empty()
                    && !file.is_empty()
                    && !file.starts_with('.')
                    && folder
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'+'))
                    && file
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_'))
                    && match file.rsplit_once('.') {
                        None => raw,
                        Some((stem, "binarypb")) => raw && !stem.contains('.'),
                        Some((_, ext)) => EXTENSIONS.contains(&ext),
                    }
            })
        {
            bail!("unsupported Android APK resource {}", item.name);
        }
        let value = format!(
            "{}:{}:{}",
            item.method,
            item.uncompressed_len,
            digest(item.data)
        );
        self.files.insert(item.name.to_string(), value);
        Ok(())
    }

    pub(crate) fn verify(mut self, manifest: Option<&[u8]>, modules: Option<&[u8]>) -> Result<()> {
        let Some(bytes) = manifest else {
            if self.files.len() > 1 {
                return Err("Android library resources require ExactResources.json".into());
            }
            return Ok(());
        };
        self.modules = digest(modules.ok_or("resource inventory without Android providers")?);
        let expected: Self =
            serde_json::from_slice(bytes).map_err(|e| format!("ExactResources.json: {e}"))?;
        if self != expected {
            return Err("compiled Android resources disagree with ExactResources.json".into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
