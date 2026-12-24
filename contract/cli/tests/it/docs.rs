//! Compile the guides' `contract` examples and parse their `contract-test`
//! blocks (LLP 1086 D10). Fence partial examples as `text`. A `forma` block
//! supplies the design for subsequent examples in its section (LLP 1121 D2).
//! Recipes must also compile without warnings (LLP 1116 D3). The async lane
//! verifies an `exact new` app with each starter pattern (LLP 1116.001 D3).

use contract_syntax::fmt::format_canonical;
use std::path::{Path, PathBuf};

mod examples;
use examples::{assemble, Block};

fn site_page(file: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../docs/site/pages")
        .join(file)
}

/// Guides with examples checked by the Contract test suite.
pub(crate) fn documents() -> Vec<PathBuf> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../reference");
    let mut docs: Vec<PathBuf> = ["docs", "docs/recipes"]
        .iter()
        .flat_map(|dir| std::fs::read_dir(root.join(dir)).unwrap())
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "md"))
        .collect();
    docs.push(site_page("contract-grammar.md"));
    docs.push(site_page("pitfalls.md"));
    docs.push(site_page("porting.md"));
    docs.push(site_page("testing.md"));
    docs.push(site_page("platforms/ios.md"));
    docs.sort();
    docs
}

/// Whether a document's examples are ones a builder copies into an app:
/// `README.md`'s, a recipe's and the start-here guides'.
fn copied(doc: &Path) -> bool {
    doc == Path::new("README.md")
        || doc.parent().is_some_and(|dir| dir.ends_with("recipes"))
        || doc
            .file_name()
            .is_some_and(|name| name.to_string_lossy().starts_with("start-here"))
}

