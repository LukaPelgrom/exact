use super::*;

type Select = fn(&Path, &CollectionPlan) -> std::result::Result<Option<Account>, String>;

/// The admitted collection of the app at `dir`, when its plan declares one.
fn collection(dir: &Path) -> Option<CollectionPlan> {
    let compiled = contract::compile_path_ported_for_target(&dir.join("app.contract"), "ios");
    match compiled.ok()? {
        contract::PortCompiled::Collection(compiled) => Some(compiled.plan),
        contract::PortCompiled::Ordinary(..) => None,
    }
}

/// The account fixture, with its manifest unless `signed` is false.
fn account_app(signed: bool) -> tempfile::TempDir {
    let app = tempfile::tempdir().unwrap();
    let fixture = root().join("contract/tests/fixtures/account");
    fs::copy(
        fixture.join("app.contract"),
        app.path().join("app.contract"),
    )
    .unwrap();
    let manifest = fs::read_to_string(fixture.join("app.json")).unwrap();
    let manifest = match signed {
        true => manifest,
        false => {
            let auth = manifest.find(",\n  \"auth\"").unwrap();
            format!("{}\n}}\n", &manifest[..auth])
        }
    };
    fs::write(app.path().join("app.json"), manifest).unwrap();
    app
}

/// What of the account unit an app built from `dir` carries through `select`: its header, its
/// Swift host and its `Links.swift` hooks. Empty for an app that is no account product.
fn account_code(dir: &Path, select: Select) -> std::result::Result<Vec<String>, String> {
    let Some(plan) = collection(dir) else {
        return Ok(Vec::new());
    };
    let (mut header, mut swift, mut sources) = (String::new(), String::new(), Vec::new());
    let account = select(dir, &plan)?;
    super::super::origin_product::startup(
        &mut header,
        &mut swift,
        &mut sources,
        false,
        false,
        None,
        account.as_ref().map(|account| account.record.as_str()),
    );
    let names = |text: &str| {
        ["AccountOrigin", "exact_account"]
            .iter()
            .any(|n| text.contains(n))
    };
    let mut found: Vec<String> = sources
        .iter()
        .filter(|path| path.starts_with(root().join("apple/account-origin")))
        .map(|path| path.display().to_string())
        .collect();
    found.extend(names(&header).then(|| "Links.h".to_owned()));
    found.extend(names(&swift).then(|| "Links.swift".to_owned()));
    Ok(found)
}

#[test]
fn hello_notes_and_notebook_carry_no_account_code() {
    for app in ["hello", "notes", "notes/fixtures/local"] {
        let found = account_code(&root().join("apps").join(app), select).unwrap();
        assert!(found.is_empty(), "{app} carries {found:?}");
    }
    let mut args = vec!["swiftc".to_owned()];
    link(&mut args, false, None, true).unwrap();
    assert_eq!(args, ["swiftc"]);
}

#[test]
fn an_account_app_that_signs_in_selects_the_account_unit_with_its_record() {
    let app = account_app(true);
    let found = account_code(app.path(), select).unwrap();
    assert_eq!(found.len(), 4, "{found:?}");
    let plan = collection(app.path()).unwrap();
    let record = select(app.path(), &plan).unwrap().unwrap().record;
    let lines: Vec<_> = record.lines().collect();
    assert_eq!(
        lines,
        [
            "http://127.0.0.1:8787",
            "http://127.0.0.1:8787/oauth/authorize",
            "http://127.0.0.1:8787/oauth/token",
            "notebook-ios",
            "com.exact.notebook:/oauth",
            "auth.access_token",
            "openid profile",
            "auth.access_token",
        ]
    );
    // The account product's scene and view entries replace the origin start's, and its
    // door's link selection replaces the origin registry.
    let envelope = contract::compile_path_collection_mapped(&app.path().join("app.contract"))
        .unwrap()
        .envelope;
    let ((mut header, mut swift), _) = crate::selection::swift_origin_registry(&envelope).unwrap();
    assert!(swift.contains(REGISTRY) && swift.contains("exact_origin_links_"));
    swift += "let exact_session_identifiers = exact_origin_view_identifiers\n";
    swift += "let kept = 1\n";
    let mut sources = Vec::new();
    super::super::origin_product::startup(
        &mut header,
        &mut swift,
        &mut sources,
        true,
        false,
        None,
        Some(&record),
    );
    assert!(header.contains("void *exact_account_origin_begin("));
    assert!(
        !swift.contains(REGISTRY) && !swift.contains("exact_origin_links_"),
        "{swift}"
    );
    assert!(swift.starts_with("import UIKit\n") && swift.contains("\nlet kept = 1\n"));
    assert!(swift.contains("let exact_session_open = exact_account_view_open\n"));
    for entry in [
        "take_renewed",
        "scroll_quiet",
        "scroll_interactive",
        "scrolled",
    ] {
        let bound = format!("let exact_session_{entry} = exact_account_view_{entry}\n");
        assert!(swift.contains(&bound), "{entry}");
    }
    assert!(swift.contains("let exact_session_identifiers = exact_account_view_identifiers\n"));
    assert!(!swift.contains("exact_origin_view_"), "{swift}");
    assert!(swift.contains("AccountOriginStartup.self"));
    assert!(swift.contains(&format!("{record:?}")) && !swift.contains(EXAMPLE));
    assert!(HOOKS.matches(EXAMPLE).count() == 1);
    let origin_start = root().join("apple/swift/OriginStartup.swift");
    assert!(!sources.contains(&origin_start), "{sources:?}");
}

