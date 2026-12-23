const _: &str = include_str!("../../ratchets/routed_state.toml");
const _: &str = include_str!("../../ratchets/routed_input_pages.toml");
use super::{generate, recorded};
use serde_json::json;
use std::fs;

#[test]
fn links_publish_canonical_anchors() {
    let dir = tempfile::tempdir().unwrap();
    super::publish(
        "apps/web-fixture/routes/links",
        dir.path().join("site"),
        false,
    );
    let html = fs::read_to_string(dir.path().join("site/index.html")).unwrap();
    assert!(html.contains("href=\"/items/a\""), "{html}");
}
#[test]
fn routed_input_publications_hold_their_byte_ceiling() {
    let limits = &recorded::ratchets()["routed_input_pages"];
    for name in ["links", "navigate"] {
        let temp = tempfile::tempdir().unwrap();
        let out = temp.path().join("site");
        let built = super::publish(format!("apps/web-fixture/routes/{name}"), &out, false);
        let files = built.result["files"].as_array().unwrap();
        assert!(files.len() >= 5);
        for file in files {
            let path = file["file"].as_str().unwrap();
            assert_eq!(
                fs::metadata(out.join(path)).unwrap().len(),
                file["raw"].as_u64().unwrap()
            );
            super::check_cost(&format!("{name}/{path}"), limits, file);
        }
    }
}

fn link_trace(case: &generate::Case) -> serde_json::Value {
    use exact_engine_api::{Answered, Engine, Event, Question, Verdict};
    use exact_kernel_style::PropId;

    let plan =
        contract::compile_path(&generate::root().join(&case.subject).join("app.contract")).unwrap();
    let routes = exact_core_route::Routes::new(&plan).unwrap();
    let mut engine = super::routes::open_engine(&plan, &case.entry).unwrap();
    let mut frames = vec![];
    for step in std::iter::once(None).chain(case.steps.iter().map(Some)) {
        let mut verdict = "Accepted";
        if let Some(step) = step {
            let test_id = step["id"].as_str().unwrap();
            let snap = engine.style_snapshot().unwrap();
            let key = snap.tree().find_first_by_test_id(test_id).unwrap();
            let node = snap.tree().node_by_key(key).unwrap();
            if step["op"] == "link" {
                let href =
                    exact_core_route::canonical_url(&plan, node.props.str(PropId::Href)).unwrap();
                engine.open(&href).unwrap();
            } else if step["op"] == "navigate" {
                let target = step["url"].as_str().unwrap();
                if engine.open(target).is_err() {
                    verdict = "CommitRefused";
                }
            } else {
                let Answered::Node(Some(id)) = engine
                    .sync(Question::Find {
                        test_id: test_id.into(),
                    })
                    .unwrap()
                else {
                    panic!("missing control {test_id}");
                };
                assert_eq!(engine.post(Event::Press { node: id }), Verdict::Queued);
                assert_eq!(engine.run(), Verdict::Accepted);
            }
        }
        let snap = engine.style_snapshot().unwrap();
        let router_slot = plan.router.unwrap();
        let router = routes
            .router(snap.slot(plan.str(plan.slot(router_slot).name)).unwrap())
            .unwrap();
        let url = exact_route::top(&router).unwrap().location();
        let visits: Vec<(u64, String)> = router
            .tabs
            .iter()
            .flat_map(|t| &t.stack)
            .map(|e| (e.id, e.url.clone()))
            .collect();
        fn read(
            node: exact_core_engine::SsrNode<'_>,
            plan: &exact_plan::Plan,
            texts: &mut std::collections::BTreeSet<String>,
            links: &mut std::collections::BTreeMap<String, String>,
        ) {
            if let Some(text) = node.props.str(PropId::Text).filter(|s| !s.is_empty()) {
                texts.insert(text.into());
            }
            if let (Some(id), Some(href)) =
                (node.props.str(PropId::TestId), node.props.str(PropId::Href))
            {
                links.insert(
                    id.into(),
                    exact_core_route::canonical_url(plan, Some(href)).unwrap(),
                );
            }
            for child in node.child_nodes() {
                read(child, plan, texts, links);
            }
        }
        let mut texts = Default::default();
        let mut links = Default::default();
        for root in snap.roots() {
            read(snap.view_node(root).unwrap(), &plan, &mut texts, &mut links);
        }
        frames.push(
            json!({"url":url,"visits":visits,"painted":texts,"links":links,"verdict":verdict}),
        );
    }
    json!({"steps":case.steps,"expected":frames})
}

