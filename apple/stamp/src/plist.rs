//! Single `Info.plist`, grant-derived `entitlements.plist`, and `PrivacyInfo.xcprivacy`
//! generator shared by prebuilt development stamping and Apple release builds (`P11`, `LLP 1242` D3).

use crate::host_manifest::{RequiredPrivacyApi, SdkMetadata};
use crate::{SdkTarget, StampError};
use exact_plan::Plan;
use serde::Deserialize;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

const PLIST_HEADER: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
<plist version=\"1.0\">";

pub fn xml_escape(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            other => out.push(other),
        }
    }
    out
}

fn valid_labels(id: &str) -> bool {
    id.split('.').all(|label| {
        !label.is_empty()
            && label
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
    })
}

pub fn bundle_id_override(manifest: &contract::Manifest) -> Option<&str> {
    manifest.json["host"]["ios"]["bundleId"].as_str()
}

pub fn validate_bundle_id(id: &str) -> Result<(), StampError> {
    if id.contains('.') && valid_labels(id) {
        Ok(())
    } else {
        Err(StampError::new(
            "stamp.invalid-bundle-id",
            format!("invalid CFBundleIdentifier {id:?}; use reverse-DNS ASCII labels"),
        ))
    }
}

pub fn validate_apple_version(field: &str, raw: &str) -> Result<(), StampError> {
    let parts: Vec<&str> = raw.split('.').collect();
    let ok = (1..=3).contains(&parts.len())
        && parts
            .iter()
            .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()));
    if ok {
        Ok(())
    } else {
        Err(StampError::new(
            "stamp.invalid-version",
            format!("invalid {field} {raw:?}; expected 1 to 3 dot-separated numeric components"),
        ))
    }
}

/// Resolve the same deployment requirement for a stamped host and a per-app link.
pub fn minimum_os(
    manifest: &contract::Manifest,
    host_minimum: Option<&str>,
) -> Result<String, StampError> {
    let version = match manifest.json.pointer("/host/ios/minimumOS") {
        Some(value) => value.as_str().ok_or_else(|| {
            StampError::new(
                "stamp.invalid-version",
                "host.ios.minimumOS must be a string",
            )
        })?,
        None => host_minimum.unwrap_or("17.0"),
    };
    validate_apple_version("MinimumOSVersion", version)?;
    if let Some(floor) = host_minimum {
        if parse_ver(version) < parse_ver(floor) {
            return Err(StampError::new(
                "stamp.minimum-os-too-low",
                format!("host.ios.minimumOS {version:?} < host minimum {floor}"),
            ));
        }
    }
    Ok(version.to_owned())
}

pub fn sanitize_bundle_stem(name: &str) -> String {
    let stem: String = name
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
        .collect();
    if stem.is_empty() {
        "ExactApp".into()
    } else {
        stem
    }
}

const RESERVED_BUNDLE_ENTRIES: &[&str] = &[
    "Info.plist",
    "PrivacyInfo.xcprivacy",
    "PkgInfo",
    "_CodeSignature",
    "Assets.car",
    "Frameworks",
    "assets",
    "haptics",
    "hello.plan",
    "hello.sites",
    "hello.selections",
    "origin.plan",
    "vectors.bin",
    "font-stacks.json",
    "launch.exls",
    "fixtures.json",
    "canvas-drawers.json",
    "ExactModules.json",
    "app.ibc",
    "delivery.json",
    "delivery-assets.json",
    "embedded.mobileprovision",
    "PlugIns",
    "Watch",
    "AppClips",
    "SC_Info",
];

const RESERVED_SWIFT_MODULES: &[&str] = &[
    // Swift keywords rejected by `swiftc -module-name` or ambiguous in module qualification.
    "Any",
    "Self",
    "as",
    "associatedtype",
    "break",
    "case",
    "catch",
    "class",
    "continue",
    "default",
    "defer",
    "deinit",
    "do",
    "else",
    "enum",
    "extension",
    "fallthrough",
    "false",
    "fileprivate",
    "for",
    "func",
    "guard",
    "if",
    "import",
    "in",
    "init",
    "inout",
    "internal",
    "is",
    "let",
    "nil",
    "open",
    "operator",
    "precedencegroup",
    "private",
    "protocol",
    "public",
    "repeat",
    "rethrows",
    "return",
    "self",
    "static",
    "struct",
    "subscript",
    "super",
    "switch",
    "throw",
    "throws",
    "true",
    "try",
    "typealias",
    "var",
    "where",
    "while",
    // Apple, Swift, and Exact modules imported by the Apple host sources.
    "AVFoundation",
    "AVKit",
    "Accelerate",
    "Accessibility",
    "AppKit",
    "AuthenticationServices",
    "BackgroundTasks",
    "Builtin",
    "CoreFoundation",
    "CoreGraphics",
    "CoreHaptics",
    "CoreImage",
    "CoreMedia",
    "CoreText",
    "CryptoKit",
    "Darwin",
    "Dispatch",
    "ExactAppModules",
    "ExactBackgroundAdapter",
    "ExactClipboardAdapter",
    "ExactClipboardFFI",
    "ExactModules",
    "ExactRegistration",
    "ExactTransport",
    "ExactVectors",
    "Foundation",
    "GameController",
    "ImageIO",
    "LinkPresentation",
    "MapKit",
    "Metal",
    "MetalKit",
    "ObjectiveC",
    "QuartzCore",
    "SQLite3",
    "SafariServices",
    "Security",
    "Swift",
    "UIKit",
    "UniformTypeIdentifiers",
    "XCTest",
    "_Concurrency",
    "_StringProcessing",
    "_SwiftConcurrencyShims",
    "os",
];

