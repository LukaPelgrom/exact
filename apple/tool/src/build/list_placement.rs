//! The UIKit consumer of windowed lists' placement requests (LLP 1172.002.001),
//! linked only into a product with a windowed list (P9).
use super::*;

/// Concrete overloads that outrank the no-op stubs in the applier and the reports.
pub(super) const HOOKS: &str = "\
@MainActor @inline(__always) func enableListPlacement(_ session: UnsafeMutableRawPointer) { let scale = UITraitCollection.current.displayScale; exact_session_place_lists(session, scale > 0 ? 1 / Double(scale) : 0) }
@MainActor @inline(__always) func noteListPlacementsHook(_ view: SessionView, _ revision: Revision) { view.noteListPlacements(revision.presented) }
@MainActor @inline(__always) func listSizeHook(_ view: SessionView, _ scroll: UIScrollView, _ id: UInt32, _ size: CGSize) -> CGSize { view.listSize(scroll, id, size) }
@MainActor @inline(__always) func stageListPlacementsHook(_ view: SessionView) { view.applyListPlacements(staging: true) }
@MainActor @inline(__always) func applyListPlacementsHook(_ view: SessionView) { view.applyListPlacements() }
@MainActor @inline(__always) func finishListRestHook(_ view: SessionView) { view.applyListPlacements(afterEmptyTake: true) }
@MainActor @inline(__always) func listGestureHook(_ view: SessionView, _ id: UInt32, _ generation: UInt32) -> Bool { view.hasListGesture(id, generation) }
@MainActor @inline(__always) func listCoastHook(_ view: SessionView, _ id: UInt32, _ generation: UInt32, _ offset: Double, _ lead: Double) -> Bool { view.refillCoastingList(id, generation, offset, lead) { exact_session_list_coast($0, $1, &$2, &$3) } }
@MainActor @inline(__always) func beginListGestureHook(_ view: SessionView, _ scroll: UIScrollView) { view.beginListGesture(scroll) }
@MainActor @inline(__always) func resumeListPlacementsHook(_ view: SessionView, _ scroll: UIScrollView) { view.resumeListPlacements(scroll) }
";

/// A per-app captured session can answer a placement request.
pub(super) fn select(
    plan: &exact_plan::Plan,
    captured: bool,
    resident: bool,
    sources: &mut Vec<PathBuf>,
) -> crate::Result<bool> {
    if !captured || resident {
        if let Some((key, message)) = exact_apple_stamp::classify::unlinked_list_placement(plan) {
            return Err(format!("{key}: {message}").into());
        }
        return Ok(false);
    }
    let selected = exact_core_plan::lists::places(plan);
    sources.swift(selected, "list-placement/ListPlacement");
    sources.swift(selected, "list-placement/AppliedPlacement");
    Ok(selected)
}

/// The shared session enables placement. Only the publisher can resolve the
/// revision a gesture or placement answer refers to.
pub(super) fn emit(
    inputs: CapturedInputs,
    companion: bool,
    header: &mut String,
    swift: &mut String,
) {
    let prefix = inputs.prefix();
    let publisher = CapturedInputs::publisher(companion);
    *header += &format!(
        "bool {publisher}placed(void *, uint64_t, uint32_t, const ExactSceneTarget *, uint32_t, uint32_t, uint32_t, double, double, bool);\nvoid {prefix}place_lists(void *, double);\nbool {prefix}list_coast(void *, uint32_t, double *, double *);\n"
    );
    *swift += &format!(
        "let exact_session_placed = {publisher}placed\nlet exact_session_place_lists = {prefix}place_lists\nlet exact_session_list_coast = {prefix}list_coast\n"
    );
    *swift += HOOKS;
}

#[cfg(test)]
#[path = "list_placement_tests.rs"]
mod tests;
