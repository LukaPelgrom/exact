//! A case owns its publication and browser. No socket or engine is attached.
use super::*;
use crate::{hosts::Running, test_driver::TestResult, Hosts};
use contract_syntax::{Span, Step, TapForm, TestDecl};
use std::collections::BTreeMap;

enum Action<'a> {
    Open(&'a str),
    Input(Record, String),
    Text(&'a str, &'a str),
    Tree(&'a str, bool),
    Screenshot(&'a str, [u32; 4], &'a str, Option<u8>),
}

pub(super) fn run(
    hosts: &Hosts,
    app: &Path,
    source: &str,
    test: &TestDecl,
    inputs: &mut Vec<String>,
    result: &mut TestResult,
) -> Result<(), (Span, String)> {
    let setup = |why| (test.span, why);
    if !test.hosts.is_empty() && !test.hosts.iter().any(|h| h == "web") {
        return Err(setup(format!(
            "requires a host from {}",
            test.hosts.join(", ")
        )));
    }
    let mut steps = Vec::new();
    if !matches!(test.steps.first(), Some(Step::At { .. })) {
        steps.push((test.span, Action::Open("/")));
    }
    for step in &test.steps {
        let action = match step {
            Step::At { location, .. } => Action::Open(location),
            Step::Tap {
                target,
                form: TapForm::Press,
                modifiers,
                ..
            } if modifiers.is_empty() => {
                Action::Input(Record::Press(target.clone()), format!("press {target}"))
            }
            Step::Type {
                target,
                text,
                append: false,
                ..
            } => {
                let edit = Record::Type {
                    test_id: target.clone(),
                    text: text.clone(),
                };
                // The browser may have selected a secure field.
                Action::Input(edit, format!("type {target}"))
            }
            Step::Burst { span, .. } => {
                return Err((*span, crate::test_driver::burst_refusal("web")))
            }
            Step::Back { .. } => Action::Input(Record::Back, "back".into()),
            Step::Key {
                target,
                key,
                phase: None,
                duration: None,
                ..
            } if key == "Enter" => {
                Action::Input(Record::Enter(target.clone()), format!("enter {target}"))
            }
            Step::ExpectText { target, value, .. } => Action::Text(target, value),
            Step::ExpectTree {
                target, present, ..
            } => Action::Tree(target, *present),
            Step::ScreenshotRegion {
                target,
                rect,
                name,
                within,
                ..
            } => Action::Screenshot(target, *rect, name, *within),
            _ => {
                let span = step.span();
                let line = source
                    .lines()
                    .nth(span.line as usize - 1)
                    .unwrap_or(step.kind());
                let mut why = format!("web tests do not support `{}`", line.trim());
                if matches!(step, Step::DeferSend { .. } | Step::ReleaseSend { .. }) {
                    why.push_str(". Run this case with `exact test` without a host.");
                }
                return Err((span, why));
            }
        };
        steps.push((step.span(), action));
    }
    let dir = tempfile::tempdir().map_err(|e| setup(e.to_string()))?;
    let component = dir.path().join("component");
    let app = if app.is_file() {
        standalone(app, source, &component).map_err(setup)?;
        &component
    } else {
        app
    };
    let mut browser = Running::new(hosts.clone(), dir.path(), Some(app), None);
    let mut incomplete = browser.get("web").err().map(|e| setup(e.message));
    if incomplete.is_none() {
        let mut screenshots = BTreeMap::new();
        for (span, step) in steps {
            match step.execute(&mut browser, inputs, &mut screenshots) {
                Ok(()) => continue,
                Err(Problem::Failed(why)) => result.failures.push((span, format!("{span}: {why}"))),
                Err(Problem::Incomplete(why)) => incomplete = Some((span, why)),
            }
            break;
        }
    }
    let checkpoint = browser.checkpoint("web");
    let mut cleanup = Vec::new();
    match browser.end_host("web").map(|answer| answer.result) {
        Some(Ok(Hosted::Closed)) => {}
        Some(Err(e)) => cleanup.push(format!("Browser cleanup: {}", e.message)),
        None if incomplete.is_some() => {}
        _ => cleanup.push("Missing browser close receipt".into()),
    }
    if let Err(e) = dir.close() {
        cleanup.push(format!("Remove test directory: {e}"));
    }
    if let Some((span, why)) = incomplete {
        cleanup.insert(0, why);
        return Err((span, cleanup.join(". ")));
    }
    if cleanup.is_empty() || !result.failures.is_empty() {
        result.checkpoint = Some(checkpoint);
    }
    if !cleanup.is_empty() {
        return Err(setup(cleanup.join(". ")));
    }
    Ok(())
}

enum Problem {
    Failed(String),
    Incomplete(String),
}

impl<'a> Action<'a> {
    fn execute(
        self,
        browser: &mut Running,
        inputs: &mut Vec<String>,
        screenshots: &mut BTreeMap<&'a str, Vec<u8>>,
    ) -> Result<(), Problem> {
        use Problem::{Failed, Incomplete};
        let mut send = |record, stage: &str| {
            let unavailable = |why: String| Incomplete(format!("Browser {stage}: {why}"));
            let answer = browser
                .drive("web", record)
                .map_err(|e| unavailable(e.message))?;
            let result = answer.result.map_err(|e| {
                if e.id == ids::SESSION_NO_TARGET.name || e.id == ids::SESSION_REFUSED.name {
                    Failed(e.message)
                } else {
                    unavailable(e.message)
                }
            })?;
            if answer.at.applied != answer.at.presented {
                return Err(unavailable("the current revision was not presented".into()));
            }
            Ok(result)
        };
        match self {
            Self::Open(url) => match send(Record::Open(url.into()), "open")? {
                Hosted::Opened(Ok(actual)) if same_location(url, &actual) => {
                    inputs.push(format!("open {url}"))
                }
                Hosted::Opened(Err(e)) => {
                    return Err(Failed(format!("open {url}: {}. {}", e.detail, e.fix)))
                }
                _ => return Err(Incomplete(format!("the browser did not open {url}"))),
            },
            Self::Input(record, name) => match send(record, &name)? {
                Hosted::Input {
                    verdict: Verdict::Accepted,
                    through: Through::Platform,
                } => inputs.push(name),
                Hosted::Input {
                    through: Through::Engine(why),
                    ..
                } => return Err(Failed(format!("{name}: {why}"))),
                Hosted::Input { .. } => {
                    return Err(Failed(format!("the browser did not accept {name}")))
                }
                _ => return Err(Incomplete(format!("missing browser receipt for {name}"))),
            },
            Self::Tree(id, expected) => {
                let Hosted::Has(present) = send(Record::Has(id.into()), "expect tree")? else {
                    return Err(Incomplete(format!(
                        "could not find {id:?} in the browser tree"
                    )));
                };
                if present != expected {
                    let state = if present { "still mounted" } else { "missing" };
                    return Err(Failed(format!("{id:?} is {state}")));
                }
            }
            Self::Screenshot(id, rect, name, within) => {
                let capture = Record::Screenshot {
                    test_id: id.into(),
                    rect,
                };
                let Hosted::Screenshot(png) = send(capture, "screenshot")? else {
                    return Err(Incomplete(format!("no screenshot for {id:?}")));
                };
                let [_, _, width, height] = rect;
                let pixels = rgba(&png, width, height)
                    .map_err(|why| Incomplete(format!("screenshot {id:?}: {why}")))?;
                if let Some(tolerance) = within {
                    let saved = screenshots
                        .get(name)
                        .ok_or_else(|| Incomplete(format!("no screenshot named {name:?}")))?;
                    if let Some(byte) = saved
                        .iter()
                        .zip(pixels)
                        .position(|(a, b)| a.abs_diff(b) > tolerance)
                    {
                        let pixel = byte / 4;
                        let (x, y) = (pixel % width as usize, pixel / width as usize);
                        return Err(Failed(format!(
                            "screenshot {id:?} differs from {name:?} at crop pixel ({x}, {y}) by more than {tolerance}"
                        )));
                    }
                } else {
                    screenshots.insert(name, pixels);
                }
            }
            Self::Text(id, expected) => {
                let Hosted::Texts(parts) = send(Record::Texts(id.into()), "expect text")? else {
                    return Err(Incomplete(format!("could not read text for {id:?}")));
                };
                let actual = parts.concat();
                if actual != expected {
                    return Err(Failed(format!(
                        "expected text {id:?} to be {expected:?}, got {actual:?}"
                    )));
                }
            }
        }
        Ok(())
    }
}

fn rgba(encoded: &str, width: u32, height: u32) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    use base64::{engine::general_purpose::STANDARD, Engine};
    let mut decoder = png::Decoder::new(std::io::Cursor::new(STANDARD.decode(encoded)?));
    decoder.set_transformations(png::Transformations::ALPHA);
    let mut reader = decoder.read_info()?;
    if reader.info().size() != (width, height)
        || reader.output_color_type() != (png::ColorType::Rgba, png::BitDepth::Eight)
    {
        return Err(format!("expected a {width} by {height} color crop").into());
    }
    let mut pixels = vec![0; reader.output_buffer_size().ok_or("oversized crop")?];
    reader.next_frame(&mut pixels)?;
    reader.finish()?;
    Ok(pixels)
}

