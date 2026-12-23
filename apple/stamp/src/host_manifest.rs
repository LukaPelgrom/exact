//! Capability-described prebuilt host manifest (`apple/manifest.json`) and
//! fail-closed ABI, commit, and executable-digest verification (`LLP 1242` D2–D3).

use crate::fs_confined::{manifest_entry, read_no_follow};
use crate::manifest_impact::CORE_ADMISSION_DIGEST;
use crate::{SdkTarget, StampError};
use exact_core_plan::StyleColumn;
use exact_module_schema::closure::{ArtifactKind, ArtifactSurfaceSet};
use exact_toolchain_api::macho::{self, MachoPolicy};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

pub const HOST_MANIFEST_SCHEMA_VERSION: u32 = 1;
pub const HOST_MANIFEST_REL_PATH: &str = "apple/manifest.json";

macro_rules! check {
    ($condition:expr, $code:literal, $($message:tt)+) => {
        if !($condition) {
            return Err(StampError::new($code, format!($($message)+)));
        }
    };
}

/// Format-7 plan ABI contract declared by a prebuilt host pack (`LLP 1242` D2, `LLP 1248` D4).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanFormatContract {
    pub format_version: u32,
    pub core_digest: String,
    pub admitted_tables_mask: String,
    pub optional_table_digests: BTreeMap<String, String>,
}

impl PlanFormatContract {
    pub fn current() -> Self {
        Self::for_admitted_mask(exact_plan::table_id::ALL_MASK)
    }

    pub fn for_admitted_mask(admitted: u128) -> Self {
        let mut optional_table_digests = BTreeMap::new();
        let opt = admitted & exact_plan::table_id::OPTIONAL_MASK;
        for tid in 0..exact_plan::table_id::COUNT {
            if (opt & (1u128 << tid)) != 0 {
                optional_table_digests.insert(
                    exact_plan::table_id::name(tid as u8).to_string(),
                    format!("{:016x}", exact_plan::table_id::table_digest(tid as u8)),
                );
            }
        }
        Self {
            format_version: exact_plan::FORMAT_VERSION,
            core_digest: format!("{:016x}", exact_plan::FORMAT_DIGEST),
            admitted_tables_mask: format!("{admitted:032x}"),
            optional_table_digests,
        }
    }

    /// Check that this host contract admits every table required by `plan`.
    pub fn admits_plan(&self, plan: &exact_plan::Plan) -> Result<(), StampError> {
        let expected_core = format!("{:016x}", exact_plan::FORMAT_DIGEST);
        check!(
            self.format_version == exact_plan::FORMAT_VERSION && self.core_digest == expected_core,
            "stamp.abi-mismatch",
            "plan_format_contract v{} core {} != v{} core {expected_core}",
            self.format_version,
            self.core_digest,
            exact_plan::FORMAT_VERSION
        );
        let admitted = u128::from_str_radix(&self.admitted_tables_mask, 16).map_err(|_| {
            StampError::new(
                "stamp.abi-mismatch",
                format!(
                    "invalid admitted_tables_mask {:?}",
                    self.admitted_tables_mask
                ),
            )
        })?;
        let missing = plan.populated_tables_mask() & !admitted;
        if missing != 0 {
            let tid = missing.trailing_zeros() as u8;
            return Err(StampError::new(
                "stamp.abi-mismatch",
                format!(
                    "host does not admit required Format-7 table `{}` (id {tid})",
                    exact_plan::table_id::name(tid)
                ),
            ));
        }
        for (name, digest) in plan.optional_table_digests() {
            let want = format!("{digest:016x}");
            check!(
                self.optional_table_digests.get(name).map(String::as_str) == Some(want.as_str()),
                "stamp.abi-mismatch",
                "host optional table `{name}` digest disagrees with plan ({want})"
            );
        }
        Ok(())
    }
}

