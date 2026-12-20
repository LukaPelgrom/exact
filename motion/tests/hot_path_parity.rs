//! Parity and edge-case regression tests for CSS transition, animation, and
//! `@keyframes` parsing and serialization hot paths.

#[path = "../../layout/api/tests/support/allocations.rs"]
mod allocations;

use exact_motion::animation::{easing_css, value_css, Animations, Keyframes};
use exact_motion::easing::{Easing, StepPosition};
use exact_motion::parse::ParseError;
use exact_motion::property::{Property, Value};
use exact_motion::transition::{TimingFunction, TransitionProperty, Transitions};

#[test]
fn one_transition_allocates_only_its_declaration() {
    let (parsed, count, _, _) = allocations::measure(|| Transitions::parse("Opacity 200ms ease"));
    let transitions = parsed.unwrap();
    assert_eq!(
        transitions.0[0].property,
        TransitionProperty::Property(Property::Opacity)
    );
    assert_eq!(count, 1);
    assert_eq!(transitions.0.capacity(), 1);
}

#[test]
fn transition_shorthand_parsing_edge_cases_and_case_folding() {
    let parsed = Transitions::parse(
        "OPACITY 250MS EASE-IN-OUT 50MS, Border-Color 0.4S Cubic-Bezier(0.2, 0.0, 0.0, 1.0), \
         translate -EXACT-SPRING(240, 22, 1), scale 1s STEPS(4, Jump-Both), \
         background-color 600ms LINEAR(0, 0.4 30%, 0.8 70% 90%, 1)",
    )
    .unwrap();
    assert_eq!(parsed.0.len(), 5);
    assert_eq!(
        parsed.0[0].property,
        TransitionProperty::Property(Property::Opacity)
    );
    assert_eq!(parsed.0[0].duration, 0.25);
    assert_eq!(parsed.0[0].delay, 0.05);
    assert_eq!(
        parsed.0[0].timing,
        TimingFunction::Easing(Easing::EaseInOut)
    );

    assert_eq!(parsed.0[1].property, TransitionProperty::BorderColor);
    assert_eq!(
        parsed.0[1].timing,
        TimingFunction::Easing(Easing::CubicBezier {
            x1: 0.2,
            y1: 0.0,
            x2: 0.0,
            y2: 1.0,
        })
    );
    assert!(matches!(parsed.0[2].timing, TimingFunction::Spring(s) if s.stiffness == 240.0));
    assert_eq!(
        parsed.0[3].timing,
        TimingFunction::Easing(Easing::Steps {
            count: 4,
            position: StepPosition::JumpBoth,
        })
    );
    let TimingFunction::Easing(Easing::PiecewiseLinear(stops)) = &parsed.0[4].timing else {
        panic!("expected piecewise linear");
    };
    assert_eq!(stops.len(), 5);
    assert_eq!((stops[0].input, stops[0].output), (0.0, 0.0));
    assert_eq!((stops[1].input, stops[1].output), (0.3, 0.4));
    assert_eq!((stops[2].input, stops[2].output), (0.7, 0.8));
    assert_eq!((stops[3].input, stops[3].output), (0.9, 0.8));
    assert_eq!((stops[4].input, stops[4].output), (1.0, 1.0));

    // `none` combined with another declaration is refused.
    assert!(matches!(
        Transitions::parse("none, opacity 1s"),
        Err(ParseError::BadShape(_))
    ));
    assert!(matches!(
        Transitions::parse("opacity 1s, none"),
        Err(ParseError::BadShape(_))
    ));
    // Over-long property name never panics or misparses.
    assert_eq!(
        Transitions::parse("very-long-unknown-css-property-name-over-32-bytes 1s"),
        Err(ParseError::UnknownProperty(
            "very-long-unknown-css-property-name-over-32-bytes".into()
        ))
    );
    // >4 parts refused cleanly.
    assert!(matches!(
        Transitions::parse("opacity 1s ease 0s extra"),
        Err(ParseError::BadShape(_))
    ));
    // Empty spring uses default config.
    let def = Transitions::parse("opacity -exact-spring()").unwrap();
    assert!(matches!(def.0[0].timing, TimingFunction::Spring(_)));
}

