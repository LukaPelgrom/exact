use super::{probe_texts, run_with_probe_and_script, Path};

pub(super) fn check_script(out: &Path, home: &Path) {
    // Each step depends on the preceding local turn, including the app reply to Tab.
    let probe = run_with_probe_and_script(
        &out.join("MailBench.app/Contents/MacOS/MailBench"),
        &home.join("script.json"),
        Some(concat!(
            "key:Tab:48;key:j:38;key:s:1;range:batch:50;",
            "wait-for:count:1000;contextmenu:count;contextmenu:secondary;contextmenu:batch-info"
        )),
    );
    // Only the count has no handler. The parent of secondary listens without showing a menu.
    assert_eq!(
        probe["script"]["missed"],
        serde_json::json!(["contextmenu:count"])
    );
    assert_eq!(probe["script"]["steps"], 7);
    assert_eq!(
        probe["last_context_menu"],
        serde_json::json!(["Archive 197", "Select thread"])
    );
    let texts = probe_texts(&probe);
    for text in ["Updates", "Thread 50001", "later unread 50"] {
        assert!(texts.contains(&text), "missing {text}");
    }
}