#[test]
fn visit_state_publishes() {
    let dir = tempfile::tempdir().unwrap();
    super::publish(generate::GATES, dir.path().join("site"), false);
}

#[test]
#[ignore = "Chrome links and browser history state run hourly"]
fn links_browser_acceptance() {
    browser(&[
        ("links", "apps/web-fixture/routes/links"),
        ("navigate", "apps/web-fixture/routes/navigate"),
    ]);
}

#[test]
#[ignore = "Chrome visit entry state runs hourly"]
fn routes_emitted_comparison_awaits_url_lowering_visit_state() {
    browser(&[
        ("state", generate::GATES),
        ("stateDevelopment", generate::GATES),
        ("visit", "apps/web-fixture/tabs"),
        ("visitDevelopment", "apps/web-fixture/tabs"),
    ]);
}

fn browser(apps: &[(&str, &str)]) {
    let dir = tempfile::tempdir().unwrap();
    let mut sites = json!({});
    for &(name, app) in apps {
        let site = dir.path().join(name);
        let result = super::publish(
            app,
            &site,
            matches!(
                name,
                "links" | "navigate" | "stateDevelopment" | "visitDevelopment"
            ),
        );
        let mutations: &[(&str, &str, &str)] = match name {
            "state" | "stateDevelopment" => &[(
                "unreachable-entry-kept",
                "history[push?'pushState':'replaceState']",
                "history[push&&!navigation.entries()[navigation.currentEntry.index+1]?'pushState':'replaceState']",
            )],
            "visit" | "visitDevelopment" => &[
                (
                    "visit-shown-on-another",
                    "keptLoad(visit[0],saved[0]);",
                    "keptLoad(visit[0],saved[0]);else if(!arrival){const other=stack.findLast(e=>e[2]===d.url);if(other)keptLoad(visit[0],other[0]);}",
                ),
                (
                    "visit-not-restored",
                    "out.next=Math.max(out.next,id+1);keptLoad(id);",
                    "out.next=Math.max(out.next,id+1);",
                ),
            ],
            "navigate" => &[
                (
                    "wrong-location",
                    "const p0=e.location;",
                    "const p0='/about';",
                ),
                (
                    "ignored-action",
                    "n._navigateRun=row.press;",
                    "n._navigateRun=()=>{};",
                ),
            ],
            "links" => &[
                // Anchored on the name callers use; the original runs renamed, whatever its
                // parameters. The map hangs off the hoisted wrapper: the first view runs before
                // the declaration's line, where a `const` would still be uninitialised.
                ("stale-href", "function routeHref(", "function routeHref(raw){const seen=routeHref.seen??=new Map(),key=raw.slice(0,-1);raw=seen.get(key)||raw;seen.set(key,raw);return seedRouteHref(raw);}function seedRouteHref("),
                ("document-reload", "event.intercept({focusReset:'manual',", "return;event.intercept({focusReset:'manual',"),
                ("modified-intercepted", "navigation.addEventListener('navigate',event=>{\n  if(publishing", "r.addEventListener('click',e=>{if(e.ctrlKey||e.metaKey){e.preventDefault();navigation.navigate(e.target.closest('a').href);}});navigation.addEventListener('navigate',event=>{\n  if(publishing"),
                ("noncanonical-href", "href:\"/items/a\"", "href:\"/items/%61\"")
            ],
            _ => panic!("unknown link case {name}"),
        };
        let seeds = super::write_seeds(
            &site,
            &dir.path().join(format!("{name}-seeds")),
            &result.result["files"],
            mutations.iter().copied(),
        );
        let steps = match name {
            "navigate" => json!([
                {"op":"navigate","id":"navigator","url":"/about"},
                {"op":"navigate","id":"navigator","url":"/items/a"},
                {"op":"navigate","id":"navigator","url":"/items/%2F"}
            ]),
            "links" => json!([
                {"op":"link","id":"item-link"},
                {"op":"press","id":"change"},
                {"op":"link","id":"state-link"},
                {"op":"press","id":"change"},
                {"op":"link","id":"row-c"}
            ]),
            _ => {
                sites["stateSeeds"][name] = seeds;
                sites[name] = json!(site);
                continue;
            }
        };
        let trace = link_trace(&generate::case(name, app, "/", steps, &[]));
        let key = if name == "navigate" {
            assert_eq!(trace["expected"][3]["verdict"], "CommitRefused", "{trace}");
            "navigateSeeds"
        } else {
            let release = dir.path().join("links-release");
            super::publish(app, &release, false);
            sites["linkRelease"] = json!(release);
            "linkSeeds"
        };
        let file = format!("{name}-trace.json");
        let json = serde_json::to_vec(&trace).unwrap();
        fs::write(site.join(&file), &json).unwrap();
        for dir in seeds.as_object().unwrap().values() {
            fs::write(
                std::path::Path::new(dir.as_str().unwrap()).join(&file),
                &json,
            )
            .unwrap();
        }
        sites[key] = seeds;
        sites[name] = json!(site);
    }
    if let Some(output) = std::env::var_os("EXACT_LINKS_CASES") {
        sites["temporary"] = json!(dir.keep());
        fs::write(output, serde_json::to_vec(&sites).unwrap()).unwrap();
        return;
    }
    super::chrome(
        "routed links and visit state",
        "EXACT_LINKS",
        sites.to_string(),
    );
}

