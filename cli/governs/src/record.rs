//! The design record's headers, read without a Markdown library
//! (`llp/AGENTS.md` states the form).
//!
//! A document is `llp/NNNN[.NNN]-slug.type.md`. Its header is the bold-label
//! lines between its title and its first `## ` heading; `**Governs:**`,
//! `**Supersedes:**` and `**Superseded by:**` are read as data. When its first
//! section is `## Properties`, that section is one table of
//! `Id | Statement | Check | Status`.

use std::collections::BTreeMap;
use std::path::Path;

use exact_diag::Range;
use serde::Serialize;

/// The labels a header line may carry. Any other is refused, so a misspelt
/// `**Governs:**` cannot pass unread.
const LABELS: &[&str] = &[
    "Type",
    "Status",
    "Systems",
    "Related",
    "Scope",
    "Source",
    "Governs",
    "Supersedes",
    "Superseded by",
];

const TYPES: &[&str] = &["rfc", "spec", "research", "plan", "principle", "explainer"];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Status {
    Holds,
    Fails,
    Unmeasured,
}

impl Status {
    pub fn word(self) -> &'static str {
        match self {
            Status::Holds => "holds",
            Status::Fails => "fails",
            Status::Unmeasured => "unmeasured",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Property {
    /// `NNNN[.NNN]/slug`, unique in the record.
    pub id: String,
    pub statement: String,
    /// The command that judges it; `None` only while it is unmeasured.
    pub check: Option<String>,
    pub status: Status,
    pub line: usize,
}

/// A path pattern of a `**Governs:**` line: a file, or with a trailing `/`
/// a directory and everything under it, from the repository's root.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pattern {
    pub text: String,
    pub line: usize,
}

impl Pattern {
    pub fn is_dir(&self) -> bool {
        self.text.ends_with('/')
    }

    /// Whether this pattern covers `path` (repository-relative, no trailing
    /// slash, `""` for the root).
    pub fn contains(&self, path: &str) -> bool {
        match self.text.strip_suffix('/') {
            Some(dir) => path == dir || path.starts_with(&self.text),
            None => path == self.text,
        }
    }

    /// Whether this pattern lies strictly inside the directory `path`.
    pub fn within(&self, path: &str) -> bool {
        let inner = self.text.trim_end_matches('/');
        inner != path
            && (path.is_empty()
                || inner
                    .strip_prefix(path)
                    .is_some_and(|rest| rest.starts_with('/')))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Document {
    pub number: String,
    /// Repository-relative: `llp/…`.
    pub file: String,
    pub title: String,
    /// The `**Status:**` line as written.
    pub stated: String,
    pub stub: bool,
    pub governs: Vec<Pattern>,
    pub supersedes: Vec<String>,
    pub superseded_by: Vec<String>,
    pub properties: Vec<Property>,
}

/// A header that does not hold to the form, at its line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    pub range: Range,
    pub message: String,
}

#[derive(Debug, Default)]
pub struct Record {
    /// In file-name order.
    pub documents: Vec<Document>,
    pub problems: Vec<Problem>,
    by_number: BTreeMap<String, usize>,
}

impl Record {
    /// Reads every document in `<root>/llp/`. A file whose name does not
    /// begin with a digit (such as `AGENTS.md`) is not a document.
    pub fn read(root: &Path) -> std::io::Result<Record> {
        let llp_dir = root.join("llp");
        let mut names: Vec<String> = std::fs::read_dir(&llp_dir)?
            .filter_map(|e| e.ok())
            .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n.starts_with(|c: char| c.is_ascii_digit()))
            .collect();
        names.sort();
        let mut files = Vec::with_capacity(names.len());
        for name in names {
            let text = String::from_utf8(std::fs::read(llp_dir.join(&name))?)
                .unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned());
            files.push((format!("llp/{name}"), text));
        }
        Ok(Record::parse(&files))
    }

