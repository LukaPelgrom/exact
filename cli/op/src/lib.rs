//! What an operation of `exact` takes and returns (LLP 1172.025 A4).
//!
//! A handler is a [`Handler`]: it takes the parsed [`Request`] and returns an
//! [`Outcome`]. The CLI wraps the outcome in the one [`Envelope`] every command
//! returns, whose verdict and exit code follow from the findings, so the two
//! always agree with the words (LLP 1172.010 E6). A handler in another crate
//! depends on this crate and `exact-diag`, never on the CLI.

use std::collections::BTreeMap;
use std::path::PathBuf;

use exact_diag::{Action, Applicability, Class, Diagnostic, Severity};
use serde::Serialize;
use serde_json::Value;

/// The version of the envelope's shape. A change to a field changes it.
pub const ENVELOPE_VERSION: u32 = 1;

pub type Handler = fn(&Request) -> Outcome;

/// A named argument's value, of the type its row declares.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Arg {
    String(String),
    /// As given; the parser has checked it names a file under `cwd`.
    Path(PathBuf),
    Integer(i64),
}

/// A command line, parsed and checked against its row of the operation table.
/// Every host, target, flag and argument in it is one the row declares.
#[derive(Clone, Debug)]
pub struct Request {
    pub verb: &'static str,
    pub host: Option<&'static str>,
    pub target: Option<String>,
    /// Every flag the verb takes, global ones included, and whether it is set.
    pub flags: BTreeMap<&'static str, bool>,
    /// Every named argument the verb takes, and its value when given.
    pub args: BTreeMap<&'static str, Option<Arg>>,
    /// The command line for receipts, with private argument values redacted.
    pub argv: Vec<String>,
    /// The directory relative paths in the request are read from.
    pub cwd: PathBuf,
}

pub fn private_argument(name: &str) -> bool {
    matches!(name, "sign-identity" | "provisioning-profile" | "device")
}

impl Request {
    /// Whether a flag the verb declares is set. Asking for a flag the verb
    /// does not declare is a defect in the handler, and panics.
    pub fn flag(&self, name: &str) -> bool {
        match self.flags.get(name) {
            Some(&set) => set,
            None => panic!(
                "`{}` asked for flag `--{name}`, which its row does not declare",
                self.verb
            ),
        }
    }

    /// A named argument's value. Asking for one the row does not declare panics.
    pub fn arg(&self, name: &str) -> Option<&Arg> {
        match self.args.get(name) {
            Some(value) => value.as_ref(),
            None => panic!(
                "`{}` asked for argument `--{name}`, which its row does not declare",
                self.verb
            ),
        }
    }

    pub fn string(&self, name: &str) -> Option<&str> {
        match self.arg(name)? {
            Arg::String(s) => Some(s),
            other => panic!("`--{name}` is declared {other:?}, not a string"),
        }
    }

    /// A path argument, read from `cwd`.
    pub fn path(&self, name: &str) -> Option<PathBuf> {
        match self.arg(name)? {
            Arg::Path(p) => Some(self.cwd.join(p)),
            other => panic!("`--{name}` is declared {other:?}, not a path"),
        }
    }

    pub fn integer(&self, name: &str) -> Option<i64> {
        match self.arg(name)? {
            Arg::Integer(i) => Some(*i),
            other => panic!("`--{name}` is declared {other:?}, not an integer"),
        }
    }

    /// The request as its operation's input schema describes it.
    pub fn input(&self) -> Value {
        let value = |name: &str, a: &Option<Arg>| match a {
            _ if private_argument(name) => Value::Null,
            None => Value::Null,
            Some(Arg::String(s)) => Value::from(s.as_str()),
            Some(Arg::Path(p)) => Value::from(p.to_string_lossy().into_owned()),
            Some(Arg::Integer(i)) => Value::from(*i),
        };
        let args: serde_json::Map<String, Value> = (self.args.iter())
            .map(|(k, v)| (k.to_string(), value(k, v)))
            .collect();
        serde_json::json!({ "host": self.host, "target": self.target, "flags": self.flags, "args": args })
    }
}