fn apfs_fold(s: &str) -> String {
    if s.is_ascii() {
        return s.to_ascii_lowercase();
    }
    let nfd = icu_normalizer::DecomposingNormalizerBorrowed::new_nfd();
    let fold = icu_casemap::CaseMapper::new();
    nfd.normalize(&fold.fold_string(&nfd.normalize(s)))
        .into_owned()
}

/// Reject characters forbidden in XML 1.0 property lists (P13).
pub fn validate_plist_xml_string(key: &str, value: &str) -> Result<(), String> {
    for code in value.chars().map(u32::from) {
        let allowed = matches!(
            code,
            0x09 | 0x0A | 0x0D | 0x20..=0xD7FF | 0xE000..=0xFFFD | 0x10000..=0x10FFFF
        );
        if !allowed {
            return Err(format!(
                "manifest field `{key}` contains U+{code:04X}, which XML 1.0 forbids in Info.plist; remove non-XML control or noncharacter scalars from `{key}`"
            ));
        }
    }
    Ok(())
}

/// Derive Xcode's `PRODUCT_NAME` for `.app`, `CFBundleName`, and `CFBundleExecutable`.
/// Strips control characters and Apple path/colon separators, bounds filename length for
/// `.app.dSYM` on APFS, disambiguates reserved bundle-root entries using APFS-compatible
/// canonical case folding, and falls back to `"Hello"` when not a single normal component.
pub fn product_name(name: &str) -> String {
    use std::path::{Component, Path};
    let filtered: String = name
        .chars()
        .filter(|c| !c.is_control() && !matches!(c, '/' | '\\' | ':' | '$'))
        .collect();
    let trimmed = filtered
        .trim_start_matches(|c: char| c == '.' || c.is_whitespace())
        .trim_end();
    // Leave room for `" App"` (4 bytes) + `.app.dSYM` (9 bytes) within APFS's 255-byte limit.
    let cleaned = trimmed[..trimmed.floor_char_boundary(240)].trim_end();
    let mut components = Path::new(cleaned).components();
    let single_normal =
        matches!(components.next(), Some(Component::Normal(_))) && components.next().is_none();
    if !single_normal {
        return "Hello".into();
    }
    let folded_ext = Path::new(cleaned)
        .extension()
        .and_then(|ext| ext.to_str())
        .map(apfs_fold);
    let has_reserved_suffix = folded_ext
        .as_deref()
        .is_some_and(|ext| ["app", "framework", "appex", "dylib", "bundle"].contains(&ext));
    let folded_name = apfs_fold(cleaned);
    if has_reserved_suffix
        || RESERVED_BUNDLE_ENTRIES
            .iter()
            .any(|reserved| folded_name == apfs_fold(reserved))
    {
        return format!("{cleaned} App");
    }
    cleaned.to_owned()
}

/// Derive an NFC-normalized Unicode XID Swift module identifier from `PRODUCT_NAME` for
/// `swiftc -module-name` and `UISceneDelegateClassName`, replacing other scalars and invalid
/// leading characters in place with `_`, and disambiguating all-underscore names, Swift
/// keywords, and host-imported Swift modules.
pub fn product_module_name(product_name: &str) -> String {
    let normalized = icu_normalizer::ComposingNormalizer::new_nfc().normalize(product_name);
    let mut out = String::with_capacity(normalized.len());
    for (idx, c) in normalized.chars().enumerate() {
        let ok = if idx == 0 {
            c == '_' || unicode_ident::is_xid_start(c)
        } else {
            c == '_' || unicode_ident::is_xid_continue(c)
        };
        out.push(if ok { c } else { '_' });
    }
    if out.is_empty() || out.bytes().all(|b| b == b'_') {
        return "ExactApp".into();
    }
    if RESERVED_SWIFT_MODULES.contains(&out.as_str()) {
        out.push_str("App");
    }
    out
}

/// Return the manifest field path (`app.name` or top-level `name`) that supplied `manifest.name`.
pub fn manifest_name_key(manifest: &contract::Manifest) -> &'static str {
    if manifest.json["app"]["name"].is_string() {
        "app.name"
    } else {
        "name"
    }
}

/// Resolve the user-visible display name and its source manifest key (`short_name`,
/// then top-level `name`, then `app.name` / `manifest.name`), skipping blank strings.
pub fn manifest_display_entry(manifest: &contract::Manifest) -> (&'static str, &str) {
    for key in ["short_name", "name"] {
        if let Some(value) = manifest.json[key].as_str().filter(|s| !s.trim().is_empty()) {
            return (key, value);
        }
    }
    (manifest_name_key(manifest), &manifest.name)
}

