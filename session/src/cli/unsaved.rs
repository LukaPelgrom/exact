//! What a session could not save as it ended, as findings.

use crate::api;
use exact_diag::{ids, Applicability, Diagnostic, Fix};

/// The edits the app took that its origin collection did not save as the session ended,
/// one finding for each way: refused by the writer (during the end, or before it and still
/// shown), answered by a writer that could not confirm them, and not answered within the
/// end's wait. Then, as warnings, since nothing the person did is lost: the served replies
/// not known stored, and the store's refusal of its close.
pub(crate) fn not_saved(left: &api::Ended) -> Vec<Diagnostic> {
    let mut findings = edits_not_saved(left);
    let warning = |message: String, lost: &str| {
        let mut finding = Diagnostic::new(ids::SESSION_REFUSED, message).lost(lost);
        finding.severity = exact_diag::Severity::Warning;
        finding
    };
    if left.unstored_replies > 0 {
        let n = left.unstored_replies;
        let (replies, was) = if n == 1 {
            ("reply", "was")
        } else {
            ("replies", "were")
        };
        findings.push(warning(
            format!("{n} {replies} of the collection's source {was} not known stored when the session ended"),
            "A reply is not an edit the app took: the next launch shows what the store holds and asks the source again.",
        ));
    }
    if let Some(why) = &left.store_close {
        findings.push(warning(
            format!("the collection's store refused its close: {why}"),
            "What the writer answered as saved stays saved; the next launch recovers the store.",
        ));
    }
    findings
}

/// The edits the app took that its origin collection did not save, one finding a way.
fn edits_not_saved(left: &api::Ended) -> Vec<Diagnostic> {
    let unanswered = left.unsaved - left.refused - left.unconfirmed;
    let within = match left.within_ms % 1000 {
        0 => format!("{} s", left.within_ms / 1000),
        _ => format!("{} ms", left.within_ms),
    };
    let ways = [
        (
            left.refused,
            ("was", "were"),
            "refused by the collection's writer".to_string(),
            "The app's data holds none of them.",
        ),
        (
            left.unconfirmed,
            ("", ""),
            "may or may not be saved: the writer could not confirm".into(),
            "Open the app again to see which its data holds.",
        ),
        (
            unanswered,
            ("", ""),
            format!("had no answer from the collection's writer within {within}"),
            "The app's data holds none of them, unless the writer finished one as it stopped.",
        ),
    ];
    let finding = |(count, verb, what, lost): (usize, (&str, &str), String, &str)| {
        let (edits, verb) = if count == 1 {
            ("edit", verb.0)
        } else {
            ("edits", verb.1)
        };
        let verb = if verb.is_empty() {
            String::new()
        } else {
            format!("{verb} ")
        };
        let message = format!("{count} {edits} the app took {verb}{what}");
        let title = format!("Read the rule for {}", ids::SESSION_REFUSED.name);
        let explain = ["exact", "explain", ids::SESSION_REFUSED.name];
        let fix = Fix::command(title, Applicability::None, explain);
        Diagnostic::new(ids::SESSION_REFUSED, message)
            .lost(lost)
            .fix(fix)
    };
    ways.into_iter().filter(|w| w.0 > 0).map(finding).collect()
}
