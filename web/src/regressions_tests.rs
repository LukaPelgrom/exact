use super::*;
use exact_op::Verdict;

pub(super) fn fixture(source: &str) -> (tempfile::TempDir, Build) {
    let temp = tempfile::tempdir().unwrap();
    let app = temp.path().join("app");
    std::fs::create_dir(&app).unwrap();
    std::fs::write(
        app.join("app.json"),
        r#"{"name":"Test","app":{"id":"dev.exact.test","name":"Test"}}"#,
    )
    .unwrap();
    std::fs::write(app.join("app.contract"), source).unwrap();
    let request = Build {
        app,
        out: temp.path().join("site"),
        development: true,
        fragment: None,
    };
    (temp, request)
}

pub(super) fn refused(request: &Build, feature: &str) -> Diagnostic {
    let result = build(request);
    assert_eq!(result.verdict, Verdict::Findings, "{:?}", result.findings);
    let d = result.findings.into_iter().next().unwrap();
    assert_eq!(d.id, "web.static-required", "{d:?}");
    assert!(d.message.contains(feature), "{d:?}");
    assert!(!request.out.exists());
    d
}

#[test]
fn web_admits_the_photo_picker_and_refuses_library_access_at_the_call() {
    let picker = include_str!("../../modules/packages/photos/tests/picker.contract");
    let (_temp, request) = fixture(picker);
    let entry = request.app.join("app.contract");
    let plan = contract::compile_path(&entry).unwrap();
    let packages: Vec<_> = plan.package_extensions().into_values().collect();
    let manifest = |grants: &[&str]| {
        let value = json!({
            "app": {"id": "dev.exact.test", "name": "Test"},
            "packages": packages,
            "grants": grants
        });
        std::fs::write(request.app.join("app.json"), value.to_string()).unwrap();
    };
    manifest(&[]);
    assert!(check_source(&entry, picker).is_empty());

    manifest(&["photos.library"]);
    let query = picker
        .replace("pickMedia,", "queryLibrary as browse,")
        .replace("pickMedia()", "browse()");
    let findings = check_source(&entry, &query);
    assert_eq!(findings.len(), 1, "{findings:?}");
    let error = &findings[0];
    assert_eq!(error.id, "contract-module-target-unsupported");
    assert!(error.message.contains("queryLibrary") && error.message.contains("pickMedia"));
    let at = error.range.as_ref().unwrap();
    assert_eq!(at.file, "app.contract");
    assert_eq!(at.start, query.find("browse()").unwrap());
    assert_eq!(&query[at.start..at.end], "browse");
}