/// Whether an account collection whose app's manifest does not sign in is refused, with the
/// remedy, by `select`.
fn refuses_unsigned(select: Select) -> bool {
    let plan = collection(account_app(true).path()).unwrap();
    let unsigned = account_app(false);
    match select(unsigned.path(), &plan) {
        Err(why) => why.contains("app.json has no `auth` block") && why.contains("`notes`"),
        Ok(_) => false,
    }
}

#[test]
fn an_account_partition_without_a_sign_in_is_refused_at_build() {
    assert!(refuses_unsigned(select));
    // Through the build's own admission, which the compiler's manifest check answers first.
    let app = account_app(false);
    let refused = origin::compile_for_build(
        None,
        &app.path().join("app.contract"),
        origin::Target::Standalone(app.path(), false),
        false,
        |errors| contract::format_compile_errors(&errors).into(),
    )
    .err()
    .expect("the build refuses an account partition without a sign-in");
    let refused = format!("{refused:?}");
    assert!(refused.contains("app-auth-required"), "{refused}");
}

#[test]
fn seeded_missing_auth_manifest_for_account_origin_is_refused() {
    // The seed: a selection that takes any account envelope for a signed-in one.
    fn ignoring(_: &Path, plan: &CollectionPlan) -> std::result::Result<Option<Account>, String> {
        Ok(plan.account_partition().map(|_| Account {
            callback: "com.example.app:/oauth".into(),
            record: "unsigned".into(),
        }))
    }
    assert!(!refuses_unsigned(ignoring), "the check passed the seed");
}

#[test]
fn a_malformed_app_json_reports_its_own_error() {
    let app = account_app(true);
    let plan = collection(app.path()).unwrap();
    fs::write(app.path().join("app.json"), "{ \"name\": 7,").unwrap();
    let refused = select(app.path(), &plan).unwrap_err();
    assert!(refused.contains("app.json does not read"), "{refused}");
    assert!(!refused.contains("has no `auth` block"), "{refused}");
}

/// The fields before a record's grants (`exact_apple_account_origin::RECORD`).
const FIELDS: usize = 7;

/// The grants a record carries after its fields.
fn grants(record: &str) -> Vec<&str> {
    record.lines().skip(FIELDS).collect()
}

#[test]
fn every_secret_the_app_keeps_is_granted_once() {
    let manifest = contract::Manifest::read(account_app(true).path()).unwrap();
    let auth = manifest.auth().unwrap().unwrap();
    // The data module's grant literal is what the compiler admits a header secret by.
    let data = tempfile::tempdir().unwrap();
    let literal =
        "export const grants = 'secret.keep notes.key\\nsecret.keep auth.access_token';\n";
    fs::write(data.path().join("app.ts"), literal).unwrap();
    let kept = contract::kept_secret_names(data.path());
    assert_eq!(kept, ["notes.key", "auth.access_token"]);
    let record = record(&auth, &kept).unwrap();
    assert_eq!(grants(&record), ["auth.access_token", "notes.key"]);
    // The seed: a record that grants only the `auth` block's secret.
    let only = record.lines().take(FIELDS + 1).collect::<Vec<_>>();
    assert!(!grants(&only.join("\n")).contains(&"notes.key"));
}

