use super::*;

#[test]
fn changing_aspect_ratio_keeps_storage_proportional_to_the_viewport() {
    let mut window = Window2D::new(512, 512, 0, 0).unwrap();
    window.scroll_step(0..512, 0..1).unwrap();
    let corner = CellCoord { row: 0, col: 0 };
    let id = window.cell_id(corner).unwrap();
    window.scroll_step(0..1, 0..512).unwrap();
    assert_eq!(window.cell_id(corner), Some(id));
    assert_eq!(window.cells.capacity(), 512);
}

#[test]
fn an_unrepresentable_delta_leaves_the_window_intact() {
    let mut window = Window2D::new(u32::MAX, u32::MAX, 0, 0).unwrap();
    window.scroll_step(0..1, 0..1).unwrap();
    let corner = CellCoord { row: 0, col: 0 };
    let id = window.cell_id(corner).unwrap();
    assert_eq!(
        window.scroll_step(0..u32::MAX, 0..u32::MAX),
        Err(CoreFault::AllocationRefused)
    );
    assert_eq!(window.version(), 1);
    assert_eq!(window.cell_id(corner), Some(id));
    assert_eq!(
        window.scroll_step(1..2, 0..1).unwrap().entered[0].1,
        CellId(id.0 + 1)
    );
}
