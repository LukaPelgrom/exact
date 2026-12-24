#[test]
fn a_publication_resolves_its_own_colors_in_reused_plan_buffers() {
    use exact_kernel_style::style::theme;
    use exact_plan_kernel_helpers::bridge;

    let (_temp, request) = crate::regressions_tests::fixture(
        "component App\n  view\n    text \"Token\" color=\"matrix.mode\"\n",
    );
    std::fs::write(
        request.app.join("app.forma"),
        "forma matrix\naxes\n  mode = normal | compact\ntheme\n  matrix.mode = #123456 scheme=fixed\n    when mode=compact: #654321\n",
    )
    .unwrap();
    let (mut plan, map) =
        contract::compile_path_mapped_with_omissions(&request.app.join("app.contract"), false)
            .unwrap();
    // Seed both cached modes at the same addresses without relying on allocator reuse.
    let name = plan.theme[0].name.0 as usize;
    plan.strings.set(name, "matrix.ink");
    for tuple in [0, 1] {
        bridge::theme_table_at(&plan, tuple);
    }
    plan.strings.set(name, "matrix.mode");
    crate::lower_plan(&mut plan, map.admitted_manifest().unwrap().0, true).unwrap();
    for (tuple, expected) in [(0, "#123456ff"), (1, "#654321ff")] {
        let _scope = theme::bind(&bridge::theme_table_at(&plan, tuple));
        assert_eq!(theme::declared("matrix.mode").as_deref(), Some(expected));
        assert_eq!(theme::declared("matrix.ink"), None);
    }
}