#[test]
fn an_account_app_with_delivery_names_the_account_scene() {
    let account = swift_hooks::account_delivery_hooks();
    assert_eq!(
        account.matches("(_ startup: AccountOriginStartup").count(),
        4,
        "{account}"
    );
    assert!(!account.contains("(_ startup: OriginStartup"), "{account}");
    // A view is lent the scene's host and hands it back without closing it; only the scene's
    // own close closes it.
    let hook = |name: &str| {
        account
            .lines()
            .find(|l| l.contains(name))
            .unwrap()
            .to_owned()
    };
    assert!(
        !hook("func lendOriginDelivery").contains("transfer"),
        "{account}"
    );
    assert!(
        !hook("func keepOriginDelivery").contains("detach"),
        "{account}"
    );
    assert!(
        hook("func closeOriginDelivery").contains("detach"),
        "{account}"
    );
    let source = include_str!("../../../account-origin/swift/AccountOriginStartup.swift");
    for needle in [
        "originDeliveryPlan($0)",
        "keepOriginDelivery(self, from: $0)",
        "lendOriginDelivery(self, to: $0)",
        "closeOriginDelivery(self)",
    ] {
        assert!(
            source.contains(needle),
            "AccountOriginStartup.swift names {needle}"
        );
    }
}

#[test]
fn account_sources_require_the_selected_account_archive() {
    let app = account_app(true);
    let source = app.path().join("app.contract");
    let compile = || {
        origin::compile_for_build(
            None,
            &source,
            origin::Target::Standalone(app.path(), false),
            false,
            |errors| contract::format_compile_errors(&errors).into(),
        )
    };
    let (mapped, origin) = compile().unwrap();
    let missing = origin::admit_mapped(&mapped, None, Failure::Check)
        .unwrap_err()
        .to_string();
    for name in ["exactAccount", "exactSignIn", "exactSignOut"] {
        assert!(missing.contains(name), "{missing}");
    }
    origin::admit_mapped(&mapped, origin.as_ref(), Failure::Check).unwrap();
    let origin = origin.unwrap();
    origin.check_view(false, true).unwrap();
    assert!(origin.check_view(false, false).is_err());

    // A URL opener that waits for a reply is unavailable on every UIKit product.
    let text = fs::read_to_string(&source)
        .unwrap()
        .replace("column:", "column id=\"status\":")
        .replace(
            "  action signIn:",
            "  action signIn:\n    openURL(\"https://example.com/\", \"status\")",
        );
    fs::write(&source, text).unwrap();
    let (mapped, origin) = compile().unwrap();
    let error = origin::admit_mapped(&mapped, origin.as_ref(), Failure::Check)
        .unwrap_err()
        .to_string();
    assert!(error.contains("command.openURL.reply"), "{error}");
    let compiled = contract::compile_path_collection_mapped(&source).unwrap();
    let check = origin::admit_ios_collection(&source, compiled)
        .err()
        .unwrap();
    assert!(
        check.to_string().contains("command.openURL.reply"),
        "{check}"
    );
}

#[test]
fn a_pkce_manifest_alone_explains_the_account_partition_requirement() {
    let app = account_app(true);
    let source = app.path().join("app.contract");
    fs::write(
        &source,
        "component App:\n  resource account = exactAccount()\n  view:\n    text account.state\n",
    )
    .unwrap();
    let error = build_app_from(Options::release(true), "account", &source).unwrap_err();
    let reason = error.to_string();
    assert!(
        reason.contains("exactAccount") && reason.contains("partition account keep-sealed"),
        "{reason}"
    );
}

fn account_build() -> (exact_plan::Plan, contract::SourceMap, origin::Origin) {
    let app = root().join("contract/tests/fixtures/account");
    let ((plan, map), origin) = origin::compile_for_build(
        None,
        &app.join("app.contract"),
        origin::Target::Standalone(&app, false),
        false,
        |errors| contract::format_compile_errors(&errors).into(),
    )
    .unwrap();
    (
        plan,
        map,
        origin.expect("the account app is an origin product"),
    )
}

#[test]
fn account_development_sites_match_the_running_collection_plan() {
    let (plan, map, origin) = account_build();
    let bytes = plan.encode();
    let sites = development_sites(&map, &bytes, Some(&origin)).unwrap();
    let running = exact_engine_origin::Collecting::running_plan(&origin.envelope).unwrap();
    contract::SourceMap::read_development_table(&sites, &running.encode()).unwrap();
    assert!(contract::SourceMap::read_development_table(&sites, &bytes).is_err());
}