/// A command to run next, why, and how safely it may be run unread.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Next {
    pub argv: Vec<String>,
    pub why: String,
    pub applicability: Applicability,
}

/// A file a command wrote.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Artifact {
    pub path: String,
    pub revision: String,
    pub bytes: u64,
}

/// What a handler returns: its result as data and as text, and the rest of
/// the envelope's content.
#[derive(Clone, Debug, Default)]
pub struct Outcome {
    /// The operation's result, as its row's output schema describes;
    /// `null` when the operation was refused before it ran.
    pub result: Value,
    /// The same result for a terminal.
    pub text: String,
    pub findings: Vec<Diagnostic>,
    pub next: Vec<Next>,
    pub artifacts: Vec<Artifact>,
}

impl Outcome {
    pub fn new(result: Value, text: impl Into<String>) -> Outcome {
        Outcome {
            result,
            text: text.into(),
            ..Outcome::default()
        }
    }

    /// Refused with these records; there is no result.
    pub fn refused(findings: Vec<Diagnostic>) -> Outcome {
        Outcome {
            result: Value::Null,
            findings,
            ..Outcome::default()
        }
    }
}

/// What the command's findings say about it, worst first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Verdict {
    Pass,
    Findings,
    Usage,
    Environment,
    Internal,
}

impl Verdict {
    /// The worst class among the findings and their consequences, at every
    /// depth. A warning counts only under `strict`; an uncounted warning is
    /// still reported.
    pub fn of(findings: &[Diagnostic], strict: bool) -> Verdict {
        let mut verdict = Verdict::Pass;
        for d in findings.iter().flat_map(every) {
            let this = match d.class {
                Class::Finding if d.severity == Severity::Warning && !strict => Verdict::Pass,
                Class::Finding => Verdict::Findings,
                Class::Usage => Verdict::Usage,
                Class::Environment => Verdict::Environment,
                Class::Internal => Verdict::Internal,
            };
            if this.rank() > verdict.rank() {
                verdict = this;
            }
        }
        verdict
    }

    fn rank(self) -> u8 {
        self.exit_code() as u8
    }

    /// 0 pass, 1 findings, 2 usage, 3 environment, 4 internal error.
    pub fn exit_code(self) -> i32 {
        match self {
            Verdict::Pass => 0,
            Verdict::Findings => 1,
            Verdict::Usage => 2,
            Verdict::Environment => 3,
            Verdict::Internal => 4,
        }
    }

    pub fn word(self) -> &'static str {
        match self {
            Verdict::Pass => "pass",
            Verdict::Findings => "findings",
            Verdict::Usage => "usage",
            Verdict::Environment => "environment",
            Verdict::Internal => "internal",
        }
    }
}

/// A record and each of its consequences, at every depth, depth first.
pub fn every(d: &Diagnostic) -> Box<dyn Iterator<Item = &Diagnostic> + '_> {
    Box::new(std::iter::once(d).chain(d.consequences.iter().flat_map(every)))
}

/// What ran, for whom, and how long it took.
#[derive(Clone, Debug, Serialize)]
pub struct Receipt {
    pub tool: String,
    pub version: String,
    pub argv: Vec<String>,
    /// The request as the operation's input schema describes it; `null` when
    /// the command line did not parse.
    pub input: Value,
    pub elapsed_ms: u64,
}

/// The one result every command returns.
#[derive(Clone, Debug, Serialize)]
pub struct Envelope {
    pub envelope: u32,
    /// `null` when the command named no verb the table holds.
    pub verb: Option<String>,
    pub verdict: Verdict,
    pub exit_code: i32,
    pub result: Value,
    pub findings: Vec<Diagnostic>,
    pub next: Vec<Next>,
    pub artifacts: Vec<Artifact>,
    pub receipt: Receipt,
    /// The result for a terminal; the JSON form carries it as `result`.
    #[serde(skip)]
    pub text: String,
}

