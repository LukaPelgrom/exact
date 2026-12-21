//! End-to-end Android native Switch, Checkbox, and Select delta encoding and control events.

#![cfg(all(
    exact_native,
    exact_select_control,
    exact_switch_control,
    exact_dynamic_colours
))]

use exact_android::{FixedMeasure, Session};
use exact_engine_api::{SafeAreaInsets, Viewport};
use exact_scene::{Kind, NativeEvent};

#[test]
fn switch_and_select_encode_native_kinds_options_and_dispatch_changes() {
    let src = r##"
component App:
  state enabled = true
  state unit = "metric"

  action toggle(next: bool):
    enabled = next

  action pickUnit(next: string):
    unit = next

  view:
    column width="100%" height="100%" align-items="flex-start" gap=12 padding=16:
      input type="checkbox" switch checked=enabled change=toggle accent-color="#0A84FF" aria-label="Timer" testId="sw"
      select value=unit change=pickUnit aria-label="Units" font-size=17 color="#0A84FF" testId="sel":
        option "Metric (kg)" value="metric"
        option "Imperial (lb)" value="imperial"
      text `${enabled}:${unit}` testId="status"
"##;
    let plan = contract::compile(src).unwrap().encode();
    let viewport = Viewport {
        width: 390.0,
        height: 844.0,
        font: 16.0,
    };
    let mut session =
        Session::boot(&plan, 1, viewport, SafeAreaInsets::default(), FixedMeasure).unwrap();
    let delta = session
        .take_and_acknowledge_delta()
        .expect("initial delta")
        .to_vec();
    assert!(!delta.is_empty());

    let find_kind = |s: &Session, kind: Kind| -> (u32, u32, f32, f32) {
        for id in s.snapshot().all_reading_order() {
            if let Some(item) = s.snapshot().item(id) {
                if item.node.kind == kind as u32 {
                    return (id, item.node.generation, item.node.width, item.node.height);
                }
            }
        }
        panic!("missing node of kind {kind:?}");
    };
    let read_status = |s: &Session| -> String {
        for id in s.snapshot().all_reading_order() {
            if let Some(item) = s.snapshot().item(id) {
                if item.node.kind == Kind::Text as u32 {
                    if let Some((_, text)) = s.snapshot().row::<exact_scene::Text>(id) {
                        if text.contains(':') {
                            return text.clone();
                        }
                    }
                }
            }
        }
        String::new()
    };

    let (sw_id, sw_gen, sw_w, sw_h) = find_kind(&session, Kind::Switch);
    assert_eq!((sw_w, sw_h), (52.0, 32.0));

    let (sel_id, sel_gen, sel_w, sel_h) = find_kind(&session, Kind::Select);
    assert!(
        sel_w > 60.0 && sel_h >= 36.0,
        "select must size for its option labels, got {sel_w}x{sel_h}"
    );
    assert_eq!(read_status(&session), "true:metric");

    // Toggle switch OFF via ControlInput + ControlChange.
    let rev = session.snapshot().header.revision;
    let _ = session.native_event(
        rev,
        sw_id,
        sw_gen,
        NativeEvent::ControlInput as u32,
        "false".into(),
        10,
    );
    assert!(session.native_event(
        rev,
        sw_id,
        sw_gen,
        NativeEvent::ControlChange as u32,
        "false".into(),
        10,
    ));
    assert!(session.take_and_acknowledge_delta().is_some());
    assert_eq!(read_status(&session), "false:metric");

    // Change select option to "imperial" via ControlInput + ControlChange.
    let rev2 = session.snapshot().header.revision;
    let _ = session.native_event(
        rev2,
        sel_id,
        sel_gen,
        NativeEvent::ControlInput as u32,
        "imperial".into(),
        20,
    );
    assert!(session.native_event(
        rev2,
        sel_id,
        sel_gen,
        NativeEvent::ControlChange as u32,
        "imperial".into(),
        20,
    ));
    assert!(session.take_and_acknowledge_delta().is_some());
    assert_eq!(read_status(&session), "false:imperial");
}