#[test]
fn account_development_sites_follow_the_mounted_view() {
    let (plan, _, origin) = account_build();
    let inputs =
        CapturedInputs::for_plan(&plan, crate::selection::clock(&plan), true, false, false);
    assert!(inputs.is_some());
    let symbol = swift_link::sites_symbol(Some(&origin), inputs, false);
    let check = |entry: &str, development| {
        let mut symbols = format!("T _{entry}\n");
        let binary: &[u8] = if development {
            symbols += "t +[C ownURL]\nt +[C revisionWork]\nt +[C sceneDidBecomeActive]\n";
            b"--open-own-url"
        } else {
            b""
        };
        publication::verify_executable_markers(
            &crate::selection::SymbolIndex::parse(&symbols).unwrap(),
            binary,
            publication::MarkerExpectations {
                flavor: if development {
                    "development"
                } else {
                    "release"
                },
                platform: "simulator",
                development,
                reference: false,
                resident: false,
                launch_marks: false,
                notes_checks: false,
                observed: false,
                own_observed: false,
                admits_canvas: false,
                sites_symbol: &symbol,
            },
        )
    };
    let account = "exact_account_view_development_sites";
    assert!(HOOKS.contains(&format!(
        "let exact_session_development_sites = {account}\n"
    )));
    assert!(C_HEADER.contains(&format!("bool {account}(")));
    check(account, true).unwrap();
    for (entry, development) in [
        (account, false),
        ("exact_clock_shown_development_sites", true),
    ] {
        let error = check(entry, development).unwrap_err().to_string();
        assert!(error.contains(account), "{error}");
    }
}

#[test]
fn an_account_product_links_its_own_archive_in_place_of_the_sign_in_archive() {
    let (_, _, origin) = account_build();
    assert_eq!(origin.view_prefix(), "exact_account_view_");
    // Its door sends the app's requests, so the request carrier is not linked beside it.
    assert!(!transport(true, Some(&origin)));
    assert!(transport(true, None) && !transport(false, None));
    let mut args = Vec::new();
    link(&mut args, true, Some(&origin), true).unwrap();
    assert_eq!(
        args,
        [
            "-framework",
            "Security",
            "-Xlinker",
            "-u",
            "-Xlinker",
            auth::START
        ]
    );
    // A field of an account product binds the account view's entries, never another origin's.
    let (mut header, mut swift) = (String::new(), String::new());
    captured_inputs::emit_field_entries(
        &mut Vec::new(),
        &mut header,
        &mut swift,
        captured_inputs::FieldEntries {
            origin: Some(origin.view_prefix()),
            canvas: false,
            selected: None,
            companion: false,
            submit: false,
            completion: false,
            commands: true,
            autofocus: true,
            image_queue_probe: false,
            secure: false,
            shown: true,
        },
    );
    let bound = "let exact_session_field_edit_queued = exact_account_view_field_edit_queued\n";
    assert!(swift.contains(bound), "{swift}");
    assert!(!swift.contains("exact_origin_view_") && !header.contains("exact_origin_view_"));
    let declared = include_str!("../../../account-origin/include/exact_apple_account_origin.h");
    assert!(declared.contains("bool exact_account_view_field_edit_queued(void *view, uint32_t node, uint32_t generation);"));
}

/// The signed account fixture with `edits` applied to its source, once each, and a field the
/// session's own entries carry: a value with one `input` handler.
fn account_app_with(edits: &[(&str, &str)]) -> tempfile::TempDir {
    let app = account_app(true);
    let path = app.path().join("app.contract");
    let field = [
        ("component Notebook:\n", "component Notebook:\n  state draft = \"\"\n"),
        ("  action signIn:\n", "  action typeTitle(v: string):\n    draft = v\n  action signIn:\n"),
        (
            "      button \"Sign in\" press=signIn\n",
            "      input value=draft input=typeTitle aria-label=\"Title\"\n      button \"Sign in\" press=signIn\n",
        ),
    ];
    let source =
        field
            .iter()
            .chain(edits)
            .fold(fs::read_to_string(&path).unwrap(), |source, (from, to)| {
                assert_eq!(source.matches(from).count(), 1, "{from}");
                source.replacen(from, to, 1)
            });
    fs::write(&path, source).unwrap();
    app
}

/// What `select` answers for the fixture with `edits`.
fn selected(edits: &[(&str, &str)]) -> std::result::Result<Option<Account>, String> {
    let app = account_app_with(edits);
    let plan = collection(app.path()).expect("the fixture compiles");
    select(app.path(), &plan)
}

