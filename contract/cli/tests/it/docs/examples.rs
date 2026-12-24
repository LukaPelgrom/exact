//! Fence and assembly rules shared by the guide compiler and CLI target tests.
use std::path::{Path, PathBuf};

/// One fenced block: its document, the line of its opening fence, its info
/// string, its body, and the nearest `contract` block before it in the same
/// section (the one a `ts` block's types come from).
pub(crate) struct Block {
    pub(crate) doc: PathBuf,
    pub(crate) line: usize,
    /// A recipe defaults to all three beta targets until a visible Targets line.
    pub(crate) targets: Vec<String>,
    pub(crate) info: String,
    pub(crate) body: String,
    pub(crate) contract: Option<String>,
    /// The nearest `forma` block before it in the same section: the app's
    /// design (`app.forma`, LLP 1121 D2), which a `contract` block names.
    pub(crate) design: Option<String>,
    /// The `<!-- check: … -->` marker on the line before the fence, if any:
    /// `app`, `route <name>` or `file`. Marked blocks are parts of one app
    /// and are compiled assembled, not one by one.
    pub(crate) check: Option<String>,
}

impl Block {
    pub(crate) fn language(&self) -> &str {
        self.info.split_whitespace().next().unwrap_or_default()
    }

    pub(crate) fn is_app(&self) -> bool {
        self.language() == "contract" && self.module_file().is_none()
    }

    fn module_file(&self) -> Option<(&str, &str)> {
        let mut words = self.info.split_whitespace();
        match words.next()? {
            "contract" if self.body.lines().any(|line| line == "module:") => {}
            "swift" => {}
            _ => return None,
        }
        let path = words.next()?;
        let (package, _) = path.strip_prefix("modules/")?.split_once('/')?;
        Some((package, path))
    }

    pub(crate) fn at(&self) -> String {
        format!("{}:{}", self.doc.display(), self.line)
    }
}

/// A fence can start up to three spaces into a block, including a list item.
/// Remember each item's content column across blank lines and nested lists.
fn content<'a>(line: &'a str, lists: &mut Vec<usize>) -> &'a str {
    let mut text = line.trim_start_matches(' ');
    if text.is_empty() {
        return text;
    }
    lists.retain(|&column| column <= line.len() - text.len());
    loop {
        if line.len() - text.len() > lists.last().copied().unwrap_or(0) + 3 {
            return "";
        }
        let after_number = text.trim_start_matches(|c: char| c.is_ascii_digit());
        let rest = if after_number == text {
            text.strip_prefix(['-', '*', '+'])
        } else {
            after_number.strip_prefix(['.', ')'])
        };
        let Some(item) = rest.and_then(|s| s.strip_prefix(' ')) else {
            return text;
        };
        text = item.trim_start_matches(' ');
        lists.push(line.len() - text.len());
    }
}

fn fence(line: &str) -> Option<(&str, &str)> {
    let ch = line.chars().next()?;
    if !matches!(ch, '`' | '~') {
        return None;
    }
    let info = line.trim_start_matches(ch);
    let width = line.len() - info.len();
    (width >= 3 && !(ch == '`' && info.contains('`'))).then(|| (&line[..width], info.trim()))
}

pub(crate) fn read(doc: &Path, shown: &Path) -> Vec<Block> {
    parse(&std::fs::read_to_string(doc).unwrap(), shown)
}

pub(crate) struct AuthoredTests {
    pub opening: String,
    pub hostless: Vec<String>,
    pub unsupported: Vec<String>,
    pub properties: Vec<&'static str>,
}

pub(crate) fn authored_tests() -> AuthoredTests {
    let guide = include_str!("../../../../reference/docs/contract-grammar.md");
    let section = guide.split_once("\n## Authored tests\n").unwrap().1;
    let section = section.split("\n## ").next().unwrap();
    let (intro, tables) = section.split_once("\n### Launch lines\n").unwrap();
    let (steps, properties) = tables.split_once("\n### Properties\n").unwrap();
    let (hostless, unsupported) = steps.split_once("\n### Steps that need a host\n").unwrap();

    fn rows(text: &str) -> impl Iterator<Item = &str> {
        text.lines().filter_map(|line| {
            let row = line.strip_prefix("| `")?;
            let example = row
                .rsplit_once("| `")
                .and_then(|(_, cell)| cell.strip_suffix("` |"));
            Some(example.unwrap_or_else(|| panic!("missing example in {line}")))
        })
    }
    fn fences(text: &str) -> impl Iterator<Item = String> {
        parse(text, Path::new("contract-grammar.md"))
            .into_iter()
            .filter(|b| b.language() == "contract-test")
            .map(|b| b.body)
    }
    fn tests(text: &str) -> Vec<String> {
        rows(text)
            .map(|step| format!("test \"example\"\n  {step}\n"))
            .chain(fences(text))
            .collect()
    }
    let examples = AuthoredTests {
        opening: fences(intro).collect(),
        hostless: tests(hostless),
        unsupported: tests(unsupported),
        properties: rows(properties).collect(),
    };
    assert!(!examples.opening.is_empty(), "missing introductory tests");
    assert!(!examples.properties.is_empty(), "missing property examples");
    examples
}

