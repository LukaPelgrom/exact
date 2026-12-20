//! Both Apple hosts link one account archive in place of the installation origin and
//! sign-in archives (LLP 1172.026.006 §8, LLP 1172.009 E15). The declaration selects
//! the archive, the door's record and the view hooks together.
use super::*;
use exact_plan::collection::CollectionPlan;

/// The C declarations of the account-origin unit, kept beside its source.
pub(super) const C_HEADER: &str =
    include_str!("../../../account-origin/include/exact_apple_account_origin.h");
const HOOKS: &str = include_str!("../../../account-origin/swift/Hooks.swift");
const EXAMPLE: &str = "\"com.example.app:/record\"";
/// The unit's Swift host, compiled only into an account product.
const SOURCES: [&str; 2] = ["AccountOriginHost", "AccountOriginStartup"];
/// The origin's C entry, kept by the link as the unit's root.
pub(super) const START: &str = "_exact_account_origin_begin";
/// The origin registry's Swift, which an account product's door replaces.
const REGISTRY: &str = "@_cdecl(\"exact_apple_origin_product_links\")";

/// The delivery hooks of an account product with `delivery.json`. The origin reads the active
/// release's envelope as it begins; the scene keeps the delivery host and lends it to each
/// mounted view for first pixel and the update check, and a view hands it back before it is
/// disposed at a change of login, so its health mark is never cancelled; it closes with the
/// scene.
pub(super) const DELIVERY_HOOKS: &str = "\
func originDeliveryPlan(_ startup: AccountOriginStartup) -> String? { DeliveryHost.originPlanPath(attachedTo: startup, withScript: Bundle.main.url(forResource: \"app\", withExtension: \"ibc\") != nil) }
func lendOriginDelivery(_ startup: AccountOriginStartup, to view: SessionView) { DeliveryHost.attach(DeliveryHost.attached(to: startup), to: view) }
func keepOriginDelivery(_ startup: AccountOriginStartup, from view: SessionView) { DeliveryHost.attach(nil, to: view) }
func closeOriginDelivery(_ startup: AccountOriginStartup) { DeliveryHost.detach(from: startup) }
";

/// The sign-in record an account product carries: the manifest's validated `auth` block, one
/// field per line in the order the unit reads (`exact_apple_account_origin::RECORD`), the
/// scopes separated by spaces, an optional UserInfo URL, then each secret the app keeps, once: the `auth` block's, then
/// every `secret.keep` grant's.
pub(super) fn record(
    auth: &contract::AuthManifest,
    kept: &[String],
) -> std::result::Result<String, String> {
    let scopes = auth.scopes.join(" ");
    let mut grants = vec![&auth.secret];
    grants.extend(kept.iter().filter(|name| **name != auth.secret));
    grants.dedup();
    let mut fields: Vec<&str> = vec![
        &auth.issuer,
        &auth.authorization_endpoint,
        &auth.token_endpoint,
        &auth.client_id,
        &auth.callback,
        &auth.secret,
        &scopes,
    ];
    let profile = auth
        .user_info_endpoint
        .as_ref()
        .map(|url| format!("userinfo {url}"));
    fields.extend(profile.as_deref());
    fields.extend(grants.into_iter().map(String::as_str));
    if fields.iter().any(|s| s.chars().any(char::is_control)) {
        return Err(
            "the sign-in record cannot contain control characters or newlines; fix app.json auth fields"
                .into(),
        );
    }
    Ok(fields.join("\n"))
}

/// What of `plan` the account archive does not carry yet: each entry the session view would
/// call from another archive, by what the author wrote.
pub(super) fn unsupported(plan: &exact_plan::Plan) -> Vec<&'static str> {
    use crate::selection;
    use exact_plan::EventKind;
    let gestures =
        swift_hooks::needs_gesture_bridge(plan) || swift_hooks::plan_uses_gesture_commits(plan);
    let dialogs = selection::alerts(plan)
        || exact_core_plan::dialog_commands_required(plan)
        || exact_core_plan::back_guards_required(plan);
    let hover = plan.handlers.iter().any(|h| h.event == EventKind::Hover);
    [
        (gestures, "gestures, drag handles or reorder lists"),
        (selection::native(plan, "Svg"), "vector drawings (`svg`)"),
        (dialogs, "alerts, dialogs or back guards"),
        (
            selection::geometry_scroll(plan),
            "scroll geometry from `exactGeometry`",
        ),
        (selection::field_submit(plan), "a field's `submit` handler"),
        (
            selection::separator_keys(plan),
            "a separator's `keydown` handler",
        ),
        (selection::window_keys(plan), "a keyboard event handler"),
        (
            selection::field_completion(plan),
            "a field with both `input` and `change`",
        ),
        (
            selection::field_policy(plan),
            "a field other than `value` with one `input`",
        ),
        (hover, "a `hover` handler"),
    ]
    .into_iter()
    .filter_map(|(used, what)| used.then_some(what))
    .collect()
}