fn same_location(requested: &str, actual: &str) -> bool {
    fn key(url: &str) -> Option<(std::borrow::Cow<'_, str>, &str)> {
        let (path, suffix) = url.split_at(url.find(['?', '#']).unwrap_or(url.len()));
        Some((exact_location::url::web_path_key(path, false)?, suffix))
    }
    requested == actual || key(requested).is_some_and(|k| Some(k) == key(actual))
}

// A development publication reads app.contract. Keep the selected component
// first and resolve its relative imports from the original directory.
fn standalone(entry: &Path, source: &str, dir: &Path) -> Result<(), String> {
    use contract_syntax::{Lexer, TokenKind};
    use std::fs;
    let io = |e: std::io::Error| e.to_string();
    let parent = entry.parent().unwrap().canonicalize().map_err(io)?;
    let root = parent
        .ancestors()
        .find(|p| p.join("app.contract").is_file())
        .unwrap_or(&parent);
    let mut text = source.to_owned();
    if root != parent {
        let tokens = Lexer::tokenize(source, 1).map_err(|e| e.message)?;
        for pair in tokens.windows(2).rev() {
            let (TokenKind::Ident(word), TokenKind::Str(path)) = (&pair[0].kind, &pair[1].kind)
            else {
                continue;
            };
            if word != "from"
                || !path.ends_with(".contract")
                || !(path.starts_with("./") || path.starts_with("../"))
            {
                continue;
            }
            let resolved = parent.join(path).canonicalize().map_err(io)?;
            let local = resolved
                .strip_prefix(root)
                .map_err(|_| format!("{path} leaves the app directory"))?;
            let (start, end) = contract::edits::span_byte_range(source, pair[1].span).unwrap();
            text.replace_range(
                start..end,
                &json!(format!("./{}", local.display())).to_string(),
            );
        }
    }
    let overlay = [(root.join("app.contract"), text)];
    let files = crate::authored::Sources::read_contracts(root, &overlay, |e| e.to_string())?;
    for (_, path, text) in files.contracts() {
        if let Ok(relative) = path.strip_prefix(root) {
            let to = dir.join(relative);
            fs::create_dir_all(to.parent().unwrap()).map_err(io)?;
            fs::write(to, text.ok_or("expected UTF-8 Contract source")?).map_err(io)?;
        }
    }
    fs::write(
        dir.join("app.json"),
        r#"{"name":"Test","app":{"id":"test.component","name":"Test"}}"#,
    )
    .map_err(io)
}
