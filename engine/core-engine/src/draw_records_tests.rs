use super::*;

fn binding(node: u32) -> CanvasBinding {
    CanvasBinding {
        node,
        generation: 1,
        name: "tile".into(),
        names: Vec::new(),
        values: Vec::new(),
    }
}

#[test]
fn a_repeated_binding_cannot_keep_a_departed_canvas_alive() {
    let mut draws = DrawRecords::default();
    draws.observe((1..=128).map(binding).collect(), 0.);
    draws.observe(vec![binding(1); 128], 1.);
    assert_eq!(draws.records.len(), 1);
    assert_eq!(draws.surface_by_node(1), Some("tile"));
    assert!(draws.records.capacity() <= 64);
}

#[test]
fn retiring_a_recorder_releases_large_gradient_buffers() {
    let mut draws = DrawRecords::default();
    draws.observe(vec![binding(1)], 0.);
    let record = draws.records.get_mut(&(1, 1)).unwrap();
    record.gradients.extend(0..128);
    record.recorder = 21;
    let mut retired = Vec::new();
    record.retire(&mut retired);
    assert_eq!(retired, [21]);
    assert!(record.gradients.is_empty());
    assert!(record.gradients.capacity() <= 16);
}
