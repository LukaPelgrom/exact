//! Project only the app approvals used by a selected Apple provider.
use super::*;

const NOTIFICATIONS: &str = "@exact/notifications";
const SCHEDULE: &str = "scheduleLocal";
const SUBSCRIBE: &str = "subscribePush";
const UNSUBSCRIBE: &str = "unsubscribePush";

/// A scoped name after `local/` is reserved for a linked Swift provider.
/// It cannot collide with an app-owned slug. Keep the declaration identity
/// for target checks and exclude the provider from app source discovery.
pub fn provider_interface(id: &str) -> &str {
    match id.strip_prefix("local/") {
        Some(name @ (media::PACKAGE_ID | NOTIFICATIONS | MAPS)) => name,
        _ => id,
    }
}

pub fn bind_apple_calls(file: &mut contract_syntax::File, ios: bool) {
    for m in &mut file.modules {
        let Some((slice, _)) = m
            .request
            .strip_prefix("schema:")
            .and_then(|s| s.split_once(':'))
        else {
            continue;
        };
        let linked = match (m.package.as_str(), slice, m.declared.as_str()) {
            (media::PACKAGE_ID, media::AUDIO, media::START | media::STOP) => ios,
            (NOTIFICATIONS, "local", SCHEDULE) => true,
            (NOTIFICATIONS, "push", SUBSCRIBE | UNSUBSCRIBE) => ios,
            _ => false,
        };
        if linked {
            m.package.insert_str(0, "local/");
        }
    }
}

#[derive(Default, serde::Serialize)]
pub struct AppleAccess {
    pub names: Vec<String>,
    pub purposes: BTreeMap<String, String>,
    pub schemes: BTreeSet<String>,
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub background_modes: BTreeSet<String>,
}

#[derive(Debug)]
pub struct AppleAccessError {
    pub message: String,
    pub missing_purpose: Option<&'static str>,
}

impl From<String> for AppleAccessError {
    fn from(message: String) -> Self {
        Self {
            message,
            missing_purpose: None,
        }
    }
}

const RECORDING: &str = "geolocation.background-updates";
const PURPOSE: &str = "NSLocationWhenInUseUsageDescription";

pub(super) fn check_recording(grants: &[GrantSpec], target: Target) -> Result<(), String> {
    let requires = |key| {
        grants
            .iter()
            .any(|grant| matches!(grant, GrantSpec::Capability { name } if name == key))
    };
    if !requires(RECORDING) {
        return Ok(());
    }
    if target != Target::Ios {
        return Err(format!(
            "{RECORDING} is iOS only. Select a foreground provider on {}.",
            target.as_str()
        ));
    }
    if !requires("geolocation") {
        return Err(format!(
            "Declare requires geolocation alongside requires {RECORDING} in module.contract."
        ));
    }
    Ok(())
}

fn location_keys(manifest: &Value) -> Result<(), String> {
    fn refuse(field: &str) -> String {
        format!(
            "Remove {field}. iOS local modules use When In Use authorization. \
             For foreground use, remove allowsBackgroundLocationUpdates = true from Swift too, \
             or iOS terminates the app. To keep recording after lock, declare requires geolocation \
             and requires {RECORDING} in module.contract, approve both in app.json grants and \
             explain locked-screen recording in apple.permissions.{PURPOSE}. \
             Leave location out of host.ios.backgroundModes. The builder adds it automatically."
        )
    }
    for key in [
        "NSLocationAlwaysAndWhenInUseUsageDescription",
        "NSLocationAlwaysUsageDescription",
    ] {
        if manifest["apple"]["permissions"].get(key).is_some() {
            return Err(refuse(&format!("apple.permissions.{key}")));
        }
    }
    if manifest["host"]["ios"]["backgroundModes"]
        .as_array()
        .is_some_and(|modes| modes.iter().any(|mode| mode == "location"))
    {
        return Err(refuse("location from host.ios.backgroundModes"));
    }
    Ok(())
}

/// App approvals cover the union of selected providers, including an empty selection.
pub fn check_ios_location(manifest: &Value, recording: bool) -> Result<(), String> {
    location_keys(manifest)?;
    if !recording
        && manifest["grants"]
            .as_array()
            .is_some_and(|items| items.iter().any(|v| v == RECORDING))
    {
        return Err(format!("Remove {RECORDING} from app.json grants or select a provider that requires it alongside geolocation."));
    }
    Ok(())
}