#[test]
fn an_account_app_using_what_the_account_archive_lacks_is_refused_at_build() {
    // A field with a value and one input handler is the session's own: the app is admitted.
    assert!(selected(&[]).unwrap().is_some());
    let input = "input value=draft input=typeTitle";
    let cases: &[(&[(&str, &str)], &str)] = &[
        (
            &[
                ("type Note = {", "type Insets = { top: number }\ntype ScrollFact = { adjustedContentInset: Insets }\ntype Box = { scroll: ScrollFact? }\ntype Note = {"),
                ("  resource account =", "  resource box = exactGeometry(\"port\") as shape Box\n  resource account ="),
                ("list virtualized=true", "list id=\"port\" virtualized=true"),
            ],
            "scroll geometry",
        ),
        (&[(input, "input value=draft input=typeTitle submit=signIn")], "`submit`"),
        (&SVG, "`svg`"),
        (&[("    column:", "    column:\n      dialog id=\"confirm\" aria-label=\"Confirm\":\n        text \"Confirm\"")], "dialogs"),
        (&[("    column:", "    column keydown=typeTitle:")], "keyboard event"),
        (&[("    column:", "    column:\n      view role=\"separator\" tabindex=0 keydown=typeTitle")], "separator"),
        (&[(input, "input value=draft input=typeTitle change=typeTitle")], "both `input` and `change`"),
        (&[(input, "input value=draft change=typeTitle")], "a field other than"),
        (
            &[(
                "      button \"Sign out\" press=signOut\n",
                "      column height=40 gesture=\"tap(taps=2)\" dblclick=signOut testId=\"twice\"\n        text \"Twice\"\n",
            )],
            "gestures",
        ),
        (
            &[
                ("  action signOut:\n", "  action point(hovered: bool):\n    draft = \"\"\n  action signOut:\n"),
                ("button \"Sign out\" press=signOut", "button \"Sign out\" press=signOut hover=point"),
            ],
            "`hover`",
        ),
    ];
    for &(edits, named) in cases {
        let app = account_app_with(edits);
        let source = app.path().join("app.contract");
        let compiled = contract::compile_path_collection_mapped(&source).unwrap();
        if matches!(named, "`svg`" | "dialogs" | "gestures") {
            assert!(select(app.path(), &compiled.plan)
                .unwrap_err()
                .contains(named));
            origin::admit_ios_collection(&source, compiled).unwrap();
            assert!(super::selected(app.path()).unwrap().is_some());
            continue;
        }
        let checked = origin::admit_ios_collection(&source, compiled)
            .err()
            .expect(named);
        let built = origin::compile_for_build(
            None,
            &source,
            origin::Target::Standalone(app.path(), false),
            false,
            |errors| contract::format_compile_errors(&errors).into(),
        )
        .err()
        .expect(named);
        let check = checked.outcome();
        let build = built.outcome();
        let finding = &check.findings[0];
        assert_eq!(finding.message, build.findings[0].message);
        assert_eq!(finding.range, build.findings[0].range);
        let range = finding.range.as_ref().unwrap();
        let text = fs::read_to_string(source).unwrap();
        assert_eq!(&text[range.start..range.end], "collection");
        let refused = &finding.message;
        assert!(
            refused.contains(named) && refused.contains("`notes`") && refused.contains("Remove"),
            "{named}: {refused}"
        );
    }
}

/// A drawing in the account view must keep the partition's own scroll reports.
const SVG: [(&str, &str); 1] = [(
    "      button \"Sign out\" press=signOut\n",
    "      button \"Sign out\" press=signOut\n      svg width=24 height=24 viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" aria-label=\"Plus\"\n        path d=\"M12 5v14M5 12h14\"\n",
)];

/// Whether `lacking` names a submit handler and a vector drawing of an account app, and
/// nothing of an account app whose field is the session's own.
fn lacking_law(lacking: fn(&exact_plan::Plan) -> Vec<&'static str>) -> bool {
    let plan = |edits: &[(&str, &str)]| collection(account_app_with(edits).path()).unwrap();
    let submit = [(
        "input value=draft input=typeTitle",
        "input value=draft input=typeTitle submit=signIn",
    )];
    let named = |edits: &[(&str, &str)], what: &str| {
        lacking(plan(edits).plan()).iter().any(|w| w.contains(what))
    };
    named(&submit, "`submit`") && named(&SVG, "`svg`") && lacking(plan(&[]).plan()).is_empty()
}

#[test]
fn seeded_account_selection_ignoring_the_archive_is_refused() {
    assert!(lacking_law(|plan| unsupported(plan, false)));
    // Keep the vector drawing check independent of the input check.
    fn admitting(_: &exact_plan::Plan) -> Vec<&'static str> {
        Vec::new()
    }
    fn admitting_vectors(plan: &exact_plan::Plan) -> Vec<&'static str> {
        let mut lacking = unsupported(plan, false);
        lacking.retain(|what| !what.contains("`svg`"));
        lacking
    }
    assert!(!lacking_law(admitting), "the check passed the seed");
    assert!(
        !lacking_law(admitting_vectors),
        "the check passed a vector drawing"
    );
}

fn account_entitlements(identifier: &str) -> exact_apple_stamp::plist::Entitlements {
    exact_apple_stamp::plist::Entitlements::new(
        &Default::default(),
        identifier,
        exact_apple_stamp::SdkTarget::Simulator,
        true,
        false,
        true,
    )
}

