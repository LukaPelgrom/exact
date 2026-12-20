//! A record's text for a terminal: what a person acts on, which never
//! contradicts the JSON form.

use std::fmt::Write;

use crate::{Action, Class, Diagnostic, Severity};

/// The record and its consequences, indented under it.
pub fn render(d: &Diagnostic) -> String {
    let mut out = String::with_capacity(256);
    render_into(&mut out, d, 0);
    out
}

/// A command's arguments as one line a shell reads back the same way.
pub fn render_argv(argv: &[String]) -> String {
    let mut out = String::with_capacity(argv.iter().map(|a| a.len() + 1).sum());
    push_argv(&mut out, argv);
    out
}

fn push_argv(out: &mut String, argv: &[String]) {
    let ok = |b: u8| b.is_ascii_alphanumeric() || b"-_./:=@%+,".contains(&b);
    for (i, arg) in argv.iter().enumerate() {
        if i > 0 {
            out.push(' ');
        }
        if !arg.is_empty() && arg.bytes().all(ok) {
            out.push_str(arg);
        } else {
            out.push('\'');
            for (j, part) in arg.split('\'').enumerate() {
                if j > 0 {
                    out.push_str("'\\''");
                }
                out.push_str(part);
            }
            out.push('\'');
        }
    }
}

pub(crate) fn class_word(class: Class) -> &'static str {
    match class {
        Class::Finding => "finding",
        Class::Usage => "usage",
        Class::Environment => "environment",
        Class::Internal => "internal",
    }
}

fn render_into(out: &mut String, d: &Diagnostic, depth: usize) {
    let (w, p) = (depth * 2, "");
    let sev = match d.severity {
        Severity::Error => "error",
        Severity::Warning => "warning",
    };
    let (cls, id, msg) = (class_word(d.class), &d.id, &d.message);
    let title = crate::catalog::find(id).map_or("", |e| e.id.title);
    let _ = writeln!(out, "{p:w$}{sev}[{id}] {cls}: {title}\n{p:w$}  {msg}");
    if let Some(r) = &d.range {
        let (f, l, c, s, e) = (&r.file, r.line, r.column, r.start, r.end);
        let _ = writeln!(out, "{p:w$}  at        {f}:{l}:{c} (bytes {s}..{e})");
    }
    if let Some(e) = &d.expected {
        let before = d.message.strip_suffix(e.as_str());
        if !before.is_some_and(|b| b.ends_with(". ")) {
            let _ = writeln!(out, "{p:w$}  expected  {e}");
        }
    }
    for (k, v) in [("actual", &d.actual), ("lost", &d.lost)] {
        if let Some(v) = v {
            let _ = writeln!(out, "{p:w$}  {k:<9} {v}");
        }
    }
    if let Some(h) = &d.host_fact {
        let _ = writeln!(out, "{p:w$}  host      {}: {}", h.host, h.fact);
    }
    for rel in &d.related {
        let (f, l, c, n) = (&rel.range.file, rel.range.line, rel.range.column, &rel.note);
        let _ = writeln!(out, "{p:w$}  related   {f}:{l}:{c}: {n}");
    }
    for fix in &d.fixes {
        let level = fix.applicability.describe();
        match &fix.action {
            Action::Command { argv } => {
                let _ = write!(out, "{p:w$}  fix       {}: ", fix.title);
                push_argv(out, argv);
                let _ = writeln!(out, " [{level}]");
            }
            Action::Edit { files } => {
                let _ = writeln!(out, "{p:w$}  fix       {} [{level}]", fix.title);
                for f in files {
                    let (file, rev) = (&f.file, &f.revision);
                    let _ = writeln!(out, "{p:w$}              edit {file} at {rev}");
                    for r in &f.replacements {
                        let (s, e) = (r.start, r.end);
                        let text = serde_json::to_string(&r.text).expect("a string is JSON");
                        let _ = writeln!(out, "{p:w$}                {s}..{e} -> {text}");
                    }
                }
            }
        }
    }
    let _ = writeln!(out, "{p:w$}  doc       {}", d.doc);
    for c in &d.consequences {
        render_into(out, c, depth + 1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Applicability, Range};

    #[test]
    fn an_expected_value_can_also_end_the_message() {
        let mut item = Diagnostic::new(crate::ids::CHECK_FINDING, "Width must be at least 24");
        item.expected = Some("24".into());
        assert!(render(&item).lines().any(|line| {
            line.trim_start()
                .strip_prefix("expected")
                .is_some_and(|v| v.trim() == "24")
        }));
    }

    #[test]
    fn arguments_with_spaces_or_quotes_are_quoted() {
        let argv = ["exact", "fix", "a b.json", "it's"].map(String::from);
        assert_eq!(render_argv(&argv), "exact fix 'a b.json' 'it'\\''s'");
    }

    #[test]
    fn a_range_inside_a_character_is_clamped_to_its_start() {
        let r = Range::in_text("f", "[\"é", 3, 9);
        assert_eq!((r.start, r.end, r.line, r.column), (2, 4, 1, 3));
    }

    #[test]
    fn an_edit_shows_its_revision_and_each_replacement() {
        let fix = crate::Fix::edit(
            "Rename it",
            Applicability::MachineApplicable,
            vec![crate::FileEdit {
                file: "src/a.ts".into(),
                revision: "sha256:abc".into(),
                replacements: vec![crate::Replacement {
                    start: 4,
                    end: 5,
                    text: "x\n".into(),
                }],
            }],
        );
        let d = Diagnostic::new(crate::ids::FIX_EDIT_INVALID, "m").fix(fix);
        let text = render(&d);
        for want in [
            "error[fix.edit-invalid] finding: An edit does not fit its file",
            "src/a.ts",
            "sha256:abc",
            "4..5",
            "\"x\\n\"",
        ] {
            assert!(text.contains(want), "{want} is not in\n{text}");
        }
    }
}