/// The fenced blocks of a document, in order. A heading ends the section
/// that pairs TypeScript and Forma with Contract. A Targets line applies
/// until the next one. Without a label every app gets all three beta targets.
pub(crate) fn parse(text: &str, shown: &Path) -> Vec<Block> {
    let mut out = Vec::new();
    let mut targets = vec!["web".into(), "ios".into(), "android".into()];
    let mut contract: Option<String> = None;
    let mut design: Option<String> = None;
    let mut marker: Option<String> = None;
    let mut split: Vec<(String, String)> = Vec::new();
    let mut after_split = false;
    let mut lists = Vec::new();
    let mut lines = text.lines().enumerate();
    while let Some((index, line)) = lines.next() {
        let start = content(line, &mut lists);
        let Some((delimiter, info)) = fence(start) else {
            marker = start
                .trim_end()
                .strip_prefix("<!-- check:")
                .and_then(|rest| rest.strip_suffix("-->"))
                .map(|m| m.trim().to_string());
            if let Some(label) = start.strip_prefix("**Targets** ") {
                let list = label.split(". ").next().unwrap();
                targets = list.split(", ").map(str::to_ascii_lowercase).collect();
                assert!(
                    targets.iter().all(|t| matches!(
                        t.as_str(),
                        "web" | "ios" | "android" | "macos" | "linux"
                    )),
                    "{}: bad targets {list}",
                    shown.display()
                );
            }
            if start.starts_with('#') {
                contract = None;
                design = None;
                after_split = false;
            }
            continue;
        };
        let indent = line.len() - start.len();
        let mut body = String::new();
        loop {
            let (_, row) = lines
                .next()
                .unwrap_or_else(|| panic!("{}:{}: unclosed fence", shown.display(), index + 1));
            let trimmed = row.trim_start_matches(' ');
            let spaces = row.len() - trimmed.len();
            if spaces <= lists.last().copied().unwrap_or(0) + 3
                && fence(trimmed)
                    .is_some_and(|(end, tail)| end.starts_with(delimiter) && tail.is_empty())
            {
                break;
            }
            body.push_str(&row[spaces.min(indent)..]);
            body.push('\n');
        }
        let mut block = Block {
            doc: shown.to_owned(),
            targets: targets.clone(),
            line: index + 1,
            info: info.to_owned(),
            body,
            contract: contract.clone(),
            design: design.clone(),
            check: marker.take(),
        };
        if block.language() == "ts" && after_split {
            let parts: Vec<(&str, &str)> = split
                .iter()
                .map(|(c, b)| (c.as_str(), b.as_str()))
                .collect();
            block.contract = Some(assemble(&parts).0);
        }
        if block.language() == "forma" {
            design = Some(block.body.clone());
        }
        if block.is_app() {
            contract = Some(block.body.clone());
            after_split = block.check.is_some();
            if let Some(check) = &block.check {
                split.push((check.clone(), block.body.clone()));
            }
        }
        out.push(block);
    }
    out
}

/// The app a guide's marked blocks make, in order: the `app` blocks, each
/// `route <name>` block in place of its placeholder, each `file` block
/// appended; and what is wrong with a part, by its index.
pub(crate) fn assemble(parts: &[(&str, &str)]) -> (String, Vec<(usize, String)>) {
    let mut wrong = Vec::new();
    let mut app = String::new();
    for (_, body) in parts.iter().filter(|(check, _)| *check == "app") {
        app.push_str(body);
    }
    let mut filled = std::collections::HashSet::new();
    for (i, (check, body)) in parts.iter().enumerate() {
        let known = *check == "app"
            || *check == "file"
            || check
                .strip_prefix("route ")
                .is_some_and(|n| !n.trim().is_empty());
        if !known {
            wrong.push((
                i,
                format!("unknown check marker `{check}` (use `app`, `file` or `route <name>`)"),
            ));
            continue;
        }
        if let Some(name) = check.strip_prefix("route ") {
            let name = name.trim();
            if !filled.insert(name.to_string()) {
                wrong.push((i, format!("route `{name}` is filled twice")));
                continue;
            }
            match fill_route(&app, name, body) {
                Some(filled) => app = filled,
                None => wrong.push((
                    i,
                    format!("no `if e.name == \"{name}\":` placeholder in the app blocks"),
                )),
            }
        }
    }
    for (_, body) in parts.iter().filter(|(check, _)| *check == "file") {
        app.push('\n');
        app.push_str(body);
    }
    (app, wrong)
}