/// An account product's Simulator link puts the Keychain's entitlements, naming the app's own
/// identifier, in the two sections the Simulator reads, from files beside the bundle.
#[test]
fn an_account_products_simulator_link_carries_its_keychain_entitlements() {
    if !Path::new("/usr/bin/derq").exists() {
        return eprintln!("skipped: no derq on this host");
    }
    let out = tempfile::tempdir().unwrap();
    let mut args = Vec::new();
    entitle(
        &mut args,
        &out.path().join("Hello.app"),
        &account_entitlements("org.example.notes"),
    )
    .unwrap();
    let xml = out.path().join("Keychain.entitlements");
    let plist = fs::read_to_string(&xml).unwrap();
    for key in ["application-identifier", "keychain-access-groups"] {
        assert!(plist.contains(&format!("<key>{key}</key>")), "{plist}");
    }
    assert_eq!(
        plist.matches("<string>org.example.notes</string>").count(),
        2
    );
    let der = out.path().join("Keychain.entitlements.der");
    let encoded = fs::read(&der).unwrap();
    assert!(encoded.windows(17).any(|w| w == b"org.example.notes"));
    let sections: Vec<_> = args
        .chunks(8)
        .map(|c| (c[1].as_str(), c[3].as_str(), c[5].as_str(), c[7].clone()))
        .collect();
    assert_eq!(
        sections,
        [
            (
                "-sectcreate",
                "__TEXT",
                "__entitlements",
                xml.display().to_string()
            ),
            (
                "-sectcreate",
                "__TEXT",
                "__ents_der",
                der.display().to_string()
            ),
        ]
    );
}

/// An identifier that would escape the entitlements' XML, or name no group, is refused before
/// anything is written.
#[test]
fn an_identifier_that_is_not_a_bundle_identifier_is_refused_before_the_entitlements() {
    let out = tempfile::tempdir().unwrap();
    for identifier in [
        "org.exact.<bad>&",
        "org.exact.\"q\"",
        "org.exact.it's",
        "org exact",
        "",
    ] {
        let mut args = Vec::new();
        let why = entitle(
            &mut args,
            &out.path().join("Hello.app"),
            &account_entitlements(identifier),
        )
        .unwrap_err();
        assert!(why.to_string().contains("is not letters, digits"), "{why}");
        assert!(args.is_empty(), "{identifier:?}");
        assert!(
            !out.path().join("Keychain.entitlements").exists(),
            "{identifier:?}"
        );
    }
}

#[test]
fn account_origin_refuses_client_id_newline_injection_and_bundled_ibc() {
    // 1. Newline / CR / NUL in auth.clientId is refused by Manifest::auth() and account_origin::record().
    for bad_client_id in [
        "legit\ncom.hijack.example:/cb",
        "legit\rcom.hijack.example:/cb",
        "legit\0id",
    ] {
        let app = account_app(true);
        let manifest_path = app.path().join("app.json");
        let mut json: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&manifest_path).unwrap()).unwrap();
        json["auth"]["clientId"] = serde_json::Value::String(bad_client_id.into());
        fs::write(&manifest_path, serde_json::to_string_pretty(&json).unwrap()).unwrap();
        let read_res = contract::Manifest::read(app.path());
        assert!(
            read_res.is_err() || read_res.unwrap().auth().is_err(),
            "Manifest::read / Manifest::auth must refuse control character in clientId: {bad_client_id:?}"
        );

        let direct = contract::AuthManifest {
            issuer: "https://id.example".into(),
            authorization_endpoint: "https://id.example/authorize".into(),
            token_endpoint: "https://id.example/token".into(),
            user_info_endpoint: None,
            apple_client: None,
            client_id: bad_client_id.into(),
            scopes: vec!["openid".into()],
            callback: "com.exact.notebook:/oauth".into(),
            secret: "auth.access_token".into(),
        };
        assert!(
            record(&direct, &[]).is_err(),
            "account_origin::record must refuse control character in clientId: {bad_client_id:?}"
        );
    }

    // A loose sidecar cannot select the account carrier.
    let app = account_app(true);
    fs::write(app.path().join("app.ibc"), b"stub").unwrap();
    let err = super::selected(app.path()).unwrap_err();
    assert!(
        err.contains("app.ibc"),
        "expected app.ibc refusal, got: {err}"
    );
}

