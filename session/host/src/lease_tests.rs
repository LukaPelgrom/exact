use super::elapsed_seconds;

#[test]
fn elapsed_time_keeps_whole_days_and_refuses_unreadable_fields() {
    assert_eq!(elapsed_seconds("02:03"), Ok(123));
    assert_eq!(elapsed_seconds("01:02:03"), Ok(3723));
    assert_eq!(elapsed_seconds("02-01:02:03"), Ok(176523));
    for invalid in ["", "12", "?:15", "01:02:03:04"] {
        assert!(elapsed_seconds(invalid).is_err(), "{invalid:?}");
    }
}
