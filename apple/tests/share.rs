//! Exercise foreground and layout order with a private directory in place of the App Group.
#![cfg(target_os = "macos")]
mod screen;

#[test]
fn a_share_waits_for_mount_and_stays_until_the_route_opens() {
    let inbox = include_str!("../share/Inbox.swift")
        .replace(
            "FileManager.default.containerURL(forSecurityApplicationGroupIdentifier: group)",
            "URL(string: group)",
        )
        .replace(", .completeFileProtection", "");
    let receive =
        include_str!("../share/Receive.swift").replace("import UIKit", "import Foundation");
    let result = screen::compile_and_run(
        "share",
        &[
            ("Inbox.swift", &inbox),
            ("Receive.swift", &receive),
            ("Share.swift", include_str!("swift/Share.swift")),
        ],
        &["-parse-as-library"],
    );
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
}