/// Resolve the user-visible display name from a manifest (`short_name`, then `name`,
/// then `manifest.name`), skipping blank strings.
pub fn manifest_display_name(manifest: &contract::Manifest) -> &str {
    manifest_display_entry(manifest).1
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AlternativeName {
    pub name: String,
    pub pronunciation: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PlistOptions {
    pub bundle_id: String,
    pub display_name: Option<String>,
    pub alternative_names: Vec<AlternativeName>,
    pub bundle_name: String,
    pub executable_name: String,
    pub module_name: String,
    pub short_version: String,
    pub build_version: String,
    pub minimum_os: String,
    pub device_family: Vec<u8>,
    pub status_bar_hidden: bool,
    pub orientations: Vec<String>,
    pub user_interface_style: Option<String>,
    pub app_accent: Option<[u32; 2]>,
    pub category: Option<String>,
    pub query_schemes: Vec<String>,
    pub url_schemes: Vec<String>,
    pub protocol_routes: BTreeMap<String, String>,
    pub authentication_schemes: Vec<String>,
    pub allows_local_networking: bool,
    pub allows_arbitrary_loads: bool,
    pub local_network_usage: Option<String>,
    pub high_refresh: bool,
    pub game_mode: bool,
    pub multiple_scenes: bool,
    pub icon_files: Vec<String>,
    pub asset_icon: Option<String>,
    pub app_fonts: Vec<String>,
    pub background_modes: Vec<String>,
    pub background_task_identifiers: Vec<String>,
    pub sdk: Option<SdkMetadata>,
    pub usage_descriptions: BTreeMap<String, String>,
}

const PORTRAIT: &str = "UIInterfaceOrientationPortrait";
const UPSIDE_DOWN: &str = "UIInterfaceOrientationPortraitUpsideDown";
const LANDSCAPE_LEFT: &str = "UIInterfaceOrientationLandscapeLeft";
const LANDSCAPE_RIGHT: &str = "UIInterfaceOrientationLandscapeRight";
const ALL_ORIENTATIONS: [&str; 4] = [PORTRAIT, UPSIDE_DOWN, LANDSCAPE_LEFT, LANDSCAPE_RIGHT];

fn phone_orientations(word: Option<&str>) -> &'static [&'static str] {
    match word {
        Some("any") => &ALL_ORIENTATIONS,
        Some("natural" | "portrait-primary") => &[PORTRAIT],
        Some("portrait-secondary") => &[UPSIDE_DOWN],
        Some("portrait") => &[PORTRAIT, UPSIDE_DOWN],
        Some("landscape") => &[LANDSCAPE_LEFT, LANDSCAPE_RIGHT],
        Some("landscape-primary") => &[LANDSCAPE_RIGHT],
        Some("landscape-secondary") => &[LANDSCAPE_LEFT],
        _ => &[],
    }
}

fn entries(value: &Value) -> &[Value] {
    value.as_array().map(Vec::as_slice).unwrap_or_default()
}

pub(crate) fn strings(value: &Value) -> impl Iterator<Item = &str> {
    entries(value).iter().filter_map(Value::as_str)
}

fn invalid_manifest(message: impl Into<String>) -> StampError {
    StampError::new("stamp.invalid-manifest", message)
}

impl PlistOptions {
    /// Apply the manifest settings common to linked apps and stamped hosts.
    pub fn with_manifest(mut self, manifest: &contract::Manifest) -> Result<Self, StampError> {
        let ios = &manifest.json["host"]["ios"];
        self.device_family = match entries(&ios["deviceFamily"]) {
            [] => self.device_family,
            family => family
                .iter()
                .map(|item| match item.as_str() {
                    Some("iphone") => Ok(1),
                    Some("ipad") => Ok(2),
                    _ => Err(invalid_manifest(
                        "Use iphone or ipad in host.ios.deviceFamily.",
                    )),
                })
                .collect::<Result<_, _>>()?,
        };
        let ats = &ios["appTransportSecurity"];
        self.local_network_usage = ios["localNetworking"].as_str().map(str::to_owned);
        if let Some(text) = &self.local_network_usage {
            validate_plist_xml_string("host.ios.localNetworking", text)
                .map_err(invalid_manifest)?;
        }
        self.allows_local_networking = ats["allowsLocalNetworking"]
            .as_bool()
            .unwrap_or(self.local_network_usage.is_some());
        self.allows_arbitrary_loads = ats["allowsArbitraryLoads"].as_bool().unwrap_or(false);
        self.with_app_preferences(manifest)
            .with_url_schemes(manifest)
            .with_open_url_schemes(manifest)
            .with_background_tasks(manifest)
    }

    /// Read the app's status bar, orientation and spoken names.
    pub fn with_app_preferences(mut self, manifest: &contract::Manifest) -> Self {
        let ios = &manifest.json["host"]["ios"];
        self.status_bar_hidden = ios["statusBarHidden"].as_bool().unwrap_or(false);
        self.orientations = phone_orientations(manifest.json["orientation"].as_str())
            .iter()
            .map(|word| (*word).to_owned())
            .collect();
        self.with_app_names(manifest)
    }

    /// Include the spoken names from a schema-checked app manifest.
    pub fn with_app_names(mut self, manifest: &contract::Manifest) -> Self {
        self.alternative_names = entries(&manifest.json["host"]["ios"]["alternativeNames"])
            .iter()
            .filter_map(|row| {
                Some(AlternativeName {
                    name: row["name"].as_str()?.to_owned(),
                    pronunciation: row["pronunciationHint"].as_str().map(str::to_owned),
                })
            })
            .collect();
        self
    }

    /// Register the schemes a schema-checked app manifest declares in `host.ios.urlSchemes`
    /// after the ones already set, once each (schemes are case-insensitive, RFC 3986 §3.1).
    pub fn with_url_schemes(mut self, manifest: &contract::Manifest) -> Self {
        for scheme in strings(&manifest.json["host"]["ios"]["urlSchemes"]) {
            self.add_url_scheme(scheme);
        }
        self
    }

    /// Register `scheme` after the ones already set unless one of them differs only in case.
    pub fn add_url_scheme(&mut self, scheme: &str) {
        if !self
            .url_schemes
            .iter()
            .any(|s| s.eq_ignore_ascii_case(scheme))
        {
            self.url_schemes.push(scheme.to_owned());
        }
    }

    /// Register each `protocol_handlers` scheme and keep its path template for a development
    /// host, which serves every app and so reads the table from the bundle at launch.
    pub fn with_protocol_routes(mut self, routes: BTreeMap<String, String>) -> Self {
        for scheme in routes.keys() {
            self.add_url_scheme(scheme);
        }
        self.protocol_routes = routes;
        self
    }

    /// Declare the schemes `open_url.schemes` lets `openURL` open. The UIKit opener reads
    /// them back from the bundle, so a stamped host needs no build of its own.
    pub fn with_open_url_schemes(mut self, manifest: &contract::Manifest) -> Self {
        self.query_schemes = strings(&manifest.json["open_url"]["schemes"])
            .map(str::to_owned)
            .collect();
        self
    }

    pub fn add_background_modes(&mut self, modes: impl IntoIterator<Item = String>) {
        self.background_modes.extend(modes);
        self.background_modes.sort_unstable();
        self.background_modes.dedup();
    }

    pub fn with_background_tasks(
        mut self,
        manifest: &contract::Manifest,
    ) -> Result<Self, StampError> {
        let tasks = background_tasks_from_manifest(&self.bundle_id, manifest)?;
        let slots = ios_background_slots(&tasks);
        self.add_background_modes(slots.iter().map(|slot| {
            if slot.processing {
                "processing"
            } else {
                "fetch"
            }
            .to_owned()
        }));
        self.background_task_identifiers = slots.into_iter().map(|s| s.identifier).collect();
        Ok(self)
    }

    pub fn minimal(bundle_id: impl Into<String>, bundle_name: impl Into<String>) -> Self {
        Self {
            bundle_id: bundle_id.into(),
            bundle_name: bundle_name.into(),
            executable_name: "Hello".into(),
            module_name: "ExactHello".into(),
            short_version: "1.0".into(),
            build_version: "1".into(),
            minimum_os: "16.0".into(),
            device_family: vec![1, 2],
            url_schemes: vec!["exact3".into()],
            ..Self::default()
        }
    }
}

struct XmlPlist(String);

impl XmlPlist {
    fn str_entry(&mut self, key: &str, val: &str) {
        let _ = write!(
            self.0,
            "<key>{}</key><string>{}</string>",
            xml_escape(key),
            xml_escape(val)
        );
    }
    fn str_line(&mut self, key: &str, val: &str) {
        self.str_entry(key, val);
        self.nl();
    }
    fn bool_entry(&mut self, key: &str, val: bool) {
        let _ = write!(self.0, "<key>{}</key><{val}/>", xml_escape(key));
    }
    fn str_array(&mut self, key: &str, vals: &[impl AsRef<str>]) {
        if vals.is_empty() {
            return;
        }
        let _ = write!(self.0, "<key>{}</key><array>", xml_escape(key));
        self.strings(vals);
        self.0.push_str("</array>\n");
    }
    fn strings(&mut self, vals: &[impl AsRef<str>]) {
        for v in vals {
            let _ = write!(self.0, "<string>{}</string>", xml_escape(v.as_ref()));
        }
    }
    fn nl(&mut self) {
        self.0.push('\n');
    }
}

pub fn render_info_plist(opts: &PlistOptions) -> String {
    let mut w = XmlPlist(String::new());
    w.str_line("CFBundleIdentifier", &opts.bundle_id);
    w.str_line("CFBundleExecutable", &opts.executable_name);
    w.str_entry("CFBundleName", &opts.bundle_name);
    if let Some(d) = &opts.display_name {
        w.str_entry("CFBundleDisplayName", d);
    }
    w.str_line("CFBundlePackageType", "APPL");
    w.str_entry("CFBundleVersion", &opts.build_version);
    w.str_line("CFBundleShortVersionString", &opts.short_version);
    if !opts.alternative_names.is_empty() {
        w.0.push_str("<key>INAlternativeAppNames</key><array>");
        for entry in &opts.alternative_names {
            w.0.push_str("<dict>");
            w.str_entry("INAlternativeAppName", &entry.name);
            if let Some(hint) = &entry.pronunciation {
                w.str_entry("INAlternativeAppNamePronunciationHint", hint);
            }
            w.0.push_str("</dict>");
        }
        w.0.push_str("</array>\n");
    }
    w.str_entry("MinimumOSVersion", &opts.minimum_os);
    w.0.push_str("<key>UIDeviceFamily</key><array>");
    for fam in &opts.device_family {
        let _ = write!(w.0, "<integer>{fam}</integer>");
    }
    w.0.push_str("</array>\n<key>UILaunchScreen</key><dict/>");
    if opts.status_bar_hidden {
        w.bool_entry("UIStatusBarHidden", true);
        w.bool_entry("UIViewControllerBasedStatusBarAppearance", false);
    }
    w.nl();
    w.str_array("ExactAuthenticationSchemes", &opts.authentication_schemes);
    if let Some([light, dark]) = opts.app_accent {
        let _ = writeln!(w.0, "<key>ExactAccentColor</key><array><integer>{light}</integer><integer>{dark}</integer></array>");
    }
    if !opts.url_schemes.is_empty() {
        w.0.push_str(
            "<key>CFBundleURLTypes</key><array><dict><key>CFBundleURLSchemes</key><array>",
        );
        w.strings(&opts.url_schemes);
        w.0.push_str("</array></dict></array>\n");
    }
    if !opts.protocol_routes.is_empty() {
        w.0.push_str("<key>ExactProtocolRoutes</key><dict>");
        for (scheme, template) in &opts.protocol_routes {
            w.str_entry(scheme, template);
        }
        w.0.push_str("</dict>\n");
    }
    let multiple_scenes = opts.multiple_scenes;
    let scene_delegate = format!("{}.SceneDelegate", opts.module_name);
    let _ = write!(
        w.0,
        "<key>UIApplicationSceneManifest</key><dict><key>UIApplicationSupportsMultipleScenes</key><{multiple_scenes}/>\n\
         <key>UISceneConfigurations</key><dict><key>UIWindowSceneSessionRoleApplication</key><array><dict>\n\
         <key>UISceneConfigurationName</key><string>Exact</string><key>UISceneClassName</key><string>UIWindowScene</string>\n\
         <key>UISceneDelegateClassName</key><string>{}</string></dict></array></dict></dict>\n",
        xml_escape(&scene_delegate)
    );
    if let Some(sdk) = &opts.sdk {
        w.bool_entry("LSRequiresIPhoneOS", true);
        w.nl();
        match sdk.platform_name.as_str() {
            "iphoneos" => w.str_array("CFBundleSupportedPlatforms", &["iPhoneOS"]),
            "iphonesimulator" => w.str_array("CFBundleSupportedPlatforms", &["iPhoneSimulator"]),
            _ => {}
        }
        for (k, v) in [
            ("DTSDKName", &sdk.name),
            ("DTSDKBuild", &sdk.build),
            ("DTPlatformName", &sdk.platform_name),
            ("DTPlatformVersion", &sdk.platform_version),
            ("DTXcode", &sdk.xcode),
            ("DTXcodeBuild", &sdk.xcode_build),
        ] {
            w.str_entry(k, v);
        }
        w.nl();
    }
    w.str_array("UISupportedInterfaceOrientations", &opts.orientations);
    if opts.device_family.contains(&2)
        && (1..ALL_ORIENTATIONS.len()).contains(&opts.orientations.len())
    {
        w.str_array("UISupportedInterfaceOrientations~ipad", &ALL_ORIENTATIONS);
    }
    if let Some(style) = &opts.user_interface_style {
        w.str_line("UIUserInterfaceStyle", style);
    }
    if let Some(category) = &opts.category {
        w.str_line("LSApplicationCategoryType", category);
    }
    w.str_array("LSApplicationQueriesSchemes", &opts.query_schemes);
    w.str_array("UIAppFonts", &opts.app_fonts);
    w.str_array("UIBackgroundModes", &opts.background_modes);
    w.str_array(
        "BGTaskSchedulerPermittedIdentifiers",
        &opts.background_task_identifiers,
    );
    if let Some(name) = &opts.asset_icon {
        let _ = writeln!(
            w.0,
            "<key>CFBundleIcons</key><dict><key>CFBundlePrimaryIcon</key><dict><key>CFBundleIconName</key><string>{}</string></dict></dict>",
            xml_escape(name)
        );
    } else if !opts.icon_files.is_empty() {
        w.0.push_str("<key>CFBundleIcons</key><dict><key>CFBundlePrimaryIcon</key><dict><key>CFBundleIconFiles</key><array>");
        w.strings(&opts.icon_files);
        w.0.push_str("</array></dict></dict>\n");
    }
    if opts.allows_local_networking || opts.allows_arbitrary_loads {
        w.0.push_str("<key>NSAppTransportSecurity</key><dict>");
        // iOS ignores NSAllowsArbitraryLoads when NSAllowsLocalNetworking is present.
        if opts.allows_arbitrary_loads {
            w.bool_entry("NSAllowsArbitraryLoads", true);
        } else {
            w.bool_entry("NSAllowsLocalNetworking", true);
        }
        w.0.push_str("</dict>");
    }
    if let Some(desc) = &opts.local_network_usage {
        w.str_entry("NSLocalNetworkUsageDescription", desc);
    }
    for (k, v) in &opts.usage_descriptions {
        w.str_entry(k, v);
    }
    if opts.high_refresh {
        w.bool_entry("CADisableMinimumFrameDurationOnPhone", true);
    }
    if opts.game_mode {
        w.bool_entry("LSSupportsGameMode", true);
    }
    format!("{PLIST_HEADER}<dict>\n{}</dict></plist>\n", w.0)
}

pub const APPLE_SIGN_IN: &str = "signin.apple";

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct Entitlements {
    pub application_identifier: String,
    #[serde(rename = "com.apple.developer.team-identifier")]
    team: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    get_task_allow: bool,
    #[serde(rename = "com.apple.developer.associated-domains")]
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub associated_domains: Vec<String>,
    #[serde(rename = "com.apple.developer.applesignin")]
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    apple_sign_in: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    aps_environment: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub keychain_access_groups: Vec<String>,
    #[serde(
        rename = "com.apple.security.application-groups",
        default,
        skip_serializing_if = "Vec::is_empty"
    )]
    pub application_groups: Vec<String>,
}

