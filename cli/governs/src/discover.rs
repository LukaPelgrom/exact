//! The `#[test]` functions of a package's own targets, each by the name the
//! test harness gives it: its module path from the target's root, then the
//! function. Modules are followed from each target's root file through its
//! `mod` declarations and literal `include!("…")` paths.
//!
//! The sources are read with a small lexer that skips comments, strings and
//! character literals. A test a macro generates is not found, so a check
//! that relies on one is refused rather than accepted unread.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// A test function, by its harness name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Test {
    /// `module::path::function`, from the target's root.
    pub name: String,
    /// Marked `#[ignore]`: it runs only under `--ignored` or
    /// `--include-ignored`.
    pub ignored: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Lib,
    Bin,
    Test,
    Example,
}

/// A target `cargo test` builds, with its tests.
#[derive(Clone, Debug)]
pub struct Target {
    pub kind: Kind,
    pub name: String,
    /// False for `harness = false`: its own `main` decides what runs.
    pub harness: bool,
    pub by_default: bool,
    pub required: Vec<String>,
    pub tests: Vec<Test>,
}

pub struct Package {
    pub targets: Vec<Target>,
    pub features: BTreeMap<String, Vec<String>>,
    pub(crate) default_run: Option<String>,
}

pub(super) fn manifest(dir: &Path) -> Result<toml::Table, String> {
    let path = dir.join("Cargo.toml");
    let text = std::fs::read_to_string(&path).map_err(|e| format!("`{}`: {e}", path.display()))?;
    toml::from_str(&text).map_err(|e| format!("`{}`: {}", path.display(), e.message()))
}

pub(super) fn string<'a>(table: Option<&'a toml::Value>, key: &str) -> Option<&'a str> {
    table?.get(key)?.as_str()
}

fn flag(table: Option<&toml::Value>, key: &str, default: bool) -> bool {
    table.and_then(|t| t.get(key)?.as_bool()).unwrap_or(default)
}

/// The package's testable targets, from its manifest and Cargo's layout.
pub fn package(dir: &Path) -> Result<Package, String> {
    let mut m = manifest(dir)?;
    let features = match m.remove("features") {
        Some(value) => value
            .try_into()
            .map_err(|err| format!("invalid features: {err}"))?,
        None => BTreeMap::new(),
    };
    let package = m.get("package");
    let package_name = string(package, "name").ok_or("the manifest names no package")?;
    let default_run = string(package, "default-run").map(String::from);
    // Before the 2018 edition, declaring one target disabled automatic
    // discovery of its kind. A missing edition defaults to 2015.
    let edition = package.and_then(|p| p.get("edition"));
    let modern = edition.is_some_and(|e| e.as_str() != Some("2015"));
    let mut targets = Vec::new();
    let mut add = |kind: Kind, name: String, root: &Path, table: Option<&toml::Value>| {
        let mut tests = Vec::new();
        read_module(root, &[], None, &mut tests, 0);
        targets.push(Target {
            kind,
            name,
            harness: flag(table, "harness", true),
            by_default: flag(table, "test", kind != Kind::Example),
            required: table
                .and_then(|t| t.get("required-features")?.as_array())
                .into_iter()
                .flatten()
                .filter_map(toml::Value::as_str)
                .map(String::from)
                .collect(),
            tests,
        });
    };

    let lib = m.get("lib");
    let root = dir.join(string(lib, "path").unwrap_or("src/lib.rs"));
    if root.is_file() {
        add(Kind::Lib, package_name.replace('-', "_"), &root, lib);
    }

    for (key, kind, default_dir) in [
        ("bin", Kind::Bin, "src/bin"),
        ("test", Kind::Test, "tests"),
        ("example", Kind::Example, "examples"),
    ] {
        let mut inferred = auto_targets(&dir.join(default_dir));
        if kind == Kind::Bin && dir.join("src/main.rs").is_file() {
            inferred.insert(package_name.into(), dir.join("src/main.rs"));
        }
        // An inferred target yields to a declaration by name or path. Two
        // declarations can share a source and have different requirements.
        let mut paths = Vec::new();
        let declared = m.get(key).and_then(toml::Value::as_array);
        for t in declared.into_iter().flatten() {
            let name = string(Some(t), "name").ok_or_else(|| format!("unnamed {key} target"))?;
            let implicit = inferred.remove(name);
            let root = string(Some(t), "path")
                .map(|p| dir.join(p))
                .or(implicit)
                .ok_or_else(|| format!("no source for {key} target `{name}`"))?;
            add(kind, name.into(), &root, Some(t));
            paths.push(root);
        }
        if flag(
            package,
            &format!("auto{key}s"),
            modern || declared.is_none(),
        ) {
            for (name, root) in inferred.into_iter().filter(|(_, r)| !paths.contains(r)) {
                add(kind, name, &root, None);
            }
        }
    }
    Ok(Package {
        targets,
        features,
        default_run,
    })
}

