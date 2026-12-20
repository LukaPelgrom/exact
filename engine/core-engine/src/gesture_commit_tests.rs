use super::*;
use exact_scene::NativeEvent;

#[test]
fn press_records_require_four_modifier_bits_and_a_positive_click_count() {
    for value in ["", "1,2", "1,2,3", "1,2,3,4,5", "1,2,16,1", "1,2,0,0"] {
        assert!(mouse(value).is_none(), "{value}");
    }
    for invalid in ["-1", "1.5", "NaN", "1e80"] {
        assert!(mouse(&format!("1,2,{invalid},1")).is_none());
        assert!(mouse(&format!("1,2,0,{invalid}")).is_none());
    }
    assert!(mouse("1,NaN,0,1").is_none());
    assert!(mouse("1e80,2,1,1").is_none());
    assert_eq!(
        mouse("-17,2.5,6,2"),
        Some(exact_core_plan::mouse_record(6, -17., 2.5, 2.))
    );
}

#[test]
#[cfg(exact_host_appkit)]
fn pointer_records_refuse_invalid_edges_and_coordinates() {
    use NativeEvent::{PointerDown, PointerMove, PointerUp};
    for (kind, payload) in [
        (PointerDown, "3,4,5,6,0,0,0"),
        (PointerUp, "3,4,5,6,0,1,0"),
        (PointerMove, "NaN,4,5,6,0,1,0"),
        (PointerMove, "3,4,5,6,1.5,1,0"),
        (PointerMove, "3,4,5,6,0,1,16"),
    ] {
        assert!(parse_core_gesture_commit(kind, payload).is_none());
    }
    assert!(parse_core_gesture_commit(PointerMove, "-120,4,5,6,0.5,1,3").is_some());
}

#[test]
fn gesture_commit_core_parser_validates_domains_and_bounds() {
    use exact_plan::EventKind as E;
    use NativeEvent::*;

    for (kind, payload, event, args) in [
        (
            TransformGeometry,
            "320,480,600,800",
            E::Transformgeometry,
            &[320., 480., 600., 800.][..],
        ),
        (SwipeRight, "", E::Swiperight, &[]),
        (
            DetentRelease,
            "-220,-12.5",
            E::Detentrelease,
            &[-220., -12.5],
        ),
        (
            TransformRelease,
            "10,20,1.5,1,2,0.1",
            E::Transformrelease,
            &[10., 20., 1.5, 1., 2., 0.1],
        ),
    ] {
        assert_eq!(super::super::native_kind(kind), Some(event));
        let expected = args.iter().copied().map(Value::Number).collect();
        assert_eq!(parse_core_gesture_commit(kind, payload), Some(expected));
    }
    for (kind, payload) in [
        (TransformGeometry, "0,-1,2,3"),
        (TransformGeometry, "1,2,3"),
        (TransformGeometry, "1,2,3,4,5"),
        (TransformGeometry, "1,2,3,NaN"),
        (SwipeLeft, "extra"),
        (HeightRelease, "-1,0"),
        (TransformRelease, "10,20,0,1,2,0.1"),
    ] {
        assert!(
            parse_core_gesture_commit(kind, payload).is_none(),
            "{kind:?} {payload}"
        );
    }
}