#[test]
fn a_second_resource_is_bound_to_a_distinct_origin_in_the_record() {
    let app = account_app(true);
    let path = app.path().join("app.json");
    let mut manifest: serde_json::Value =
        serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    manifest["auth"]["userInfoEndpoint"] = "https://id.example/me".into();
    manifest["auth"]["resource"] = "https://api.example/notes".into();
    manifest["auth"]["apple"] = serde_json::json!({"additionalClients":[{"clientId":"catalog","resource":"https://API.example:443/catalog"}]});
    fs::write(&path, serde_json::to_vec(&manifest).unwrap()).unwrap();
    assert!(
        matches!(contract::Manifest::read(app.path()), Err(reason) if reason.contains("distinct origins"))
    );
    manifest["auth"]["apple"]["additionalClients"][0]["resource"] =
        "https://catalog.example/items".into();
    fs::write(&path, serde_json::to_vec(&manifest).unwrap()).unwrap();
    let plan = collection(app.path()).unwrap();
    let selected = select(app.path(), &plan).unwrap().unwrap();
    assert!(selected.record.ends_with("userinfo https://id.example/me\nclient https://catalog.example/items catalog\nauth.access_token"));
}

#[test]
fn provider_record_keeps_the_resource_and_separates_user_info_from_grants() {
    let app = account_app(true);
    let path = app.path().join("app.json");
    let mut manifest: serde_json::Value =
        serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    manifest["auth"]["userInfoEndpoint"] = "https://id.example/me".into();
    manifest["auth"]["resource"] = "https://api.example/notes".into();
    fs::write(path, serde_json::to_vec(&manifest).unwrap()).unwrap();
    let plan = collection(app.path()).unwrap();
    let selected = select(app.path(), &plan).unwrap().unwrap();
    assert!(selected
        .record
        .contains("authorize?resource=https%3A%2F%2Fapi.example%2Fnotes\n"));
    assert!(selected
        .record
        .ends_with("openid profile\nuserinfo https://id.example/me\nauth.access_token"));
}

#[test]
fn account_product_accepts_bundled_typescript_and_images_together() {
    let app = account_app_with(&[
        ("  resource account =", "  resource greeting = welcome() as shape Profile else empty(subject=\"\")\n  resource account ="),
        ("      button \"Sign in\"", "      text greeting.subject\n      image \"symbol:sf/star.fill\" width=40 height=40 aria-label=\"Star\"\n      button \"Sign in\""),
    ]);
    fs::write(
        app.path().join("app.ts"),
        "export function welcome() { return {subject: 'Ready'} }",
    )
    .unwrap();
    assert!(super::selected(app.path()).unwrap().is_some());
    fs::remove_file(app.path().join("app.ts")).unwrap();
    assert!(super::selected(app.path()).unwrap_err().contains("welcome"));
}

#[test]
fn account_files_require_the_storage_grant_and_standard_shape() {
    let app = account_app_with(&[
        ("  resource account =", "  resource greeting = welcome() as shape Profile else empty(subject=\"\")\n  resource account ="),
        ("      button \"Sign in\"", "      text greeting.subject\n      button \"Sign in\""),
    ]);
    let dir = app.path();
    let module = dir.join("modules/storage");
    for (file, content) in exact_module_schema::local::install::files("storage").unwrap() {
        let path = module.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }
    fs::write(
        dir.join("app.ts"),
        r#"import {listFiles} from "local/storage";
export async function welcome() { return {subject: (await listFiles({cache:false})).join(",")} }"#,
    )
    .unwrap();
    let path = dir.join("app.json");
    let mut m: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    m["packages"] = serde_json::json!(["local/storage"]);
    fs::write(&path, m.to_string()).unwrap();
    assert!(super::selected(dir).unwrap_err().contains("storage.files"));
    m["grants"] = serde_json::json!(["storage.files"]);
    fs::write(&path, m.to_string()).unwrap();
    assert!(super::selected(dir).unwrap().is_some());
    let schema = module.join("module.contract");
    fs::write(
        &schema,
        fs::read_to_string(&schema)
            .unwrap()
            .replace("removeFile", "erase"),
    )
    .unwrap();
    assert!(super::selected(dir).is_err());
}

#[test]
fn ios_account_confirmation_and_chart_keep_the_partition() {
    let confirm = (
        "  action signOut:",
        "  action confirm:\n    showModal(\"confirm\")\n  action signOut:",
    );
    let modal = ("    column:", "    column:\n      dialog id=\"confirm\" role=\"alertdialog\" aria-label=\"Sign out?\":\n        button \"Continue\" press=signOut commandfor=\"confirm\" command=\"close\"\n      button \"Confirm\" press=confirm");
    let app = account_app_with(&[SVG[0], confirm, modal]);
    assert!(super::selected(app.path()).unwrap().is_some());
    let entry = app.path().join("app.contract");
    let compiled = contract::compile_path_collection_mapped(&entry).unwrap();
    super::super::origin::admit_ios_collection(&entry, compiled).unwrap();
}