#[test]
fn cold_viewport_answers_only_open_gates() {
    let source = include_str!("../tests/fixtures/viewport/gated.contract");
    for (threshold, expected) in [("640", "0"), ("390", "390")] {
        let html = crate::expr_tests::build(&source.replace("640", threshold)).unwrap();
        let markup = html.rsplit_once("<script>").unwrap().0;
        assert!(markup.contains(r#"data-testid="window">390<"#));
        assert!(markup.contains(&format!(r#"data-testid="measured">{expected}<"#)));
    }
}

#[test]
fn only_unnamed_symbols_in_controls_are_decorative_by_default() {
    let html = crate::expr_tests::build(
        r#"component App:
  view:
    column:
      text#label "More"
      button aria-label="Add":
        image#labelled "symbol:add"
      button aria-labelledby="label":
        image#referenced "symbol:more"
      link href="https://example.com/":
        row:
          image#nested "symbol:add"
          text "New"
      row role="button" aria-label="Open":
        image#widget "symbol:add"
      button:
        image#caption "symbol:add" alt="Add"
      button:
        image#reference "symbol:more" aria-labelledby="label"
      button aria-label="Options":
        image#authored "symbol:more" role="presentation" alt=""
        image#title "symbol:more" title="More" alt="More"
        image#visible "symbol:more" aria-hidden=false alt="More"
      image#named "symbol:add" alt="Add"
"#,
    )
    .unwrap();
    let symbol = |id: &str| {
        let target = format!(r#"id="{id}""#);
        html.split("<svg ")
            .skip(1)
            .map(|svg| svg.split_once('>').unwrap().0)
            .find(|attrs| attrs.contains(&target))
            .unwrap()
    };
    for id in ["labelled", "referenced", "nested", "widget"] {
        assert!(symbol(id).contains(r#"aria-hidden="true""#), "{id}");
    }
    for id in ["caption", "reference", "authored", "title", "named"] {
        assert!(!symbol(id).contains("aria-hidden"), "{id}");
    }
    assert!(symbol("visible").contains(r#"aria-hidden="false""#));
    assert!(symbol("named").contains(r#"role="img""#));
    assert!(symbol("named").contains(r#"aria-label="Add""#));
}

#[test]
fn symbol_needs_a_named_widget_to_hide() {
    use crate::projection::props::artwork::{symbol_control, SymbolControl};
    let raw = contract::compile(
        r#"component App:
  state on = false
  action toggle:
    on = !on
  view:
    column:
      if on:
        text "Changed"
      button "Toggle" press=toggle
      row role=(on ? "group" : "region") aria-label="Tools":
        image "symbol:add"
      row role=(on ? "group" : "button"):
        image "symbol:add"
      button aria-label="Options":
        image "symbol:more" role="presentation"
        image "symbol:more" title="More"
        image "symbol:more" aria-hidden=false
        image "symbol:add" tabindex=0
      image "symbol:add"
"#,
    )
    .unwrap();
    let plan = crate::plan::Plan::new(&raw);
    let mut images = 0;
    for (site, node) in plan.view_nodes() {
        if node.node_type == exact_kernel_style::NodeType::Image as u8 {
            let context = symbol_control(&plan, exact_plan::NodesId(site as u32));
            assert!(matches!(context, SymbolControl::Outside));
            images += 1;
        }
    }
    assert_eq!(images, 7);
}

#[test]
fn symbol_visibility_uses_each_initial_role() {
    let source = r#"component App:
  view:
    column:
      for kind in ["group", "button", "link"] key=kind:
        row role=kind aria-label="Add":
          image "symbol:add"
"#;
    let (_temp, request) = crate::regressions_tests::fixture(source);
    let entry = request.app.join("app.contract");
    let (raw, map) = contract::compile_path_mapped(&entry).unwrap();
    let runner = crate::projection::boot(raw, "/").unwrap();
    let mut census = crate::census::Census::default();
    let page =
        crate::projection::project(&runner, &map, &request.app, &[], &mut census, false, false)
            .unwrap()
            .html;
    let hidden: Vec<_> = page
        .split("<svg ")
        .skip(1)
        .map(|svg| {
            svg.split_once('>')
                .unwrap()
                .0
                .contains(r#"aria-hidden="true""#)
        })
        .collect();
    assert_eq!(hidden, [false, true, true]);
    // The group exposes its symbol, so the shared declaration needs an alternative.
    let findings = crate::check_source(&entry, source);
    assert_eq!(findings.len(), 1, "{findings:?}");
    assert!(findings[0].message.contains("no text alternative"));
}

#[test]
fn native_shell_props_publish_the_authored_tree() {
    use crate::expr_tests::build;

    let plain = r#"component App:
  view:
    column:
      row role="toolbar":
        button "Save"
"#;
    let page = build(plain).unwrap();
    assert!(page.contains(r#"role="toolbar""#));
    assert!(page.contains(">Save<"));
    assert!(!page.contains("<script"));
    let placed = plain
        .replace("column:", "column glassGroup=12:")
        .replace("row ", r#"row toolbarPlacement="bottom" "#);
    assert_eq!(build(&placed).unwrap(), page);

    let live = r#"component App:
  state saved = false
  action save:
    saved = !saved
  view:
    column:
      row role="toolbar":
        button (saved ? "Saved" : "Save") press=save
"#;
    let bound = live
        .replace("column:", r#"column glassGroup=(saved ? "auto" : 12):"#)
        .replace("row ", r#"row toolbarPlacement=(saved ? "" : "bottom") "#);
    assert_eq!(build(&bound).unwrap(), build(live).unwrap());
}

#[test]
fn reply_only_list_maximum_stays_within_its_brotli_ceiling() {
    use std::fs;
    let rows: toml::Value =
        toml::from_str(include_str!("../ratchets/list_maximum_reply.toml")).unwrap();
    let limit = rows["list_maximum_reply"]["brotli_delta"]
        .as_integer()
        .unwrap() as usize;
    let fixture = include_str!("../tests/fixtures/list-maximum-reply.contract");
    assert_eq!(fixture.matches("Row[2]").count(), 2);
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("app");
    fs::create_dir(&app).unwrap();
    fs::write(
        app.join("app.json"),
        r#"{"name":"Bounds","app":{"id":"dev.exact.bounds","name":"Bounds"}}"#,
    )
    .unwrap();
    let publish = |name: &str, source: &str, development| {
        let out = dir.path().join(name);
        fs::write(app.join("app.contract"), source).unwrap();
        let built = crate::build_unmeasured(&crate::Build {
            app: app.clone(),
            out: out.clone(),
            development,
            fragment: None,
        });
        assert_eq!(built.exit_code, 0, "{:?}", built.findings);
        fs::read(out.join("index.html")).unwrap()
    };
    let unbounded = fixture.replace("Row[2]", "Row[]");
    for (mode, development) in [("release", false), ("development", true)] {
        let before = publish(&format!("{mode}-unbounded"), &unbounded, development);
        let bounded = publish(&format!("{mode}-bounded"), fixture, development);
        let base = super::brotli_bytes(&before).unwrap();
        let size = super::brotli_bytes(&bounded).unwrap();
        let added = size.saturating_sub(base);
        eprintln!(
            "{mode}: raw {} -> {}, Brotli {base} -> {size} (+{added})",
            before.len(),
            bounded.len(),
        );
        if !development {
            let within_limit = |delta| delta <= limit;
            assert!(within_limit(added), "release Brotli delta exceeds {limit}");
            let mut seed = bounded;
            seed.extend_from_slice(
                b"<!-- 377106d75b735c96e821bac7af85ea64d74947c42b406ec210b2aa32d7407c1f -->",
            );
            let grown = super::brotli_bytes(&seed).unwrap().saturating_sub(base);
            assert!(
                !within_limit(grown),
                "seeded growth must exceed the ceiling"
            );
            eprintln!("seeded release Brotli delta +{grown} exceeds +{limit}");
        }
    }
}

#[test]
fn a_baked_reply_names_the_bounded_list_in_its_refusal() {
    use crate::app_data::rust_plan::Entry;
    use exact_plan::Value;

    let plan = contract::compile(
        "component App\n  resource rows = count() as shape number[2] else empty()\n  view\n    text rows.length.toString()\n",
    )
    .unwrap();
    let entry = Entry::new(&plan).unwrap();
    assert!(entry
        .evaluate(|_| Ok(Value::list(vec![Value::Number(1.0); 2])))
        .is_ok());
    let error = entry
        .evaluate(|_| Ok(Value::list(vec![Value::Number(1.0); 3])))
        .unwrap_err();
    assert_eq!(error.id, "web.rust-bake-type");
    assert!(
        error
            .detail
            .contains("list: list length 3 exceeds the declared maximum 2"),
        "{error:?}"
    );
}

#[test]
fn a_generated_route_cannot_replace_a_referenced_asset() {
    for path in ["assets/item/index.html", "assets/Item/index.html"] {
        refuse_asset_overlapping_a_route(path);
    }
}

#[test]
fn a_route_directory_cannot_overlap_a_referenced_file() {
    for (asset, route) in [
        ("icon", "ICON"),
        ("É", "é"),
        ("ς", "σ/bar"),
        ("e\u{301}", "é/bar"),
        ("k", "K"),
    ] {
        refuse_asset_overlap(
            asset,
            &format!("  item \"/Assets/{route}\" render=build\n"),
            None,
            &format!("Publication paths overlap: assets/{asset} and Assets/{route}/index.html"),
        );
    }
}

#[test]
fn folded_names_ignore_case_and_canonical_equivalence_only() {
    use crate::output::folded;
    assert_eq!(folded("assets/\u{e9}.png"), folded("ASSETS/e\u{301}.PNG"));
    assert_eq!(folded("\u{212b}"), folded("\u{c5}"));
    // Uppercasing keeps these apart (SS and the capital sharp s); case folding does not.
    assert_eq!(folded("assets/\u{df}.png"), folded("assets/\u{1e9e}.png"));
    assert_ne!(folded("e.png"), folded("\u{e9}.png"));
    assert_ne!(folded("\u{e9}"), folded("\u{e8}"));
}

#[test]
fn unicode_case_aliases_cannot_replace_referenced_assets() {
    // Canonically equivalent spellings name one file where the filesystem ignores the
    // difference: a precomposed letter and its base letter with a combining accent.
    for (name, alias) in [
        ("É.png", "é.png"),
        ("ς.png", "σ.png"),
        ("µ.png", "μ.png"),
        ("e\u{301}.png", "\u{e9}.png"),
        ("E\u{301}.png", "\u{e9}.png"),
        ("\u{df}.png", "\u{1e9e}.png"),
    ] {
        let hashed_a = crate::assets::hashed_path(
            &format!("assets/{name}"),
            &format!(
                "{:x}",
                <sha2::Sha256 as sha2::Digest>::digest("referenced bytes")
            ),
        );
        let hashed_b = crate::assets::hashed_path(
            &format!("assets/{alias}"),
            &format!(
                "{:x}",
                <sha2::Sha256 as sha2::Digest>::digest("referenced bytes")
            ),
        );
        refuse_asset_overlap(
            name,
            "",
            Some(alias),
            &format!("Publication paths overlap: {hashed_a} and {hashed_b}"),
        );
    }
}

fn refuse_asset_overlap(name: &str, route: &str, alias: Option<&str>, reason: &str) {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("app");
    let asset = app.join("assets").join(name);
    std::fs::create_dir_all(asset.parent().unwrap()).unwrap();
    std::fs::write(&asset, "referenced bytes").unwrap();
    let extra_view = alias.map_or_else(String::new, |alias| {
        std::fs::write(app.join("assets").join(alias), "referenced bytes").unwrap();
        format!("      image \"assets/{alias}\" alt=\"Alias\"\n")
    });
    std::fs::write(
        app.join("app.json"),
        r#"{"name":"Collision","app":{"id":"dev.exact.collision","name":"Collision"}}"#,
    )
    .unwrap();
    std::fs::write(
        app.join("app.contract"),
        format!(
            r#"routes nav
  home "/" render=build
{route}component App
  view
    column
      image "assets/{name}" alt="Item"
      text top(nav).url
{extra_view}"#
        ),
    )
    .unwrap();
    let out = dir.path().join("uncreated/dist");
    let result = crate::build(&crate::Build {
        app,
        out: out.clone(),
        development: false,
        fragment: None,
    });
    assert_eq!(result.exit_code, 1, "{:?}", result.findings);
    assert!(
        result
            .findings
            .iter()
            .any(|finding| finding.message.contains(reason)),
        "{:?}",
        result.findings
    );
    assert!(!out.parent().unwrap().exists());
    assert_eq!(std::fs::read_to_string(asset).unwrap(), "referenced bytes");
}

fn refuse_asset_overlapping_a_route(path: &str) {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("app");
    let asset = app.join(path);
    std::fs::create_dir_all(asset.parent().unwrap()).unwrap();
    std::fs::write(&asset, "referenced bytes").unwrap();
    std::fs::write(
        app.join("app.json"),
        r#"{"name":"Collision","app":{"id":"dev.exact.collision","name":"Collision"}}"#,
    )
    .unwrap();
    std::fs::write(
        app.join("app.contract"),
        format!(
            r#"routes nav
  home "/" render=build
  item "/Assets/item" render=build
component App
  view
    image "{path}" alt="Item"
"#
        ),
    )
    .unwrap();
    let out = dir.path().join("uncreated/dist");
    let result = crate::build(&crate::Build {
        app,
        out: out.clone(),
        development: false,
        fragment: None,
    });
    assert_eq!(result.exit_code, 1, "{:?}", result.findings);
    assert!(
        result
            .findings
            .iter()
            .any(|finding| finding.message.contains(&format!(
                "Generated document overlaps referenced asset {path}"
            ))),
        "{:?}",
        result.findings
    );
    assert!(!out.parent().unwrap().exists());
    assert_eq!(std::fs::read_to_string(asset).unwrap(), "referenced bytes");
}

fn assert_reserved(request: &crate::Build, url: &str, prefix: &str) {
    let built = crate::build_unmeasured(request);
    assert_eq!(built.exit_code, 1, "{url} {:?}", built.findings);
    assert_eq!(built.findings[0].id, "web.input-invalid");
    let message = &built.findings[0].message;
    assert!(
        message.contains(url) && message.contains(&format!("reserved prefix {prefix}")),
        "{message}"
    );
    assert!(!request.out.exists());
}

#[test]
fn seeded_web_entries_cannot_shadow_fixture_scripts() {
    use std::fs;
    let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../apps/web-fixture");
    let (_tmp, mut request) =
        crate::regressions_tests::fixture(include_str!("../../apps/web-fixture/app.contract"));
    fs::create_dir(request.app.join("assets")).unwrap();
    for file in ["article.contract", "assets/hero.svg", "assets/object.svg"] {
        fs::copy(fixture.join(file), request.app.join(file)).unwrap();
    }
    let manifest = request.app.join("app.json");
    let original = include_str!("../../apps/web-fixture/app.json");
    let mut app: serde_json::Value = serde_json::from_str(original).unwrap();
    for development in [false, true] {
        request.development = development;
        fs::write(&manifest, original).unwrap();
        let site = crate::prepare(&request).unwrap();
        let script = site
            .files
            .keys()
            .find(|name| name.starts_with("regions/") && name.ends_with(".js"))
            .unwrap();
        let url = format!("/{script}");
        app["web_entries"] = serde_json::json!([url]);
        fs::write(&manifest, app.to_string()).unwrap();
        assert_reserved(&request, &url, "/regions/");
    }
}

#[test]
fn seeded_routes_and_redirects_cannot_claim_publication_paths() {
    let source = r#"routes nav:
  home "/" render=build
  map "/regions-map" render=build
component App:
  view:
    text top(nav).url
"#;
    let (_tmp, request) = crate::regressions_tests::fixture(source);
    let site = crate::prepare(&request).unwrap();
    assert!(site.files.contains_key("regions-map/index.html"));
    let check = |row: &str, url: &str, prefix: &str| {
        let app = source.replace("component App", &format!("  {row}\ncomponent App"));
        std::fs::write(request.app.join("app.contract"), app).unwrap();
        assert_reserved(&request, url, prefix);
    };
    for (url, prefix) in [
        ("/regions/app.js", "/regions/"),
        ("/assets/:id", "/assets/"),
    ] {
        check(&format!(r#"item "{url}""#), url, prefix);
    }
    for (url, prefix) in [
        ("/exact-pkg/old", "/exact-pkg/"),
        ("/routes.json", "/routes.json"),
    ] {
        check(&format!(r#"redirect "{url}" -> home"#), url, prefix);
    }
    check(
        r#"item "/:section/intro" render=build pages=["regions"]"#,
        "/regions/intro",
        "/regions/",
    );
    std::fs::write(request.app.join("app.contract"), source).unwrap();
    std::fs::write(
        request.app.join("app.json"),
        r#"{"app":{"id":"dev.exact.test","name":"Test"},"web_entries":["/%72egions/a?x=1"]}"#,
    )
    .unwrap();
    assert_reserved(&request, "/%72egions/a?x=1", "/regions/");
}

#[test]
fn seeded_external_exact_refuses_generated_files_before_writing() {
    let (_tmp, request) = crate::regressions_tests::fixture(
        r#"routes nav:
  lookup "/de/whois-lookup" render=build
  notfound render=build
component App:
  view:
    text "Search"
"#,
    );
    for file in [
        "/provenance.json",
        "/de/whois-lookup/index.html",
        "/DE/WHOIS-LOOKUP",
    ] {
        let manifest = serde_json::json!({
            "app":{"id":"dev.exact.search","name":"Search"},
            "web_routes":{"external_exact":[file]}
        });
        std::fs::write(request.app.join("app.json"), manifest.to_string()).unwrap();
        let refused = crate::build_unmeasured(&request);
        assert!(
            refused
                .findings
                .iter()
                .any(|d| d.message.contains("external_exact") && d.message.contains(file)),
            "{:?}",
            refused.findings
        );
        assert!(!request.out.exists());
    }
}

#[test]
fn seeded_external_paths_refuse_the_path_a_redirect_serves() {
    // Each row holds an option, its entry, a redirect and a request under the entry.
    let statistics = "/domain-extensions/statistics";
    let rows = [
        ("external_exact", "/de", "/old/../de", "/de"),
        ("external_exact", "/", "/.", "/"),
        (
            "external_exact",
            statistics,
            "/old/../domain-extensions/statistics",
            statistics,
        ),
        ("external_exact", "/de/one", "/old/../de/:id", "/de/one"),
        ("external_paths", "/whois", "/old/../whois/x", "/whois/x"),
    ];
    let redirects: String = rows
        .iter()
        .map(|(_, _, source, _)| format!("  redirect \"{source}\" -> lookup\n"))
        .collect();
    let source = format!(
        r#"routes nav:
  lookup "/de/whois-lookup" render=build
  domain "/domain-extensions/:tld" render=build pages=["com"]
{redirects}  notfound render=build
component App:
  view:
    text "Search"
"#
    );
    let app = serde_json::json!({"app":{"id":"dev.exact.search","name":"Search"}});
    // Without either option the static host answers each request with the redirect.
    check_publication(
        &app,
        &source,
        &format!(
            "for(const row of {})assert.equal((await serve(row[3])).redirect,'/de/whois-lookup',row[3]);",
            serde_json::json!(rows)
        ),
    );
    let mut accepted = Vec::new();
    for (key, entry, redirect, _) in rows {
        let mut manifest = app.clone();
        manifest["web_routes"] = serde_json::json!({key:[entry]});
        let (dir, refused) = crate::tests::build_app(&manifest.to_string(), &source, false);
        // The prefix refusal names the redirect alone.
        let named = |d: &crate::Diagnostic| {
            d.message.contains(key)
                && d.message.ends_with(redirect)
                && (key == "external_paths" || d.message.contains(&format!("Remove {entry} from")))
        };
        if !refused.findings.iter().any(named) || dir.path().join("out").exists() {
            accepted.push((entry, redirect, refused.findings));
        }
    }
    assert!(accepted.is_empty(), "{accepted:#?}");
}

/// Route admission decides which path a redirect serves with the Rust
/// canonicalizer, and the static host serves it with its JavaScript port.
#[test]
fn seeded_static_host_canonicalizes_like_route_admission() {
    let parts = [
        "/", "/", "\\", ".", "..", "%2e", "%2E", ".%2e", "%2E.", "%2e%2E", "?", "#", " ", "\t",
        "\n", "\r", "\0", "\x7f", "%", "%64", "%2F", "%2f", "%5C", "é", "\"", "<", "^", "`", "{",
        "|", "'", "+", ":id", "de", "old", "a.b",
    ];
    let mut seed = 7067u32;
    let mut next = |n| {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        (seed >> 8) as usize % n
    };
    let mut cases: Vec<_> = ["/old/../de", "/.", "/old/../de/:id", "/old/%2E./de#top"]
        .map(str::to_owned)
        .into();
    for _ in 0..100_000 {
        let mut raw = String::new();
        for _ in 0..1 + next(12) {
            if next(4) != 0 {
                raw.push('/');
            }
            raw.push_str(parts[next(parts.len())]);
        }
        cases.push(raw);
    }
    let pairs: Vec<_> = cases
        .iter()
        .map(|raw| (raw, exact_route::canonical(raw)))
        .collect();
    let output = crate::tests::bun::run(&format!(
        r#"
import {{canonical}} from './serve/route-pattern.js';
for (const [raw, rust] of {}) {{
  if (canonical(raw) !== rust) throw Error(JSON.stringify([raw, canonical(raw), rust]));
}}
"#,
        serde_json::to_string(&pairs).unwrap()
    ));
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// The reviewed cases and the first generated rows of the differential check;
/// the hourly run covers 100,000 pairs (`external_paths_tests`).
#[test]
fn seeded_external_entries_are_refused_as_the_static_host_serves_them() {
    use crate::external_paths_tests::{cases, differential};
    let counts = differential(&cases(1_000));
    assert!(
        counts.refused >= 100 && counts.accepted >= 100 && counts.exception >= 2,
        "{counts:?}"
    );
}

#[test]
fn seeded_external_paths_do_not_publish_cold_documents() {
    let source = r#"routes nav:
  home "/" render=build
  item "/items/:id" render=request
  notfound render=build
component App:
  view:
    column:
      head title=top(nav).name
      link href="/docs/read?lang=fr#start":
        text "Read"
      link href="/items/one":
        text "Item"
"#;
    let (_tmp, mut request) = crate::regressions_tests::fixture(source);
    std::fs::write(request.app.join("app.json"), r#"{"app":{"id":"dev.exact.paths","name":"Paths"},"web_routes":{"external_paths":["/docs","/provenance.json"]}}"#).unwrap();
    let refused = crate::build_unmeasured(&request);
    assert!(refused.findings[0]
        .message
        .contains("external_paths covers /provenance.json"));
    assert!(!request.out.exists());
    request.development = false;
    let site = crate::prepare(&request).unwrap();
    let table = std::str::from_utf8(&site.files["routes.json"]).unwrap();
    assert!(table.contains("/items/one"), "{table}");
    assert!(!table.contains("docs"), "{table}");
    let html = std::str::from_utf8(&site.files["index.html"]).unwrap();
    assert!(html.contains(r#"href="/docs/read?lang=fr#start""#));
}

#[test]
fn seeded_external_paths_skip_only_sibling_markdown_links_in_discovery() {
    let (_tmp, request) = crate::regressions_tests::fixture(
        r#"component App:
  view:
    text "[Outside](/outside) [Local](/b#start)" markup="markdown"
"#,
    );
    let (compiled, map) = contract::compile_path_mapped(&request.app.join("app.contract")).unwrap();
    let runner = crate::projection::boot(compiled, "/").unwrap();
    let mut plan = crate::plan::Plan::new(runner.plan());
    plan.facts
        .route_options
        .external_paths
        .prefixes
        .push("/outside".into());
    let mut census = crate::census::Census::default();
    census.split_regions = true;
    let page = crate::projection::project_plan(
        plan,
        &runner,
        Some((&map, &request.app)),
        &[],
        &mut census,
        (false, false),
    )
    .unwrap();
    assert_eq!(page.region_links, ["/b"]);
}

#[test]
fn seeded_external_paths_agree_across_browser_and_publisher() {
    external_cases(false);
}

#[test]
#[ignore = "requires Chromium and Playwright"]
fn seeded_external_paths_stay_on_origin_in_chromium() {
    external_cases(true);
}

fn external_cases(browser: bool) {
    use contract_types::routes::external_link;
    let paths = contract_syntax::ExternalPaths {
        prefixes: ["/docs", "/app/page/docs", "/api/v1.0_~-"]
            .map(str::to_owned)
            .into(),
        exact: ["/", "/de", "/domain-extensions/statistics"]
            .map(str::to_owned)
            .into(),
    };
    let mut cases = Vec::new();
    for (name, raw, expected) in [
        ("root", "/?q=%20#top", true),
        ("localized root", "/de#top", true),
        ("static sibling", "/domain-extensions/statistics", true),
        ("trailing slash", "/de/", false),
        ("descendant", "/de/whois-lookup", false),
        ("different case", "/DE", false),
        ("escaped spelling", "/d%65", false),
        ("backslash", r"/de\", false),
        ("relative", "de", false),
        ("deferred startup", "/docs/intro", true),
        ("cross-origin window", "https://other.example/docs", false),
        ("leading backslash", r"\docs?q=1#start", false),
        ("relative at canonical page", "docs", false),
        ("published index", "/about/index.html", false),
        ("prefetch", "/docs/two?x=%20#next", true),
        ("shell typo", "typo", false),
        ("query only", "?bogus=1", false),
        ("alternate document", "./docs", false),
        ("space before fragment", "/docs #start", false),
        ("space after dots", "/docs/.. #start", false),
        ("drive into prefix", "/x:/../docs?q=1", false),
        ("drive beyond prefix", "/docs/x:/../../typo", false),
        ("template backslash", r"/docs\two", false),
        ("keyboard", "/docs#start", true),
        ("same-origin absolute", "https://app.example/docs", false),
        ("encoded segment", "/d%6fcs", false),
        ("encoded child", "/docs/a%2fb", false),
        ("partial", "/docs2", false),
        ("redirect", "/old", false),
        ("dot", "/docs/.", false),
        ("double slash", "//docs", false),
        ("nested", "/api/v1.0_~-/a", true),
    ] {
        assert_eq!(external_link(&paths, raw), expected, "{name}");
        cases.push((raw.to_owned(), expected));
    }
    let mut seed = 7067u32;
    let mut next = |n| {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        (seed >> 8) as usize % n
    };
    let starts = [
        "",
        "/",
        "/doc",
        "/docs",
        "/docs/",
        "/docs/..",
        &paths.prefixes[1],
        &paths.prefixes[2],
    ];
    let alphabet = b"/\\.%?#: \t\n\x00\x7f/./abcdefghijklmnopqrstuvwxyz";
    for _ in 0..100_000 {
        let mut raw = starts[next(starts.len())].to_owned();
        for _ in 0..8 + next(23) {
            raw.push(alphabet[next(alphabet.len())] as char);
        }
        let answer = external_link(&paths, &raw);
        cases.push((raw, answer));
    }
    let script = format!(
        r#"
function check(pairs) {{
  const external = {}, prefixes = {}, exact = {};
  const routes = ['', '/app/page', '/app/docs', '/local', '/old', '/order', '/about', '/catering', '/detail', '/other'];
  const bases = new Set(routes.flatMap(p => [p||'/',p+'/',p+'/index.html']).concat('/404.html'));
  const origin = 'https://app.example';
  let accepted = 0;
  for (const [s,rust] of pairs) {{
    if (external(s)!==rust) throw Error('Decision for '+JSON.stringify(s));
    if (!rust) continue;
    accepted++;
    const prefix = prefixes.find(p=>s.startsWith(p));
    for (const base of bases) {{
      const u = new URL(s,origin+base);
      const inPrefix = prefix && (u.pathname===prefix || u.pathname.startsWith(prefix+'/'));
      if (u.origin!==origin || !(inPrefix || (exact.includes(u.pathname) && u.pathname===s.split(/[?#]/,1)[0])))
        throw Error(JSON.stringify([s,base,u.href]));
    }}
  }}
  if (!accepted) throw Error('No sibling links');
  return [pairs.length,accepted,accepted*bases.size];
}}
const pairs = {};
if ({browser}) {{
  const {{suiteBrowser}} = await import('../tools/browser/launch.mjs');
  const host = await suiteBrowser();
  try {{
    const page = await host.newPage();
    console.log(await page.evaluate('('+check+')('+JSON.stringify(pairs)+')'));
  }} finally {{await host.browser.close()}}
}} else console.log(check(pairs));
"#,
        crate::routes::external_test(&paths).unwrap(),
        serde_json::json!(paths.prefixes),
        serde_json::json!(paths.exact),
        serde_json::to_string(&cases).unwrap()
    );
    let output = crate::tests::bun::run(&script);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    println!("{}", String::from_utf8_lossy(&output.stdout));
}

#[path = "refusal_tests.rs"]
mod refusal_tests;

#[test]
fn seeded_captions_do_not_select_startup_or_navigation_handlers() {
    let source = include_str!("../../apps/web-fixture/delivery-turn/startup/app.contract");
    let mut failed = Vec::new();
    for caption in [
        "data-exact-route-requests",
        "function regionRunLink( function regionEntryChange(",
        "data-exact-viewport",
        "data-exact-height-target",
        "r._focus",
        "document.currentScript",
        "!startupBoundary(activate))activate();",
    ] {
        let source = source.replace(r#"text "Mark""#, &format!(r#"text "{caption}""#));
        let (_temp, mut request) = crate::regressions_tests::fixture(&source);
        request.development = false;
        let built = crate::build_unmeasured(&request);
        assert_eq!(built.exit_code, 0, "{:?}", built.findings);
        let read = |path: &str| std::fs::read_to_string(request.out.join(path)).unwrap();
        let root = read("index.html");
        let arrival = read("routes/1.html");
        let boot = arrival
            .split_once(r#"<script defer src="/"#)
            .and_then(|(_, rest)| rest.split_once('"'))
            .map(|(path, _)| read(path))
            .unwrap_or_default();
        if !root.contains("function startupBoundary(")
            || !arrival.contains("<script data-exact-route-requests>")
            || !boot.contains(&format!(r#""{caption}""#))
            || !boot.contains("if(_s||!startupBoundary(activate))activate();")
            || !boot.contains("return {nav(e){routeCapture(e);firstLink(e);},ec:firstEntry};")
        {
            failed.push(caption);
        }
    }
    assert!(failed.is_empty(), "{failed:?}");
}

#[test]
fn split_templates_carry_their_own_row_helpers() {
    use std::fs;
    let source = r#"routes nav:
  home "/" render=build
  catalog "/catalog" render=build
  notfound render=build
component App:
  state alt = false
  state angle = 0
  action follow(url: string):
    nav = go(nav, url)
  action toggle:
    alt = !alt
  action rotate(dx: number, dy: number):
    angle = angle + dx
  view:
    column navigationKey="main" navigate=follow:
      link href="/catalog":
        text "Catalog"
      if top(nav).name == "home":
        column:
          button (alt ? "/*<tx.art>*/" : "Toggle") press=toggle
          input focus=toggle aria-label="Field"
          text "PAD"
      elif top(nav).name == "catalog":
        column:
          ROWS
      else:
        text "Missing"
"#;
    // Cross the split threshold with a single static row.
    let source = source.replace("PAD", &"x".repeat(1200));
    let photo = r#"image (alt ? "/a.jpg" : "/b.jpg") alt="Photo""#;
    let live = r#"image (alt ? "symbol:icon.day" : "/photo.jpg") alt="Photo"
          video src=(alt ? "/a.mp4" : "/b.mp4")
          head canonical=(alt ? "/a" : "/b") image=(alt ? "/a.jpg" : "/b.jpg")
          box pan=rotate rotate=angle width=40 height=40"#;
    let names = [
        "$image",
        "$media",
        "$href",
        "$mcss",
        "$symbolSource",
        "$symbolRow",
    ];
    for (rows, artwork, helpers) in [
        (
            r#"text "'data-symbol': $image( $media( $href( $mcss(""#,
            false,
            &[][..],
        ),
        (r#"image "symbol:refresh" alt="Refresh""#, true, &[][..]),
        (photo, false, &["$image"][..]),
        (live, true, &names[..]),
    ] {
        let (_temp, mut request) = crate::regressions_tests::fixture(&source.replace("ROWS", rows));
        request.development = false;
        if rows == live {
            fs::write(
                request.app.join("app.forma"),
                "forma Sky\nicons\n  icon.day = icon(svg \"day.svg\")\n",
            )
            .unwrap();
            fs::create_dir(request.app.join("assets")).unwrap();
            fs::write(
                request.app.join("assets/day.svg"),
                r#"<svg viewBox="0 0 24 24"><path d="M2 2H22V22H2Z"/></svg>"#,
            )
            .unwrap();
        }
        let site = crate::prepare(&request).unwrap();
        let regions = site.regions.as_ref().unwrap();
        assert_eq!(regions["single_session"], true);
        let read =
            |file: &str| std::str::from_utf8(&site.files[file.trim_start_matches('/')]).unwrap();
        let home = read(
            regions["entries"]["index.html"]["boot"]
                .as_str()
                .unwrap_or("index.html"),
        );
        let catalog = read(regions["templates"]["catalog"].as_str().unwrap());
        if helpers.is_empty() {
            assert!(!read("catalog/index.html").contains("<script"));
        }
        assert!(!home.contains("Refresh"));
        assert!(home.contains(r"/*\u003ctx.art>*/"));
        assert!(home.contains("function patchRows("));
        assert!(!home.contains("document.createElementNS("));
        assert!(!home.contains("innerHTML="));
        assert_eq!(home.contains("row.make?.()"), artwork);
        assert_eq!(home.contains("row.paint(node)"), artwork);
        assert_eq!(catalog.contains("document.createElementNS("), artwork);
        assert_eq!(catalog.contains("innerHTML="), artwork);
        let fallback = read(regions["templates"]["notfound"].as_str().unwrap());
        assert!(!fallback.contains("document.createElementNS("));
        for name in names {
            let definition = format!("function {name}(");
            assert!(!home.contains(name), "{name}");
            assert!(!fallback.contains(name), "{name}");
            assert_eq!(
                catalog.matches(&definition).count(),
                usize::from(helpers.contains(&name)),
                "{name}"
            );
        }
        let mut required = names.to_vec();
        required.extend(["$art", "finite"]);
        let missing = crate::chunk_api::missing_session_helpers(catalog, &required).unwrap();
        assert!(missing.is_empty(), "{missing:?}");
    }
    // A helper bound in every opening document stays in the session context.
    let shared = source.replace("ROWS", photo).replace(
        "      if top(nav)",
        &format!("      {photo}\n      if top(nav)"),
    );
    let (_temp, mut request) = crate::regressions_tests::fixture(&shared);
    request.development = false;
    let site = crate::prepare(&request).unwrap();
    let regions = site.regions.as_ref().unwrap();
    let path = regions["templates"]["catalog"].as_str().unwrap();
    let module = std::str::from_utf8(&site.files[path.trim_start_matches('/')]).unwrap();
    assert!(module.contains("$image("));
    assert!(!module.contains("function $image("));
    assert!(
        crate::chunk_api::missing_session_helpers(module, &["$image"])
            .unwrap()
            .is_empty()
    );
}

#[test]
fn escaped_route_literals_are_checked_before_publication() {
    let manifest =
        r#"{"app":{"id":"test.paths","name":"Paths"},"web_routes":{"reserved_literals":true}}"#;
    for pattern in [
        "/%FF/:id",
        "/%zz/:id",
        "/a%2Fb/x",
        "/a%2Fb/:id",
        "/a%00b/:id",
        "/a%5Cb/:id",
    ] {
        let source = format!(
            r#"routes nav:
  root "/"
    first "{pattern}"
component App:
  view:
    text top(nav).name
"#
        );
        let (_dir, built) = crate::tests::build_app(manifest, &source, false);
        assert_eq!(built.exit_code, 1, "{pattern}");
        let message = &built.findings[0].message;
        assert!(
            message.contains("valid UTF-8 escapes") && message.contains(pattern),
            "{message}"
        );
    }
}

fn check_publication(manifest: &serde_json::Value, source: &str, script: &str) {
    let (dir, built) = crate::tests::build_app(&manifest.to_string(), source, false);
    assert_eq!(built.exit_code, 0, "{:?}", built.findings);
    std::fs::write(
        dir.path().join("out.json"),
        serde_json::to_vec(&built).unwrap(),
    )
    .unwrap();
    let js = format!(
        r#"
import {{staticPublication}} from './serve/static-publication.mjs';
import assert from 'node:assert/strict';
const out={}, serve=staticPublication(out);
{script}
"#,
        serde_json::json!(dir.path().join("out"))
    );
    let output = crate::tests::bun::run(&js);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn seeded_web_entries_reject_escaped_separators_and_nul_in_paths() {
    let source = r#"routes nav:
  home "/" render=build
  item "/items/:a" render=request
  notfound render=build
component App:
  view:
    text searchParam(top(nav), "q")
"#;
    let valid = "/gone//%2500%252F%255C/?q=%00%2F%5C";
    let escapes = ["%00", "%2F", "%5C", "%2f", "%5c"];
    let manifest = |url: &str| serde_json::json!({"app":{"id":"test.paths","name":"Paths"},"web_entries":[url]});
    let js = format!(
        r#"import {{decodedPath}} from './serve/route-pattern.js';
assert.equal((await serve('{valid}')).status, 200);
for (const escape of {}) assert.equal(decodedPath('/gone/a' + escape + 'b'), null);"#,
        serde_json::json!(escapes)
    );
    check_publication(&manifest(valid), source, &js);
    for escape in escapes {
        let url = format!("/gone/a{escape}b");
        let (dir, built) = crate::tests::build_app(&manifest(&url).to_string(), source, false);
        assert_eq!(built.exit_code, 1, "{url}");
        assert!(!dir.path().join("out").exists());
        let finding = &built.findings[0];
        assert_eq!(finding.id, "web.input-invalid");
        let message = &finding.message;
        assert!(
            message.contains(&url) && message.contains(&format!("Remove {escape}")),
            "{message}"
        );
    }
}

#[test]
fn escaped_paths_agree_across_web_readers() {
    let source = r#"routes nav:
  root "/"
    exact "/studio/search"
    percent "/100%25/search"
    search "/:ws/search"
    plus "/%2B/:id/detail"
    space "/a%20b/:id/detail"
    unicode "/é/:id/detail"
    colon "/%3Aname/:id/detail"
component App:
  view:
    text top(nav).name
"#;
    let manifest = serde_json::json!({"app":{"id":"test.paths","name":"Paths"},"web_routes":{"reserved_literals":true}});
    let compiled = contract::compile(source).unwrap();
    let mut plan = crate::plan::Plan::new(&compiled);
    crate::routes::codec::read_options(&mut plan, &manifest).unwrap();
    let cases = [
        ("/Studio/search", Some("search")),
        ("/%73tudio/search", Some("exact")),
        ("/studio/%73earch", Some("exact")),
        ("/100%25/search", Some("percent")),
        ("/100%2525/search", Some("search")),
        ("/%31%30%30%25%32%35/%73%65%61%72%63%68", Some("search")),
        ("/a%252Fb/search?ignored=%zz", Some("search")),
        ("/%2B/x/detail", Some("plus")),
        ("/%2b/x/detail", Some("plus")),
        ("/+/x/detail", Some("plus")),
        ("/a%20b/x/detail", Some("space")),
        ("/A%20b/x/detail", None),
        ("/%c3%a9/x/detail", Some("unicode")),
        ("/%C3%89/x/detail", None),
        ("/%3Aname/x/detail", Some("colon")),
        ("/%3ANAME/x/detail", None),
        ("/other/x/detail", None),
        ("/%2E%2E/search", None),
        ("/studio/%2e", None),
        ("/studio%2Freports/search", None),
        ("/studio%5Creports/search", None),
        ("/a%00b/search", None),
        ("/%FF/search", None),
        ("/%zz/search", None),
        ("/%/search", None),
        ("/100%/search", None),
    ];
    for (url, owner) in cases {
        let index = plan.route_pattern(url);
        assert_eq!(index.map(|i| plan.str(plan.routes[i].name)), owner, "{url}");
    }
    let js = format!(
        r#"
import {{matchPattern}} from './serve/route-pattern.js';
import {{readFileSync}} from 'node:fs';
const rows=JSON.parse(readFileSync(out+'/routes.json')).filter(r=>!r.redirect);
{}
for(const [url,owner] of {}){{
  let d;
  try{{d=routeURL(url,true);}}
  catch(e){{if(!['Type','Utf8','Escape','UnknownRoute'].includes(e.reason))throw e;}}
  assert.equal(d?.row.name??null,owner,url);
  if(d)assert.equal(routeURL(d.url).row,d.row,url);
  const index=matchPattern(rows,url);
  assert.equal(routeRows[index]?.name??null,owner,url);
  const res=await serve(url);
  assert.equal(res.status,owner?200:404,url);
  if(owner)assert.equal(res.found.route,'/'+rows[index].document,url);
}}
const search=routeRows.find(r=>r.name==='search');
assert.throws(()=>routePathname(search,{{ws:'100%'}}),e=>e.reason==='UnknownRoute');
assert.equal(routeURL('/a%252Fb/search').params.ws,'a%2Fb');
"#,
        crate::routes::codec::emit_for_plan(&plan),
        serde_json::json!(cases)
    );
    check_publication(&manifest, source, &js);
}

#[test]
fn seeded_capture_redirect_escapes_fail_check_and_publication() {
    let manifest = r#"{"app":{"id":"test.paths","name":"Paths"}}"#;
    for pattern in [
        "/%zz/:a",
        "/old/:a/%",
        "/%FF/:a",
        "/%2F/:a",
        "/%5C/:a",
        "/%00/:a",
    ] {
        let row = format!(r#"redirect "{pattern}" -> lookup"#);
        let source = crate::external_paths_tests::source(&row, None);
        let (dir, built) = crate::tests::build_app(manifest, &source, false);
        assert_eq!(built.exit_code, 1, "{pattern}");
        assert!(!dir.path().join("out").exists());
        let checked = contract::check_path(&dir.path().join("app.contract"));
        let error = &checked.diagnostics[0].error;
        assert_eq!(error.id, "route-pattern", "{error:?}");
        let line = source.lines().nth(error.span.line as usize - 1).unwrap();
        assert_eq!(line.trim(), row);
        let name = format!("redirect {pattern}");
        assert!(error.message.contains(&name), "{error:?}");
        assert!(built.findings[0].message.contains(&error.message));
    }
}

#[test]
fn static_redirects_match_the_source_spelling_before_route_decoding() {
    let source = r#"routes nav:
  root "/" render=build:
    home "/home" render=build
    lit "/a%20b/x" render=build
    item "/items/:id" render=request
  redirect "/old%2Fpath" -> home
  redirect "/old%5Cpath" -> home
  redirect "/old%00path" -> home
  redirect "/old%FF" -> home
  redirect "/old%zz" -> home
  redirect "/kept%zz/:id/.." -> home
  redirect "/%25zz/:id" -> item
  redirect "/old%20name//:x" -> home
  redirect "/raw space//:a" -> home
  redirect "/old%2Bpath" -> home
  redirect "/old|path" -> home
component App:
  view:
    text top(nav).name
"#;
    let manifest = serde_json::json!({"app":{"id":"test.paths","name":"Paths"}});
    check_publication(
        &manifest,
        source,
        r#"
for (const path of ['/old%2Fpath', '/old%5Cpath', '/old%00path', '/old%FF', '/old%zz', '/kept%zz/',
    '/old%2Bpath', '/old|path', '/old%7Cpath']) {
  assert.deepEqual(await serve(path+'?from=old'), {status:302, redirect:'/home?from=old'}, path);
}
for (const path of ['/old%2fpath', '/old+path', '/old%2bpath', '/old%7cpath',
    '/a/%2e%2e/old%2Fpath', '/a/%2e%2e/routes.json']) {
  assert.equal((await serve(path)).status, 404, path);
}
assert.equal((await serve('/home')).status, 200);
assert.equal((await serve('/%zz/book')).status, 404);
assert.deepEqual(await serve('/%25zz/book?q=1'), {status:302, redirect:'/items/book?q=1'});
assert.deepEqual(await serve('/old%20name//book?q=1'), {status:302, redirect:'/home?q=1'});
assert.deepEqual(await serve('/raw%20space//book?q=1'), {status:302, redirect:'/home?q=1'});
assert.deepEqual(await serve('/%61%20%62/%78'), {status:308, redirect:'/a%20b/x'});
"#,
    );
}

#[test]
fn seeded_embed_keeps_quoted_document_apis() {
    let message = "document.currentScript";
    let more =
        "document.activeElement, document.addEventListener('click', scrollTo(, new ResizeObserver(";
    let (_dir, request) = crate::regressions_tests::fixture(&format!(
        r#"component App:
  state message = "{more}"
  action show:
    message = "{message}"
  view:
    column:
      text message
      button "Show" press=show
"#
    ));
    let built = crate::build_embed(&request, &Default::default());
    assert_eq!(built.exit_code, 0, "{:?}", built.findings);
    let js = std::fs::read_to_string(request.out.join("index.js")).unwrap();
    for text in [message, more] {
        assert!(js.contains(&format!(r#""{text}""#)), "{text}");
    }
    assert!(!js.contains("const r=document.currentScript.parentElement;"));
}

#[test]
fn seeded_css_slots_in_manifest_text_preserve_shared_styles() {
    let source = format!(
        "component App:\n  view:\n    column:\n{}",
        "      text \"Card\" padding=12 font-size=16 color=\"#1c1917\"\n".repeat(8)
    );
    let (_dir, mut build) = crate::regressions_tests::fixture(&source);
    build.development = false;
    let publish = |title: &str| {
        let manifest = serde_json::json!({
            "name": title, "app": {"id": "test.cards", "name": "Cards"}
        });
        std::fs::write(build.app.join("app.json"), manifest.to_string()).unwrap();
        let mut site = crate::prepare(&build).unwrap();
        String::from_utf8(site.files.remove("index.html").unwrap()).unwrap()
    };
    let plain = publish("Title");
    assert_eq!(plain.matches("class=\"e0\"").count(), 8);
    let title = "\x1dS\x1d\x1dH0\x1d &\x1dS&\x1d";
    assert_eq!(
        publish(title),
        plain.replace("Title", &crate::sanitize::escape(title))
    );
}

#[test]
fn seeded_sdui_preserves_attribute_writer_text() {
    let writer = "if(node.getAttribute(name)!==String(value))node.setAttribute(name,value);";
    let (_dir, mut request) = crate::regressions_tests::fixture(&format!(
        r#"routes nav:
  home "/" render=build
component App:
  state label = "{writer}"
  action clear:
    label = ""
  view:
    column width=(label == "" ? 80 : 120):
      text label
      button "Clear" press=clear
      remote-surface:
        text "Slot"
"#
    ));
    for development in [false, true] {
        request.development = development;
        let site = crate::prepare(&request).unwrap();
        let html = std::str::from_utf8(&site.files["index.html"]).unwrap();
        assert!(html.contains(&format!(">{writer}<")));
        assert!(html.contains(&format!(r#""{writer}""#)));
        assert_eq!(html.matches("node.style.setProperty(k,val)").count(), 1);
    }
}

#[test]
fn seeded_sdui_style_updates_cover_initial_and_continuation_scripts() {
    let source = r#"routes nav:
  home "/" render=build:
    other "/other" render=request
component App:
  state wide = false
  action toggle:
    wide = !wide
  action follow(url: string):
    nav = go(nav, url)
  view:
    main navigationKey=`${top(nav).id}` navigate=follow:
      if top(nav).name == "home":
        column width=(wide ? 240 : 120):
          text "Home"
        button("Toggle", press=toggle)
        remote-surface testId="slot":
          text "Slot"
        link href="/other":
          text "Other"
      else:
        text "Other"
        link href="/":
          text "Home"
"#;
    fn check_script(script: &str) -> bool {
        for guard in [
            "if(fresh||node.getAttribute(name)",
            "if(node.getAttribute(name)",
        ] {
            for (offset, _) in script.match_indices(guard) {
                assert!(script[..offset].ends_with("}else "), "unguarded {guard}");
            }
        }
        script.contains("node.style.setProperty(k,val)")
    }
    for render in ["request", "build"] {
        let (_dir, mut req) = crate::regressions_tests::fixture(
            &source.replace("render=request", &format!("render={render}")),
        );
        req.development = false;
        let site = crate::prepare(&req).unwrap();
        let html = std::str::from_utf8(&site.files["index.html"]).unwrap();
        assert!(check_script(html), "{render} initial activation");
        let mut continuation = false;
        for (path, bytes) in &site.files {
            if path.starts_with("regions/") && path.ends_with(".js") {
                continuation |= check_script(std::str::from_utf8(bytes).unwrap());
            }
        }
        if render == "request" {
            assert!(continuation, "missing continuation writer");
        }
    }
}

#[test]
fn seeded_kept_resource_preserves_initializer_and_timer_text() {
    let request = "row.active={resource:index,request:row.request(),forced:!!row.force||row.enabled===false};";
    let reply = "if(success)row.value=answer.value;";
    let pointer = format!("/{reply}");
    let (_dir, mut build) = crate::regressions_tests::fixture(&format!(
        r#"routes nav:
  home "/" render=build
  catalog "/catalog" render=build
source fetchCart() as shape string:
  url "https://shop.example/cart"
  pointer "{pointer}"
component App:
  state note = "{request}"
  resource cart = fetchCart() as shape string else empty() keep
  action show:
    note = "{reply}"
  task reveal when true:
    after(40, show)
  action clear:
    note = ""
  action follow(url: string):
    nav = go(nav, url)
  view:
    column navigationKey=`${{top(nav).id}}` navigate=follow:
      text `${{note}} ${{top(nav).name}}`
      text cart
      link href="/catalog":
        text "Catalog"
      button "Clear" press=clear
"#
    ));
    std::fs::write(
        build.app.join("app.json"),
        r#"{"app":{"id":"test.shop","name":"Shop"},"grants":["net.fetch https://shop.example"]}"#,
    )
    .unwrap();
    for development in [false, true] {
        build.development = development;
        let site = crate::prepare(&build).unwrap();
        let html = std::str::from_utf8(&site.files["index.html"]).unwrap();
        for text in [request, reply, &pointer] {
            assert!(html.contains(&crate::resource::quote(text)), "{text}");
        }
        for hook in [
            "keptHydrate(index,row,req);",
            "keptPersist(row.family??entry.resource,entry.request,reply);",
        ] {
            assert_eq!(
                html.matches(hook).count(),
                usize::from(!development),
                "{hook}"
            );
        }
    }
}
