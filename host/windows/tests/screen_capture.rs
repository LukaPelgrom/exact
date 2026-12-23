//! The screen capture link as a Rust host uses it.
#![cfg(all(windows, feature = "screen-capture"))]

use exact_grants::GrantSet;
use exact_windows::screen_capture::Consent;
use std::{sync::mpsc::channel, thread, time::Duration};
use windows::Win32::Foundation::E_ACCESSDENIED;

#[test]
fn seeded_a_host_without_the_grant_is_refused_before_a_dialog_opens() {
    let (answered, answer) = channel();
    // A consent dialog would hold this thread until somebody closed it.
    thread::spawn(move || {
        let consent = Consent::request(&GrantSet::none());
        answered
            .send(consent.err().map(|e| (e.code(), e.message())))
            .unwrap();
    });
    let refusal = answer.recv_timeout(Duration::from_secs(10));
    let (code, reason) = refusal.expect("a dialog opened").unwrap();
    assert_eq!(code, E_ACCESSDENIED);
    // A declined dialog has the same code.
    assert!(reason.starts_with("Grant screen-capture.captureScreens"));
}
