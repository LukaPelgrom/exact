use exact_diag::catalog::{Entry, FixtureFile, ENTRIES};
use exact_diag::{ids, Applicability, Fix};
use exact_op::{Outcome, Request};
use serde_json::{json, Value};

use crate::parse::{nearest, refusal, suggest};

fn files(files: &[FixtureFile]) -> Value {
    files
        .iter()
        .map(|f| json!({ "path": f.path, "text": String::from_utf8_lossy(f.bytes) }))
        .collect()
}

fn summary(entry: &Entry) -> Value {
    json!({
        "id": entry.id.name,
        "layer": entry.layer,
        "class": entry.id.class,
        "severity": entry.id.severity,
        "title": entry.id.title,
    })
}

/// The reference for an id this table does not hold: a compiler id, which a
/// check finding shows in brackets, or a static web build id.
fn elsewhere(name: &str) -> Option<&'static str> {
    if name.starts_with("web.") {
        return Some("the static web build's `web.*` ids are in web/REFERENCE.md#refusals");
    }
    let word = |w: &str| {
        !w.is_empty()
            && w.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
    };
    let compiler = name.contains('-') && name.split('-').all(word);
    compiler.then_some(
        "compiler ids, such as `[type-unknown-name]` in a check finding, are in contract/reference/DIAGNOSTICS.md",
    )
}

pub fn run(request: &Request) -> Outcome {
    let Some(name) = request.target.as_deref() else {
        let width = ENTRIES.iter().map(|e| e.id.name.len()).max().unwrap_or(0);
        let mut text = String::new();
        for e in ENTRIES {
            let class = serde_json::to_value(e.id.class).expect("JSON");
            text.push_str(&format!(
                "{:<width$}  {:<11}  {}\n",
                e.id.name,
                class.as_str().unwrap_or(""),
                e.id.title
            ));
        }
        let entries: Vec<Value> = ENTRIES.iter().map(summary).collect();
        return Outcome::new(json!({ "entries": entries }), text);
    };
    let Some(entry) = exact_diag::catalog::find(name) else {
        let (line, at) = super::target_at(request);
        let d = refusal(
            ids::EXPLAIN_UNKNOWN_ID,
            format!("no diagnostic has the id `{name}`"),
            line.token(at),
        )
        .expected(match elsewhere(name) {
            Some(reference) => format!("an id from the diagnostic table; {reference}"),
            None => "an id from the diagnostic table".into(),
        })
        .actual(format!("`{name}`"));
        let guess = nearest(name, ENTRIES.iter().map(|e| e.id.name));
        let d = suggest(d, &line, at, guess);
        let list = Fix::command(
            "List the ids",
            Applicability::MachineApplicable,
            ["exact", "explain"],
        );
        return Outcome::refused(vec![d.fix(list)]);
    };
    let mut detail = summary(entry);
    let record: Value =
        serde_json::from_str(entry.record).expect("the table's test holds each record JSON");
    detail["rule"] = json!(entry.rule);
    detail["failing"] = files(entry.input);
    detail["record"] = record;
    detail["repaired"] = if entry.repaired.is_empty() {
        Value::Null
    } else {
        files(entry.repaired)
    };
    Outcome::new(json!({ "entries": [detail] }), entry.explain())
}
