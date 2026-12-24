//! System browser presentations for reading external links (LLP 1209.003 D1).
#![forbid(unsafe_code)]

pub use exact_module_schema::local::browser::*;
use exact_module_schema::*;

pub const ANDROID_SOURCE: &str = include_str!("../android/Browser.kt");
pub const KOTLIN_PACKAGE: &str = "exact.modules.exact_in_app_browser";
pub const SERVICE_QUERY: &str = r#"<queries>
        <intent><action android:name="android.support.customtabs.action.CustomTabsService" /></intent>
        <intent>
            <action android:name="android.intent.action.VIEW" />
            <data android:scheme="https" />
        </intent>
    </queries>"#;

pub fn schema() -> ModuleSchema {
    let mut supported = Vec::new();
    let mut contributions = Vec::new();
    let targets = Target::ALL
        .into_iter()
        .map(|target| {
            let adapter = match target {
                Target::Ios => Some(("SFSafariViewController", "swift/Browser.swift")),
                Target::Macos => Some(("NSWorkspace", "swift/Browser.swift")),
                Target::Android => Some(("CustomTabs", "android/Browser.kt")),
                Target::Web => Some(("Window.open", "web/in-app-browser.mjs")),
                Target::Linux | Target::Windows | Target::Tvos => None,
            };
            if let Some((_, path)) = adapter {
                supported.push(target);
                contributions.push(BundleContribution::AdapterSources {
                    target,
                    paths: vec![path.into()],
                });
            }
            TargetSupport {
                target,
                supported: adapter.is_some(),
                min_os: None,
                refusal_reason: adapter.is_none().then(|| {
                    format!(
                        "Remove openBrowser from the {} build or display the URL as text.",
                        target.as_str()
                    )
                }),
                binding: adapter.map(|(binding, _)| binding.into()),
                predicates: vec![],
                receipt_class: ReceiptClass::Unattended,
            }
        })
        .collect();
    let result = "BrowserResult";
    ModuleSchema {
        package_id: PACKAGE_ID.into(),
        kind: ModuleKind::FirstParty,
        version: env!("CARGO_PKG_VERSION").into(),
        doc: "Open a web link in the system browser.".into(),
        allowed_profiles: vec![],
        coordinators: vec![],
        shapes: vec![ShapeDecl {
            name: result.into(),
            fields: vec![FieldDecl {
                name: "dismissed".into(),
                ty: TypeRef::Bool,
                optional: false,
                doc: "True after dismissal, false for a handoff to the default browser.".into(),
            }],
            doc: "How the presentation ended.".into(),
        }],
        enums: vec![],
        slices: vec![SliceDecl {
            name: CORE.into(),
            link_unit: "exact_pkg_in_app_browser_core".into(),
            shared_rust_core: None,
            host_services: vec![],
            grants: vec![],
            contributions,
            required_config_keys: vec![],
            doc: "Read one source link.".into(),
        }],
        providers: vec![ProviderDecl {
            name: "default".into(),
            default_for_targets: supported,
            targets,
            contributions: vec![],
            required_config_keys: vec![],
        }],
        operations: vec![OperationDecl {
            name: OPEN.into(),
            slice: CORE.into(),
            affinity: ExecutionAffinity::Main,
            sync_from_owner: false,
            args: vec![FieldDecl {
                name: "url".into(),
                ty: TypeRef::String {
                    max_bytes: Some(4096),
                },
                optional: false,
                doc: "Absolute HTTP or HTTPS URL.".into(),
            }],
            result: TypeRef::Named {
                name: result.into(),
            },
            errors: vec![
                "InvalidURL".into(),
                "Busy".into(),
                "Unavailable".into(),
                "Cancelled".into(),
            ],
            resources: vec![ResourceKey::new(PACKAGE_ID, "browser")],
            coordinators: vec![],
            contention: ContentionPolicy::Busy,
            retain_lease_across_callbacks: false,
            callbacks: vec![],
            durable: None,
            grants: vec![],
            requires_user_activation: true,
            requires_foreground: true,
            doc: "Present a link from the calling screen.".into(),
        }],
        published_values: vec![],
        streams: vec![],
        views: vec![],
        activation_roots: vec![],
    }
}

#[cfg(test)]
mod tests;