#[derive(Clone, Debug)]
pub struct Account {
    callback: String,
    pub(super) record: String,
}

pub const ACCOUNT_SIGNING_REMEDY: &str =
    "Sign-in unavailable. Sign the app with a provisioning profile for its own Keychain access group.";

impl Account {
    pub fn callback_scheme(&self) -> &str {
        self.callback.split_once(':').expect("validated callback").0
    }

    pub fn appkit_sources(&self, sources: &mut Vec<PathBuf>) {
        let unit = root().join("apple/account-origin/swift");
        sources.push(unit.join("AccountStartup.swift"));
        sources.push(unit.join("AccountOriginHost.swift"));
        sources.push(root().join("apple/auth/swift/AuthHost.swift"));
    }

    pub(super) fn appkit_links(&self, header: &mut String, swift: &mut String) {
        *header += C_HEADER;
        *header += super::auth::C_HEADER;
        *swift += &super::auth::hooks(&self.callback);
        *swift += &hooks(&self.record);
        *swift += include_str!("../../../auth/swift/AccountSigning.swift");
        *swift += &format!("let macAccountSigningRemedy = {ACCOUNT_SIGNING_REMEDY:?}\n");
        *swift += r#"let exact_session_identifiers = exact_account_view_identifiers
let queryAppScrollQuiet = exact_account_view_scroll_quiet
let setAppScrollInteractive = exact_account_view_scroll_interactive
@MainActor func startAppOriginSession(_ host: SessionView) { MacAccountStartup.begin(in: host) }
"#;
    }
}

/// Both hosts refuse unsupported features at the account declaration before selecting an archive.
pub fn select(dir: &Path, plan: &CollectionPlan) -> std::result::Result<Option<Account>, String> {
    let name = &plan.declaration().name;
    if plan.account_partition().is_none() {
        return Ok(None);
    }
    let partition = format!("The collection `{name}` declares `partition account keep-sealed`");
    let manifest = contract::Manifest::read(dir)
        .map_err(|why| format!("{partition}, but app.json does not read: {why}. Fix app.json."))?;
    let auth = manifest.auth()?.ok_or_else(|| format!(
        "{partition}, but app.json has no `auth` block. Add an `oauth2-pkce` `auth` block or remove the account partition."
    ))?;
    let unsupported = unsupported(plan.plan());
    if !unsupported.is_empty() {
        return Err(format!(
            "{partition}, but the app uses {}, which the Apple account product does not carry yet. Remove it from the app, or remove the account partition.",
            unsupported.join(", ")
        ));
    }
    Ok(Some(Account {
        record: record(&auth, &contract::kept_secret_names(dir))?,
        callback: auth.callback,
    }))
}

/// What the build selects for the app at `dir` without building it: the sign-in record of an
/// account product, `None` for any other app, or the refusal its build stops at.
pub fn selected(dir: &Path) -> std::result::Result<Option<String>, String> {
    let compiled = contract::compile_path_ported_for_target(&dir.join("app.contract"), "ios")
        .map_err(|errors| format!("{errors:?}"))?;
    let contract::PortCompiled::Collection(compiled) = compiled else {
        return Ok(None);
    };
    if compiled.plan.account_partition().is_none() {
        return Ok(None);
    }
    origin::select_collection(
        &dir.join("app.contract"),
        origin::Target::Standalone(dir, false),
        compiled,
        false,
    )
    .map(|(_, origin)| origin.account)
    .map_err(|error| error.to_string())
}

/// The hooks `Links.swift` carries for an account product with `record`.
pub(super) fn hooks(record: &str) -> String {
    HOOKS.replace(EXAMPLE, &format!("{record:?}"))
}