impl Envelope {
    /// Wraps an outcome. The verdict follows from the findings; the next
    /// commands are the handler's, then the command fixes of each finding and
    /// consequence, machine-applicable first, each once.
    pub fn new(verb: Option<&str>, outcome: Outcome, receipt: Receipt, strict: bool) -> Envelope {
        let verdict = Verdict::of(&outcome.findings, strict);
        let mut next = outcome.next;
        for level in [
            Applicability::MachineApplicable,
            Applicability::PossiblyWrong,
            Applicability::None,
        ] {
            for fix in outcome
                .findings
                .iter()
                .flat_map(every)
                .flat_map(|d| &d.fixes)
            {
                if let (Action::Command { argv }, true) = (&fix.action, fix.applicability == level)
                {
                    if !next.iter().any(|n| &n.argv == argv) {
                        next.push(Next {
                            argv: argv.clone(),
                            why: fix.title.clone(),
                            applicability: level,
                        });
                    }
                }
            }
        }
        Envelope {
            envelope: ENVELOPE_VERSION,
            verb: verb.map(str::to_string),
            verdict,
            exit_code: verdict.exit_code(),
            result: outcome.result,
            findings: outcome.findings,
            next,
            artifacts: outcome.artifacts,
            receipt,
            text: outcome.text,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use exact_diag::{ids, Fix};

    fn finding(severity: Severity) -> Diagnostic {
        let mut d = Diagnostic::new(ids::CLI_UNKNOWN_VERB, "x");
        d.class = Class::Finding;
        d.severity = severity;
        d
    }

    #[test]
    fn a_warning_counts_only_under_strict() {
        let warn = [finding(Severity::Warning)];
        assert_eq!(Verdict::of(&warn, false), Verdict::Pass);
        assert_eq!(Verdict::of(&warn, true), Verdict::Findings);
        assert_eq!(
            Verdict::of(&[finding(Severity::Error)], false),
            Verdict::Findings
        );
    }

    #[test]
    fn a_warning_with_an_error_consequence_counts_without_strict() {
        let root = finding(Severity::Warning).consequence(finding(Severity::Error).fix(
            Fix::command("go", Applicability::PossiblyWrong, ["exact", "help"]),
        ));
        assert_eq!(
            Verdict::of(std::slice::from_ref(&root), false),
            Verdict::Findings
        );
        let receipt = Receipt {
            tool: "exact".into(),
            version: "0".into(),
            argv: vec![],
            input: Value::Null,
            elapsed_ms: 0,
        };
        let e = Envelope::new(None, Outcome::refused(vec![root]), receipt, false);
        assert_eq!((e.verdict, e.exit_code), (Verdict::Findings, 1));
        assert_eq!(e.next[0].argv, ["exact", "help"]);
    }

    #[test]
    fn the_worst_class_decides() {
        let both = [
            Diagnostic::new(ids::CLI_OUTPUT_FAILED, "x"),
            Diagnostic::new(ids::CLI_UNKNOWN_FLAG, "y"),
        ];
        assert_eq!(Verdict::of(&both, false), Verdict::Environment);
        assert_eq!(Verdict::of(&[], true), Verdict::Pass);
    }

    #[test]
    fn next_commands_put_machine_applicable_fixes_first_once() {
        let d = Diagnostic::new(ids::CLI_UNKNOWN_VERB, "x")
            .fix(Fix::command(
                "guess",
                Applicability::PossiblyWrong,
                ["exact", "version"],
            ))
            .fix(Fix::command(
                "list",
                Applicability::MachineApplicable,
                ["exact", "help"],
            ));
        let again = d.clone();
        let receipt = Receipt {
            tool: "exact".into(),
            version: "0".into(),
            argv: vec![],
            input: Value::Null,
            elapsed_ms: 0,
        };
        let e = Envelope::new(None, Outcome::refused(vec![d, again]), receipt, false);
        let argv: Vec<_> = e.next.iter().map(|n| n.argv.join(" ")).collect();
        assert_eq!(argv, ["exact help", "exact version"]);
        assert_eq!((e.verdict, e.exit_code), (Verdict::Usage, 2));
    }
}
