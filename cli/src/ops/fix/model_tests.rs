//! The derived outputs are functions of the items and records alone: checked
//! over generated item lists, each also shuffled.

use super::*;
use exact_diag::Diagnostic;
use exact_op::Verdict;

/// A small deterministic generator, so a failure reproduces.
struct Rng(u64);

impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }

    fn shuffle<T>(&mut self, v: &mut [T]) {
        for i in (1..v.len()).rev() {
            v.swap(i, self.below(i + 1));
        }
    }
}

fn records() -> Vec<Diagnostic> {
    let severities = [
        Severity::Error,
        Severity::Warning,
        Severity::Error,
        Severity::Error,
    ];
    let records = severities.iter().enumerate().map(|(i, &severity)| {
        let mut d = Diagnostic::new(ids::FIX_EDIT_INVALID, format!("record {i}"));
        d.id = format!("r{i}");
        d.severity = severity;
        d
    });
    records.collect()
}

fn outcome(rng: &mut Rng, file: usize) -> Outcome {
    let written = Written {
        revision: format!("sha256:{file}"),
        bytes: file as u64,
    };
    let reason = |id: Id| Reason {
        id,
        detail: format!("detail {file}"),
    };
    match rng.below(5) {
        0 => Outcome::Applied(written),
        1 => Outcome::WouldApply(written),
        2 => Outcome::Skipped(reason(ids::FIX_STALE_REVISION)),
        3 => Outcome::Skipped(reason(ids::FIX_NOT_MACHINE_APPLICABLE)),
        _ => Outcome::Failed(reason(ids::FIX_IO_FAILED)),
    }
}

/// What the verdict must be, as the rule states it: findings when an item
/// was skipped or failed, or an error record is left that no item applied
/// (or would apply) repairs.
fn rule(items: &[Item], records: &[&Diagnostic]) -> Verdict {
    let not_applied = items.iter().any(|i| i.outcome.reason().is_some());
    let left = records.iter().enumerate().any(|(r, d)| {
        d.severity == Severity::Error
            && !items
                .iter()
                .any(|i| i.record == r && i.outcome.reason().is_none())
    });
    if not_applied || left {
        Verdict::Findings
    } else {
        Verdict::Pass
    }
}

/// The rows as a set: (file, outcome, how many items).
fn row_set(items: &[Item]) -> Vec<(PathBuf, Outcome, usize)> {
    let mut set: Vec<_> = rows(items)
        .iter()
        .map(|r| (r.identity.to_path_buf(), r.outcome.clone(), r.items.len()))
        .collect();
    set.sort_by(|a, b| format!("{a:?}").cmp(&format!("{b:?}")));
    set
}

/// The findings as a set, without the spelling of each file's path, which
/// is its first spelling and so depends on order.
fn finding_set(items: &[Item], records: &[&Diagnostic]) -> Vec<String> {
    let mut set: Vec<String> = findings(items, &rows(items), records, &None)
        .iter()
        .map(|d| format!("{} {:?}", d.id, d.actual))
        .collect();
    set.sort();
    set
}

#[test]
fn every_derived_output_is_a_function_of_the_items() {
    let owned = records();
    let records: Vec<&Diagnostic> = owned.iter().collect();
    let fix = Fix::edit("e", Applicability::MachineApplicable, vec![]);
    let edit = FileEdit {
        file: "f".into(),
        revision: "sha256:0".into(),
        replacements: vec![],
    };
    let mut rng = Rng(0x2545_f491_4f6c_dd1d);
    for _ in 0..2000 {
        let n = rng.below(10);
        let mut items: Vec<Item> = (0..n)
            .map(|_| {
                let file = rng.below(3);
                let spelling = ["", "./"][rng.below(2)];
                Item {
                    record: rng.below(records.len()),
                    fix: &fix,
                    edit: &edit,
                    file: File {
                        written: format!("{spelling}f{file}"),
                        identity: PathBuf::from(format!("/f{file}")),
                    },
                    outcome: outcome(&mut rng, file),
                }
            })
            .collect();

        let rows_of = rows(&items);
        let grouped: usize = rows_of.iter().map(|r| r.items.len()).sum();
        assert_eq!(grouped, items.len(), "an item is in one row, once");
        for item in &items {
            let holding = rows_of
                .iter()
                .filter(|r| r.items.iter().any(|i| std::ptr::eq(*i, item)))
                .count();
            assert_eq!(holding, 1);
        }
        for r in &rows_of {
            assert!(r
                .items
                .iter()
                .all(|i| i.file.identity == r.identity && i.outcome == *r.outcome));
        }

        let c = counts(&items);
        assert_eq!(
            c.applied + c.would_apply + c.skipped + c.failed,
            items.len()
        );
        let not_applied: usize = rows_of
            .iter()
            .filter(|r| r.outcome.reason().is_some())
            .map(|r| r.items.len())
            .sum();
        assert_eq!(not_applied, c.skipped + c.failed);

        let found = findings(&items, &rows_of, &records, &None);
        let reported_rows = rows_of
            .iter()
            .filter(|r| r.outcome.reason().is_some())
            .count();
        assert_eq!(
            found.len(),
            reported_rows + without_edits(&items, &records).len(),
            "one finding per row not applied and per error record without edits"
        );
        assert_eq!(Verdict::of(&found, false), rule(&items, &records));
        assert_eq!(Verdict::of(&found, true), rule(&items, &records));
        let applied_rows = rows_of
            .iter()
            .filter(|r| matches!(r.outcome, Outcome::Applied(_)))
            .count();
        assert_eq!(artifacts(&rows_of).len(), applied_rows);

        let before = (c, row_set(&items), finding_set(&items, &records));
        let verdict = rule(&items, &records);
        rng.shuffle(&mut items);
        let after = (
            counts(&items),
            row_set(&items),
            finding_set(&items, &records),
        );
        assert_eq!(
            before, after,
            "shuffled, the same rows, counts and findings"
        );
        assert_eq!(
            Verdict::of(&findings(&items, &rows(&items), &records, &None), false),
            verdict
        );
    }
}

#[test]
fn next_commands_keep_their_order_and_level_each_exact_duplicate_once() {
    let help = |level| Fix::command("help", level, ["exact", "help"]);
    let one = Diagnostic::new(ids::FIX_UNREPAIRED, "a")
        .fix(help(Applicability::None))
        .fix(Fix::command(
            "v",
            Applicability::MachineApplicable,
            ["exact", "version"],
        ));
    let two = Diagnostic::new(ids::FIX_UNREPAIRED, "b")
        .fix(help(Applicability::None))
        .fix(help(Applicability::PossiblyWrong));
    let next = next(&[&one, &two]);
    let got: Vec<(String, Applicability)> = next
        .iter()
        .map(|n| (n.argv.join(" "), n.applicability))
        .collect();
    assert_eq!(
        got,
        [
            ("exact help".to_string(), Applicability::None),
            (
                "exact version".to_string(),
                Applicability::MachineApplicable
            ),
            ("exact help".to_string(), Applicability::PossiblyWrong),
        ]
    );
}