pub fn apple_access(
    app: &Path,
    id: &str,
    target: Target,
    required: &[GrantSpec],
) -> Result<AppleAccess, AppleAccessError> {
    let mut result = AppleAccess::default();
    if required.is_empty() {
        return Ok(result);
    }
    let manifest = release::read_manifest(app)?;
    let permissions = &manifest["apple"]["permissions"];
    for grant in required {
        if let (Target::Ios, GrantSpec::Capability { name }) = (target, grant) {
            if matches!(name.as_str(), "fs.read" | "fs.write") {
                if !permits_temporary_files(&manifest, name) {
                    return Err(format!("{id} requires {name} app:/tmp in app.json grants").into());
                }
                result.names.push(name.clone());
                continue;
            }
        }
        let name = approved_capability(&manifest, id, grant)?;
        result.names.push(name.clone());
        let key = match name.as_str() {
            "auth.redirect" => {
                let settings = &manifest["host"][target.as_str()];
                let field = format!("host.{}.urlSchemes", target.as_str());
                if target == Target::Macos && settings.get("urlSchemes").is_none() {
                    // Older Mac apps register callback schemes as protocol handlers.
                    result.schemes.extend(protocol_routes(app)?.into_keys());
                } else if let Some(items) = settings["urlSchemes"].as_array() {
                    for value in items {
                        let scheme = value.as_str().unwrap_or_default().to_ascii_lowercase();
                        if !valid_scheme(&scheme) || matches!(scheme.as_str(), "http" | "https") {
                            return Err(format!("{id} needs a custom callback scheme in app.json {field} for {name}").into());
                        }
                        result.schemes.insert(scheme);
                    }
                }
                if result.schemes.is_empty() {
                    return Err(format!(
                        "{id} needs an app callback scheme in app.json {field} for {name}"
                    )
                    .into());
                }
                continue;
            }
            "media.camera" => "NSCameraUsageDescription",
            "contacts.read" => "NSContactsUsageDescription",
            "reminders.write" => "NSRemindersFullAccessUsageDescription",
            "speech.recognize" => "NSSpeechRecognitionUsageDescription",
            "photos.library" => "NSPhotoLibraryUsageDescription",
            "media.microphone" => "NSMicrophoneUsageDescription",
            "device.health-read" if target == Target::Ios => "NSHealthShareUsageDescription",
            "device.health-write" if target == Target::Ios => "NSHealthUpdateUsageDescription",
            "device.photos-add" if target == Target::Ios => "NSPhotoLibraryAddUsageDescription",
            "geolocation" if target == Target::Ios => {
                location_keys(&manifest)?;
                PURPOSE
            }
            RECORDING => {
                check_recording(required, target)?;
                result.background_modes.insert("location".into());
                continue;
            }
            "geolocation-background"
            | "geolocation-always"
            | "geolocation.background"
            | "geolocation.always"
                if target == Target::Ios =>
            {
                return Err(format!("{id} cannot request {name} on iOS. Use geolocation for When In Use location only.").into());
            }
            _ => continue,
        };
        let purpose = permissions[key]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| AppleAccessError {
                message: format!(
                    "{id} requires a purpose for {name} in app.json apple.permissions.{key}"
                ),
                missing_purpose: Some(key),
            })?;
        result.purposes.insert(key.into(), purpose.into());
    }
    Ok(result)
}

pub struct AppleProvider {
    pub schema: ModuleSchema,
    pub access: AppleAccess,
    pub temporary_files: bool,
    pub directory: PathBuf,
    pub sources: Vec<PathBuf>,
}

