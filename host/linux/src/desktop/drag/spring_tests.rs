use super::*;

#[test]
fn seeded_transfer_hover_tracks_the_exact_path_and_withdraws_on_leave() {
    let start = Instant::now();
    let delay = Duration::from_millis(400);
    let mut state = None;
    let mut hit = |ms, path| sample(&mut state, path, start + Duration::from_millis(ms), delay);
    assert!(hit(0, Some("/caf\u{e9}")).is_none());
    let next = Some("/cafe\u{301}");
    assert!(hit(390, next).is_none());
    assert!(hit(400, next).is_none());
    let first = hit(790, next).unwrap();
    assert!(hit(1290, next).is_none());
    assert!(hit(1310, None).is_none());
    assert!(!first.claim());
    assert!(hit(1320, next).is_none());
    let second = hit(1720, next).unwrap();
    assert!(second.claim());
    assert!(!second.claim());
}
