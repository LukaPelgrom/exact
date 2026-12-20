use super::*;
use std::fs;

#[test]
fn document_head_brotli_and_raw_bytes_follow_the_bound_fields() {
    let script = |source| {
        let compiled = contract::compile(source).unwrap();
        let plan = Plan::new(&compiled);
        let mut census = crate::census::Census::default();
        census.title = "Hello".into();
        helper(&plan, &census) + patch_end(&plan, &census)
    };
    let basic = script(
        r#"component App:
  view:
    head title="Home" description="Summary"
"#,
    );
    let tagged = script(include_str!("../tests/root-head.contract"));
    let robots = script("component App:\n  view:\n    head robots=\"noindex\"\n");
    assert!(robots.contains("robots"));
    assert!(!robots.contains("og:image") && !robots.contains("canonical"));
    assert!(basic.contains("documentHead") && !basic.contains("headTags"));
    assert!(tagged.contains("headTags"));
    let limits: toml::Value = toml::from_str(concat!(
        include_str!("../ratchets/root_head.toml"),
        include_str!("../ratchets/root_head_tags.toml"),
    ))
    .unwrap();
    for (row, source) in [("root_head", basic), ("root_head_tags", tagged)] {
        let raw = source.len();
        let brotli = crate::output_measure::brotli_bytes(source.as_bytes()).unwrap();
        println!("{row}={raw}/{brotli} raw/Brotli");
        for (key, size) in [("raw", raw), ("brotli", brotli)] {
            let limit = limits[row][key].as_integer().unwrap() as usize;
            assert!(size <= limit, "{row} {key} {size} exceeds {limit}");
        }
    }
}