pub fn associated_domains(manifest: &contract::Manifest) -> impl Iterator<Item = &str> {
    strings(&manifest.json["host"]["ios"]["associatedDomains"])
}

pub fn share_group(identifier: &str) -> String {
    format!("group.{identifier}.share")
}

impl Entitlements {
    pub fn new(
        manifest: &contract::Manifest,
        identifier: &str,
        sdk: SdkTarget,
        development: bool,
        local_modules: bool,
        account_origin: bool,
    ) -> Self {
        let device = sdk == SdkTarget::Device;
        let application_identifier = if device {
            format!("$(AppIdentifierPrefix){identifier}")
        } else {
            identifier.to_owned()
        };
        let group = (local_modules || account_origin).then(|| application_identifier.clone());
        Self {
            keychain_access_groups: group.into_iter().collect(),
            application_groups: if manifest.json.get("share_target").is_some() {
                vec![share_group(identifier)]
            } else {
                Vec::new()
            },
            application_identifier,
            team: "$(TeamIdentifier)".into(),
            get_task_allow: device && development,
            apple_sign_in: Vec::new(),
            aps_environment: None,
            associated_domains: associated_domains(manifest).map(str::to_owned).collect(),
        }
    }

    /// The extension can deliver text but cannot use the app's account or push grants.
    pub fn share_extension(&self) -> Self {
        Self {
            application_identifier: format!("{}.share", self.application_identifier),
            team: self.team.clone(),
            get_task_allow: self.get_task_allow,
            application_groups: self.application_groups.clone(),
            associated_domains: Vec::new(),
            apple_sign_in: Vec::new(),
            keychain_access_groups: Vec::new(),
            aps_environment: None,
        }
    }

