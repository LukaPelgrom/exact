use std::fs;
use std::path::Path;

pub(crate) const READOUT_BAR_SEEDS: &[(&str, &str, &str)] = &[
    (
        "if (item.flags & chromeReadoutFlag) != 0 {",
        "if false && (item.flags & chromeReadoutFlag) != 0 {",
        "passive status readout must mount both leading and trailing custom views",
    ),
    (
        "guard item.customView == nil else { return }",
        "",
        "refreshChromeBadges must preserve passive readout hidesSharedBackground",
    ),
    (
        "spec: readout ? decodeChromeItemSpec(raw).2 : raw",
        "spec: raw",
        "passive status must keep its name without a button action",
    ),
    (
        "spec: readout ? decodeChromeItemSpec(raw).2 : raw",
        "spec: readout ? decodeChromeItemSpec(raw).2 + decodeChromeItemSpec(raw).0 : raw",
        "live text update on status readout must not rebuild UIBarButtonItem",
    ),
    (
        "itemsByNode = itemsByNode.filter { id, item in",
        "itemsByNode = itemsByNode.filter { id, item in if item.customView != nil { return true }",
        "pruning dead controller must evict readout ownership",
    ),
    (
        "e.controller != nil && routes[key] == e.signature.route",
        "if routes[key] != e.signature.route { for item in e.signature.leading + e.signature.trailing { itemsByNode[item.id] = nil } }; return e.controller != nil && routes[key] == e.signature.route",
        "pruning dead controller must preserve replacement controller readout ownership",
    ),
];

pub(crate) fn run_seeds(
    seeds: &[(&str, &str, &str)],
    stdout: &str,
    chrome_src: &str,
    badge_src: &str,
    chrome_path: &Path,
    badge_path: &Path,
    seed: &Path,
    mutant: &Path,
    compile_chrome: impl Fn(&Path, &Path, &Path),
    run_on_sim: impl Fn(&Path) -> std::process::Output,
) {
    for &(from, to, failure) in seeds.iter().chain(READOUT_BAR_SEEDS.iter()) {
        if (from == "touched.contains(title.subtitle)"
            || from.starts_with("(touched != nil")
            || from.starts_with("projectNativeNavigationItem")
            || from.starts_with("applyBarProminence")
            || from.starts_with(", item.customView")
            || from == "guard item.customView == nil else { return }")
            && !stdout.contains("CHROME_NATIVE_SUBTITLE")
        {
            continue;
        }
        let (source, other) = if chrome_src.contains(from) {
            (chrome_src, badge_path)
        } else {
            (badge_src, chrome_path)
        };
        assert_eq!(source.matches(from).count(), 1, "{from}");
        fs::write(seed, source.replace(from, to)).unwrap();
        compile_chrome(seed, other, mutant);
        let result = run_on_sim(mutant);
        let error = String::from_utf8_lossy(&result.stderr);
        assert!(
            !result.status.success() && error.contains(failure),
            "bar seed {from:?} should fail at {failure}: {error}"
        );
    }
}