/// Cargo's automatic targets in `dir`: each `<name>.rs`, and each
/// `<name>/main.rs`.
fn auto_targets(dir: &Path) -> BTreeMap<String, PathBuf> {
    let mut out = BTreeMap::new();
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        let path = entry.path();
        if path.is_dir() {
            let main = path.join("main.rs");
            if main.is_file() {
                out.insert(name, main);
            }
        } else if let Some(stem) = name.strip_suffix(".rs") {
            out.insert(stem.to_string(), path);
        }
    }
    out
}

/// Modules nest no deeper than this; a cycle of `#[path]` attributes stops.
const MAX_DEPTH: usize = 32;

/// Reads the module in `file` at `prefix`. `children` is the directory its
/// `mod x;` declarations resolve in; `None` derives it from the file name,
/// as for a file the compiler found by its module's name.
fn read_module(
    file: &Path,
    prefix: &[&str],
    children: Option<PathBuf>,
    out: &mut Vec<Test>,
    depth: usize,
) {
    if depth > MAX_DEPTH {
        return;
    }
    let Ok(text) = std::fs::read_to_string(file) else {
        return;
    };
    let parent = file.parent().unwrap_or(Path::new(""));
    let children = children.unwrap_or_else(|| {
        let stem = file.file_stem().and_then(|s| s.to_str()).unwrap_or("");
        if depth == 0 || stem == "mod" {
            parent.to_path_buf()
        } else {
            parent.join(stem)
        }
    });
    let tokens = lex(&text);
    let mut path: Vec<&str> = prefix.to_vec();
    let mut inline = Vec::new();
    let mut attrs: Vec<&str> = Vec::new();
    let mut braces = 0usize;
    for i in 0..tokens.len() {
        match &tokens[i..] {
            [Token::Attr(a), ..] => {
                attrs.push(*a);
                continue;
            }
            [Token::Open, ..] => braces += 1,
            [Token::Close, ..] => {
                if inline.last() == Some(&braces) {
                    inline.pop();
                    path.pop();
                }
                braces = braces.saturating_sub(1);
            }
            [Token::Include(inc), ..] => {
                let target = parent.join(inc);
                let dir = target.parent().map(Path::to_path_buf);
                read_module(&target, &path, dir, out, depth + 1);
            }
            [Token::Ident("mod"), Token::Ident(name), Token::Open, ..] => {
                inline.push(braces + 1);
                path.push(*name);
            }
            [Token::Ident("mod"), Token::Ident(name), Token::Semi, ..] => {
                let here = path[prefix.len()..]
                    .iter()
                    .fold(children.clone(), |d, n| d.join(n));
                let (target, dir) = if let Some(p) = path_attribute(&attrs) {
                    let t = if inline.is_empty() { parent } else { &here }.join(p);
                    let dir = t.parent().map(Path::to_path_buf);
                    (t, dir)
                } else {
                    let flat = here.join(name).with_extension("rs");
                    let source = if flat.is_file() {
                        flat
                    } else {
                        here.join(name).join("mod.rs")
                    };
                    (source, None)
                };
                path.push(*name);
                read_module(&target, &path, dir, out, depth + 1);
                path.pop();
            }
            [Token::Ident("fn"), Token::Ident(name), ..] => {
                if attrs.iter().any(|a| {
                    let p = attr_path(a);
                    p == "test" || p.ends_with("::test")
                }) {
                    path.push(name);
                    out.push(Test {
                        name: path.join("::"),
                        ignored: attrs.iter().any(|a| attr_path(a) == "ignore"),
                    });
                    path.pop();
                }
            }
            [Token::Ident(_), ..] => continue,
            _ => {}
        }
        attrs.clear();
    }
}