    pub fn enable_push(&mut self, development: bool) {
        let environment = if development {
            "development"
        } else {
            "production"
        };
        self.aps_environment = Some(environment.into());
    }

    pub fn enable_apple_sign_in(&mut self) {
        self.apple_sign_in = vec!["Default".into()];
    }

    // The device profile supplies the two identity entitlements. Simulator
    // Keychain clients need their unprefixed identifier in the linker sections.
    pub fn plist(&self, simulator_link: bool) -> String {
        let mut w = XmlPlist(String::new());
        if simulator_link && !self.keychain_access_groups.is_empty() {
            w.str_entry("application-identifier", &self.application_identifier);
        } else if self.get_task_allow {
            w.0.push_str("  <key>get-task-allow</key>\n  <true/>\n");
        }
        w.str_array(
            "com.apple.developer.associated-domains",
            &self.associated_domains,
        );
        if let Some(environment) = &self.aps_environment {
            w.str_entry("aps-environment", environment);
        }
        w.str_array("com.apple.developer.applesignin", &self.apple_sign_in);
        w.str_array("keychain-access-groups", &self.keychain_access_groups);
        w.str_array(
            "com.apple.security.application-groups",
            &self.application_groups,
        );
        format!("{PLIST_HEADER}\n<dict>\n{}</dict>\n</plist>\n", w.0)
    }
}