#[test]
fn animations_and_keyframes_roundtrip_and_css_serialization_parity() {
    let anims = Animations::parse(
        "fade 0.3s cubic-bezier(0.2, 0, 0, 1) 50ms 2 alternate forwards running, \
         spin 1s linear(0, 0.5 40%, 1) infinite paused, \
         \"123name\" 200ms steps(3, start) both",
    )
    .unwrap();
    let css = anims.css();
    assert_eq!(
        css,
        "0.3s cubic-bezier(0.2, 0, 0, 1) 0.05s 2 alternate forwards running fade, \
         1s linear(0 0%, 0.5 40%, 1 100%) 0s infinite normal none paused spin, \
         0.2s steps(3, jump-start) 0s 1 normal both running \"123name\""
    );
    assert_eq!(Animations::parse(&css).unwrap(), anims);
    assert_eq!(Animations::parse("none").unwrap().css(), "none");
    assert!(matches!(
        Animations::parse("a 1s ease 0s 1 normal both running extra"),
        Err(ParseError::BadShape(_))
    ));

    let kf_src = concat!(
        "from { opacity: 0; translate: 0px 10%; box-shadow: none; background-color: light-dark(#fff, #000); font-variation-settings: \"wght\" 400, \"wdth\" 100; animation-timing-function: ease-out }",
        "25%, 75% { opacity: 0.5; translate: 12px 24px; box-shadow: 0px 4px 12px rgba(0, 0, 0, 0.25) }",
        "to { opacity: 1; translate: 50% 0px; box-shadow: 0px 8px 16px light-dark(#111, #eee); background-color: #ff0000; font-variation-settings: \"wght\" 700, \"wdth\" 125 }",
    );
    let kf = Keyframes::parse(kf_src).unwrap();
    assert_eq!(kf.0.len(), 4);
    let css = kf.css();
    let reparsed = Keyframes::parse(&css).unwrap();
    assert_eq!(reparsed.css(), css);

    // Individual value_css and easing_css helpers match direct serialization.
    assert_eq!(
        value_css(Property::Translate, Value::four(10.0, 0.0, 0.0, 50.0)),
        "10px 50%"
    );
    assert_eq!(
        easing_css(&Easing::CubicBezier {
            x1: 0.4,
            y1: 0.0,
            x2: 0.2,
            y2: 1.0,
        }),
        "cubic-bezier(0.4, 0, 0.2, 1)"
    );
}

#[test]
fn steady_animation_allocates_only_the_returned_frame() {
    let frames = Keyframes::parse("from { opacity: 0 } to { opacity: 1 }").unwrap();
    let mut plays = Animations::parse("fade 1s linear both").unwrap();
    plays.resolve(|_| Some(&frames));
    let mut engine = exact_motion::Engine::new();
    for node in 0..512 {
        engine.set_animations(node, &plays).unwrap();
    }
    assert_eq!(engine.frame().len(), 512);
    let (frame, count, _, _) = allocations::measure(|| {
        engine.advance(0.5).unwrap();
        engine.frame()
    });
    assert_eq!(frame.len(), 512);
    for (node, p) in frame.iter().enumerate() {
        assert_eq!(
            (p.node, p.property, p.value.x),
            (node as u64, Property::Opacity, 0.5)
        );
    }
    assert_eq!(count, 1);
}

#[test]
fn restating_and_scheduling_a_full_track_allocates_only_the_frame() {
    use exact_motion::animation::{Keyframe, MAX_KEYFRAMES};
    let mut plays = Animations::parse("fade 1s linear both").unwrap();
    plays.0[0].keyframes = Keyframes(
        (1..=MAX_KEYFRAMES)
            .map(|i| {
                let offset = i as f64 / 64.;
                Keyframe {
                    offset,
                    easing: None,
                    values: vec![(Property::Opacity, Value::scalar(offset))],
                    dark: Vec::new(),
                }
            })
            .collect(),
    );
    let mut engine = exact_motion::Engine::new();
    engine.set_animations(1, &plays).unwrap();
    engine.frame();
    engine.advance(0.25).unwrap();
    for duration in [1., 2.] {
        plays.0[0].duration = duration;
        let (frame, count, _, _) = allocations::measure(|| {
            engine.set_animations(1, &plays).unwrap();
            assert_eq!(engine.next_change(), Some(0.25));
            engine.frame()
        });
        assert_eq!(frame.len(), 1);
        assert_eq!(frame[0].value.x, 0.25 / duration);
        assert_eq!(count, 1, "duration {duration}");
    }
}