#[test]
fn account_sharing_and_copy_use_the_current_mount() {
    let app = account_app_with(&[
        (
            "  action signOut:",
            r#"  action copy:
    copyText("Note")
  action sendNote:
    share(text="Note")
  action signOut:"#,
        ),
        (
            "    column:",
            r#"    column:
      button "Copy" press=copy
      button "Share" press=sendNote"#,
        ),
    ]);
    let path = app.path().join("app.json");
    let mut manifest: serde_json::Value =
        serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    manifest["packages"] = serde_json::json!([exact_pkg_clipboard::schema().package_id]);
    manifest["grants"] = serde_json::json!(["clipboard.write"]);
    fs::write(path, manifest.to_string()).unwrap();
    let collection =
        contract::compile_path_collection_mapped(&app.path().join("app.contract")).unwrap();
    let plan = collection.plan.plan();
    assert!(super::super::clipboard::select(plan, &manifest, false).unwrap());
    manifest["grants"] = serde_json::json!([]);
    assert!(super::super::clipboard::select(plan, &manifest, false).is_err());
    let mut commands = super::super::sharing::select(plan, false, true, false).unwrap();
    commands.origin = Some("exact_account_view_");
    let mut swift = String::new();
    super::super::sharing::emit(None, commands, &mut vec![], &mut String::new(), &mut swift);
    assert!(swift.contains("= exact_account_view_acknowledge_host_commands"));
    assert!(swift.contains("= exact_account_view_take_host_commands"));
}

#[test]
fn associated_domains_resident_refusal_names_a_supported_link() {
    let out = tempfile::tempdir().unwrap();
    let dir = out.path();
    let manifest = serde_json::json!({"app":{"id":"org.example.test","name":"Test"},
        "host":{"ios":{"associatedDomains":["applinks:example.org"]}}});
    fs::write(dir.join("app.json"), manifest.to_string()).unwrap();
    for (view, command) in [
        (r#"text "Test""#, "exact build ios --sdk simulator"),
        (
            r#"image "symbol:sf/star.fill" aria-label="Favourite""#,
            "exact-apple-tool build simulator --app ./app.contract development core",
        ),
    ] {
        fs::write(
            dir.join("app.contract"),
            format!("component Test:\n  view:\n    {view}\n"),
        )
        .unwrap();
        let refusal = resident::Resident::preflight("domains", dir).unwrap_err();
        assert!(refusal.to_string().contains(command), "{view}: {refusal}");
    }
}

#[cfg(target_os = "macos")]
#[test]
fn associated_domains_reach_the_simulator_and_device_signers() {
    use exact_apple_stamp::SdkTarget::{Device, Simulator};
    use serde_json::json;

    let out = tempfile::tempdir().unwrap();
    let dir = out.path();
    let manifest = json!({"app":{"id":"org.example.test","name":"Test"},
        "host":{"ios":{"associatedDomains":["applinks:example.org","webcredentials:example.org"]}}});
    fs::write(dir.join("app.json"), manifest.to_string()).unwrap();
    let app = contract::Manifest::read(dir).unwrap();
    let packages = native_views::local::Packages::default();
    let grants = |sdk, dev| packages.ios_entitlements(&app, "org.example.test", sdk, dev, false);
    let simulator = grants(Simulator, true);
    let mut args = Vec::new();
    let sections =
        swift_link::entitle_simulator(&mut args, &out.path().join("Test.app"), true, &simulator)
            .unwrap();
    let inputs = json!({
        "manifest": app.json,
        "link": args,
        "simulator": simulator.plist(false),
        "device": grants(Device, true),
        "release": grants(Device, false).plist(false),
    });
    // Captured, because its test lines would otherwise split those of the tests beside this one.
    let checked = std::process::Command::new("/usr/bin/python3")
        .arg("-IB")
        .arg(root().join("cli/tests/build_ios/development.py"))
        .arg("domains")
        .arg(inputs.to_string())
        .output()
        .unwrap();
    sections.remove().unwrap();
    assert!(
        checked.status.success(),
        "{}",
        String::from_utf8_lossy(&checked.stderr)
    );
}

#[test]
fn account_composition_selects_only_available_entries() {
    for (from, to, name) in [
        (
            "typeTitle(v: string)",
            "typeTitle(v: string, e: InputEvent)",
            "InputEvent",
        ),
        (
            "input=typeTitle",
            "compositionend=typeTitle",
            "compositionend",
        ),
    ] {
        let app = account_app_with(&[(from, to)]);
        let error = super::selected(app.path()).unwrap_err();
        assert!(error.contains(name), "{error}");
    }
}