/// Discover bundled `.ttf`/`.otf` fonts under `<app_dir>/assets/fonts/` and declared
/// `plan.faces`, returning deterministic sorted relative bundle paths (`assets/...`) for `UIAppFonts`.
pub fn collect_bundled_fonts(app_dir: &std::path::Path, plan: &Plan) -> Vec<String> {
    use crate::fs_confined::join_confined;
    let mut found = BTreeSet::new();
    let mut add = |source: &str| {
        let lower = source.to_ascii_lowercase();
        if (lower.ends_with(".ttf") || lower.ends_with(".otf"))
            && exact_plan::is_portable_asset_path(source)
            && join_confined(app_dir, source)
                .is_ok_and(|path| path.symlink_metadata().is_ok_and(|m| m.is_file()))
        {
            found.insert(source.to_owned());
        }
    };
    for face in &plan.faces {
        add(plan.str(face.source).trim());
    }
    let mut pending = vec![std::path::PathBuf::from("assets/fonts")];
    while let Some(relative) = pending.pop() {
        let Ok(dir) = join_confined(app_dir, &relative) else {
            continue;
        };
        let Ok(entries) = std::fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let name = entry.file_name();
            let path = relative.join(&name);
            if kind.is_dir() {
                pending.push(path);
            } else if kind.is_file() && !name.as_encoded_bytes().starts_with(b".") {
                if let Some(source) = path.to_str() {
                    add(&source.replace('\\', "/"));
                }
            }
        }
    }
    found.into_iter().collect()
}

/// Serialize custom font stacks (`index >= 8`) and declared family face records from `plan`
/// into the shared `font-stacks.json` document (`exact_core_link::serialize_custom_font_stacks`, `P11`).
pub use exact_core_link::serialize_custom_font_stacks;

pub fn derive_plan_grants(plan: &Plan) -> BTreeSet<String> {
    let mut grants = BTreeSet::new();
    for fetch in &plan.fetches {
        let origin = plan.str(fetch.origin);
        if !origin.is_empty() {
            grants.insert(format!("net.fetch {origin}"));
        }
    }
    if plan.slots.iter().any(|s| s.persist) {
        grants.insert("storage.persist".into());
    }
    if exact_core_plan::clipboard_writer_required(plan) {
        grants.insert("clipboard.write".into());
    }
    for module in &plan.modules {
        let pkg = plan.str(module.package);
        if !pkg.is_empty() {
            grants.insert(format!("module.{pkg}"));
        }
    }
    grants
}