    /// Parses documents given as `(repository-relative path, text)`.
    pub fn parse(files: &[(String, String)]) -> Record {
        let mut record = Record {
            documents: Vec::with_capacity(files.len()),
            ..Record::default()
        };
        let mut lines_buf = Vec::new();
        for (file, text) in files {
            let mut problems = Vec::new();
            if let Some(doc) = parse_document(file, text, &mut lines_buf, &mut problems) {
                if let Some(&first) = record.by_number.get(&doc.number) {
                    let other = &record.documents[first].file;
                    problems.push(problem(
                        file,
                        text,
                        1,
                        format!(
                            "LLP {} is also {other}; a number names one document",
                            doc.number
                        ),
                    ));
                } else {
                    record
                        .by_number
                        .insert(doc.number.clone(), record.documents.len());
                    record.documents.push(doc);
                }
            }
            record.problems.extend(problems);
        }
        record.check_supersession(files);
        record
    }

    pub fn get(&self, number: &str) -> Option<&Document> {
        self.by_number.get(number).map(|&i| &self.documents[i])
    }

    /// Each supersession names a document that states the converse.
    fn check_supersession(&mut self, files: &[(String, String)]) {
        let text = |file: &str| {
            files
                .iter()
                .find(|(f, _)| f == file)
                .map(|(_, t)| t.as_str())
                .unwrap_or("")
        };
        let mut found = Vec::new();
        for doc in &self.documents {
            let pairs = doc
                .supersedes
                .iter()
                .map(|n| (n, "Supersedes", "Superseded by"))
                .chain(
                    doc.superseded_by
                        .iter()
                        .map(|n| (n, "Superseded by", "Supersedes")),
                );
            for (number, label, converse) in pairs {
                let message = match self.get(number) {
                    None => format!("`**{label}:**` names LLP {number}, which has no document"),
                    Some(other) => {
                        let back = if label == "Supersedes" {
                            &other.superseded_by
                        } else {
                            &other.supersedes
                        };
                        if back.contains(&doc.number) {
                            continue;
                        }
                        format!(
                            "`**{label}:**` names LLP {number}, whose header has no \
                             `**{converse}:** LLP {}`",
                            doc.number
                        )
                    }
                };
                let doc_text = text(&doc.file);
                let line = header_line_of(doc_text, label);
                found.push(problem(&doc.file, doc_text, line, message));
            }
        }
        self.problems.extend(found);
    }
}

fn header_line_of(text: &str, label: &str) -> usize {
    text.lines()
        .position(|l| {
            l.strip_prefix("**")
                .and_then(|r| r.strip_prefix(label))
                .is_some_and(|r| r.starts_with(":**"))
        })
        .map_or(1, |i| i + 1)
}

/// A problem at a whole line (counted from 1) of `text`.
fn problem(file: &str, text: &str, line: usize, message: String) -> Problem {
    let start: usize = text
        .split_inclusive('\n')
        .take(line - 1)
        .map(str::len)
        .sum();
    let start = start.min(text.len());
    let end = text[start..].find('\n').map_or(text.len(), |n| start + n);
    Problem {
        range: Range::in_text(file, text, start, end),
        message,
    }
}

/// `NNNN` then any number of `.NNN`.
pub fn is_number(s: &str) -> bool {
    let mut parts = s.split('.');
    let first = parts.next().unwrap_or("");
    let digits = |p: &str, n: usize| p.len() == n && p.bytes().all(|b| b.is_ascii_digit());
    digits(first, 4) && parts.all(|p| digits(p, 3))
}

fn is_slug(s: &str) -> bool {
    !s.is_empty()
        && s.split('-').all(|w| {
            !w.is_empty()
                && w.bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        })
}