#[test]
fn declared_samples_leave_room_for_explicit_cold_entries() {
    use std::fmt::Write;
    let dir = tempfile::tempdir().unwrap();
    let mut source = String::from("routes nav\n  home \"/\" render=build\n");
    for i in 0..63 {
        writeln!(source, "  item{i} \"/items{i}/:id\" render=request").unwrap();
    }
    source.push_str("component App\n  view\n    column\n      head title=\"Catalog\"\n      text top(nav).url\n");
    let app = dir.path().join("app");
    fs::create_dir(&app).unwrap();
    fs::write(app.join("app.contract"), source).unwrap();
    fs::write(app.join("app.json"), r#"{"name":"Catalog","app":{"id":"dev.exact.catalog","name":"Catalog"},"web_entries":["/items0/concrete"]}"#).unwrap();
    let out = dir.path().join("out");
    let built = crate::build_unmeasured(&crate::Build {
        app,
        out: out.clone(),
        development: false,
        fragment: None,
    });
    assert_eq!(built.exit_code, 0, "{:?}", built.findings);
    let rows: Vec<serde_json::Value> =
        serde_json::from_slice(&fs::read(out.join("routes.json")).unwrap()).unwrap();
    let entry = rows
        .iter()
        .find(|row| row["url"] == "/items0/concrete")
        .unwrap();
    let html = fs::read_to_string(out.join(entry["document"].as_str().unwrap())).unwrap();
    assert!(html.contains(">/items0/concrete<"));
}

#[test]
fn seeded_head_hooks_refuse_missing_and_duplicate_anchors() {
    let plan = contract::compile(include_str!("../tests/root-head.contract")).unwrap();
    let plan = crate::plan::Plan::new(&plan);
    let census = crate::census::Census::default();
    let anchor = "/*head.patch-end*/";
    let template = crate::resource::RUNTIME;
    assert!(simple_patch(&plan, template, &census)
        .unwrap()
        .contains("if(parent===r)documentHead();"));
    for replacement in [String::new(), anchor.repeat(2)] {
        assert!(
            simple_patch(&plan, &template.replace(anchor, &replacement), &census)
                .unwrap_err()
                .contains(anchor)
        );
    }
}

#[test]
fn authored_notfound_does_not_spend_a_concrete_url() {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("app");
    fs::create_dir(&app).unwrap();
    fs::write(
        app.join("app.contract"),
        "routes nav\n  home \"/\" render=build\n  item \"/items/:id\" render=request\n  notfound render=build\ncomponent App\n  view\n    text top(nav).name\n",
    )
    .unwrap();
    for (count, development) in [(63, false), (64, false), (63, true)] {
        let entries = (0..count)
            .map(|i| format!("/items/{i}"))
            .collect::<Vec<_>>();
        fs::write(
            app.join("app.json"),
            serde_json::json!({
                "name": "Entry budget",
                "app": {"id": "dev.exact.entry-budget", "name": "Entry budget"},
                "web_closure_limit": 64,
                "web_entries": entries,
            })
            .to_string(),
        )
        .unwrap();
        let out = dir.path().join(format!("{count}-{development}"));
        let result = crate::build_unmeasured(&crate::Build {
            app: app.clone(),
            out: out.clone(),
            development,
            fragment: None,
        });
        if count == 64 {
            assert_ne!(result.exit_code, 0);
            assert!(result
                .findings
                .iter()
                .any(|d| d.message.contains("exceeds 64 URLs")));
            assert!(!out.exists());
        } else {
            assert_eq!(result.exit_code, 0, "{:?}", result.findings);
            let rows: Vec<serde_json::Value> =
                serde_json::from_slice(&fs::read(out.join("routes.json")).unwrap()).unwrap();
            assert_eq!(
                rows.iter().filter(|row| row["url"].is_string()).count(),
                count
            );
            assert!(out.join("404.html").is_file());
        }
    }
}

#[test]
fn seeded_cold_entry_declarations_refuse_invalid_urls_and_growth() {
    let compiled=contract::compile("routes nav\n  home \"/\" render=build\n  away \"/away\" render=build\ncomponent App\n  view\n    text top(nav).name\n").unwrap();
    let plan = Plan::new(&compiled);
    let entries = serde_json::json!(["/away"]);
    let mut docs = vec![("/".into(), "index.html".into())];
    let mut table = b"[]".to_vec();
    let mut known = KnownUrls::new(&plan, &docs, &BTreeSet::new());
    entry_documents(&plan, Some(&entries), &mut docs, &mut table, &mut known).unwrap();
    assert_eq!(docs.len(), 2);
    for value in [
        serde_json::json!({}),
        serde_json::json!([false]),
        serde_json::json!(["/%61way"]),
    ] {
        assert!(entry_documents(
            &plan,
            Some(&value),
            &mut docs.clone(),
            &mut table.clone(),
            &mut known
        )
        .is_err());
    }
    let mut full = (0..DEFAULT_LIMIT)
        .map(|i| (format!("/entry-{i}"), format!("entry-{i}.html")))
        .collect::<Vec<_>>();
    let mut known = KnownUrls::new(&plan, &full, &BTreeSet::new());
    assert!(entry_documents(&plan, Some(&entries), &mut full, &mut table, &mut known).is_err());
}

#[test]
fn seeded_closure_limit_default_512_and_override() {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("app");
    fs::create_dir(&app).unwrap();
    let mut links = String::new();
    for i in 0..70 {
        links.push_str(&format!(
            "        link href=\"/items/{i}\"\n          text \"Item {i}\"\n"
        ));
    }
    let src = format!(
        "routes nav\n  home \"/\" render=build\n  item \"/items/:id\" render=request\ncomponent App\n  view\n    column\n      head title=`Catalog ${{top(nav).url}}`\n      if top(nav).name == \"home\"\n{links}      if top(nav).name == \"item\"\n        text top(nav).params.id\n"
    );
    fs::write(app.join("app.contract"), src).unwrap();

    // 1. 70-link static catalog builds under the default 512 ceiling.
    fs::write(
        app.join("app.json"),
        r#"{"name":"Catalog","app":{"id":"dev.exact.catalog70","name":"Catalog"}}"#,
    )
    .unwrap();
    let out_ok = dir.path().join("ok");
    let ok = crate::build_unmeasured(&crate::Build {
        app: app.clone(),
        out: out_ok,
        development: false,
        fragment: None,
    });
    assert_eq!(ok.exit_code, 0, "{:?}", ok.findings);

    // 2. Explicit web_closure_limit: 5 refuses the 70-link catalog loudly.
    fs::write(
        app.join("app.json"),
        r#"{"name":"Catalog","app":{"id":"dev.exact.catalog70","name":"Catalog"},"web_closure_limit":5}"#,
    )
    .unwrap();
    let low = crate::build_unmeasured(&crate::Build {
        app: app.clone(),
        out: dir.path().join("low"),
        development: false,
        fragment: None,
    });
    assert_ne!(low.exit_code, 0);
    assert!(
        low.findings
            .iter()
            .any(|d| d.message.contains("exceeds 5 URLs")),
        "{:?}",
        low.findings
    );

    // 3. Out-of-range or non-integer web_closure_limit refuses with INPUT diagnostic.
    for bad in [
        serde_json::json!(0),
        serde_json::json!(4097),
        serde_json::json!("bad"),
    ] {
        assert!(parse_closure_limit(Some(&bad)).is_err(), "{bad}");
    }
    assert_eq!(
        parse_closure_limit(Some(&serde_json::json!(4096))).unwrap(),
        4096
    );
}

#[test]
fn head_urls_follow_the_web_url_rules_before_publication() {
    let dir = tempfile::tempdir().unwrap();
    let build = crate::Build {
        app: dir.path().into(),
        out: dir.path().join("site"),
        development: false,
        fragment: None,
    };
    fs::write(
        dir.path().join("app.json"),
        include_str!("../../apps/hello/app.json"),
    )
    .unwrap();
    let publish = |attributes: &str| {
        let source = format!(
            "component App:\n  view:\n    column:\n      head {attributes}\n      text \"Home\"\n"
        );
        fs::write(dir.path().join("app.contract"), source).unwrap();
        crate::build_unmeasured(&build)
    };
    for field in ["canonical", "image"] {
        let result = publish(&format!(r#"{field}="file:///preview""#));
        assert_ne!(result.exit_code, 0, "{field} must refuse a file URL");
        assert!(
            result.findings.iter().any(|d| d.message.contains("scheme")),
            "{:?}",
            result.findings
        );
        assert!(!build.out.exists());
    }
    let result = publish(r#"canonical="/home?a=1&b=2" image="/cover.png" robots="noindex""#);
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    let html = fs::read_to_string(build.out.join("index.html")).unwrap();
    assert!(html.contains(r#"<link rel="canonical" href="/home?a=1&amp;b=2">"#));
    assert!(html.contains(r#"<meta property="og:image" content="/cover.png">"#));
    assert!(html.contains(r#"<meta name="robots" content="noindex">"#));
    assert!(!html.contains("<script"));
}