pub fn render_privacy_manifest(
    grants: &[&str],
    host_required_apis: &[RequiredPrivacyApi],
) -> String {
    let mut merged: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    if grants
        .iter()
        .any(|g| g.starts_with("storage.") || g.starts_with("fs."))
    {
        merged
            .entry("NSPrivacyAccessedAPICategoryFileTimestamp".into())
            .or_default()
            .insert("C617.1".into());
    }
    if grants
        .iter()
        .any(|g| g.starts_with("secret.") || g.starts_with("auth."))
    {
        merged
            .entry("NSPrivacyAccessedAPICategoryUserDefaults".into())
            .or_default()
            .insert("CA92.1".into());
    }
    for api in host_required_apis {
        merged
            .entry(api.category.clone())
            .or_default()
            .extend(api.reasons.iter().cloned());
    }
    if merged.is_empty() {
        return exact_toolchain_api::generate_privacy_manifest(&[]);
    }
    let mut entries = String::new();
    for (cat, reasons) in merged {
        let _ = writeln!(
            entries,
            "    <dict>\n      <key>NSPrivacyAccessedAPIType</key>\n      <string>{}</string>\n      <key>NSPrivacyAccessedAPITypeReasons</key>\n      <array>",
            xml_escape(&cat)
        );
        for r in reasons {
            let _ = writeln!(entries, "        <string>{}</string>", xml_escape(&r));
        }
        entries.push_str("      </array>\n    </dict>\n");
    }
    format!(
        "{PLIST_HEADER}\n<dict>\n  <key>NSPrivacyTracking</key>\n  <false/>\n  \
         <key>NSPrivacyTrackingDomains</key>\n  <array/>\n  \
         <key>NSPrivacyCollectedDataTypes</key>\n  <array/>\n  \
         <key>NSPrivacyAccessedAPITypes</key>\n  <array>\n{entries}  </array>\n</dict>\n</plist>\n"
    )
}

#[derive(Clone, Copy, Default)]
pub struct BundleOverrides<'a> {
    pub bundle_id: Option<&'a str>,
    pub version: Option<&'a str>,
    pub build_number: Option<&'a str>,
}

impl BundleOverrides<'_> {
    pub fn versions(self, manifest: &contract::Manifest) -> Result<(String, String), StampError> {
        let version = self.version.or(manifest.version()).unwrap_or("1.0.0");
        let build = self
            .build_number
            .or(manifest.build_number("ios"))
            .unwrap_or("1");
        validate_apple_version("CFBundleShortVersionString", version)?;
        validate_apple_version("CFBundleVersion", build)?;
        Ok((version.into(), build.into()))
    }
}

pub(crate) fn options_from_manifest(
    manifest: &contract::Manifest,
    overrides: BundleOverrides<'_>,
    executable_name: &str,
    sdk: Option<SdkMetadata>,
) -> Result<PlistOptions, StampError> {
    let bundle_id = overrides
        .bundle_id
        .or_else(|| bundle_id_override(manifest))
        .unwrap_or(&manifest.id);
    validate_bundle_id(bundle_id)?;
    let (short_version, build_version) = overrides.versions(manifest)?;

    let ios = &manifest.json["host"]["ios"];
    let (display_key, display_raw) = manifest_display_entry(manifest);
    validate_plist_xml_string(display_key, display_raw).map_err(invalid_manifest)?;
    validate_plist_xml_string(manifest_name_key(manifest), &manifest.name)
        .map_err(invalid_manifest)?;
    validate_plist_xml_string("CFBundleExecutable", executable_name).map_err(invalid_manifest)?;
    let host_minimum = sdk.as_ref().map(|s| s.minimum_os_version.as_str());

    let user_interface_style = match manifest.json["userInterfaceStyle"].as_str() {
        Some("light") => Some("Light".into()),
        Some("dark") => Some("Dark".into()),
        _ => None,
    };
    let category = strings(&manifest.json["categories"]).find_map(apple_category);
    let game_mode = ios["gameMode"]
        .as_bool()
        .unwrap_or_else(|| category.as_deref().is_some_and(|c| c.contains("games")));
    PlistOptions {
        display_name: Some(display_raw.to_owned()),
        executable_name: executable_name.into(),
        short_version,
        build_version,
        minimum_os: minimum_os(manifest, host_minimum)?,
        user_interface_style,
        category,
        high_refresh: game_mode,
        game_mode,
        sdk,
        ..PlistOptions::minimal(bundle_id, &manifest.name)
    }
    .with_manifest(manifest)
}

fn parse_ver(s: &str) -> [u32; 3] {
    let mut out = [0; 3];
    for (i, part) in s.split('.').take(3).enumerate() {
        out[i] = part.parse().unwrap_or(0);
    }
    out
}

fn apple_category(raw: &str) -> Option<String> {
    const DIRECT: &[&str] = &[
        "business",
        "developer-tools",
        "education",
        "entertainment",
        "finance",
        "games",
        "graphics-design",
        "lifestyle",
        "medical",
        "music",
        "news",
        "productivity",
        "reference",
        "sports",
        "travel",
        "utilities",
        "video",
        "weather",
        "action-games",
        "adventure-games",
        "arcade-games",
        "board-games",
        "card-games",
        "casino-games",
        "dice-games",
        "educational-games",
        "family-games",
        "kids-games",
        "music-games",
        "puzzle-games",
        "racing-games",
        "role-playing-games",
        "simulation-games",
        "sports-games",
        "strategy-games",
        "trivia-games",
        "word-games",
    ];
    let suffix = match raw {
        "fitness" | "health" => "healthcare-fitness",
        "photo" => "photography",
        "social" => "social-networking",
        other if DIRECT.contains(&other) => other,
        _ => return None,
    };
    Some(format!("public.app-category.{suffix}"))
}