pub(crate) fn blocks() -> Vec<Block> {
    let mut out = Vec::new();
    for doc in documents() {
        let shown = doc
            .strip_prefix(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."))
            .unwrap_or(&doc);
        out.extend(examples::read(&doc, shown));
    }
    out
}

#[test]
fn testing_guide_covers_hostless_steps_and_each_example_parses() {
    let guide = std::fs::read_to_string(site_page("testing.md")).unwrap();
    let section = guide.split_once("## Steps\n").unwrap().1;
    let examples: Vec<_> = section
        .lines()
        .take_while(|line| !line.starts_with("## "))
        .filter_map(|row| row.strip_prefix('|')?.split('|').next())
        .flat_map(|cell| cell.split('`').skip(1).step_by(2))
        .collect();
    for step in [
        "prefer prefers-reduced-motion",
        "prefer prefers-color-scheme",
        "prefer root-font-size",
        "prefer visibility-state",
        "prefer safe-area",
        "rotate",
        "pick",
        "expect focused",
        "expect name",
        "expect fetch",
        "expect request",
        "expect no requests",
    ] {
        let prefix = format!("{step} ");
        assert!(
            examples
                .iter()
                .any(|s| *s == step || s.starts_with(&prefix)),
            "missing `{step}` in Steps"
        );
    }
    for example in examples {
        contract::tests(&format!("test \"example\":\n  {example}\n"))
            .unwrap_or_else(|e| panic!("testing.md: `{example}`: {e}"));
    }
}

#[test]
fn grammar_reference_shows_every_authored_test_step() {
    let examples = examples::authored_tests();
    let mut shown = std::collections::BTreeSet::new();
    for source in std::iter::once(examples.opening)
        .chain(examples.hostless)
        .chain(examples.unsupported)
    {
        let tests = contract::tests(&source).unwrap_or_else(|e| panic!("{e}\n{source}"));
        shown.extend(tests.iter().flat_map(|t| &t.steps).map(|step| step.kind()));
    }
    for kind in contract_syntax::Step::KINDS {
        assert!(shown.contains(kind), "missing {kind} in Authored tests");
    }

    for example in examples.properties {
        let sources = if example.ends_with(':') {
            vec![format!("{example}\n  expect state count == 1\n")]
        } else if example.starts_with("never ") {
            vec![format!("{example}\n")]
        } else {
            ["always", "after \"add\""]
                .map(|kind| format!("{kind} \"example\"\n  {example}\n"))
                .into()
        };
        assert!(
            sources
                .iter()
                .any(|s| contract::properties(s).is_ok_and(|p| p.len() == 1)),
            "`{example}` is no property form"
        );
    }
}

#[test]
fn number_field_guides_explain_when_to_supply_stepper_buttons() {
    use crate::exact_runner::from_plan_viewport;
    use crate::vocab::{stdout, vocab};
    use exact_engine_api::{Engine, DEFAULT_VIEWPORT};
    use exact_plan::{EventKind, Value};

    let output = stdout(&vocab(&[
        "--json",
        "stepper",
        "number-field",
        "grouped-form",
    ]));
    let entries: serde_json::Value = serde_json::from_str(&output).unwrap();
    let stepper = &entries[0]["concept"];
    let answer = stepper["answer"].as_str().unwrap();
    for guide in [
        answer,
        entries[1]["recipe"]["text"].as_str().unwrap(),
        entries[2]["recipe"]["text"].as_str().unwrap(),
    ] {
        assert!(
            guide.contains("iOS and macOS") && guide.contains("without a stepper"),
            "{guide}"
        );
        assert!(!guide.contains("native.stepper"), "{guide}");
    }
    assert!(
        answer.contains("spin buttons") && answer.contains("appearance=\"textfield\""),
        "{answer}"
    );

    let plan = contract::compile(stepper["contract"][0].as_str().unwrap()).unwrap();
    let mut app = from_plan_viewport(plan, 1, DEFAULT_VIEWPORT).unwrap();
    app.open("/").unwrap();
    for (button, expected) in [("more", "15"), ("less", "10")] {
        app.dispatch_test_id_event(button, EventKind::Press, None)
            .unwrap();
        assert_eq!(
            app.style_snapshot().unwrap().slot("qty"),
            Some(&Value::str(expected))
        );
        assert!(app.take_host_commands().is_empty());
    }
}

#[test]
fn keyboard_recipes_keep_typing_or_dismiss_on_submit() {
    use crate::exact_runner::from_plan_viewport;
    use exact_core_engine::{CoreEngine, HostCommand};
    use exact_engine_api::{Engine, DEFAULT_VIEWPORT};
    use exact_plan::{EventKind, Value};

    let examples = blocks();
    let boot = |recipe: &str| {
        let example = examples
            .iter()
            .find(|b| b.doc.ends_with(recipe) && b.is_app())
            .unwrap_or_else(|| panic!("missing example in {recipe}"));
        let plan = contract::compile(&example.body).unwrap();
        let mut engine = from_plan_viewport(plan, 1, DEFAULT_VIEWPORT).unwrap();
        engine.open("/").unwrap();
        engine
    };

    let send = |app: &mut CoreEngine, field: &str, event, text: Option<&str>| {
        app.dispatch_test_id_event(field, event, text.map(Value::str))
            .unwrap_or_else(|e| panic!("{field} {event:?}: {e}"));
    };

    let mut split = boot("recipes/number-field.md");
    send(&mut split, "bill", EventKind::Input, Some("84"));
    assert!(split.take_host_commands().is_empty());
    send(&mut split, "bill", EventKind::Submit, None);
    assert_eq!(split.take_host_commands(), [HostCommand::Blur]);
    for (typed, settled) in [("0", "2"), ("3", "3")] {
        send(&mut split, "people", EventKind::Input, Some(typed));
        send(&mut split, "people", EventKind::Change, Some(typed));
        assert!(split.take_host_commands().is_empty());
        send(&mut split, "people", EventKind::Submit, None);
        assert_eq!(split.take_host_commands(), [HostCommand::Blur]);
        let state = split.style_snapshot().unwrap();
        assert_eq!(state.slot("peopleText"), Some(&Value::str(settled)));
    }

    let mut guests = boot("recipes/keyboard-and-focus.md");
    send(&mut guests, "draft", EventKind::Focus, None);
    send(&mut guests, "draft", EventKind::Input, Some("Guest"));
    send(&mut guests, "draft", EventKind::Submit, None);
    let state = guests.style_snapshot().unwrap();
    assert!(matches!(state.slot("guests"), Some(Value::List(items)) if items.len() == 1));
    assert_eq!(state.slot("draft"), Some(&Value::str("")));
    assert!(guests.take_host_commands().is_empty());
    send(&mut guests, "done", EventKind::Press, None);
    assert_eq!(guests.take_host_commands(), [HostCommand::Blur]);
}

fn compile_module_example(doc: &str, package: &str, files: &[&str]) -> exact_plan::Plan {
    let app = super::diagnostics::App::new(package);
    let manifest = serde_json::json!({
        "app": {"name": package, "id": format!("org.example.{package}")},
        "packages": [format!("local/{package}")],
    });
    app.write("app.json", &manifest.to_string());
    // A guide can show several apps. Read each app.contract after its own module.
    let mut examples = blocks().into_iter().filter(|b| b.doc.ends_with(doc));
    for &file in files {
        let block = examples
            .by_ref()
            .find(|b| b.info == file)
            .unwrap_or_else(|| panic!("missing {file} in {doc}"));
        app.write(file.split_once(' ').unwrap().1, &block.body);
    }
    contract::compile_path(&app.0.join("app.contract")).unwrap()
}

#[test]
fn apple_export_guide_allows_retry_until_the_copy_succeeds() {
    use crate::exact_runner::{DataError, DataSource, Event, Kernel, Runner};
    use exact_kernel_style::PropId;
    use exact_plan::Value;

    struct Deck(Option<bool>);
    impl DataSource for Deck {
        fn query(&mut self, _: &str, args: &[Value]) -> Result<Value, DataError> {
            assert_eq!(args, [Value::record(vec![Value::str("Vocabulary.zip")])]);
            self.0
                .map(Value::Bool)
                .ok_or_else(|| DataError::Unavailable("write".into()))
        }
    }

    let plan = compile_module_example(
        "platforms/ios.md",
        "deck",
        &[
            "contract modules/deck/module.contract",
            "contract app.contract",
        ],
    );
    let mut runner = Runner::boot(
        plan,
        Deck(None),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let button = runner.kernel().find_by_test_id("export")[0];
    for (result, message, disabled) in [
        (Some(false), "Cancelled. Try again.", false),
        (None, "Export failed. Try again.", false),
        (Some(true), "Saved", true),
    ] {
        runner.data().0 = result;
        runner.dispatch(button, Event::Press).unwrap();
        let nodes = runner.kernel().tree().preorder_nodes();
        let texts: Vec<_> = nodes
            .iter()
            .filter_map(|n| n.props.str(PropId::Text))
            .collect();
        assert_eq!(texts, ["Export", message]);
        let node = runner.kernel().node(button).unwrap();
        assert_eq!(node.props.bool(PropId::Disabled), Some(disabled));
    }
}

#[test]
fn native_editor_recipe_tracks_equal_edits_and_rejects_late_ones() {
    use crate::exact_runner::{Kernel, Runner};
    use exact_plan::Value;

    let plan = compile_module_example(
        "recipes/native-views.md",
        "search",
        &[
            "contract modules/search/module.contract",
            "contract app.contract",
            "swift modules/search/ios/Search.swift",
        ],
    );
    let mut runner =
        Runner::boot(plan, (), Kernel::with_monospace(), Default::default(), "/").unwrap();
    let edit = |epoch, serial, text: &str| {
        vec![Value::record(vec![
            Value::Number(epoch),
            Value::Number(serial),
            Value::str(text),
        ])]
    };
    for serial in [2., 3.] {
        runner.act("accept", edit(0., serial, "生")).unwrap();
        assert_eq!(runner.slot("ack"), Some(&Value::Number(serial)));
    }
    runner.act("accept", edit(0., 1., "old")).unwrap();
    assert_eq!(runner.slot("ack"), Some(&Value::Number(3.)));
    assert_eq!(runner.slot("query"), Some(&Value::str("生")));
    for epoch in [1., 2.] {
        runner.act("clear", vec![]).unwrap();
        assert_eq!(runner.slot("epoch"), Some(&Value::Number(epoch)));
    }
    runner.act("accept", edit(0., 4., "late")).unwrap();
    assert_eq!(runner.slot("ack"), Some(&Value::Number(0.)));
    assert_eq!(runner.slot("query"), Some(&Value::str("")));
    runner.act("accept", edit(2., 1., "new")).unwrap();
    assert_eq!(runner.slot("query"), Some(&Value::str("new")));
}

#[test]
fn hosted_page_recipe_rejects_late_failures_after_returning_to_the_same_url() {
    use crate::exact_runner::{Kernel, Runner};
    use exact_plan::Value;

    let plan = compile_module_example(
        "recipes/native-views.md",
        "hosted-page",
        &[
            "contract modules/hosted-page/module.contract",
            "fragment app.contract",
        ],
    );
    let mut app =
        Runner::boot(plan, (), Kernel::with_monospace(), Default::default(), "/").unwrap();
    let failure = |id| {
        vec![Value::record(vec![
            Value::str("Cancelled"),
            Value::Number(id),
        ])]
    };
    let first = app.slot("pageURL").unwrap().clone();
    for url in [Value::str("https://example.com/b"), first] {
        app.act("openPage", vec![url]).unwrap();
        app.act("reportFailure", failure(1.)).unwrap();
        assert_eq!(app.slot("message"), Some(&Value::str("")));
    }
    app.act("reportFailure", failure(3.)).unwrap();
    assert_eq!(app.slot("message"), Some(&Value::str("Cancelled")));
}

#[test]
fn intersect_help_and_paging_guide_match_native_admission() {
    use crate::vocab::{stdout, vocab};
    use exact_core_plan::{AdmissionHost, StyleColumn};

    let text = stdout(&vocab(&["intersect", "intersect-margin"]));
    let entries: serde_json::Value = serde_json::from_str(&stdout(&vocab(&[
        "--json",
        "intersect",
        "intersect-margin",
        "responsive-columns",
    ])))
    .unwrap();
    let note = entries[0]["attribute"]["note"]
        .as_str()
        .expect("intersect help");
    assert_eq!(entries[1]["attribute"]["note"], note);
    assert_eq!(text.matches(note).count(), 2, "{text}");
    let guide = entries[2]["recipe"]["text"].as_str().unwrap();
    for help in [note, guide] {
        for term in [
            "The web and macOS deliver `intersect`",
            "iOS",
            "`reachend=`",
            "`list virtualized=true`",
            "`scroll=`",
        ] {
            assert!(help.contains(term), "missing {term} in {help}");
        }
    }
    let plan = contract::compile(&paging_columns()).unwrap();
    for (name, host, column) in [
        ("iOS", AdmissionHost::UIKit, StyleColumn::Ios),
        ("macOS", AdmissionHost::AppKit, StyleColumn::Web),
        ("Android", AdmissionHost::AndroidCanvas, StyleColumn::Web),
        ("Linux", AdmissionHost::Gtk, StyleColumn::Web),
    ] {
        let admission = exact_core_link::dynamic_images(column)
            .admit_on(host, &plan, |_, _| {})
            .unwrap();
        assert_eq!(
            admission.missing.get("handlers.event.intersect"),
            (host != AdmissionHost::AppKit).then_some(&1),
            "{name}"
        );
    }
}

fn paging_columns() -> String {
    blocks()
        .into_iter()
        .find(|block| {
            block.doc.ends_with("recipes/responsive-columns.md")
                && block.is_app()
                && block.body.starts_with("component Feed:\n")
        })
        .expect("paging columns example")
        .body
}

#[test]
fn the_paging_columns_recipe_ignores_leave_and_loads_until_the_last_page() {
    use crate::exact_runner::{Event, Runner};
    use crate::exact_runner::{Kernel, Offer};
    use exact_plan::Value;

    let mut runner = Runner::boot(
        contract::compile(&paging_columns()).unwrap(),
        (),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    runner
        .act(
            "loadMore",
            vec![Value::record(vec![Value::Bool(false), Value::Number(0.0)])],
        )
        .unwrap();
    let cards = |count| Value::list((0..count).map(|n| Value::Number(n as f64)).collect());
    assert_eq!(runner.slot("cards"), Some(&cards(3)));
    for count in [6, 9, 12] {
        let root = runner.kernel().roots()[0];
        runner
            .kernel_mut()
            .compute_layout(root, Offer::definite(390.0, 844.0))
            .unwrap();
        let due = runner.intersect_due();
        assert_eq!(due.len(), 1, "one marker after all columns");
        let entry = &due[0];
        assert!(entry.is_intersecting);
        assert!(runner.intersect_delivered(entry));
        runner
            .dispatch(
                entry.view,
                Event::Intersect {
                    is_intersecting: entry.is_intersecting,
                    intersection_ratio: entry.intersection_ratio,
                },
            )
            .unwrap();
        assert_eq!(runner.slot("cards"), Some(&cards(count)));
    }
    assert!(runner.intersect_due().is_empty());
    assert!(runner.kernel().find_by_test_id("load-more").is_empty());
}

#[test]
fn the_long_list_recipe_appends_pages_and_stops_at_the_last() {
    use crate::exact_runner::Kernel;
    use crate::exact_runner::{DataError, DataSource, Runner};
    use exact_plan::Value;

    #[derive(Default)]
    struct Pages(Vec<usize>);

    impl DataSource for Pages {
        fn query(&mut self, source: &str, args: &[Value]) -> Result<Value, DataError> {
            assert_eq!(source, "loadCatalog");
            let [Value::Number(offset)] = args else {
                panic!("expected a row offset, got {args:?}")
            };
            let row = *offset as usize;
            self.0.push(row);
            if self.0 == [0, 1] {
                return Err(DataError::Unavailable("offline".into()));
            }
            Ok(Value::record(vec![
                Value::list(vec![Value::record(vec![
                    Value::str(&row.to_string()),
                    Value::list(vec![]),
                ])]),
                Value::Bool(row < 2),
            ]))
        }
    }
    let source = blocks()
        .into_iter()
        .find(|b| b.doc.ends_with("recipes/long-lists.md") && b.is_app())
        .expect("long list example")
        .body;
    let mut runner = Runner::boot(
        contract::compile(&source).unwrap(),
        Pages::default(),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    // The final row holds the loading and retry controls.
    assert_eq!(runner.collections()[0].count, 2);
    for (action, rows) in [
        ("loadMore", 2), // Offline. The loaded row stays in place.
        ("loadMore", 2), // Only an explicit retry can repeat the request.
        ("tryAgain", 3),
        ("loadMore", 4),
        ("loadMore", 4),
    ] {
        runner.act(action, vec![]).unwrap();
        assert_eq!(runner.collections()[0].count, rows);
    }
    assert_eq!(runner.data().0, [0, 1, 1, 2]);
}

// The CLI test also runs the web publisher and the native presenters.
fn check_recipe_plan(block: &Block, plan: &exact_plan::Plan, failures: &mut Vec<String>) {
    if block
        .doc
        .parent()
        .is_some_and(|dir| dir.ends_with("recipes"))
    {
        for host in block
            .targets
            .iter()
            .filter(|h| matches!(h.as_str(), "ios" | "macos" | "android"))
        {
            let (links, target) = contract::target_links(host, plan);
            let missing = links.admit_on(target, plan, |_, _| {}).unwrap().missing;
            if !missing.is_empty() {
                failures.push(format!("{} on {host}: {missing:?}", block.at()));
            }
        }
    }
}

#[test]
fn every_contract_example_in_the_guides_compiles_and_every_test_parses() {
    let dir = std::env::temp_dir().join(format!("exact-docs-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("app.contract");
    let (mut compiled, mut parsed) = (0, 0);
    let mut failures = Vec::new();
    let mut termination = std::collections::BTreeMap::new();
    let all_blocks = blocks();
    examples::write_data(&dir, &all_blocks);
    for (index, block) in all_blocks.iter().enumerate() {
        // A diagnostic's line is the block's, so the document line is the
        // fence's plus it.
        let at = |line: u32| format!("{}:{}", block.doc.display(), block.line + line as usize);
        match block.language() {
            "contract" if block.is_app() && block.check.is_none() => {
                compiled += 1;
                block.write_assets(&dir, &block.body);
                let packages = block.write_modules(&dir, &all_blocks, &block.body);
                // A manifest belongs only to the example immediately before it.
                let manifest = all_blocks
                    .get(index + 1)
                    .filter(|next| next.doc == block.doc && next.info == "json app.json");
                if let Some(manifest) = manifest {
                    examples::write(&dir, "app.json", &manifest.body);
                } else if !packages.is_empty() {
                    let manifest = serde_json::json!({
                        "app": {"id": "org.example.recipe", "name": "Recipe"},
                        "packages": packages,
                    });
                    examples::write(&dir, "app.json", manifest.to_string());
                }
                match contract::compile_path_source_all(&path, &block.body, false) {
                    Ok((plan, _)) => check_recipe_plan(block, &plan, &mut failures),
                    Err(all) => {
                        for e in all {
                            failures.push(format!("{}: [{}] {}", at(e.span.line), e.id, e.message));
                        }
                    }
                }
                // `verify` counts a warning as a problem, so an example a
                // builder copies as written must draw none; information it
                // only says. The reference guides show some warnings on purpose.
                if copied(&block.doc) {
                    std::fs::write(&path, &block.body).unwrap();
                    let warnings = contract::compile_path_all_warned(&path, false).1;
                    for e in warnings.iter().filter(|w| !contract::information(w)) {
                        if e.id == "lower-termination-bound" {
                            let guide = block
                                .doc
                                .file_name()
                                .unwrap()
                                .to_string_lossy()
                                .into_owned();
                            *termination.entry(guide).or_insert(0) += 1;
                        } else {
                            failures.push(format!("{}: [{}] {}", at(e.span.line), e.id, e.message));
                        }
                    }
                }
                if manifest.is_some() || !packages.is_empty() {
                    std::fs::remove_file(dir.join("app.json")).unwrap();
                }
            }
            "forma" => {
                parsed += 1;
                if let Err(all) = exact_forma::check(&block.body, &contract_lower::forma_vocab()) {
                    for d in all {
                        failures.push(format!("{}: [{}] {}", at(d.line), d.id, d.message));
                    }
                }
            }
            "contract-test" => {
                parsed += 1;
                if let Err(e) = contract::tests(&block.body) {
                    failures.push(format!("{}: [{}] {}", at(e.span.line), e.id, e.message));
                }
            }
            _ => {}
        }
    }
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(
        termination,
        [
            ("dates-and-days.md", 4),
            ("edit-sheet.md", 2),
            ("editable-rows.md", 3),
            ("keyboard-and-focus.md", 1),
            ("list-rows.md", 4),
            ("motion.md", 1),
            ("random-and-shuffle.md", 1),
            ("responsive-columns.md", 4),
            ("tools.md", 2),
        ]
        .into_iter()
        .map(|(name, count)| (name.to_owned(), count))
        .collect(),
        "list-step warnings in the complete guide examples",
    );
    assert!(compiled > 0 && parsed > 0, "no examples found");
    assert!(
        failures.is_empty(),
        "{} of {compiled} contract and {parsed} contract-test blocks fail; fence a deliberately partial block as `text`:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

/// Blocks marked `<!-- check: app -->`, `<!-- check: route <name> -->` and
/// `<!-- check: file -->` are one app split across a guide (LLP 1115 D7;
/// docs/recipes/navigation-stack.md): the `app` blocks in order, each `route` block in
/// place of the placeholder under `if e.name == "<name>":`, and each `file`
/// block appended. The assembled app compiles with no diagnostics.
#[test]
fn every_split_app_in_the_guides_compiles_assembled() {
    let dir = std::env::temp_dir().join(format!("exact-docs-app-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("app.contract");
    let mut docs: Vec<(PathBuf, Vec<Block>)> = Vec::new();
    let all_blocks = blocks();
    examples::write_data(&dir, &all_blocks);
    for block in all_blocks {
        if !block.is_app() || block.check.is_none() {
            continue;
        }
        match docs.last_mut() {
            Some((doc, list)) if *doc == block.doc => list.push(block),
            _ => docs.push((block.doc.clone(), vec![block])),
        }
    }
    assert!(
        !docs.is_empty(),
        "no split apps found (docs/recipes/navigation-stack.md has one)"
    );
    let mut failures = Vec::new();
    for (doc, list) in &docs {
        let parts: Vec<(&str, &str)> = list
            .iter()
            .map(|b| (b.check.as_deref().unwrap_or(""), b.body.as_str()))
            .collect();
        let (app, wrong) = assemble(&parts);
        for (i, why) in wrong {
            failures.push(format!("{}: {why}", list[i].at()));
        }
        list[0].write_assets(&dir, &app);
        match contract::compile_path_source_all(&path, &app, false) {
            Ok((plan, _)) => check_recipe_plan(&list[0], &plan, &mut failures),
            Err(all) => {
                let lines: Vec<&str> = app.lines().collect();
                for e in all {
                    let at = lines
                        .get(e.span.line.saturating_sub(1) as usize)
                        .copied()
                        .unwrap_or("");
                    failures.push(format!(
                        "{} (assembled line {}: `{}`): [{}] {}",
                        doc.display(),
                        e.span.line,
                        at.trim(),
                        e.id,
                        e.message
                    ));
                }
            }
        }
    }
    std::fs::remove_dir_all(&dir).unwrap();
    assert!(
        failures.is_empty(),
        "{} failures in assembled guide apps:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

fn recipe_sources() -> Vec<(String, String)> {
    let mut sources = Vec::new();
    let mut split: Vec<(PathBuf, Vec<Block>)> = Vec::new();
    for block in blocks() {
        let recipe = block
            .doc
            .parent()
            .is_some_and(|dir| dir.ends_with("recipes"));
        let slate = block.is_app() || block.language() == "contract-test";
        if !recipe || !slate {
            continue;
        }
        if block.check.is_none() {
            sources.push((block.at(), block.body));
            continue;
        }
        match split.last_mut() {
            Some((doc, parts)) if *doc == block.doc => parts.push(block),
            _ => split.push((block.doc.clone(), vec![block])),
        }
    }
    for (doc, list) in split {
        let parts: Vec<(&str, &str)> = list
            .iter()
            .map(|b| (b.check.as_deref().unwrap_or(""), b.body.as_str()))
            .collect();
        sources.push((format!("{} (assembled)", doc.display()), assemble(&parts).0));
    }
    sources
}

#[test]
fn every_recipe_example_is_canonical_slate() {
    let sources = recipe_sources();
    assert!(!sources.is_empty(), "no recipe examples found");
    let failures: Vec<String> = sources
        .iter()
        .filter_map(|(at, source)| match format_canonical(source) {
            Ok(canonical) if canonical == *source => None,
            Ok(canonical) => {
                let line = source
                    .lines()
                    .zip(canonical.lines())
                    .find(|(written, wanted)| written != wanted)
                    .map_or(String::new(), |(written, wanted)| {
                        format!("`{}` should be `{}`", written.trim(), wanted.trim())
                    });
                Some(format!("{at}: {line}"))
            }
            Err(e) => Some(format!("{at}: [{}] {}", e.id, e.message)),
        })
        .collect();
    assert!(
        failures.is_empty(),
        "{} recipe examples are not canonical Slate; write them as `contract fmt --canonical` does:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

/// The starter patterns (LLP 1116.001 D3): each directory under
/// `docs/patterns` holding an `app.contract`, by path from the repo root.
pub(crate) fn patterns() -> Vec<PathBuf> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../reference/docs/patterns");
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(&root)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|dir| dir.join("app.contract").is_file())
        .collect();
    dirs.sort();
    dirs
}

/// Every retained pattern compiles with only its documented diagnostics.
#[test]
fn every_pattern_compiles_with_expected_diagnostics() {
    let mut failures = Vec::new();
    let mut termination = std::collections::BTreeMap::new();
    let all = patterns();
    assert!(all.len() >= 5, "docs/patterns has {} patterns", all.len());
    for dir in &all {
        let path = dir.join("app.contract");
        let name = dir.file_name().unwrap().to_string_lossy().to_string();
        let at = |e: &contract::CompileError| {
            format!(
                "{name}/app.contract:{}: [{}] {}",
                e.span.line, e.id, e.message
            )
        };
        if let Err(all) = contract::compile_path_all(&path, false) {
            failures.extend(all.iter().map(at));
        }
        let warnings = contract::compile_path_all_warned(&path, false).1;
        for warning in &warnings {
            if warning.id == "lower-termination-bound" {
                *termination.entry(name.clone()).or_insert(0) += 1;
            } else {
                failures.push(at(warning));
            }
        }
    }
    assert_eq!(
        termination,
        [("list-detail", 6), ("rest", 5), ("site", 8), ("tabs", 7)]
            .into_iter()
            .map(|(name, count)| (name.to_owned(), count))
            .collect(),
        "list-step warnings in the complete starter patterns",
    );
    assert!(
        failures.is_empty(),
        "{} failures in docs/patterns:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

#[test]
fn readout_examples_pass_native_admission_without_width_warnings() {
    let examples = blocks();
    let dir = std::env::temp_dir().join(format!("exact-readouts-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("app.contract");
    let results = [
        "numeric-readout.md",
        "content-design.md",
        "timer-that-survives-relaunch.md",
    ]
    .map(|recipe| {
        let block = examples
            .iter()
            .find(|b| b.doc.ends_with(recipe) && b.is_app())
            .expect(recipe);
        std::fs::write(&path, &block.body).unwrap();
        (recipe, contract::compile_path_all_warned(&path, false))
    });
    std::fs::remove_dir_all(&dir).unwrap();
    for (recipe, (result, warnings)) in results {
        let (plan, _) = result.unwrap();
        assert!(warnings.is_empty(), "{recipe}: {warnings:?}");
        for host in ["ios", "macos", "android"] {
            let (links, target) = contract::target_links(host, &plan);
            let missing = links.admit_on(target, &plan, |_, _| {}).unwrap().missing;
            assert!(missing.is_empty(), "{recipe} on {host}: {missing:?}");
        }
    }
}