pub fn current_kernel_schema_digest() -> String {
    format!("{:016x}", exact_schema::SCHEMA_DIGEST)
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

pub fn empty_surface_set(artifact_id: &str) -> ArtifactSurfaceSet {
    ArtifactSurfaceSet {
        artifact_kind: ArtifactKind::MainExecutable,
        artifact_id: artifact_id.into(),
        entries: BTreeSet::new(),
        surface_digest: sha256_hex(b"[]"),
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SdkMetadata {
    pub name: String,
    pub build: String,
    pub platform_name: String,
    pub platform_version: String,
    pub minimum_os_version: String,
    pub xcode: String,
    pub xcode_build: String,
}

impl SdkMetadata {
    pub fn default_for(sdk: SdkTarget) -> Self {
        let (name, platform_name) = match sdk {
            SdkTarget::Device => ("iphoneos18.0", "iphoneos"),
            SdkTarget::Simulator => ("iphonesimulator18.0", "iphonesimulator"),
        };
        Self {
            name: name.into(),
            build: "22A3362".into(),
            platform_name: platform_name.into(),
            platform_version: "18.0".into(),
            minimum_os_version: "17.0".into(),
            xcode: "1600".into(),
            xcode_build: "16A242d".into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RequiredPrivacyApi {
    pub category: String,
    pub reasons: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostTemplate {
    pub id: String,
    pub flavor: String,
    pub engine: String,
    pub style_column: String,
    pub bundle_dir: String,
    pub executable_name: String,
    pub executable_sha256: String,
    pub host_bytes: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub core_admission_digest: Option<String>,
    /// The template applies the loaded plan's scroll policy against its mounted controller.
    #[serde(default)]
    pub scroll_policy: bool,
    #[serde(default)]
    pub view_margins: bool,
    #[serde(default)]
    pub system_bars: bool,
    #[serde(default)]
    pub gesture_bridge: bool,
    #[serde(default)]
    pub svg_vectors: bool,
    #[serde(default)]
    pub images: bool,
    #[serde(default)]
    pub custom_fonts: bool,
    pub surface_set: ArtifactSurfaceSet,
    #[serde(default)]
    pub required_privacy_apis: Vec<RequiredPrivacyApi>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ledger_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub symbols_id: Option<String>,
}

impl HostTemplate {
    pub fn parse_style_column(&self) -> Result<StyleColumn, StampError> {
        parse_style_column(&self.style_column)
    }

    pub fn supports_surface(&self, package_id: &str, symbol_name: &str) -> bool {
        self.surface_set
            .entries
            .iter()
            .any(|e| e.package_id == package_id && e.symbol_name == symbol_name)
    }

    pub fn has_ibex_runtime(&self) -> bool {
        self.surface_set
            .entries
            .iter()
            .any(|e| e.package_id == "runtime/ibex3")
    }

    pub(crate) fn has_image_reader(&self) -> bool {
        self.images || self.engine == "interim" || self.supports_surface("exact/images", "image")
    }

    pub(crate) fn has_font_reader(&self) -> bool {
        self.custom_fonts
            || self.engine == "interim"
            || self.supports_surface("exact/fonts", "fonts")
    }

    pub(crate) fn has_vector_reader(&self) -> bool {
        self.svg_vectors
            || self.engine == "interim"
            || self.supports_surface("exact/vectors", "svg")
    }
}

pub fn parse_style_column(raw: &str) -> Result<StyleColumn, StampError> {
    match raw.to_ascii_lowercase().as_str() {
        "web" => Ok(StyleColumn::Web),
        "ios" => Ok(StyleColumn::Ios),
        "mac" => Ok(StyleColumn::Mac),
        "neutral" => Ok(StyleColumn::Neutral),
        "material" => Ok(StyleColumn::Material),
        "terminal" => Ok(StyleColumn::Terminal),
        other => Err(StampError::new(
            "stamp.invalid-style-column",
            format!("unknown host style_column {other:?}"),
        )),
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostPackManifest {
    pub schema_version: u32,
    pub commit: String,
    pub target: String,
    pub plan_format_version: u32,
    pub plan_format_contract: PlanFormatContract,
    pub kernel_schema_digest: String,
    pub sdk: SdkMetadata,
    pub hosts: Vec<HostTemplate>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostPartPin {
    pub part: String,
    pub sha256: String,
    pub archive_bytes: u64,
}

#[derive(Clone, Debug)]
pub struct VerifiedHost {
    pub manifest: HostPackManifest,
    pub template: HostTemplate,
    pub bundle_dir: PathBuf,
    pub executable_path: PathBuf,
    pub(crate) stamped_executable: String,
    pub(crate) executable: Vec<u8>,
    pub ledger: BTreeMap<String, u64>,
    pub unpinned_host_pack: bool,
}

impl VerifiedHost {
    /// Planning checks the same resources without writing a bundle.
    pub fn stage_resources(&self, to: Option<&Path>) -> Result<(), StampError> {
        crate::fs_confined::copy_dir_confined(&self.bundle_dir, to, Some(self))
    }

    pub(crate) fn device(&self) -> bool {
        self.manifest.target == SdkTarget::Device.artifact_target()
    }
}

impl HostPackManifest {
    pub fn load_metadata_only(path: &Path) -> Result<Self, StampError> {
        let bytes = read_no_follow(path)?;
        let manifest: Self = serde_json::from_slice(&bytes).map_err(|e| {
            StampError::new(
                "stamp.manifest-invalid",
                format!("invalid `{}`: {e}", path.display()),
            )
        })?;
        manifest.validate_schema_and_abi()?;
        Ok(manifest)
    }

    pub fn validate_schema_and_abi(&self) -> Result<(), StampError> {
        check!(
            self.schema_version == HOST_MANIFEST_SCHEMA_VERSION,
            "stamp.manifest-version",
            "unsupported schema_version {} (expected {HOST_MANIFEST_SCHEMA_VERSION})",
            self.schema_version
        );
        check!(
            self.plan_format_version == exact_plan::FORMAT_VERSION,
            "stamp.abi-mismatch",
            "plan_format_version {} != {}",
            self.plan_format_version,
            exact_plan::FORMAT_VERSION
        );
        let expected_contract = PlanFormatContract::current();
        check!(
            self.plan_format_contract == expected_contract,
            "stamp.abi-mismatch",
            "plan_format_contract {:?} != {expected_contract:?}",
            self.plan_format_contract
        );
        let expected_kernel = current_kernel_schema_digest();
        check!(
            self.kernel_schema_digest == expected_kernel,
            "stamp.abi-mismatch",
            "kernel_schema_digest {} != {expected_kernel}",
            self.kernel_schema_digest
        );
        check!(
            !self.hosts.is_empty(),
            "stamp.manifest-invalid",
            "host manifest declares no templates"
        );
        for host in &self.hosts {
            check!(
                host.flavor == "development",
                "stamp.invalid-host-flavor",
                "host `{}` flavor {:?} is not development",
                host.id,
                host.flavor
            );
            host.parse_style_column()?;
            if host.engine == "core" {
                check!(
                    host.core_admission_digest.as_deref() == Some(CORE_ADMISSION_DIGEST),
                    "stamp.abi-mismatch",
                    "host `{}` requires core admission digest {CORE_ADMISSION_DIGEST}",
                    host.id
                );
            }
        }
        Ok(())
    }

    pub fn select_template(&self, sdk: SdkTarget) -> Result<&HostTemplate, StampError> {
        let want = sdk.artifact_target();
        check!(
            self.target == want,
            "stamp.target-mismatch",
            "host pack target `{}` != requested `{want}`",
            self.target
        );
        let preferred = match sdk {
            SdkTarget::Device => "dev-device",
            SdkTarget::Simulator => "dev-sim",
        };
        self.hosts
            .iter()
            .find(|h| h.id == preferred)
            .or_else(|| self.hosts.first())
            .ok_or_else(|| StampError::new("stamp.manifest-invalid", "no host template found"))
    }

    pub fn load_and_verify(
        host_pack_dir: &Path,
        expected_commit: Option<&str>,
        allow_unpinned_host_pack: bool,
        sdk: SdkTarget,
    ) -> Result<VerifiedHost, StampError> {
        let path = manifest_entry(host_pack_dir, HOST_MANIFEST_REL_PATH)?;
        let mut manifest = Self::load_metadata_only(&path)?;
        let core = expected_commit.unwrap_or(&manifest.commit);
        let unpinned_host_pack = manifest.commit != core;
        check!(
            !unpinned_host_pack || allow_unpinned_host_pack,
            "stamp.commit-mismatch",
            "host pack commit `{}` != core `{core}`. Pass --allow-unpinned-host-pack to override.",
            manifest.commit
        );
        let (template, bundle_dir, executable_path, executable) = loop {
            let template = manifest.select_template(sdk)?.clone();
            check!(
                macho::names_file(Path::new(&template.executable_name)),
                "stamp.invalid-path",
                "Expected an executable file name, got {:?}",
                template.executable_name
            );
            let bundle_dir = manifest_entry(host_pack_dir, &template.bundle_dir)?;
            let executable_path = manifest_entry(&bundle_dir, &template.executable_name)?;
            let executable = read_no_follow(&executable_path)?;
            let actual_sha = sha256_hex(&executable);
            check!(
                actual_sha == template.executable_sha256,
                "stamp.executable-digest-mismatch",
                "host executable sha256 {actual_sha} != manifest {}",
                template.executable_sha256
            );
            if macho::visit_slices(
                &executable,
                |_| (),
                |cpu, bytes| {
                    macho::verify_slice(cpu, bytes, &template.executable_name, MachoPolicy::Stamp)
                        .map_err(|_| ())
                },
            )
            .is_ok()
            {
                break (template, bundle_dir, executable_path, executable);
            }
            manifest.hosts.retain(|h| h.id != template.id);
            check!(
                !manifest.hosts.is_empty(),
                "stamp.invalid-template",
                "No eligible {} template. Supply an unsigned arm64 or universal host without embedded entitlements or link the app from source.",
                sdk.as_str()
            );
        };
        let inside = executable_path.strip_prefix(&bundle_dir).unwrap();
        let stamped_executable = macho::ios_executable_path(inside, &template.executable_name)
            .map_err(|e| StampError::new("stamp.invalid-path", e.to_string()))?;
        let ledger = match &template.ledger_path {
            Some(rel) => {
                let p = manifest_entry(host_pack_dir, rel)?;
                serde_json::from_slice(&read_no_follow(&p)?).map_err(|e| {
                    StampError::new("stamp.ledger-invalid", format!("invalid ledger: {e}"))
                })?
            }
            None => BTreeMap::new(),
        };
        Ok(VerifiedHost {
            manifest,
            template,
            bundle_dir,
            executable_path,
            stamped_executable,
            executable,
            ledger,
            unpinned_host_pack,
        })
    }

    pub fn default_for(sdk: SdkTarget) -> Self {
        let (id, engine, admission) = match sdk {
            SdkTarget::Device => (
                "dev-device",
                "core",
                Some(CORE_ADMISSION_DIGEST.to_string()),
            ),
            SdkTarget::Simulator => ("dev-sim", "interim", None),
        };
        Self {
            schema_version: HOST_MANIFEST_SCHEMA_VERSION,
            commit: "0".repeat(40),
            target: sdk.artifact_target().into(),
            plan_format_version: exact_plan::FORMAT_VERSION,
            plan_format_contract: PlanFormatContract::current(),
            kernel_schema_digest: current_kernel_schema_digest(),
            sdk: SdkMetadata::default_for(sdk),
            hosts: vec![HostTemplate {
                id: id.into(),
                flavor: "development".into(),
                engine: engine.into(),
                style_column: "web".into(),
                bundle_dir: format!("apple/{id}/Hello.app"),
                executable_name: "Hello".into(),
                executable_sha256: "0".repeat(64),
                host_bytes: 0,
                core_admission_digest: admission,
                scroll_policy: true,
                view_margins: true,
                system_bars: true,
                gesture_bridge: true,
                svg_vectors: true,
                images: true,
                custom_fonts: true,
                surface_set: empty_surface_set(id),
                required_privacy_apis: Vec::new(),
                ledger_path: None,
                symbols_id: None,
            }],
        }
    }
}