fn parse_document<'a>(
    file: &str,
    text: &'a str,
    lines: &mut Vec<&'a str>,
    problems: &mut Vec<Problem>,
) -> Option<Document> {
    let name = file.rsplit('/').next().unwrap_or(file);
    let at = |problems: &mut Vec<Problem>, line: usize, message: String| {
        problems.push(problem(file, text, line, message));
    };
    let parsed_name = name.split_once('-').and_then(|(number, rest)| {
        let (slug, ty) = rest.strip_suffix(".md")?.rsplit_once('.')?;
        (is_number(number) && is_slug(slug) && TYPES.contains(&ty)).then_some(number)
    });
    let Some(number) = parsed_name else {
        at(
            problems,
            1,
            format!(
                "`{name}` is not `NNNN[.NNN]-slug.type.md` with a type of {}",
                TYPES.join(", ")
            ),
        );
        return None;
    };
    lines.clear();
    lines.extend(text.lines());
    let title = lines
        .first()
        .and_then(|l| l.strip_prefix("# LLP "))
        .and_then(|l| l.split_once(": "))
        .filter(|(n, _)| *n == number)
        .map(|(_, t)| t.trim().to_string());
    let Some(title) = title else {
        at(
            problems,
            1,
            format!("the first line must be `# LLP {number}: <title>`"),
        );
        return None;
    };
    let mut doc = Document {
        number: number.to_string(),
        file: file.to_string(),
        title,
        stated: String::new(),
        stub: false,
        governs: Vec::new(),
        supersedes: Vec::new(),
        superseded_by: Vec::new(),
        properties: Vec::new(),
    };
    let mut seen = [false; LABELS.len()];
    let mut i = 1;
    while i < lines.len() && !lines[i].starts_with("## ") {
        let line = lines[i];
        i += 1;
        let Some(rest) = line.strip_prefix("**") else {
            continue;
        };
        let Some((label, value)) = rest.split_once(":**") else {
            at(
                problems,
                i,
                format!(
                    "`{}` is not a header line `**Label:** value`: the colon closes the label, \
                     inside the bold",
                    line.trim_end()
                ),
            );
            continue;
        };
        let Some(label_idx) = LABELS.iter().position(|&l| l == label) else {
            at(
                problems,
                i,
                format!(
                    "`**{label}:**` is not a header label; the labels are {}",
                    LABELS.join(", ")
                ),
            );
            continue;
        };
        if std::mem::replace(&mut seen[label_idx], true) {
            at(problems, i, format!("`**{label}:**` appears twice"));
            continue;
        }
        let value = value.trim();
        match label {
            "Status" => {
                doc.stated = value.to_string();
                doc.stub = value.starts_with("Stub");
            }
            "Governs" => doc.governs = parse_governs(value, i, &mut |m| at(problems, i, m)),
            "Supersedes" => {
                doc.supersedes = parse_numbers(value, label, &mut |m| at(problems, i, m))
            }
            "Superseded by" => {
                doc.superseded_by = parse_numbers(value, label, &mut |m| at(problems, i, m))
            }
            _ => {}
        }
    }
    for (&need, present) in LABELS.iter().zip(seen) {
        if matches!(need, "Type" | "Status") && !present {
            at(problems, 2, format!("the header has no `**{need}:**` line"));
        }
    }
    if lines
        .get(i)
        .is_some_and(|l| l.trim_end() == "## Properties")
    {
        doc.properties =
            parse_properties(lines, i + 1, number, &mut |line, m| at(problems, line, m));
    }
    for (j, line) in lines.iter().enumerate().skip(i + 1) {
        if line.trim_end() == "## Properties" {
            at(
                problems,
                j + 1,
                "`## Properties` must be the first section, directly after the header".into(),
            );
        }
    }
    if doc.stub && !doc.properties.is_empty() {
        at(
            problems,
            i + 1,
            "a stub states no properties: its public text is pending".into(),
        );
    }
    Some(doc)
}