/// The app with the route's block in place of the lines under
/// `if e.name == "<name>":` (the placeholder screen and its comment).
fn fill_route(app: &str, name: &str, route: &str) -> Option<String> {
    let lines: Vec<&str> = app.lines().collect();
    let head = format!("if e.name == \"{name}\":");
    let at = lines.iter().position(|l| l.trim() == head)?;
    let depth = lines[at].len() - lines[at].trim_start().len();
    let mut end = at + 1;
    while end < lines.len() {
        let l = lines[end];
        if !l.trim().is_empty() && l.len() - l.trim_start().len() <= depth {
            break;
        }
        end += 1;
    }
    let pad = " ".repeat(depth + 2);
    let mut out: Vec<String> = lines[..=at].iter().map(|l| l.to_string()).collect();
    for l in route.lines() {
        out.push(if l.trim().is_empty() {
            String::new()
        } else {
            format!("{pad}{l}")
        });
    }
    out.extend(lines[end..].iter().map(|l| l.to_string()));
    let mut s = out.join("\n");
    s.push('\n');
    Some(s)
}

/// A 10 ms, 48 kHz, 16-bit mono WAV of silence.
fn wav() -> Vec<u8> {
    let data = 480u32 * 2;
    let mut b = b"RIFF".to_vec();
    b.extend_from_slice(&(36 + data).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&[1, 0, 1, 0]);
    b.extend_from_slice(&48_000u32.to_le_bytes());
    b.extend_from_slice(&96_000u32.to_le_bytes());
    b.extend_from_slice(&[2, 0, 16, 0]);
    b.extend_from_slice(b"data");
    b.extend_from_slice(&data.to_le_bytes());
    b.resize(b.len() + data as usize, 0);
    b
}

/// A one-colour icon: one filled path under its viewBox.
const ICON_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M8 5v14l11-7z"/></svg>"#;

pub(crate) fn write(root: &Path, name: &str, bytes: impl AsRef<[u8]>) {
    assert!(
        Path::new(name)
            .components()
            .all(|p| matches!(p, std::path::Component::Normal(_))),
        "{name}"
    );
    let path = root.join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, bytes).unwrap();
}

pub(crate) fn write_data(dir: &Path, blocks: &[Block]) {
    for block in blocks {
        if let Some(("json" | "md" | "txt", name)) = block.info.split_once(' ') {
            if name.trim() != "app.json" {
                write(dir, name.trim(), &block.body);
            }
        }
    }
}

impl Block {
    /// A module declaration and its implementation accompany the app importing it.
    pub(crate) fn write_modules(&self, dir: &Path, blocks: &[Block], app: &str) -> Vec<String> {
        let mut packages = Vec::new();
        for block in blocks.iter().filter(|b| b.doc == self.doc) {
            let Some((package, name)) = block.module_file() else {
                continue;
            };
            let local = format!("local/{package}");
            if app.contains(&format!("\"{local}\"")) {
                write(dir, name, &block.body);
                if !packages.contains(&local) {
                    packages.push(local);
                }
            }
        }
        packages
    }

    /// The compiler opens declared sounds and Forma icons during lowering.
    pub(crate) fn write_assets(&self, dir: &Path, app: &str) {
        for line in app.lines() {
            if let Some(name) = line
                .strip_prefix("sound \"")
                .and_then(|s| s.strip_suffix('"'))
            {
                write(dir, name, wav());
            }
        }
        if let Some(design) = &self.design {
            write(dir, "app.forma", design);
            for src in design.split("svg \"").skip(1) {
                write(
                    &dir.join("assets"),
                    src.split('"').next().unwrap(),
                    ICON_SVG,
                );
            }
        } else {
            let _ = std::fs::remove_file(dir.join("app.forma"));
        }
    }
}