#[test]
fn reorder_validation_counts_escaped_bytes_without_allocating() {
    use exact_motion::gesture::{
        GestureCommitKind, ReorderDropCommit, REORDER_DROP_MAX_PAYLOAD_BYTES,
    };
    for before_key in [None, Some("next".into())] {
        let mut drop = ReorderDropCommit {
            item_key: "\"\\\t\n\r\u{08}\u{0c}\u{01}雪".into(),
            before_key,
            from_list_id: "a".into(),
            to_list_id: "b".into(),
        };
        let bytes = GestureCommitKind::ReorderDrop(Box::new(drop.clone()))
            .format_payload()
            .len();
        drop.item_key
            .push_str(&"x".repeat(REORDER_DROP_MAX_PAYLOAD_BYTES - bytes));
        for valid in [true, false] {
            let commit = GestureCommitKind::ReorderDrop(Box::new(drop.clone()));
            let (actual, count, _, _) = allocations::measure(|| commit.is_valid());
            assert_eq!(actual, valid);
            assert_eq!(count, 0);
            drop.item_key.push('x');
        }
    }
}

#[test]
fn steady_pan_allocates_only_the_returned_event_list() {
    use exact_motion::gesture::*;
    let mut arena = GestureArena::new();
    arena
        .register(1, GestureSpec::pan(PanAxes::Any), ScrollPolicy::BlockScroll)
        .unwrap();
    arena
        .step_down(PointerSample::new(1, PointerPhase::Down, 0., 0., 0.), &[1])
        .unwrap();
    let mut drag = |i| {
        arena
            .step(PointerSample::new(
                1,
                PointerPhase::Move,
                i * 8.,
                0.,
                i / 120.,
            ))
            .unwrap()
    };
    for i in 1..=16 {
        drag(f64::from(i));
    }
    let (events, count, _, _) = allocations::measure(|| drag(17.));
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].kind, GestureEventKind::Changed);
    assert_eq!(count, 1);
}

#[test]
fn a_full_set_of_thresholds_fires_in_travel_order_without_a_scratch_allocation() {
    use exact_motion::gesture::*;
    let GestureProgram::Single(mut swipe) =
        GestureProgram::default_swipe(1, CommitDirection::Positive)
    else {
        unreachable!()
    };
    swipe.haptics = (1..=MAX_HAPTIC_THRESHOLDS)
        .rev()
        .map(|i| HapticThreshold {
            value: i as f64,
            kind: if i == 1 {
                HapticKind::Selection
            } else {
                HapticKind::Commit
            },
            hysteresis: 0.,
            direction: CrossingDirection::Both,
        })
        .collect();
    let mut rt = GestureRuntime::new();
    rt.register(GestureProgram::Single(swipe)).unwrap();
    let mut engine = exact_motion::Engine::new();
    engine
        .observe(exact_motion::Change {
            node: 1,
            property: Property::Translate,
            value: Value::ZERO,
            velocity: None,
        })
        .unwrap();
    rt.step_down(
        PointerSample::new(1, PointerPhase::Down, 0., 0., 0.),
        &[1],
        &mut engine,
    )
    .unwrap();
    let mut drag = |x, t| {
        rt.step(
            PointerSample::new(1, PointerPhase::Move, x, 0., t),
            &mut engine,
        )
        .unwrap()
    };
    drag(20., 0.01);
    for (x, t, first) in [(50., 0.02, 0), (20., 0.03, MAX_HAPTIC_THRESHOLDS - 1)] {
        let (events, count, _, _) = allocations::measure(|| drag(x, t));
        assert_eq!(events.len(), MAX_HAPTIC_THRESHOLDS + 2);
        for (i, event) in events[..MAX_HAPTIC_THRESHOLDS].iter().enumerate() {
            let GestureProgramEvent::Haptic(cue) = event else {
                panic!("expected threshold")
            };
            assert_eq!(cue.kind == HapticKind::Selection, i == first);
        }
        // The arena returns its events. The output grows once for all cues.
        assert!(count <= 3, "{count} allocations");
    }
}
