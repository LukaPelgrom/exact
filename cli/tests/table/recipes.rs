//! Compile the same examples as the guide tests through each named target's
//! presenter or web publisher. A syntax check alone accepts a sequence clock.
use super::examples::{self, Block};
use super::Scratch;
use std::fs;
use std::path::Path;

#[test]
fn recipe_targets() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../contract/reference/docs/recipes");
    let mut docs: Vec<_> = fs::read_dir(root)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    docs.sort();
    let mut failures = Vec::new();
    let mut checked = 0;
    for doc in docs
        .iter()
        .filter(|p| p.extension().is_some_and(|ext| ext == "md"))
    {
        checked += check_recipe(&examples::read(doc, doc), &mut failures);
    }
    assert!(checked > 0);
    assert!(
        failures.is_empty(),
        "{} of {checked} target checks failed:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

#[test]
fn indented_apps_use_named_targets_or_all_three_beta_targets() {
    for info in ["contract", "contract Drums", "contract sequencer.contract"] {
        let doc = format!(
            r#"  ```{info}
  component App
    state playing = false
    sequence groove when playing
      play([], bpm=120)
    view
      text "Drums"
  ```

1. **Targets** iOS

    ~~~contract
    component App
      view
        text "Title"
    ~~~
"#
        );
        let blocks = examples::parse(&doc, Path::new("sequencer.md"));
        assert_eq!(blocks.len(), 2);
        assert_eq!(blocks[0].targets, ["web", "ios", "android"]);
        assert_eq!(blocks[1].targets, ["ios"]);
        contract::compile(&blocks[0].body).unwrap();
        let mut failures = Vec::new();
        assert_eq!(check_recipe(&blocks, &mut failures), 4, "{info}");
        assert_eq!(failures.len(), 3, "{failures:?}");
        for (host, failure) in blocks[0].targets.iter().zip(failures) {
            assert!(
                failure.starts_with(&format!("sequencer.md:1 on {host}:"))
                    && failure.contains("sequence"),
                "{failure}"
            );
        }
    }
}

fn check_recipe(blocks: &[Block], failures: &mut Vec<String>) -> usize {
    let mut checked = 0;
    let parts: Vec<_> = blocks
        .iter()
        .filter_map(|b| Some((b.check.as_deref()?, b.body.as_str())))
        .collect();
    let mut assembled = false;
    for block in blocks {
        if !block.is_app() {
            continue;
        }
        let source = match block.check.as_deref() {
            Some("app") if !assembled => {
                assembled = true;
                let (app, errors) = examples::assemble(&parts);
                assert!(errors.is_empty(), "{}: {errors:?}", block.at());
                app
            }
            Some(_) => continue,
            None => block.body.clone(),
        };
        let dir = recipe_app(blocks, block, &source);
        for host in &block.targets {
            let out = exact_cli::run(
                &["check".into(), host.clone(), "app.contract".into()],
                &dir.0,
            );
            checked += 1;
            if out.exit_code != 0 {
                let messages = out
                    .findings
                    .iter()
                    .map(|d| d.message.as_str())
                    .collect::<Vec<_>>();
                failures.push(format!("{} on {host}: {}", block.at(), messages.join(", ")));
            }
        }
    }
    checked
}

fn recipe_app(blocks: &[Block], block: &Block, source: &str) -> Scratch {
    let dir = Scratch::new(&[("app.contract", source.as_bytes())]);
    let mut manifest = serde_json::json!({"app":{"id":"org.example.recipe", "name":"Recipe"}});
    if block.doc.ends_with("native-module.md") {
        manifest["packages"] = serde_json::json!(["@exact/clipboard"]);
        manifest["grants"] = serde_json::json!(["clipboard.write"]);
    }
    if block.doc.ends_with("combobox.md") {
        manifest["web_mounted_references"] = true.into();
    }
    examples::write_data(&dir.0, blocks);
    block.write_assets(&dir.0, source);
    if block.doc.ends_with("corner-overlay.md") {
        fs::create_dir(dir.0.join("assets")).unwrap();
        fs::write(
            dir.0.join("assets/profile.png"),
            include_bytes!("../../../contract/tests/reference/apps/markdown/assets/monitor.png"),
        )
        .unwrap();
    }
    for b in blocks {
        if b.language() == "ts" && b.contract.as_deref() == Some(source) {
            fs::write(dir.0.join("app.ts"), &b.body).unwrap();
        }
        if b.info == "json" && block.doc.ends_with("tools.md") {
            manifest["intents"] =
                serde_json::from_str::<serde_json::Value>(&b.body).unwrap()["intents"].take();
        }
    }
    let packages = block.write_modules(&dir.0, blocks, source);
    if !packages.is_empty() {
        manifest["packages"] = packages.into();
    }
    fs::write(dir.0.join("app.json"), manifest.to_string()).unwrap();
    dir
}

#[test]
fn translated_text_guide_distinguishes_launch_from_switching() {
    let guide = include_str!("../../../docs/site/pages/contract.md");
    let (_, section) = guide.split_once("### Translated text\n").unwrap();
    let block = |text: &'static str, tag: &str| {
        let (_, code) = text.split_once(&format!("```{tag}\n")).expect(tag);
        code.split_once("\n```").unwrap().0.as_bytes()
    };
    let app = Scratch::new(&[
        ("app.json", block(guide, "json app.json")),
        ("app.contract", block(section, "contract")),
        ("strings/en.json", block(section, "json strings/en.json")),
        ("strings/de.json", block(section, "json strings/de.json")),
    ]);
    let check = |host: &str| exact_cli::run(&["check".into(), host.into()], &app.0);
    let hosts = [
        "ios", "android", "macos", "linux", "windows", "web", "--strict",
    ];
    for host in hosts {
        let out = check(host);
        assert_eq!(out.exit_code, 0, "{host}: {:?}", out.findings);
    }

    let switch = r#"component App:
  action change:
    setLocale("de")
  view:
    button("Switch", press=change)
"#;
    std::fs::write(app.0.join("app.contract"), switch).unwrap();
    for host in hosts {
        let out = check(host);
        if matches!(host, "macos" | "--strict") {
            assert_eq!(out.exit_code, 0, "{host}: {:?}", out.findings);
            continue;
        }
        assert_eq!(out.exit_code, 1, "{host}");
        assert!(
            out.findings.iter().any(|d| d.message.contains("setLocale")
                && (matches!(host, "web" | "windows")
                    || d.message.contains("let the host choose"))),
            "{host}: {:?}",
            out.findings
        );
    }
}