#[test]
fn routed_state_bytes() {
    super::check_split_cost(generate::GATES, &recorded::ratchets()["routed_state"]);
}

#[test]
#[ignore = "Explicit release-byte capture for all baseline apps"]
fn routes_capture_release_artifacts() {
    let baseline = recorded::json("events-baseline");
    let dir = tempfile::tempdir().unwrap();
    let mut hashes = json!({});
    let mut sizes = json!({});
    for app in baseline.as_object().unwrap().keys() {
        let site = dir.path().join(app.replace('/', "-"));
        let result = super::publish(app, &site, false);
        hashes[app] = json!(result
            .artifacts
            .iter()
            .map(|a| (&a.path[site.to_str().unwrap().len() + 1..], &a.revision))
            .collect::<std::collections::BTreeMap<_, _>>());
        sizes[app] = result.result["files"].clone();
    }
    super::save("route-release-artifact-hashes", &hashes);
    super::save("route-release-artifact-sizes", &sizes);
}

#[test]
fn boolean_gate_uses_a_transaction() {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("app");
    let source = include_str!("../../../apps/web-fixture/routes/gates/boolean.contract");
    generate::variant(&app, generate::GATES, source);
    let site = dir.path().join("site");
    super::publish(&app, &site, true);
    let case = generate::case(
        "boolean gate",
        app.to_str().unwrap(),
        "/items/a",
        json!([{"op":"cancelPrerequisite"}]),
        &[],
    );
    let payload = json!({"subject":"boolean gate","site":site,"pages":[super::routes::trace(&case)],"seeds":{},"seedCases":{}});
    super::carriers(dir.path(), &payload, false);
    assert_eq!(source.matches("enabled = false").count(), 1);
    fs::write(
        app.join("app.contract"),
        source.replace("enabled = false", "refresh item"),
    )
    .unwrap();
    let out = dir.path().join("refused");
    let result = exact_static_web::build(&super::publication(app, &out, false));
    assert_eq!(result.exit_code, 1);
    assert_eq!(
        result.findings[0].message,
        "Unsupported pair: resource refresh + scalar routes. Scalar routed refresh needs transactional action lowering"
    );
    assert!(!out.exists());
}