#[test]
fn routed_share_target_reaches_the_linked_web_manifest() {
    let (_temp, mut request) = fixture(
        r#"routes nav:
  home "/" render=build
  inbox "/share" render=build
  folder "/box/:id" render=build pages=["saved"]
component App:
  view:
    text top(nav).name
"#,
    );
    request.development = false;
    let app = &request.app;
    std::fs::create_dir(app.join("assets")).unwrap();
    std::fs::write(app.join("assets/icon.svg"), "<svg/>").unwrap();
    let mut manifest = json!({
        "app": {"id": "dev.exact.test", "name": "Test"},
        "start_url": "/",
        "icons": [{"src": "assets/icon.svg"}],
        "share_target": {
            "action": "/share",
            "params": {"title": "subject", "text": "body", "url": "link"},
            "apple": {"postTitle": "Device"}
        }
    });
    let publish = |input: &serde_json::Value| {
        std::fs::write(app.join("app.json"), input.to_string()).unwrap();
        prepare(&request)
    };
    let linked_manifest = |site: &Prepared| {
        let html = std::str::from_utf8(&site.files["share/index.html"]).unwrap();
        let (_, href) = html.split_once(r#"rel="manifest" href="/"#).unwrap();
        let path = href.split_once('"').unwrap().0;
        serde_json::from_slice::<serde_json::Value>(&site.files[path]).unwrap()
    };
    let site = publish(&manifest).unwrap();
    assert!(site.warnings.is_empty(), "{:?}", site.warnings);
    assert_eq!(
        linked_manifest(&site)["share_target"],
        json!({
            "action": "/share", "method": "GET", "enctype": "application/x-www-form-urlencoded",
            "params": {"title": "subject", "text": "body", "url": "link"}
        })
    );
    let mut plain = manifest.clone();
    plain.as_object_mut().unwrap().remove("share_target");
    assert!(linked_manifest(&publish(&plain).unwrap())
        .get("share_target")
        .is_none());

    let refused = |input: &serde_json::Value, field: &str| {
        let Err(errors) = publish(input) else {
            panic!("Expected a refusal for {field} in {input}");
        };
        assert!(errors[0].message.contains(field), "{errors:?}");
    };
    for key in ["icons", "start_url"] {
        let mut missing = manifest.clone();
        missing.as_object_mut().unwrap().remove(key);
        refused(&missing, key);
    }
    manifest["share_target"]["action"] = "/share/".into();
    refused(&manifest, "share_target.action");
    manifest["share_target"]["action"] = r"/share\..\share".into();
    refused(&manifest, "same-origin");
    manifest["share_target"]["action"] = "/box/missing".into();
    refused(&manifest, "share_target.action");

    manifest["share_target"] = json!({
        "action": "/box/saved", "method": "POST", "enctype": "multipart/form-data",
        "params": {"text": "caption", "files": [{"name": "photo", "accept": "image/png"}]}
    });
    let site = publish(&manifest).unwrap();
    assert_eq!(
        linked_manifest(&site)["share_target"],
        json!({
            "action": "/box/saved", "method": "GET", "enctype": "application/x-www-form-urlencoded",
            "params": {"text": "caption"}
        })
    );
    assert_eq!(site.warnings[0].id, "web.share-target-get");
    manifest["share_target"]["params"] =
        json!({"files": [{"name": "photo", "accept": "image/png"}]});
    refused(&manifest, "share_target.params");
    manifest["share_target"]["params"] = json!({"title": "data", "text": "data"});
    refused(&manifest, "distinct names");
}

#[test]
fn seeded_muted_projection_leaves_mounted_references_untouched() {
    let references = include_str!("mounted-references.js");
    for (muted, data, unmute) in [
        ("quiet", false, "node.muted=false;}else "),
        ("quiet", true, "node.muted=false;continue;"),
        ("true", false, ""),
    ] {
        let compiled = contract::compile(&format!(
            "component App\n  state quiet = true\n  view\n    video muted={muted}\n"
        ))
        .unwrap();
        let plan = crate::plan::Plan::new(&compiled);
        if data {
            crate::expr::Helper::Data.require(&plan);
        }
        let writer =
            crate::bindings::data_resource_patch(&plan, include_str!("resource.js")).unwrap();
        let mut runtime = format!("{references}{writer}");
        projection::nodes::runtime(&plan, &mut runtime).unwrap();
        assert!(runtime.starts_with(references));
        assert!(runtime.contains("if(name==='muted')node.muted=true;"));
        assert_eq!(
            runtime.matches("node.muted=false").count(),
            usize::from(muted == "quiet")
        );
        if !unmute.is_empty() {
            assert!(runtime.contains(&format!("if(name==='muted'){unmute}")));
        }
        assert!(projection::nodes::runtime(&plan, &mut writer.repeat(2)).is_err());
    }
}

#[test]
fn stroked_icon_uses_the_published_svg_as_its_mask() {
    use std::fs;
    let source = r#"component App:
  view:
    image("symbol:icon.mark",width=20,height=20,aria-hidden=true)
"#;
    let (_temp, mut request) = fixture(source);
    request.development = false;
    let forma = "forma trial\nicons\n  icon.mark = icon(svg \"icons/mark.svg\")\n";
    let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path fill="none" stroke="#333333" stroke-width="2" d="M2 2 L22 22 L2 22 Z"/></svg>"##;
    fs::write(request.app.join("app.forma"), forma).unwrap();
    fs::create_dir_all(request.app.join("assets/icons")).unwrap();
    fs::write(request.app.join("assets/icons/mark.svg"), svg).unwrap();
    let result = build(&request);
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    let digest = format!("{:x}", Sha256::digest(svg));
    let file = format!("assets/icons/mark.{}.svg", &digest[..12]);
    assert_eq!(fs::read_to_string(request.out.join(&file)).unwrap(), svg);
    let html = fs::read_to_string(request.out.join("index.html")).unwrap();
    assert!(html.contains(&format!("mask=\"url(/{file}) center/contain no-repeat\"")));
    assert!(html.contains("aria-hidden=\"true\"") && !html.contains("<script"));
}

#[test]
fn svg_references_publish_ids_that_css_escapes() {
    let html = crate::expr_tests::build(
        r#"component References:
  view:
    column:
      svg width=40 height=20:
        path d="M0 0L20 10" fill="url('#soft shade')" stroke="url('#edge(ink') currentcolor"
          marker-end="url('#arrow head')" mask="url('#soft mask')"
"#,
    )
    .unwrap();
    for css in [
        r"fill:url(#soft\20 shade)",
        r"stroke:url(#edge\(ink) currentcolor",
        r"marker-end:url(#arrow\20 head)",
        r"mask:url(#soft\20 mask)",
    ] {
        assert!(html.contains(css), "{css} in {html}");
    }
}

#[test]
fn mutable_background_resolves_forma_tokens_in_the_snapshot_and_script() {
    use crate::component_factories::component_dom;

    let html = crate::expr_tests::build(
        r##"theme:
  ocean="#123456"
  sky="#abcdef"
  unused="#fedcba"

component App:
  state fill = "ocean"
  action change:
    fill = "sky"
  view:
    column:
      button "Change" press=change
      view background-color=fill
"##,
    )
    .unwrap();
    let (snapshot, _) = html.rsplit_once("<script>").unwrap();
    assert!(snapshot.contains("background-color:#123456"));
    assert!(!html.contains("#fedcba"));
    component_dom::run(
        &component_dom::extract_scripts(&html),
        r#"
const swatch = root.firstElementChild.children[1];
function expectColor(hex) {
  const style = swatch.getAttribute('style');
  if (!style.includes('background-color:' + hex)) throw Error(style);
}
expectColor('#123456');
buttons(root)[0].onclick(ev());
expectColor('#abcdef');
"#,
    );
}

#[test]
fn conditional_badge_tints_publish_the_payload_of_each_present_arm() {
    let source = include_str!("../tests/fixtures/viewport/tints.contract");
    let html = crate::expr_tests::build(source).unwrap();
    assert!(html.contains(">Token<") && html.contains(">Hex<"));
}

#[test]
fn badge_selects_only_custom_contrast() {
    let badge = r#"use Badge from "exact:content"
component App:
  view:
    Badge(label="Full", tint=some("-exact-system-orange"))
"#;
    let html = crate::expr_tests::build(badge).unwrap();
    assert!(html.contains(">Full<"));
    assert!(html.contains("(prefers-contrast: custom)"));
    assert!(!html.contains("(prefers-contrast: more)"));
    assert!(!html.contains("(prefers-contrast: less)"));

    let source = include_str!("../tests/fixtures/viewport/contrast.contract");
    let wrong = source.replace("prefersContrast: string", "prefersContrast: number");
    let (_temp, request) = fixture(&wrong);
    refused(&request, "declare viewport.prefersContrast as string");

    let motion = include_str!("../tests/fixtures/viewport/motion.contract");
    let html = crate::expr_tests::build(motion).unwrap();
    assert!(html.contains("prefers-reduced-motion"));
    assert!(!html.contains("prefers-contrast"));
}

#[test]
fn resource_used_by_later_node_names_its_declaration() {
    let source = "component App\n  resource answer = load() as shape string\n  view\n    column\n      text \"First\"\n      text answer\n";
    let (_temp, request) = fixture(source);
    let d = refused(&request, "resource");
    let range = d.range.unwrap();
    assert_eq!(&source[range.start..range.end], "resource");
    assert!(!d.message.contains("Node 0"));
}

#[test]
fn refused_commands_point_to_each_authored_call_in_shared_and_inlined_bodies() {
    let source = r#"component App:
  action copyPair:
    copyText("x")
    copyText("x")
  action run:
    copyPair()
  action first:
    copyText("x")
  action second:
    copyText("x")
  view:
    column:
      button "Pair" press=run
      button "First" press=first
      button "Second" press=second
"#;
    let (_temp, request) = fixture(source);
    let result = build(&request);
    assert_eq!(result.verdict, Verdict::Findings, "{:?}", result.findings);
    let mut ranges = result
        .findings
        .iter()
        .map(|finding| {
            assert!(finding.message.contains("copyText"), "{finding:?}");
            let range = finding.range.as_ref().unwrap();
            (range.start, &source[range.start..range.end])
        })
        .collect::<Vec<_>>();
    ranges.sort_unstable();
    assert_eq!(ranges, source.match_indices("copyText").collect::<Vec<_>>());
}

#[test]
fn copy_text_uses_the_granted_clipboard_writer_only_when_reachable() {
    use exact_pkg_clipboard::PACKAGE_ID;

    let source = r#"app App uses [clipboard]
component App:
  state title = "Tea"
  action copy:
    copyText(title)
  view:
    button "Copy" press=copy
"#;
    let (_temp, request) = fixture(source);
    let manifest = request.app.join("app.json");
    let grant = |name| {
        serde_json::json!({
            "app":{"id":"dev.exact.copy","name":"Copy"}, "grants":[name]
        })
        .to_string()
    };
    std::fs::write(&manifest, grant("clipboard.read")).unwrap();
    let denial = refused(&request, "copyText");
    assert!(denial.message.contains("clipboard.write"));
    assert!(denial.range.is_some());

    std::fs::write(&manifest, grant("clipboard.write")).unwrap();
    let result = build(&request);
    assert_eq!(result.verdict, Verdict::Pass, "{:?}", result.findings);
    assert!(request
        .out
        .join("exact-pkg/clipboard/clipboard.mjs")
        .is_file());
    assert!(request.out.join("exact-modules.mjs").is_file());

    let shared_source = format!(
        "use writeText from \"{PACKAGE_ID}\"\n{}",
        source
            .replace("[clipboard]", "[clipboard, writeText]")
            .replace(
                "copyText(title)",
                "copyText(title)\n    writeText(text=title)"
            )
    );
    let (_shared, shared) = fixture(&shared_source);
    let mut declared: serde_json::Value = serde_json::from_str(&grant("clipboard.write")).unwrap();
    declared["packages"] = serde_json::json!([PACKAGE_ID]);
    std::fs::write(shared.app.join("app.json"), declared.to_string()).unwrap();
    let result = build(&shared);
    assert_eq!(result.verdict, Verdict::Pass, "{:?}", result.findings);
    let html = std::fs::read_to_string(shared.out.join("index.html")).unwrap();
    assert_eq!(
        html.matches("import(\"./exact-pkg/clipboard/clipboard.mjs\")")
            .count(),
        1
    );
    assert_eq!(
        html.matches("[moduleCommand,[\"clipboard\",\"writeText\",")
            .count(),
        2
    );

    let (_quiet, quiet) = fixture(&source.replace("button \"Copy\" press=copy", "text title"));
    std::fs::write(quiet.app.join("app.json"), grant("clipboard.write")).unwrap();
    let result = build(&quiet);
    assert_eq!(result.verdict, Verdict::Pass, "{:?}", result.findings);
    assert!(!quiet.out.join("exact-pkg").exists());
    assert!(!quiet.out.join("exact-modules.mjs").exists());
}

#[test]
fn sign_in_publishes_only_the_selected_client_id() {
    let package = format!("{}/sign-in", "@exact");
    let apple = "dev.example.notes";
    let google = "notes.apps.googleusercontent.com";
    for (provider, selected, unused) in [("Apple", apple, google), ("Google", google, apple)] {
        let (_temp, request) = fixture(&format!(
            r#"use signInWith{provider}, SignInCredential from "{package}"
component App:
  mutation result as shape SignInCredential
  action signIn:
    send result = signInWith{provider}(nonce="sign-in-test-12345678")
  view:
    button "Sign in" press=signIn
"#
        ));
        let manifest = serde_json::json!({
            "app": {"id": "dev.exact.test", "name": "Test"},
            "packages": [package],
            "grants": [format!("signin.{}", provider.to_lowercase())],
            "config": { (package.clone()): {
                "apple.clientId": apple, "google.serverClientId": google
            }},
        });
        std::fs::write(request.app.join("app.json"), manifest.to_string()).unwrap();
        let result = build(&request);
        assert_eq!(result.verdict, Verdict::Pass, "{:?}", result.findings);
        let html = std::fs::read_to_string(request.out.join("index.html")).unwrap();
        assert!(html.contains(selected), "missing {provider} client ID");
        assert!(
            !html.contains(unused),
            "published unused client ID {unused}"
        );
    }
}

#[test]
fn mutation_completion_can_use_state_the_view_never_reads() {
    let (_temp, request) = fixture(
        r#"source save() -> string:
  url "https://publication.example/save"
  method "POST"
component App:
  state seed = "Saved"
  state prefix = seed + " "
  state message = ""
  mutation result as shape string then finish
  action commit:
    send result = save()
  action finish:
    match result:
      some(value):
        message = prefix + value
      none:
        message = "Failed"
  view:
    button "Save" press=commit
"#,
    );
    let result = build(&request);
    assert_eq!(result.verdict, Verdict::Pass, "{:?}", result.findings);
}

#[test]
fn sending_to_an_http_source_named_copy_text_keeps_the_declared_destination() {
    let (_temp, req) = fixture(
        r#"source copyText(value: string) -> bool:
  url "https://publication.example/saved/{value}"
  method "POST"
component App:
  mutation saved as shape bool
  action copy:
    copyText("clip")
  action save:
    send saved = copyText("outbox")
  view:
    column:
      button "Copy" press=copy
      button "Save" press=save
"#,
    );
    std::fs::write(
        req.app.join("app.json"),
        r#"{"app":{"id":"dev.exact.copy","name":"Copy"},"grants":["clipboard.write"]}"#,
    )
    .unwrap();
    let result = build(&req);
    assert_eq!(result.verdict, Verdict::Pass, "{:?}", result.findings);
    let html = std::fs::read_to_string(req.out.join("index.html")).unwrap();
    assert!(html.contains(r#"send(0,0,["outbox"])"#));
    assert!(html.contains(r#""writeText",[{text:"clip"}]"#));
}

#[test]
fn refused_web_styles_point_to_each_attribute_across_components() {
    let entry = r#"use Other from "./other.contract"
component App:
  view:
    column:
      text "Café" testId="first" -exact-press-opacity=0.5 -exact-layout-transition="500ms ease-in-out"
      Other()
"#;
    let other = r#"component Other:
  view:
    text "Imported" -exact-press-opacity=0.5
"#;
    let (_temp, mut request) = fixture(entry);
    std::fs::write(request.app.join("other.contract"), other).unwrap();
    for development in [false, true] {
        request.development = development;
        let result = build(&request);
        assert_eq!(result.verdict, Verdict::Findings, "{:?}", result.findings);
        let mut actual = Vec::new();
        for finding in &result.findings {
            assert_eq!(finding.id, "web.static-required", "{finding:?}");
            let range = finding.range.as_ref().unwrap();
            let file = range.file.strip_prefix("app/").unwrap();
            let source = match file {
                "app.contract" => entry,
                "other.contract" => other,
                _ => panic!("unexpected refusal source {file}"),
            };
            let name = &source[range.start..range.end];
            assert!(
                finding.actual.as_ref().unwrap().contains(name),
                "{finding:?}"
            );
            actual.push((file, name));
        }
        actual.sort_unstable();
        assert_eq!(
            actual,
            [
                ("app.contract", "-exact-layout-transition"),
                ("app.contract", "-exact-press-opacity"),
                ("other.contract", "-exact-press-opacity"),
            ]
        );
        assert!(!request.out.exists());
    }
}

#[test]
fn row_button_labels_are_scanned_once_per_publication() {
    for count in [2, 32] {
        let pages = (1..=count)
            .map(|i| format!(r#""item-{i}""#))
            .collect::<Vec<_>>()
            .join(", ");
        let source = format!(
            r#"routes nav:
  home "/" render=build
  item "/items/:slug" render=build pages=[{pages}]
  notfound render=build
component App:
  state count = 0
  action add:
    count = count + 1
  view:
    column:
      text top(nav).url
      text count.toString()
      scroll height=120:
        for i in range(48) key=i:
          button press=add height=30 flex-shrink=0:
            text `Item ${{i}}`
"#
        );
        let (_temp, mut request) = fixture(&source);
        request.development = false;
        let publish = |rebuild| {
            let mut census = census::Census::default();
            std::rc::Rc::get_mut(&mut census.publication_work)
                .unwrap()
                .rebuild_view_index = rebuild;
            let site = prepare_recorded(&request, &mut census).unwrap();
            (site.files, census.publication_work.row_label_scans.get())
        };
        let (files, scans) = publish(false);
        assert_eq!(scans, 1, "{count} pages");
        let (uncached, repeated) = publish(true);
        assert!(repeated >= count, "{repeated} scans for {count} pages");
        assert!(
            files == uncached,
            "sharing changed the {count}-page publication"
        );
        for i in 1..=count {
            let path = format!("items/item-{i}/index.html");
            let html = std::str::from_utf8(&files[&path]).unwrap();
            assert!(html.contains(">Item 47</button>"), "{path}");
        }
    }
}

mod native_route {
    use crate::native_route::{prove, Proof, Reason, SlotReason};
    use crate::plan::Plan;
    use std::path::Path;

    #[test]
    fn prove_computes_route_invariants_once_per_plan() {
        let source = r#"routes nav:
  a "/" render=build
  b "/b" render=build
  c "/c" render=build
  notfound render=build
component Routes:
  state prefs = 0 persist
  state count = 0
  action bump:
    count = count + 1
  view:
    column:
      if top(nav).name == "a":
        text "A"
      if top(nav).name == "b":
        button "Add" press=bump
      if top(nav).name == "c":
        text `${prefs}`
"#;
        let app = Path::new(".");
        let (raw, map) =
            contract::compile_path_source_mapped(&app.join("app.contract"), source).unwrap();
        let plan = Plan::new(&raw);
        assert_eq!(prove(&plan, &map, app, "/", None), Proof::Static);
        assert!(matches!(
            prove(&plan, &map, app, "/b", None),
            Proof::Refused(Reason::Handler { .. })
        ));
        assert_eq!(
            prove(&plan, &map, app, "/c", None),
            Proof::Refused(Reason::Slot {
                slot: "prefs".into(),
                why: SlotReason::Persist,
            })
        );
        assert_eq!(plan.facts.publication_work.native_route_invariants.get(), 1);
    }

    #[test]
    fn only_visible_handlers_extend_post_boot_writes() {
        let source = r#"source save() -> bool:
  url "https://example.test/save"
  method "POST"
routes nav:
  home "/" render=build
  edit "/edit" render=build
component App:
  state armed = false
  state wide = false
  mutation saved as shape bool then arm
  action submit:
    send saved = save()
  action arm:
    armed = true
  action widen:
    wide = true
  task reveal when armed:
    after(20, widen)
  view:
    column width=(wide ? 240 : 120):
      text "Details"
      if top(nav).name == "edit":
        button "Save" press=submit
        button "Retry" press=submit
"#;
        let app = Path::new(".");
        let (raw, map) =
            contract::compile_path_source_mapped(&app.join("app.contract"), source).unwrap();
        let plan = Plan::new(&raw);
        let work = &plan.facts.publication_work;
        assert!(matches!(
            prove(&plan, &map, app, "/edit", None),
            Proof::Refused(Reason::StateBinding { slot, .. }) if slot == "wide"
        ));
        // Both buttons reach the same chain. Its writes stay local to the editor.
        assert_eq!(prove(&plan, &map, app, "/", None), Proof::Static);
        assert_eq!(work.native_route_actions.get(), 3);
        assert_eq!(work.native_route_timer_checks.get(), 2);
    }
}

#[test]
fn static_route_refuses_persisted_resource_and_timer_inputs() {
    use crate::native_route::{prove, Proof, Reason, SlotReason};
    for input in [
        "resource item = readItem() when prefs > 0 as shape Item else empty()",
        "task later when prefs > 0:\n    after(300, tick)",
        "task later when true key=prefs:\n    after(300, tick)",
        "task later when true:\n    after(prefs, tick)",
    ] {
        let source = format!(
            r#"type Item = {{
  title: string,
}}
source readItem() -> Item:
  url "https://example.test/item"
routes nav:
  home "/" render=build
  notfound render=build
component App:
  state prefs = 300 persist
  action tick:
    let done = true
  {input}
  view:
    text "Home"
"#
        );
        let (_temp, request) = fixture(&source);
        let entry = request.app.join("app.contract");
        let (raw, map) = contract::compile_path_mapped(&entry).unwrap();
        let plan = crate::plan::Plan::new(&raw);
        assert_eq!(
            prove(&plan, &map, &request.app, "/", None),
            Proof::Refused(Reason::Slot {
                slot: "prefs".into(),
                why: SlotReason::Persist,
            }),
            "{input}"
        );
    }
}

#[test]
fn only_computed_delays_publish_the_interval_check() {
    let source = include_str!("../../semantics/corpus/timers/reconnect.contract");
    for (app, computed) in [
        (source.to_owned(), true),
        (source.replace("delayMs / divisor", "250"), false),
    ] {
        let (_temp, request) = fixture(&app);
        let result = build(&request);
        assert_eq!(result.exit_code, 0, "{:?}", result.findings);
        let page = std::fs::read_to_string(request.out.join("index.html")).unwrap();
        assert_eq!(page.contains("TaskInterval"), computed);
    }
}

#[test]
fn timer_without_handlers_does_not_borrow_a_text_range() {
    let source = "component App\n  action tick\n    let done = true\n  task clock mount\n    after(1000, tick, wait=frame)\n  view\n    text \"Static\"\n";
    let (_temp, request) = fixture(source);
    let d = refused(&request, "timer");
    assert!(!d.message.contains("Node 0"), "{d:?}");
    assert!(d.range.is_none(), "{d:?}");
}

#[test]
fn a_routed_development_link_cancels_only_its_own_press() {
    use exact_plan::EventKind::{Hover, Press, Resize};

    let (_temp, request) = fixture(
        r#"routes nav:
  home "/" render=build
component App:
  state w = 0
  action sized(width: number, height: number):
    w = width
  action moved(over: bool):
    w = over ? 1 : 0
  action go:
    w = 0
  view:
    column:
      a href="/" resize=sized hover=moved press=go:
        text "Home"
      text `${w}`
"#,
    );
    let site = prepare(&request).unwrap();
    let html = std::str::from_utf8(&site.files["index.html"]).unwrap();
    // Resize and the final hover leave on removal have no preventDefault method.
    for (event, calls) in [(Resize, 0), (Hover, 0), (Press, 1)] {
        let (before, _) = html.split_once(&events::event_field(event)).unwrap();
        let (_, body) = before.rsplit_once("{press:").unwrap();
        assert_eq!(
            body.matches("e.preventDefault()").count(),
            calls,
            "{event:?} {body}"
        );
    }
}

#[test]
fn route_depth_reads_the_stack_length() {
    let source = r#"routes nav:
  home "/" render=build
component App:
  view:
    text `${depth(nav)}` testId="depth"
"#;
    for development in [false, true] {
        let (_dir, mut req) = fixture(source);
        req.development = development;
        let result = build(&req);
        assert_eq!(result.verdict, Verdict::Pass, "{:?}", result.findings);
        let html = std::fs::read_to_string(req.out.join("index.html")).unwrap();
        assert!(html.contains(r#"data-testid="depth">1<"#), "{html}");
        if development {
            assert!(html.contains("String(nav.stack.length)"), "{html}");
        } else {
            assert!(!html.contains("<script"), "{html}");
        }
    }
}

#[test]
fn route_depth_uses_the_result_of_a_move() {
    let (_dir, mut req) = fixture(
        r#"routes nav:
  home "/" render=build:
    item "/items/:id"
component App:
  view:
    text `${depth(push(nav, "/items/1"))}` testId="depth"
"#,
    );
    req.development = false;
    let result = build(&req);
    assert_eq!(result.verdict, Verdict::Pass, "{:?}", result.findings);
    let html = std::fs::read_to_string(req.out.join("index.html")).unwrap();
    assert!(html.contains(r#"data-testid="depth">2<"#), "{html}");
    let shell = std::fs::read_to_string(req.out.join("routes/1.html")).unwrap();
    assert!(shell.contains("function routeMove("), "{shell}");
    assert!(
        shell.contains(r#"routeMove("push", nav, "/items/1").stack.length"#),
        "{shell}"
    );
}

#[test]
#[ignore = "hourly: query and fragment bindings publish with a url script"]
fn query_and_fragment_bindings_publish_with_a_url_script() {
    for (expr, feature) in [
        ("searchParam(top(nav), \"q\")", "query"),
        ("fragment(top(nav))", "fragment"),
    ] {
        let source = format!("routes nav\n  tab home \"/\" render=build\n  notfound render=build\ncomponent App\n  view\n    column\n      text \"First\"\n      text {expr}\n");
        let (_temp, request) = fixture(&source);
        let _ = feature;
        url_script(&request);
    }
}

#[test]
#[ignore = "hourly: query read through a derive publishes with a url script"]
fn query_read_through_a_derive_publishes_with_a_url_script() {
    let source = "routes nav\n  tab home \"/\" render=build\n  notfound render=build\ncomponent App\n  derive query = searchParam(top(nav), \"q\")\n  view\n    text query\n";
    let (_temp, request) = fixture(source);
    url_script(&request);
}

#[test]
#[ignore = "hourly: fragment binding publishes with a url script"]
fn fragment_binding_publishes_with_a_url_script() {
    let source = "routes nav\n  tab home \"/\" render=build\n  notfound render=build\ncomponent App\n  view\n    text fragment(top(nav))\n";
    let (_temp, request) = fixture(source);
    url_script(&request);
}

#[test]
fn inline_runs_are_spans_of_their_paragraph() {
    let source = "component App\n  view\n    text\n      text \"One\"\n      text \"Two\"\n";
    let (_temp, request) = fixture(source);
    let result = build(&request);
    assert_eq!(result.verdict, Verdict::Pass, "{:?}", result.findings);
    let html = std::fs::read_to_string(request.out.join("index.html")).unwrap();
    assert!(
        html.contains(">One</span><span data-k=\"n2\">Two</span>"),
        "{html}"
    );
    assert!(html.contains("{tag:'span',key:'n2'+k"), "{html}");
}

#[test]
#[ignore = "hourly: percentage height root has a definite document basis"]
fn percentage_height_root_has_a_definite_document_basis() {
    let source = "component App\n  view\n    column height=\"100%\"\n      text \"Full height\"\n";
    let (_temp, request) = fixture(source);
    let result = build(&request);
    assert_eq!(result.verdict, Verdict::Pass, "{:?}", result.findings);
    let html = std::fs::read_to_string(request.out.join("index.html")).unwrap();
    assert!(html.contains(super::projection::styles::ROOT_CHAIN));
}

const NOTFOUND: &str = "routes nav\n  tab home \"/\" render=build\n  notfound render=build\ncomponent App\n  view\n    column\n      if top(nav).name == \"notfound\"\n        text \"Authored missing page\"\n      else\n        text \"Home\"\n";

#[test]
#[ignore = "hourly: authored notfound renders its own state and provenance"]
fn authored_notfound_renders_its_own_state_and_provenance() {
    let (_temp, request) = fixture(NOTFOUND);
    let result = build(&request);
    assert_eq!(result.verdict, Verdict::Pass, "{:?}", result.findings);
    let html = std::fs::read_to_string(request.out.join("404.html")).unwrap();
    assert!(html.contains("Authored missing page"), "{html}");
    assert!(!html.contains(">Home<"), "{html}");
    let table: serde_json::Value =
        serde_json::from_slice(&std::fs::read(request.out.join("provenance.json")).unwrap())
            .unwrap();
    assert!(table["elements"]
        .as_object()
        .unwrap()
        .values()
        .any(|range| range["line"] == 8));
}

#[test]
fn authored_notfound_with_unsupported_view_is_refused() {
    // PressScale is Behaviour: it needs the host's held-press state.
    let source = NOTFOUND.replace(
        "text \"Authored missing page\"",
        "text \"Authored missing page\"\n          :active\n            scale=0.9",
    );
    let (_temp, mut request) = fixture(&source);
    request.development = false;
    let d = refused(&request, "press_scale");
    assert!(d.message.contains("notfound"), "{d:?}");
    let range = d.range.unwrap();
    assert_eq!(&source[range.start..range.end], "scale");
}

#[test]
fn existing_output_fix_names_only_the_output_problem() {
    let (_temp, request) = fixture("component App\n  view\n    text \"Hello\"\n");
    std::fs::create_dir(&request.out).unwrap();
    let result = build(&request);
    assert_eq!(result.verdict, Verdict::Environment);
    let fix = &result.findings[0].fixes[0].title;
    assert!(fix.contains("new output"), "{fix}");
    assert!(!fix.contains("Bun"), "{fix}");
}

#[test]
#[ignore = "hourly: location fields do not capture query or fragment at build"]
fn location_fields_do_not_capture_query_or_fragment_at_build() {
    for expr in ["top(nav).fragment", "top(nav).url"] {
        let source = format!("routes nav\n  tab home \"/\" render=build\n  notfound render=build\ncomponent App\n  view\n    text {expr}\n");
        let (_temp, request) = fixture(&source);
        url_script(&request);
    }
}

#[test]
fn repeated_active_site_is_refused_with_its_range_and_fix() {
    let temp = tempfile::tempdir().unwrap();
    let app = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/repeated-active");
    let source = std::fs::read_to_string(app.join("app.contract")).unwrap();
    let request = Build {
        app,
        out: temp.path().join("site"),
        development: false,
        fragment: None,
    };
    let result = build(&request);
    assert_eq!(result.verdict, Verdict::Findings, "{:?}", result.findings);
    let d = &result.findings[0];
    assert_eq!(d.id, "web.repeated-active-site");
    assert!(d.message.contains("Node"), "{d:?}");
    let range = d.range.as_ref().unwrap();
    assert_eq!(range.line, 10);
    assert_eq!(
        &source[range.start..range.end],
        "button press=increment testId=\"repeated-press\":\n              text `${count}`"
    );
    assert!(d.fixes[0].title.contains("instance"), "{d:?}");
    assert!(!request.out.exists());
}

#[test]
fn repeated_binding_without_a_repeated_handler_is_refused() {
    let source = "component App\n  state count = 0\n  action increment\n    count = count + 1\n  view\n    column\n      button press=increment\n        text \"Add\"\n      for item in [1, 2] key=item\n        text `${count}`\n";
    let (_temp, request) = fixture(source);
    let result = build(&request);
    assert_eq!(result.verdict, Verdict::Findings);
    assert_eq!(result.findings[0].id, "web.repeated-active-site");
    assert_eq!(result.findings[0].range.as_ref().unwrap().line, 10);
}

#[test]
fn resource_gates_do_not_make_region_reads_local() {
    let source = r#"source load() -> string:
  url "https://feed.example/data"
component App:
  state enabled = false
  resource reply = load() when enabled as shape string else empty()
  derive visible = failed(reply)
  action toggle:
    enabled = !enabled
  view:
    column:
      button "Toggle" press=toggle
      if visible:
        text "Failed"
"#;
    for (condition, local) in [("failed(reply)", false), ("enabled && failed(reply)", true)] {
        let compiled = contract::compile(&source.replace("failed(reply)", condition)).unwrap();
        let plan = crate::plan::Plan::new(&compiled);
        assert_eq!(active::changing_regions(&plan), local, "{condition}");
    }
}

#[test]
fn route_guards_exclude_constant_prop_comparisons() {
    let source = r#"routes nav:
  home "/" render=build
  about "/about" render=build
  notfound render=build

component App:
  derive page = top(nav).name
  view:
    column:
      if page == "home" || page == "about":
        Drawer(kind="lists")

component Drawer:
  props:
    kind: string
  view:
    column:
      if kind == "search":
        text "search footer"
"#;
    let compiled = contract::compile(source).unwrap();
    let plan = crate::plan::Plan::new(&compiled);
    assert_eq!(plan.regions.len(), 2);
    assert_eq!(regions::route_guard_regions(&plan), [0]);
}

#[test]
fn regions_reading_local_state_choose_their_publication() {
    let source = r#"component App:
  state rows = [1, 2]
  derive entries = rows
  view:
    column:
      for item in entries key=item:
        text "Entry"
"#;
    let (_temp, mut request) = fixture(source);
    request.development = false;
    let result = build(&request);
    assert_eq!(result.verdict, Verdict::Pass, "{:?}", result.findings);
    let html = std::fs::read_to_string(request.out.join("index.html")).unwrap();
    assert_eq!(html.matches(">Entry</div>").count(), 2);
    assert!(!html.contains("<script"));

    let source = source
        .replace("  view:", "  action clear:\n    rows = []\n  view:")
        .replace(
            "    column:",
            "    column:\n      button \"Clear\" press=clear",
        );
    let (_temp, request) = fixture(&source);
    let result = build(&request);
    assert_eq!(result.verdict, Verdict::Pass, "{:?}", result.findings);
}

pub(crate) const DECIMAL_COUNTER: &str = r#"component App:
  state count = 999
  action increment:
    count = count + 1
  view:
    column:
      text formatNumber(count, "decimal") testId="value"
      button "Add" press=increment testId="run"
"#;

#[path = "number_format_tests.rs"]
mod number_format;

fn add_format_locales(request: &Build) {
    let strings = request.app.join("strings");
    std::fs::create_dir(&strings).unwrap();
    for locale in ["en", "de"] {
        std::fs::write(strings.join(format!("{locale}.json")), "{}").unwrap();
    }
}

pub(crate) const DAY_BUTTON: &str = r#"component App:
  state day = 86400000
  action next:
    day = day + 86400000
  view:
    button press=next testId="run":
      text formatDay(day, 0, 0, "section") testId="label"
"#;

#[test]
fn an_interactive_day_label_publishes_in_the_scalar_page() {
    let (_temp, mut request) = fixture(DAY_BUTTON);
    request.development = false;
    let result = build(&request);
    assert_eq!(result.verdict, Verdict::Pass, "{:?}", result.findings);
    let html = std::fs::read_to_string(request.out.join("index.html")).unwrap();
    assert!(html.contains("Tomorrow") && html.contains("function $day("));

    add_format_locales(&request);
    request.out = request.out.with_file_name("localized");
    refused(&request, "Live formatDay needs the default en-US locale");
}

#[test]
fn repeated_static_sites_still_ship_no_script() {
    let (_temp, request) = fixture("component App\n  view\n    column\n      for item in [1, 2] key=item\n        text \"Static\"\n");
    let mut request = request;
    request.development = false;
    let result = build(&request);
    assert_eq!(result.verdict, Verdict::Pass, "{:?}", result.findings);
    let html = std::fs::read_to_string(request.out.join("index.html")).unwrap();
    assert_eq!(html.matches(">Static</div>").count(), 2);
    assert!(!html.contains("<script"));
}

fn url_script(request: &Build) {
    let result = build(request);
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    assert!(std::fs::read_to_string(request.out.join("index.html"))
        .unwrap()
        .contains("<script>"));
    assert!(std::fs::read_to_string(request.out.join("404.html"))
        .unwrap()
        .contains("<script>"));
}

#[test]
fn a_url_shell_refuses_local_slots_without_handlers() {
    let (_temp,request)=fixture("routes nav\n  home \"/\" render=build\ncomponent App\n  state count = 0\n  view\n    column\n      text top(nav).url\n      text `${count}`\n");
    refused(
        &request,
        "Routed state needs visit-owned history and retirement lowering",
    );
}

/// Depth and inner value are generated: an option inside an option is refused whatever the inner value.
/// A disagreement is read from the route list's `lowering` rows; one listed that agrees fails.
#[test]
fn nested_option_lowering_refuses_each_generated_depth() {
    use exact_plan::{asm::Asm, builder::PlanBuilder, Opcode};
    let rows: Vec<serde_json::Value> =
        serde_json::from_str(include_str!("../tests/routes-disagreements.json")).unwrap();
    let listed: Vec<_> = rows
        .iter()
        .filter(|w| w["subject"] == "lowering")
        .map(|w| w["check"].as_str().unwrap().to_owned())
        .collect();
    let mut observed = vec![];
    for depth in 1..=3 {
        for inner in ["none", "1"] {
            let mut builder = PlanBuilder::new(0, 1);
            let mut asm = Asm::new();
            if inner == "none" {
                asm.op(Opcode::None, &[]);
            } else {
                asm.number(1.);
            }
            for _ in 0..depth {
                asm.op(Opcode::Some, &[]);
            }
            asm.op(Opcode::Return, &[]);
            let code = builder.code(asm);
            let plan = builder.finish().unwrap();
            let plan = crate::plan::Plan::new(&plan);
            let nested = depth + usize::from(inner == "none") >= 2;
            let refused = resource::expr(&plan, code).is_err_and(|e| e.contains("nested option"));
            if nested != refused {
                observed.push(format!("some depth {depth} of {inner}"));
            }
        }
    }
    assert_eq!(
        observed, listed,
        "a lowering disagreement is unlisted, or a listed one agrees"
    );
}

#[test]
#[ignore = "hourly: repeating no op action still publishes its deadline"]
fn repeating_no_op_action_still_publishes_its_deadline() {
    let (_temp,request)=fixture("component App\n  action tick\n    let done = true\n  task clock mount\n    every(1000, tick)\n  view\n    text \"Static\"\n");
    let built = build(&request);
    assert_eq!(built.exit_code, 0, "{:?}", built.findings);
    let html = std::fs::read_to_string(request.out.join("index.html")).unwrap();
    assert!(html.contains("repeat:true"));
}

// Whether lowering the fixture root's tree with `lower` fills the plan-wide
// facts of the plan it was given, once, and reads them back from there.
fn reads_given_facts(lower: impl Fn(&crate::plan::Plan, &mut census::Census)) -> bool {
    let entry =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../apps/web-fixture/app.contract");
    let (compiled, _) = contract::compile_path_mapped(&entry).unwrap();
    let plan = crate::plan::Plan::new(&compiled);
    let proof = plan.selection().unselected();
    let mut census = census::Census::default();
    lower(&plan, &mut census);
    let (slots, writable) = (plan.facts.slots.get(), plan.facts.writable.get());
    slots.is_some_and(|s| std::ptr::eq(crate::resource::slots(&plan), s.as_slice()))
        && writable.is_some_and(|w| std::ptr::eq(crate::active::writable(&plan), w))
        && plan.facts.transactional.get().is_some()
        && plan.facts.joined.get().is_some()
        && plan.facts.indexed.get().is_some()
        && proof.facts.indexed.get() == plan.facts.indexed.get()
        && proof.facts.slots.get().is_none()
}
#[test]
#[ignore = "hourly: lowering reads plan facts computed once"]
fn lowering_reads_plan_facts_computed_once() {
    assert!(reads_given_facts(|plan, census| {
        crate::resource::children(plan, None, None, census).unwrap();
    }));
}
// The seed lowers through a fresh plan, as each expression once recomputed its facts.
#[test]
fn seeded_lowering_with_fresh_facts_is_refused() {
    assert!(!reads_given_facts(|plan, census| {
        crate::resource::children(&crate::plan::Plan::new(plan), None, None, census).unwrap();
    }));
}

#[test]
fn keyboard_dismiss_mode_is_inert_on_static_and_live_web() {
    use exact_kernel_style::{PropId, PropValue};

    assert!(matches!(
        projection::props::disposition(PropId::KeyboardDismissMode),
        projection::props::Disposition::Inert(_)
    ));
    assert_eq!(
        projection::props::attribute(
            PropId::KeyboardDismissMode,
            &PropValue::Str("interactive".into()),
            "div",
            projection::nodes::HTML,
            &[],
        )
        .unwrap(),
        ""
    );

    let (_base_dir, mut base_req) = fixture(
        "component App:\n  state mode = \"interactive\"\n  view:\n    column height=300:\n      scroll flex=1:\n        text \"Body\"\n      list listStyle=\"none\" height=120:\n        text \"Row\"\n",
    );
    base_req.development = false;
    let base_res = build(&base_req);
    assert_eq!(base_res.verdict, Verdict::Pass, "{:?}", base_res.findings);
    let base_html = std::fs::read_to_string(base_req.out.join("index.html")).unwrap();
    assert!(!base_html.contains("<script"), "{base_html}");

    for mode in [
        "\"none\"",
        "\"on-drag\"",
        "\"interactive\"",
        "\"on-drag-with-accessory\"",
        "\"interactive-with-accessory\"",
        "mode",
    ] {
        let source = format!(
            "component App:\n  state mode = \"interactive\"\n  view:\n    column height=300:\n      scroll flex=1 keyboardDismissMode={mode}:\n        text \"Body\"\n      list listStyle=\"none\" height=120 keyboardDismissMode={mode}:\n        text \"Row\"\n"
        );
        let findings = check_source(&base_req.app.join("app.contract"), &source);
        assert!(findings.is_empty(), "{mode}: {findings:?}");

        let (_dir, mut req) = fixture(&source);
        req.development = false;
        let res = build(&req);
        assert_eq!(res.verdict, Verdict::Pass, "{mode}: {:?}", res.findings);
        let html = std::fs::read_to_string(req.out.join("index.html")).unwrap();
        assert_eq!(html, base_html, "{mode} must emit no web bytes");
        assert!(!html.contains("keyboardDismissMode"), "{mode}: {html}");
        assert!(!html.contains("keyboard-dismiss-mode"), "{mode}: {html}");
    }

    let invalid = check_source(
        &base_req.app.join("app.contract"),
        "component App:\n  view:\n    scroll flex=1 keyboardDismissMode=1:\n      text \"Body\"\n",
    );
    assert!(
        !invalid.is_empty(),
        "non-string keyboardDismissMode must be refused"
    );

    let active_base_src = r#"component App:
  state compact = false
  action toggle:
    compact = !compact
  view:
    column height=300:
      button "Toggle" press=toggle
      text (compact ? "Compact" : "Full")
      for item in [1, 2] key=item:
        scroll height=60:
          text "Row"
"#;
    let active_mode_src = active_base_src.replace(
        "scroll height=60:",
        r#"scroll height=60 keyboardDismissMode=(compact ? "on-drag" : "interactive"):"#,
    );
    let (_ab_dir, mut ab_req) = fixture(active_base_src);
    ab_req.development = false;
    let ab_res = build(&ab_req);
    assert_eq!(ab_res.verdict, Verdict::Pass, "{:?}", ab_res.findings);
    let ab_html = std::fs::read_to_string(ab_req.out.join("index.html")).unwrap();

    let (_am_dir, mut am_req) = fixture(&active_mode_src);
    am_req.development = false;
    let am_res = build(&am_req);
    assert_eq!(am_res.verdict, Verdict::Pass, "{:?}", am_res.findings);
    let am_html = std::fs::read_to_string(am_req.out.join("index.html")).unwrap();
    assert_eq!(
        am_html, ab_html,
        "dynamic keyboardDismissMode on active app must emit no web bytes"
    );

    let live_base_src = r#"component App:
  state rows = [1, 2]
  state compact = false
  action toggle:
    compact = !compact
    rows = []
  view:
    column height=300:
      button "Toggle" press=toggle
      text (compact ? "Compact" : "Full")
      scroll flex=1:
        for item in rows key=item:
          text "Entry"
      list listStyle="none" height=120:
        for item in rows key=item:
          text "Item"
"#;
    let live_mode_src = live_base_src
        .replace(
            "scroll flex=1:",
            r#"scroll flex=1 keyboardDismissMode=(compact ? "on-drag" : "interactive"):"#,
        )
        .replace(
            r#"list listStyle="none" height=120:"#,
            r#"list listStyle="none" height=120 keyboardDismissMode="interactive":"#,
        );
    let (_lb_dir, mut lb_req) = fixture(live_base_src);
    lb_req.development = false;
    let lb_res = build(&lb_req);
    assert_eq!(lb_res.verdict, Verdict::Pass, "{:?}", lb_res.findings);
    let lb_html = std::fs::read_to_string(lb_req.out.join("index.html")).unwrap();
    assert!(lb_html.contains("<script>"), "{lb_html}");

    let (_lm_dir, mut lm_req) = fixture(&live_mode_src);
    lm_req.development = false;
    let lm_res = build(&lm_req);
    assert_eq!(lm_res.verdict, Verdict::Pass, "{:?}", lm_res.findings);
    let lm_html = std::fs::read_to_string(lm_req.out.join("index.html")).unwrap();
    assert_eq!(
        lm_html, lb_html,
        "live VDOM with keyboardDismissMode must emit identical bytes"
    );
    assert!(!lm_html.contains("keyboardDismissMode"), "{lm_html}");
    assert!(!lm_html.contains("...{}"), "{lm_html}");
}

#[test]
fn route_scroll_keeps_declared_and_computed_scrollers() {
    let source = r#"component App
  state active = false
  view
    column
      box overflow="hidden" testId="clipped"
      box overflow="hidden auto" testId="auto"
      box overflow-x="scroll" testId="x"
      box overflow-x="hidden" testId="implicit"
      box overflow="hidden" scrollTop=40 testId="bound"
      box overflow-y=(active ? "auto" : "hidden") testId="live"
      list height=80 testId="list"
"#;
    let compiled = contract::compile(source).unwrap();
    let plan = plan::Plan::new(&compiled);
    let ids: Vec<_> = route_scroll::scroll_kinds(&plan)
        .into_iter()
        .map(|i| projection::props::literal(&plan, i, exact_kernel_style::PropId::TestId).unwrap())
        .collect();
    assert_eq!(ids, ["auto", "x", "implicit", "bound", "live", "list"]);
}

#[test]
fn native_scroll_adjustments_emit_no_web_attributes_or_effects() {
    let page = |attrs: &str| {
        let source = format!("component App\n  state mode = \"automatic\"\n  view\n    scroll height=120 {attrs}\n      text \"Body\"\n");
        crate::expr_tests::build(&source).unwrap()
    };
    let plain = page("");
    let declared = page(
        r#"-exact-respects-system-minimum-layout-margins="false" -exact-layout-margins="1 2 3 4" -exact-preserves-superview-layout-margins="true" -exact-scroll-inset-adjustment=mode -exact-scroll-content-inset="12px 0" -exact-scroll-indicator-adjustment="none" -exact-scroll-horizontal-indicator-insets="1px" -exact-scroll-vertical-indicator-insets="2px" -exact-scroll-edge-effect-style="top bottom soft" -exact-scroll-edge-effect-hidden="top""#,
    );
    assert_eq!(plain, declared);
}

#[test]
fn native_geometry_stays_absent_in_a_document() {
    let source = r#"type Edges = { top: number }
type Reading = { adjustedContentInset: Edges }
type PortReading = { generation: number, available: bool, scroll: Reading? }
type Controller = { insets: Edges? }
type Chain = { entries: Controller[]? }
component App:
  resource port = exactGeometry("list") as shape PortReading
  resource owner = exactNativeChain("list") as shape Chain
  view:
    scroll id="list" height=120:
      text (match port.scroll { case some(x) => "Measured", case none => "No measurement" })
      text (match owner.entries { case some(x) => "Mounted", case none => "No controller" })
"#;
    let (_dir, mut req) = fixture(source);
    req.development = false;
    let result = build(&req);
    assert_eq!(result.verdict, Verdict::Pass, "{:?}", result.findings);
    let published = std::fs::read_to_string(req.out.join("index.html")).unwrap();
    assert!(published.contains("No measurement") && published.contains("No controller"));
    let (_dir, bad) = fixture(&source.replace("top: number", "top: string"));
    assert_ne!(build(&bad).verdict, Verdict::Pass);
}

#[test]
fn translate_and_filter_transitions_print_as_css() {
    let html = crate::expr_tests::build(
        r#"component App:
  view:
    column translate="10px 0px" transition="translate 200ms ease":
      text "Hi" filter="blur(4px)" transition="filter 200ms ease"
"#,
    )
    .unwrap();
    for css in [
        "translate:10px 0px;",
        "transition:translate 0.2s ease 0s;",
        "filter:blur(4px);",
        "transition:filter 0.2s ease 0s;",
    ] {
        assert!(html.contains(css), "{css} missing from {html}");
    }
    assert!(!html.contains("<script"), "{html}");
}

#[test]
fn retain_focus_on_a_container_marks_the_container_and_installs_the_listener() {
    let (_dir, req) = fixture(
        r#"component App:
  state n = 0
  action go:
    n = n + 1
  view:
    column retainFocus=true:
      button press=go:
        text "Go"
"#,
    );
    let result = build(&req);
    assert_eq!(result.verdict, Verdict::Pass, "{:?}", result.findings);
    let html = std::fs::read_to_string(req.out.join("index.html")).unwrap();
    assert!(html.contains(r#"<div data-k="n0" data-exact-retain-focus"#));
    assert!(html.contains("'[data-exact-retain-focus]'"), "{html}");
}

#[test]
fn text_shadow_and_font_settings_print_as_css() {
    let (_dir, req) = fixture(
        r#"component App:
  view:
    text "Hi" text-shadow="1px 2px 3px light-dark(#555555, #aaaaaa)" font-variation-settings="'wght' 500" font-feature-settings="'liga' 0"
"#,
    );
    let result = build(&req);
    assert_eq!(result.verdict, Verdict::Pass, "{:?}", result.findings);
    let html = std::fs::read_to_string(req.out.join("index.html")).unwrap();
    for css in [
        "html{color-scheme:light dark}",
        "text-shadow:1px 2px 3px light-dark(#555555ff, #aaaaaaff);",
        "font-variation-settings:&quot;wght&quot; 500;",
        "font-feature-settings:&quot;liga&quot; 0;",
    ] {
        assert!(html.contains(css), "{css}");
    }
}