/// One validated logical background task declaration derived from `app.json` (`LLP 1266.003`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BackgroundTaskSpec {
    pub id: String,
    pub handler: String,
    pub slot_identifier: String,
    pub processing: bool,
    pub requires_network: bool,
    pub requires_external_power: bool,
}

/// One deduplicated physical iOS `BGTaskScheduler` slot derived from `background_tasks`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IosBackgroundSlot {
    pub identifier: String,
    pub processing: bool,
    pub requires_network: bool,
    pub requires_external_power: bool,
}

/// Deduplicate physical iOS `BGTaskScheduler` slots in deterministic sorted identifier order.
pub fn ios_background_slots(tasks: &[BackgroundTaskSpec]) -> Vec<IosBackgroundSlot> {
    let mut slots = BTreeMap::new();
    for task in tasks {
        slots
            .entry(task.slot_identifier.clone())
            .or_insert_with(|| IosBackgroundSlot {
                identifier: task.slot_identifier.clone(),
                processing: task.processing,
                requires_network: task.requires_network,
                requires_external_power: task.requires_external_power,
            });
    }
    slots.into_values().collect()
}

fn valid_task_id(raw: &str) -> bool {
    raw.len() <= 128 && valid_labels(raw)
}

fn valid_handler_name(raw: &str) -> bool {
    let mut bytes = raw.bytes();
    let Some(first) = bytes.next() else {
        return false;
    };
    (first.is_ascii_alphabetic() || matches!(first, b'_' | b'$'))
        && bytes.all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'$'))
}

pub fn physical_slot_suffix(
    processing: bool,
    requires_network: bool,
    requires_external_power: bool,
) -> &'static str {
    if !processing {
        "refresh"
    } else {
        match (requires_network, requires_external_power) {
            (false, false) => "processing",
            (true, false) => "processing.network",
            (false, true) => "processing.power",
            (true, true) => "processing.network-power",
        }
    }
}

#[derive(Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum RawBackgroundKind {
    Refresh,
    Processing,
}

#[derive(Clone, Copy, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum RawNetworkConstraint {
    Any,
    #[default]
    Connected,
    Unmetered,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawIosConstraints {
    #[serde(default, rename = "requiresExternalPower")]
    requires_external_power: bool,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
#[allow(dead_code)]
struct RawAndroidConstraints {
    #[serde(default)]
    charging: bool,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawBackgroundConstraints {
    #[serde(default)]
    network: RawNetworkConstraint,
    #[serde(default)]
    ios: RawIosConstraints,
    #[serde(default)]
    #[allow(dead_code)]
    android: RawAndroidConstraints,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawBackgroundTask {
    id: String,
    kind: RawBackgroundKind,
    handler: String,
    #[serde(default)]
    constraints: RawBackgroundConstraints,
}

/// Validate `background_tasks` in `manifest` and return sorted logical task specifications
/// mapped to deduplicated physical iOS `BGTaskScheduler` slots (`LLP 1266.003`).
pub fn background_tasks_from_manifest(
    bundle_id: &str,
    manifest: &contract::Manifest,
) -> Result<Vec<BackgroundTaskSpec>, StampError> {
    let invalid = |msg: String| StampError::new("stamp.invalid-background-tasks", msg);
    let Some(raw) = manifest.json.get("background_tasks") else {
        return Ok(Vec::new());
    };
    let entries = raw
        .as_array()
        .ok_or_else(|| invalid("background_tasks must be an array of task declarations".into()))?;
    if entries.is_empty() {
        return Ok(Vec::new());
    }
    validate_bundle_id(bundle_id)?;
    let mut specs = BTreeMap::new();
    for (idx, entry) in entries.iter().enumerate() {
        let task = RawBackgroundTask::deserialize(entry)
            .map_err(|err| invalid(format!("background_tasks[{idx}]: {err}")))?;
        if !valid_task_id(&task.id) {
            return Err(invalid(format!(
                "background_tasks[{idx}].id must be dot-separated ASCII labels"
            )));
        }
        if !valid_handler_name(&task.handler) {
            return Err(invalid(format!(
                "background_tasks[{idx}].handler must be a valid exported identifier"
            )));
        }
        let processing = task.kind == RawBackgroundKind::Processing;
        let requires_network = task.constraints.network != RawNetworkConstraint::Any;
        let requires_external_power = task.constraints.ios.requires_external_power;
        if requires_external_power && !processing {
            return Err(invalid(format!(
                "background_tasks[{idx}] sets requiresExternalPower on a refresh task; use kind \"processing\""
            )));
        }
        let slot_identifier = format!(
            "{bundle_id}.{}",
            physical_slot_suffix(processing, requires_network, requires_external_power)
        );
        let spec = BackgroundTaskSpec {
            id: task.id,
            handler: task.handler,
            slot_identifier,
            processing,
            requires_network,
            requires_external_power,
        };
        if let Some(prev) = specs.insert(spec.id.clone(), spec) {
            return Err(StampError::new(
                "stamp.duplicate-background-task",
                format!("duplicate background task id {:?}", prev.id),
            ));
        }
    }
    Ok(specs.into_values().collect())
}

#[cfg(test)]
#[path = "plist_product_tests.rs"]
mod product_name_tests;