/// Select sources and grants from the same slice. The tool supplies the
/// schemas because provider packages themselves depend on this crate.
pub fn apple_provider(
    app: &Path,
    target: Target,
    plan: &exact_plan::Plan,
    id: &str,
    root: &Path,
    (media_schema, notification_schema): (
        impl FnOnce() -> ModuleSchema,
        impl FnOnce() -> ModuleSchema,
    ),
) -> Result<AppleProvider, AppleAccessError> {
    let recording = target == Target::Ios && provider_interface(id) == media::PACKAGE_ID;
    let (schema, folder, sources) = if recording {
        let schema = linked_slice(
            plan,
            id,
            media_schema(),
            &[(media::AUDIO, &[media::START, media::STOP])],
            include_bytes!("../../../registry/declarations/media.json"),
        )?;
        let folder = root.join("modules/packages/media/swift");
        let sources = ["ExactMedia.swift", "RecordingProvider.swift"].map(|name| folder.join(name));
        (schema, folder, sources.into())
    } else if matches!(target, Target::Ios | Target::Macos)
        && provider_interface(id) == NOTIFICATIONS
    {
        let mut allowed: Vec<(&str, &[&str])> = vec![("local", &[SCHEDULE])];
        if target == Target::Ios {
            allowed.push(("push", &[SUBSCRIBE, UNSUBSCRIBE]));
        }
        let schema = linked_slice(
            plan,
            id,
            notification_schema(),
            &allowed,
            include_bytes!("../../../registry/declarations/notifications.json"),
        )?;
        let folder = root.join("modules/packages/notifications/swift");
        let mut sources = if schema.operations.iter().any(|op| op.name == SCHEDULE) {
            vec![
                folder.join("ExactNotifications.swift"),
                folder.join("NotificationProvider.swift"),
            ]
        } else {
            vec![folder.join("PushOnly.swift")]
        };
        if schema.operations.iter().any(|op| op.name == SUBSCRIBE) {
            sources.push(folder.join("PushProvider.swift"));
        }
        (schema, folder, sources)
    } else {
        let (schema, folder) = if id == MAPS_PROVIDER {
            use sha2::{Digest, Sha256};
            let digest = Sha256::digest(include_bytes!("../../../registry/declarations/maps.json"));
            let expected = format!("schema:core:{digest:x}");
            let mut views = plan.views.iter().filter(|v| plan.str(v.package) == id);
            if views
                .next()
                .is_none_or(|v| plan.str(v.extension) != expected)
                || views.next().is_some()
            {
                return Err(format!("Recompile {MAPS} with the installed camera schema").into());
            }
            let folder = root.join("modules/packages/maps");
            let source = fs::read(folder.join("swift/MapProvider.swift"));
            if source.as_deref().ok() != Some(maps::SWIFT) {
                return Err(format!(
                    "{MAPS} needs the matching MapProvider.swift. Reinstall the Apple toolchain with the MapKit provider."
                ).into());
            }
            (maps::schema(), folder)
        } else {
            (load(app, id, target)?, app.join("modules").join(slug(id)?))
        };
        let sources = schema.slices[0]
            .adapter_sources(target)
            .ok_or_else(|| format!("{id} needs Swift sources for {}", target.as_str()))?
            .iter()
            .map(|path| folder.join(path))
            .collect();
        (schema, folder, sources)
    };
    let grants: Vec<_> = schema
        .slices
        .iter()
        .flat_map(|s| s.grants.iter().cloned())
        .collect();
    let access = apple_access(app, &schema.package_id, target, &grants)?;
    let temporary_files = recording
        || (target == Target::Ios
            && access
                .names
                .iter()
                .any(|g| matches!(g.as_str(), "fs.read" | "fs.write")));
    Ok(AppleProvider {
        schema,
        access,
        temporary_files,
        directory: folder.join(target.as_str()),
        sources,
    })
}

/// Verify the declaration before generating a decoder. A stored plan can only
/// link operations from the selected slice of the installed package.
fn linked_slice(
    plan: &exact_plan::Plan,
    id: &str,
    mut schema: ModuleSchema,
    allowed: &[(&str, &[&str])],
    declaration: &[u8],
) -> Result<ModuleSchema, String> {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(declaration);
    let mut selected = BTreeSet::new();
    for row in plan.modules.iter().filter(|m| plan.str(m.package) == id) {
        let Some(&(slice, _)) = allowed
            .iter()
            .find(|(_, names)| names.contains(&plan.str(row.declared)))
        else {
            return Err(format!(
                "{id} has no provider for {}",
                plan.str(row.declared)
            ));
        };
        if !row.send || row.live || plan.str(row.request) != format!("schema:{slice}:{digest:x}") {
            return Err(format!("Recompile {id} with the installed {slice} schema"));
        }
        selected.insert(slice);
    }
    schema.slices.retain(|s| selected.contains(s.name.as_str()));
    schema.operations.retain(|op| {
        selected.contains(op.slice.as_str())
            && allowed
                .iter()
                .any(|(slice, names)| *slice == op.slice && names.contains(&op.name.as_str()))
    });
    if schema.slices.is_empty() {
        return Err(format!("No linked operations in {id}"));
    }
    schema.streams.clear();
    schema.views.clear();
    Ok(schema)
}
