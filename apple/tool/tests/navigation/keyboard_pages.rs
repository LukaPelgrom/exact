use std::fs;
use std::path::{Path, PathBuf};

/// Changes to the keyboard's resize that the probe must refuse.
const SEEDS: [(&str, &str, &str, &str, &str); 14] = [
    (
        "keyboard_field_revision",
        "Viewport.swift",
        "guard !applyingFieldRevision, contentRect.width == viewport.width, settle",
        "guard contentRect.width == viewport.width, settle",
        "resize lost during an edit",
    ),
    (
        "keyboard_new_width",
        "Viewport.swift",
        "guard !applyingFieldRevision, contentRect.width == viewport.width, settle",
        "guard !applyingFieldRevision, settle",
        "published a transient width",
    ),
    (
        "keyboard_fixed_page",
        "ContentOwners.swift",
        "    host.scheduleOwnerReport(content)\n    OwnerReport",
        "    OwnerReport",
        "a page that kept its size waited for the next turn",
    ),
    (
        "keyboard_fixed_window",
        "Viewport.swift",
        "guard viewportUpdatePending || forKeyboard",
        "guard viewportUpdatePending",
        "a window that kept its size missed the keyboard",
    ),
    (
        "keyboard_late_take",
        "Viewport.swift",
        "if acknowledgement == nil { take() }",
        "",
        "a page that kept its size missed the keyboard",
    ),
    (
        "keyboard_window_first",
        "Viewport.swift",
        "settleWaitingRevision(),\n      reportKeyboardPages(self) ||",
        "settleWaitingRevision(),\n      { publishPendingViewport(forKeyboard: true); return reportKeyboardPages(self) }() ||",
        "a page that kept its size missed the keyboard",
    ),
    (
        "keyboard_placed_page",
        "Viewport.swift",
        "if reportKeyboardPages(self), settle",
        "if false, settle",
        "a page was not measured after the window's revision",
    ),
    (
        "keyboard_modal_page",
        "ContentOwners.swift",
        "host.entryByNode[node]?.modal_group == 0",
        "host.entryByNode[node] != nil",
        "a modal page was reported with the keyboard",
    ),
    (
        "keyboard_waiting_revision",
        "Viewport.swift",
        "viewport.width, settleWaitingRevision(),",
        "viewport.width,",
        "a waiting revision held the keyboard back",
    ),
    (
        "keyboard_animated_revision",
        "Viewport.swift",
        "UIView.performWithoutAnimation { acknowledgeViewport?(held, .beforeWaiting) }",
        "acknowledgeViewport?(held, .beforeWaiting)",
        "a waiting revision joined the keyboard's animation",
    ),
    (
        "keyboard_repeated_take",
        "Viewport.swift",
        "if acknowledgement == nil { take() }",
        "take()",
        "an unchanged page took another revision",
    ),
    (
        "keyboard_unchanged_page",
        "Viewport.swift",
        "if reportKeyboardPages(self), settle",
        "if reportKeyboardPages(self) || true, settle",
        "an unchanged page took another revision",
    ),
    (
        "keyboard_running_revision",
        "Viewport.swift",
        ", CFRunLoopObserverIsValid(held)",
        "",
        "a running acknowledgement was entered again",
    ),
    (
        "keyboard_lost_resize",
        "Viewport.swift",
        "return acknowledgement == nil\n",
        "return true\n",
        "a running acknowledgement lost the keyboard's resize",
    ),
];

pub fn compile_seeds(
    tmp: &Path,
    owners: &str,
    fold_path: &Path,
    compile: &dyn Fn(&Path, &Path),
    seeds: &mut Vec<(PathBuf, &'static str, bool)>,
) {
    // The seeds before these leave their own change behind.
    fs::write(tmp.join("ContentOwners.swift"), owners).unwrap();
    for (name, file, old, new, expected) in SEEDS {
        let path = tmp.join(file);
        let source = fs::read_to_string(&path).unwrap();
        let changed = source.replacen(old, new, 1);
        assert_ne!(changed, source, "missing anchor {old:?}");
        fs::write(&path, changed).unwrap();
        let out = tmp.join(name);
        compile(fold_path, &out);
        fs::write(&path, source).unwrap();
        seeds.push((out, expected, false));
    }
}