/// The account product's scene, its view entries and its Swift host, in place of the origin
/// start's: the origin registry, which the door's own link selection replaces, is dropped,
/// and the registry's opener and the identifiers entry are the account view's.
pub(super) fn startup(
    header: &mut String,
    swift: &mut String,
    sources: &mut Vec<PathBuf>,
    record: &str,
) {
    *header += "#include \"Origin.h\"\n";
    *header += C_HEADER;
    let mut registry = false;
    *swift = swift
        .lines()
        .filter(|line| {
            // The registry runs from its `@_cdecl` to its closing brace.
            let inside = registry || line.starts_with(REGISTRY);
            registry = inside && *line != "}";
            !inside && !line.starts_with("let exact_session_open = ")
        })
        .map(|line| match line {
            "let exact_session_identifiers = exact_origin_view_identifiers" => {
                "let exact_session_identifiers = exact_account_view_identifiers"
            }
            line => line,
        })
        .fold(String::new(), |out, line| out + line + "\n");
    *swift += r#"@inline(__always) func appSceneDelegate(_: SceneDelegate.Type) -> AnyClass {
  AccountOriginStartup.self
}
@inline(__always) func defersAppSession(_: SessionView.Type) -> Bool { true }
"#;
    *swift += &hooks(record);
    let unit = root().join("apple/account-origin/swift");
    sources.extend(SOURCES.map(|name| unit.join(format!("{name}.swift"))));
}

/// Appends the sign-in archive of an app that signs in, unless the app is an account
/// product, whose own archive carries the sign-in unit: it gets the Security framework the
/// Keychain store calls and keeps the sign-in hooks' C entry.
pub(super) fn link(
    args: &mut Vec<String>,
    auth: bool,
    origin: Option<&origin::Origin>,
    simulator: bool,
) -> Result<()> {
    if origin.is_none_or(|origin| origin.account.is_none()) {
        return super::auth::link(args, auth, simulator);
    }
    args.extend(strings(&["-framework", "Security"]));
    args.extend(strings(&["-Xlinker", "-u", "-Xlinker", super::auth::START]));
    Ok(())
}

/// Gives an account product's Simulator executable the entitlements its Keychain store needs:
/// the Simulator's Keychain refuses a client with neither `application-identifier` nor
/// `keychain-access-groups` (`errSecMissingEntitlement`), so without them every account reads
/// `unavailable`. An ad-hoc signature cannot carry them, since the host refuses to run such an
/// executable, so the link puts them in the sections the Simulator reads, as XML and as DER;
/// the access group is the app's own identifier, which must be letters, digits, `.` and `-`.
pub(super) fn entitle(
    args: &mut Vec<String>,
    bundle: &Path,
    entitlements: &exact_apple_stamp::plist::Entitlements,
) -> Result<()> {
    let identifier = &entitlements.application_identifier;
    if identifier.is_empty()
        || !identifier
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || ".-".contains(c))
    {
        return Err(format!(
            "the bundle identifier {identifier:?} is not letters, digits, `.` and `-`"
        )
        .into());
    }
    let out = bundle
        .parent()
        .ok_or("the bundle has no product directory")?;
    let xml = out.join("Keychain.entitlements");
    let der = out.join("Keychain.entitlements.der");
    fs::write(&xml, entitlements.plist(true)).map_err(|e| format!("{}: {e}", xml.display()))?;
    let (xml, der) = (xml.display().to_string(), der.display().to_string());
    crate::run_in(
        out,
        "/usr/bin/derq",
        &strings(&["query", "-f", "xml", "-i", &xml, "-o", &der, "--raw"]),
    )?;
    for (section, file) in [("__entitlements", &xml), ("__ents_der", &der)] {
        args.extend(strings(&["-Xlinker", "-sectcreate", "-Xlinker", "__TEXT"]));
        args.extend(strings(&["-Xlinker", section, "-Xlinker", file]));
    }
    Ok(())
}

/// Whether an app links the request carrier. An account product does not: its door takes the
/// engine's requests and sends them through the unit's own carrier with the account's token.
pub(super) fn transport(transport: bool, origin: Option<&origin::Origin>) -> bool {
    transport && origin.is_none_or(|origin| origin.account.is_none())
}

#[cfg(test)]
#[path = "account_origin_tests.rs"]
mod tests;