/// Splits `value` on commas into items, each wrapped in backticks.
fn backticked<'a>(value: &'a str, report: &mut dyn FnMut(String)) -> Vec<&'a str> {
    let mut out = Vec::new();
    for item in value.split(',').map(str::trim) {
        match item.strip_prefix('`').and_then(|s| s.strip_suffix('`')) {
            Some(inner) if !inner.is_empty() && !inner.contains('`') => out.push(inner),
            _ => report(format!("`{item}` is not one backticked item")),
        }
    }
    out
}

fn parse_governs(value: &str, line: usize, report: &mut dyn FnMut(String)) -> Vec<Pattern> {
    let mut out = Vec::new();
    for text in backticked(value, report) {
        let body = text.strip_suffix('/').unwrap_or(text);
        let bad = text.starts_with('/')
            || text.contains(['\\', '*', '?', '[', ' '])
            || body
                .split('/')
                .any(|s| s.is_empty() || s == "." || s == "..");
        if bad {
            report(format!(
                "`{text}` is not a path from the repository's root: a file, or a directory \
                 ending in `/`, with no glob, `.` or `..`"
            ));
            continue;
        }
        if out.iter().any(|p: &Pattern| p.text == text) {
            report(format!("`{text}` is listed twice"));
            continue;
        }
        out.push(Pattern {
            text: text.to_string(),
            line,
        });
    }
    out
}

fn parse_numbers(value: &str, label: &str, report: &mut dyn FnMut(String)) -> Vec<String> {
    let mut out = Vec::new();
    for item in value.split(',').map(str::trim) {
        match item.strip_prefix("LLP ").filter(|n| is_number(n)) {
            Some(n) => out.push(n.to_string()),
            None => report(format!(
                "`**{label}:**` takes `LLP <number>` items; `{item}` is not one"
            )),
        }
    }
    out
}

/// Up to 4 cells of a table row `| a | b |`, with the total cell count.
fn cells(line: &str) -> Option<([&str; 4], usize)> {
    let inner = line.trim().strip_prefix('|')?.strip_suffix('|')?;
    let (mut out, mut n) = ([""; 4], 0usize);
    for part in inner.split('|') {
        if n < 4 {
            out[n] = part.trim();
        }
        n += 1;
    }
    Some((out, n))
}

