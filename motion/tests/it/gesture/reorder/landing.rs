use super::*;

#[test]
fn a_row_released_in_place_finishes_its_scale() {
    let mut engine = Engine::new();
    let mut rt = GestureRuntime::new();
    let reorder = rt.reorder_mut();
    let (list, handles) = make_list(
        10,
        "a",
        None,
        120.,
        300.,
        180.,
        180.,
        0.,
        3,
        0..3,
        60.,
        100,
        200,
        &["x", "y", "z"],
    );
    reorder.sync_lists(vec![list], handles, &mut engine, 0.);
    // Back over its slot and still, so only the scale is left to settle.
    for (phase, y, time) in [
        (PointerPhase::Down, 330., 0.),
        (PointerPhase::Move, 345., 0.05),
        (PointerPhase::Move, 330., 0.2),
        (PointerPhase::Move, 330., 0.4),
        (PointerPhase::Up, 330., 0.4),
    ] {
        reorder.step_pointer_root(1, phase, 140., y, time, &[200], 8., &mut engine);
    }
    reorder.advance(0.416, &mut engine);
    let landing = reorder.lifted_visual(&engine).expect("a scaled copy");
    assert!(
        landing.dy == 0. && landing.scale > 1. && landing.scale < 1.03,
        "{landing:?}"
    );
    let scale = last_lifted_frame(reorder, &mut engine).scale;
    assert!(
        (scale - 1.).abs() < 0.002,
        "the copy vanished at scale {scale}"
    );
}