/// The path of an attribute's text (`test` in `#[test]`, `tokio::test` in
/// `#[tokio::test(flavor = "x")]`).
fn attr_path(attr: &str) -> &str {
    attr[..attr.find(['(', '=', ']']).unwrap_or(attr.len())].trim()
}

/// The file a `#[path = "…"]` attribute names.
fn path_attribute<'a>(attrs: &[&'a str]) -> Option<&'a str> {
    attrs.iter().find_map(|a| {
        let inner = a
            .trim()
            .strip_prefix("path")?
            .trim_start()
            .strip_prefix('=')?
            .trim()
            .strip_prefix('"')?;
        Some(&inner[..inner.find('"')?])
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Token<'a> {
    Ident(&'a str),
    /// An outer attribute's text, between `#[` and `]`.
    Attr(&'a str),
    Include(&'a str),
    Open,
    Close,
    Semi,
    /// Any other punctuation that ends what an attribute applies to.
    Other,
}

fn scan_ident(text: &str, start: usize) -> usize {
    text[start..]
        .find(|c: char| !c.is_alphanumeric() && c != '_')
        .map_or(text.len(), |end| start + end)
}

/// The tokens of Rust source that decide modules and tests. Whitespace,
/// comments, literals, lifetimes and inner attributes are dropped.
fn lex(text: &str) -> Vec<Token<'_>> {
    let (b, mut out, mut i) = (text.as_bytes(), Vec::with_capacity(text.len() / 12), 0);
    while i < b.len() {
        let (byte, next) = (b[i], b.get(i + 1).copied());
        let ch = text[i..].chars().next().unwrap();
        if ch.is_whitespace() {
            i += ch.len_utf8();
        } else if byte == b'/' && next == Some(b'/') {
            i = text[i..].find('\n').map_or(b.len(), |end| i + end);
        } else if byte == b'/' && next == Some(b'*') {
            i = skip_block_comment(b, i);
        } else if byte == b'"' {
            i = skip_string(text, i + 1);
        } else if byte == b'\'' {
            i = skip_quote(text, i);
        } else if byte == b'#'
            && (next == Some(b'[') || (next == Some(b'!') && b.get(i + 2) == Some(&b'[')))
        {
            let open = i + if next == Some(b'[') { 1 } else { 2 };
            i = skip_brackets(text, open);
            if next == Some(b'[') {
                let attr = &text[open + 1..i];
                out.push(Token::Attr(attr.strip_suffix(']').unwrap_or(attr)));
            }
        } else if ch.is_alphabetic() || ch == '_' {
            let start = i;
            i = scan_ident(text, i + ch.len_utf8());
            let word = &text[start..i];
            if word == "include" && b[i..].starts_with(b"!(\"") {
                let end = skip_string(text, i + 3);
                if b.get(end) == Some(&b')') {
                    out.push(Token::Include(&text[i + 3..end - 1]));
                    i = end + 1;
                    continue;
                }
            }
            if matches!(word, "r" | "br" | "cr") {
                let j = i + b[i..].iter().take_while(|&&x| x == b'#').count();
                if b.get(j) == Some(&b'"') {
                    i = skip_raw_string(b, j + 1, j - i);
                    continue;
                }
                if word == "r" && j - i == 1 && j < b.len() {
                    let c = text[j..].chars().next().unwrap();
                    if c.is_alphabetic() || c == '_' {
                        i = scan_ident(text, j + c.len_utf8());
                        out.push(Token::Ident(&text[j..i]));
                        continue;
                    }
                }
            }
            if matches!(word, "b" | "c") && b.get(i) == Some(&b'"') {
                i = skip_string(text, i + 1);
            } else if word == "b" && b.get(i) == Some(&b'\'') {
                i = skip_quote(text, i);
            } else {
                out.push(Token::Ident(word));
            }
        } else if byte.is_ascii_digit() {
            i = scan_ident(text, i + 1);
        } else {
            if !b":<>(),!-&*.".contains(&byte) {
                out.push(match byte {
                    b'{' => Token::Open,
                    b'}' => Token::Close,
                    b';' => Token::Semi,
                    _ => Token::Other,
                });
            }
            i += ch.len_utf8();
        }
    }
    out
}

fn skip_block_comment(b: &[u8], mut i: usize) -> usize {
    let mut depth = 0usize;
    while i < b.len() {
        if b[i..].starts_with(b"/*") {
            (depth, i) = (depth + 1, i + 2);
        } else if b[i..].starts_with(b"*/") {
            (depth, i) = (depth - 1, i + 2);
            if depth == 0 {
                return i;
            }
        } else {
            i += 1;
        }
    }
    i
}

/// From just after an opening `"`, to just after its closing one.
fn skip_string(text: &str, mut i: usize) -> usize {
    let b = text.as_bytes();
    while i < b.len() {
        match b[i] {
            b'\\' => i += 1 + usize::from(i + 1 < b.len()),
            b'"' => return i + 1,
            _ => i += 1,
        }
    }
    i
}

fn skip_raw_string(b: &[u8], mut i: usize, hashes: usize) -> usize {
    while i < b.len() {
        if b[i] == b'"'
            && b.get(i + 1..i + 1 + hashes)
                .is_some_and(|s| s.iter().all(|&x| x == b'#'))
        {
            return i + 1 + hashes;
        }
        i += 1;
    }
    i
}

/// At a `'`: a character literal is skipped whole, a lifetime's quote alone.
fn skip_quote(text: &str, i: usize) -> usize {
    let b = text.as_bytes();
    if b.get(i + 1) == Some(&b'\\') {
        let j = (i + 3).min(b.len());
        return b[j..]
            .iter()
            .position(|&x| x == b'\'')
            .map_or(b.len(), |p| j + p + 1);
    }
    let after = i + 1;
    let Some(c) = text[after..].chars().next() else {
        return after;
    };
    let end = after + c.len_utf8();
    if b.get(end) == Some(&b'\'') {
        end + 1
    } else {
        after
    }
}

/// From a `[`, to just after its matching `]`.
fn skip_brackets(text: &str, mut i: usize) -> usize {
    let b = text.as_bytes();
    let mut depth = 0usize;
    while i < b.len() {
        match b[i] {
            b'[' => depth += 1,
            b']' => {
                depth -= 1;
                if depth == 0 {
                    return i + 1;
                }
            }
            b'"' => {
                i = skip_string(text, i + 1);
                continue;
            }
            _ => {}
        }
        i += 1;
    }
    i
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(files: &[(&str, &str)]) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "exact-governs-discover-{}-{}",
            std::process::id(),
            files.len()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        for (path, text) in files {
            let path = dir.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        dir
    }

    fn names(targets: &[Target], kind: Kind) -> Vec<String> {
        targets
            .iter()
            .filter(|t| t.kind == kind)
            .flat_map(|t| t.tests.iter().map(|x| x.name.clone()))
            .collect()
    }

    #[test]
    fn cargo_selects_tests_by_target_and_module_path() {
        let dir = scratch(&[
            (
                "Cargo.toml",
                r#"example = [
  { name = "demo", test = true, required-features = ["base"] },
  { name = "alt", path = "actual.rs", required-features = ["base", "trial"] },
  { name = "alias", path = "examples/demo/main.rs", required-features = ["trial"] },
]
test = [{ name = "it", test = false }]
[features]
default = ["entry"]
entry = ["base"]
base = []
trial = []
[workspace]
members = ["."]
[package]
name = "p"
edition = "2021"
"#,
            ),
            ("actual.rs", "mod suite { include!(\"support/cases.rs\"); }"),
            ("support/cases.rs", "#[test] fn actual() {}"),
            ("examples/alt.rs", "#[test] fn shadowed() {}"),
            ("examples/demo/main.rs", "#[test] fn scheduled() {}"),
            ("examples/extra.rs", "#[test] fn optional() {}"),
            ("examples/.hidden.rs", "#[test] fn hidden() {}"),
            (
                "src/lib.rs",
                "mod a;\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn root_case() {}\n}\n\
                 /* #[test] fn commented() {} */\nconst S: &str = \"#[test] fn quoted() {}\";\n",
            ),
            (
                "src/a.rs",
                "mod b;\nmod inline { #[test] #[ignore] fn deep() {} }\n",
            ),
            (
                "src/a/b.rs",
                "#[tokio::test]\nasync fn waits() {}\nfn helper() {}\n",
            ),
            ("src/undeclared.rs", "#[test]\nfn never_compiled() {}\n"),
            ("tests/it/main.rs", "mod part;\n"),
            ("tests/it/part.rs", "#[test]\nfn integration() {}\n"),
            (
                "nested/Cargo.toml",
                "[package]\nname = \"q\"\n[[example]]\nname = \"one\"\n",
            ),
            ("nested/src/lib.rs", "#[test]\nfn belongs_to_q() {}\n"),
            ("nested/examples/one.rs", "#[test] fn declared() {}"),
            ("nested/examples/two.rs", "#[test] fn implicit() {}"),
        ]);
        let legacy = package(&dir.join("nested")).unwrap();
        assert_eq!(names(&legacy.targets, Kind::Example), ["declared"]);
        let targets = package(&dir).unwrap().targets;
        let mut lib = names(&targets, Kind::Lib);
        lib.sort();
        assert_eq!(lib, ["a::b::waits", "a::inline::deep", "tests::root_case"]);
        assert_eq!(names(&targets, Kind::Test), ["part::integration"]);
        let examples = names(&targets, Kind::Example);
        assert_eq!(
            examples,
            ["scheduled", "suite::actual", "scheduled", "optional"]
        );
        let workspace = crate::checks::Workspace::read(&dir).unwrap();
        let check = |args: &str| workspace.resolve(&format!("cargo test -p p {args}"));
        assert!(check("--all-features --example alt shadowed").is_err());
        assert!(check("--all-features actual").is_err());
        assert!(check("--no-default-features scheduled").is_err());
        assert!(check("--examples actual").is_err());
        let missing = check("--example alt actual").unwrap_err();
        assert!(missing.contains("--features base,trial"), "{missing}");
        assert!(check("--example alt --lib root_case").is_err());
        assert!(check("--no-default-features -F trial --examples actual").is_err());
        check("--features trial --example alt actual").unwrap();
        check("--no-default-features -Ftrial --example alias scheduled").unwrap();
        check("--no-default-features -Fp/entry,trial --examples actual").unwrap();
        check("--all-features --examples actual").unwrap();
        check("scheduled").unwrap();
        check("--tests scheduled").unwrap();
        check("--test it integration").unwrap();
        assert!(check("--all-targets integration").is_err());
        assert!(check("--test it --tests integration").is_err());
        check("--examples --example alt optional").unwrap();
        check("--example missing --all-targets optional").unwrap();
        check("--examples optional").unwrap();
        check("--example extra optional").unwrap();
        assert!(check("optional").is_err());
        assert!(check("--tests optional").is_err());
        let missing = check("--example missing").unwrap_err();
        assert!(missing.contains("no example target `missing`"), "{missing}");
        assert!(check("--example demo optional").is_err());
        assert!(targets[0]
            .tests
            .iter()
            .any(|t| t.name == "a::inline::deep" && t.ignored));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn unfinished_attributes_keep_utf8_boundaries() {
        let tokens = lex("mod café; #[é");
        assert!(tokens.starts_with(&[Token::Ident("mod"), Token::Ident("café"), Token::Semi]));
    }

    #[test]
    fn the_lexer_skips_literals_lifetimes_and_raw_strings() {
        let tokens = lex("fn f<'a>(x: &'a str) { let c = '}'; let r = r#\"}\"#; }");
        let opens = tokens.iter().filter(|t| **t == Token::Open).count();
        let closes = tokens.iter().filter(|t| **t == Token::Close).count();
        assert_eq!((opens, closes), (1, 1));
        assert_eq!(path_attribute(&["path = \"x/y.rs\""]), Some("x/y.rs"));
    }
}
