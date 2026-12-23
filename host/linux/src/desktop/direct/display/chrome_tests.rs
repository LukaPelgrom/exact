use super::*;

#[test]
fn seeded_edges_and_corners_resize_the_side_they_touch() {
    use ResizeEdge::{Bottom, BottomLeft, BottomRight, Left, Right, Top, TopLeft, TopRight};
    let size = (400, 300);
    let at = |x, y| edge(x, y, size).map(|(edge, _)| edge);
    assert_eq!(at(200, 299), None);
    assert_eq!(at(200, -HEADER), None);
    assert_eq!(at(200, 300), Some(Bottom));
    assert_eq!(at(200, -HEADER - 1), Some(Top));
    assert_eq!(at(-1, 100), Some(Left));
    assert_eq!(at(400, 100), Some(Right));
    assert_eq!(at(-1, -HEADER), Some(TopLeft));
    assert_eq!(at(CORNER - 1, -HEADER - 1), Some(TopLeft));
    assert_eq!(at(400, 299), Some(BottomRight));
    assert_eq!(at(400 - CORNER, 300), Some(BottomRight));
    assert_eq!(at(-1, 299), Some(BottomLeft));
    assert_eq!(at(400, -HEADER), Some(TopRight));
}

#[test]
fn seeded_buttons_follow_the_desktop_layout() {
    let placed = |layout: &str, back| -> Vec<_> {
        let mut all: Vec<_> = Buttons::read(layout).place(400, back).collect();
        all.sort_by_key(|(_, r)| r.x);
        all.into_iter().map(|(tool, _)| tool).collect()
    };
    use Tool::*;
    let usual = ":minimize,maximize,close";
    assert_eq!(placed(usual, false), [Minimize, Maximize, Close]);
    assert_eq!(placed(usual, true), [Back, Minimize, Maximize, Close]);
    assert_eq!(placed("close,appmenu:", true), [Close, Back]);
    assert!(placed("", false).is_empty());
    for (_, r) in Buttons::read(usual).place(400, true) {
        assert!(r.y >= -HEADER && r.y + r.h <= 0 && r.x >= 0 && r.x + r.w <= 400);
    }
}

#[test]
fn seeded_states_choose_the_shadow() {
    let read = |states: &[State]| {
        let bytes: Vec<_> = states
            .iter()
            .flat_map(|&s| u32::from(s).to_ne_bytes())
            .collect();
        Mode::read(&bytes)
    };
    assert_eq!(read(&[State::Activated]).margin(), SHADOW);
    assert!(read(&[State::Activated]).active);
    assert_eq!(read(&[State::TiledLeft]).margin(), 0);
    assert!(!read(&[State::TiledLeft]).maximized);
    assert!(read(&[State::Maximized]).maximized);
    assert_eq!(read(&[State::Maximized]).margin(), 0);
}

#[test]
fn seeded_the_shadow_fades_out_before_its_margin_ends() {
    let size = (400., 300.);
    let at = |x, y| shade(x, y, size, true);
    assert!(at(200., 301.) > at(200., 310.));
    assert!(at(200., 310.) > 0);
    let m = f64::from(SHADOW);
    for (x, y) in [
        (200., 300. + m),
        (-m, 150.),
        (400. + m, 150.),
        (-m, -m),
        (200., -m),
    ] {
        assert_eq!(at(x, y), 0, "{x}, {y}");
    }
    assert!(shade(200., 301., size, false) < at(200., 301.));
}