fn parse_properties(
    lines: &[&str],
    mut i: usize,
    number: &str,
    report: &mut dyn FnMut(usize, String),
) -> Vec<Property> {
    while i < lines.len() && lines[i].trim().is_empty() {
        i += 1;
    }
    if lines.get(i).and_then(|l| cells(l)) != Some((["Id", "Statement", "Check", "Status"], 4)) {
        report(
            i + 1,
            "the table's header must be `| Id | Statement | Check | Status |`".into(),
        );
        return Vec::new();
    }
    if !lines
        .get(i + 1)
        .and_then(|l| cells(l))
        .is_some_and(|(c, n)| {
            n == 4
                && c.iter()
                    .all(|s| !s.is_empty() && s.bytes().all(|b| b == b'-' || b == b':'))
        })
    {
        report(
            i + 2,
            "the header must be followed by `|---|---|---|---|`".into(),
        );
        return Vec::new();
    }
    let mut out: Vec<Property> = Vec::new();
    i += 2;
    while i < lines.len() && lines[i].trim_start().starts_with('|') {
        let line = i + 1;
        let (row, cell_count) = cells(lines[i]).unwrap_or(([""; 4], 0));
        i += 1;
        if cell_count != 4 {
            report(
                line,
                format!("a row has 4 cells, not {cell_count}; a cell holds no `|`"),
            );
            continue;
        }
        let Some(id) = row[0]
            .strip_prefix('`')
            .and_then(|s| s.strip_suffix('`'))
            .filter(|id| {
                id.split_once('/')
                    .is_some_and(|(n, slug)| n == number && is_slug(slug))
            })
        else {
            report(line, format!("{} is not a backticked id `{number}/<slug>`, its slug in lowercase, digits and `-`", row[0]));
            continue;
        };
        if out.iter().any(|p| p.id == id) {
            report(line, format!("`{id}` is declared twice"));
            continue;
        }
        let status = match row[3] {
            "holds" => Status::Holds,
            "fails" => Status::Fails,
            "unmeasured" => Status::Unmeasured,
            other => {
                report(
                    line,
                    format!("`{id}`: status `{other}` is not holds, fails or unmeasured"),
                );
                continue;
            }
        };
        let check = match row[2] {
            "—" if status == Status::Unmeasured => None,
            "—" => {
                report(
                    line,
                    format!("`{id}` has status {} but names no check", status.word()),
                );
                continue;
            }
            cell => match cell.strip_prefix('`').and_then(|s| s.strip_suffix('`')) {
                Some(cmd) if !cmd.trim().is_empty() && !cmd.contains('`') => Some(cmd.to_string()),
                _ => {
                    report(
                        line,
                        format!("`{id}`: the check must be one backticked command, or `—`"),
                    );
                    continue;
                }
            },
        };
        if row[1].is_empty() {
            report(line, format!("`{id}` has no statement"));
            continue;
        }
        out.push(Property {
            id: id.into(),
            statement: row[1].into(),
            check,
            status,
            line,
        });
    }
    while i < lines.len() && !lines[i].starts_with("## ") {
        if !lines[i].trim().is_empty() {
            report(i + 1, "the Properties section holds only its table".into());
            break;
        }
        i += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEAD: &str = "# LLP 1177: A plan\n\n**Type:** RFC\n**Status:** Draft\n";

    fn one(name: &str, text: &str) -> Record {
        Record::parse(&[(format!("llp/{name}"), text.to_string())])
    }

    fn messages(r: &Record) -> Vec<String> {
        r.problems
            .iter()
            .map(|p| format!("{}: {}", p.range.line, p.message))
            .collect()
    }

    #[test]
    fn a_header_with_governs_and_properties_parses() {
        let text = format!(
            "{HEAD}**Governs:** `cli/`, `Cargo.toml`\n\n## Properties\n\n\
             | Id | Statement | Check | Status |\n|---|---|---|---|\n\
             | `1177/one` | It holds (E1). | `cargo test -p exact-cli one` | holds |\n\
             | `1177/two` | Not yet read. | — | unmeasured |\n\n## Summary\n\nText.\n"
        );
        let r = one("1177-a-plan.rfc.md", &text);
        assert_eq!(messages(&r), Vec::<String>::new());
        let d = r.get("1177").unwrap();
        assert_eq!(d.title, "A plan");
        let pats: Vec<_> = d.governs.iter().map(|p| p.text.as_str()).collect();
        assert_eq!(pats, ["cli/", "Cargo.toml"]);
        assert_eq!(d.properties.len(), 2);
        assert_eq!(
            d.properties[0].check.as_deref(),
            Some("cargo test -p exact-cli one")
        );
        assert_eq!(d.properties[1].check, None);
        assert_eq!(d.properties[0].line, 11);
    }

    #[test]
    fn each_malformed_part_is_refused_at_its_line() {
        let text = format!(
            "{HEAD}**Governs:** `../x`, kernel/\n**Govern:** `x/`\n\n## Properties\n\n\
             | Id | Statement | Check | Status |\n|---|---|---|---|\n\
             | `1177/a` | S. | `cargo test` | holds |\n\
             | `1177/a` | S. | `cargo test` | holds |\n\
             | `1001/b` | S. | `cargo test` | holds |\n\
             | `1177/c` | S. | — | holds |\n\
             | `1177/d` | S. | `x` | maybe |\n"
        );
        let r = one("1177-a-plan.rfc.md", &text);
        let got = messages(&r);
        assert_eq!(got.len(), 7, "{got:#?}");
        assert!(
            got[0].starts_with("5: `kernel/` is not one backticked"),
            "{got:#?}"
        );
        assert!(got[1].starts_with("5: `../x`"), "{got:#?}");
        assert!(got[2].starts_with("6: `**Govern:**`"), "{got:#?}");
        assert!(
            got[3].starts_with("13: `1177/a` is declared twice"),
            "{got:#?}"
        );
        assert!(got[4].starts_with("14: `1001/b`"), "{got:#?}");
        assert!(
            got[5].starts_with("15: `1177/c` has status holds but names no check"),
            "{got:#?}"
        );
        assert!(got[6].starts_with("16: `1177/d`: status"), "{got:#?}");
    }

    #[test]
    fn a_bold_line_with_a_misplaced_delimiter_is_refused() {
        let text = format!("{HEAD}**Governs**: `kernel/`\n**Scope** whole\n**Source:**`x`\n");
        let r = one("1177-a-plan.rfc.md", &text);
        let got = messages(&r);
        assert_eq!(got.len(), 2, "{got:#?}");
        assert!(
            got[0].starts_with("5: `**Governs**: `kernel/`` is not"),
            "{got:#?}"
        );
        assert!(
            got[1].starts_with("6: `**Scope** whole` is not"),
            "{got:#?}"
        );
        assert!(r.get("1177").unwrap().governs.is_empty());
    }

    #[test]
    fn supersession_names_a_document_that_states_the_converse() {
        let a =
            "# LLP 1001: Old\n\n**Type:** Spec\n**Status:** Draft\n**Superseded by:** LLP 1177\n";
        let b = format!("{HEAD}**Supersedes:** LLP 1001, LLP 1005\n");
        let r = Record::parse(&[
            ("llp/1001-old.spec.md".into(), a.into()),
            ("llp/1177-a-plan.rfc.md".into(), b),
        ]);
        let got = messages(&r);
        assert_eq!(
            got,
            ["5: `**Supersedes:**` names LLP 1005, which has no document"]
        );
        let lone = Record::parse(&[("llp/1001-old.spec.md".into(), a.into())]);
        assert_eq!(messages(&lone).len(), 1);
    }

    #[test]
    fn names_titles_stubs_and_placement_are_checked() {
        let r = one("1177-A.rfc.md", HEAD);
        assert!(messages(&r)[0].contains("is not `NNNN[.NNN]-slug.type.md`"));
        let r = one("1005-a-plan.rfc.md", HEAD);
        assert!(messages(&r)[0].contains("`# LLP 1005: <title>`"));
        let stub = "# LLP 1177: A plan\n\n**Type:** RFC\n**Status:** Stub; public text pending\n\n\
                    ## Properties\n\n| Id | Statement | Check | Status |\n|---|---|---|---|\n\
                    | `1177/a` | S. | — | unmeasured |\n";
        let r = one("1177-a-plan.rfc.md", stub);
        assert_eq!(
            messages(&r),
            ["6: a stub states no properties: its public text is pending"]
        );
        assert!(r.get("1177").unwrap().stub);
        let late = format!("{HEAD}\n## Summary\n\n## Properties\n");
        assert_eq!(
            messages(&one("1177-a-plan.rfc.md", &late)),
            ["8: `## Properties` must be the first section, directly after the header"]
        );
    }

    #[test]
    fn patterns_contain_and_lie_within_paths() {
        let dir = Pattern {
            text: "vendor/taffy/".into(),
            line: 1,
        };
        assert!(dir.contains("vendor/taffy") && dir.contains("vendor/taffy/src/lib.rs"));
        assert!(!dir.contains("vendor/taffyx") && !dir.contains("vendor"));
        assert!(dir.within("vendor") && dir.within("") && !dir.within("vendor/taffy"));
        let file = Pattern {
            text: "Cargo.toml".into(),
            line: 1,
        };
        assert!(file.contains("Cargo.toml") && !file.contains("Cargo.toml/x"));
        assert!(file.within("") && !file.within("Cargo.toml"));
    }
}
