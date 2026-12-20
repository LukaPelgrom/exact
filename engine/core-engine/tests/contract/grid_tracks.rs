use super::*;

#[test]
fn a_grid_repeat_with_a_min_minimum_fits_columns_to_its_width() {
    let plan = contract::compile(
        r#"component App:
  view:
    column:
      view display="grid" width=320 grid-template-columns="repeat(auto-fit, minmax(min(100%, 140px), 1fr))":
        view height=20
        view height=20
        view height=20
      view display="grid" width=100 grid-template-columns="repeat(auto-fit, minmax(min(100%, 140px), 1fr))":
        view height=20
"#,
    )
    .unwrap();
    let mut engine = exact_core_engine::CoreEngine::new(&plan, 1, host(VIEWPORT)).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    present(&mut engine, &mut scene);
    let root = scene.item(scene.tables().roots[0]).unwrap();
    let cells = |grid: u32| {
        let grid = scene.item(grid).unwrap();
        grid.children
            .iter()
            .map(|&c| {
                let cell = &scene.item(c).unwrap().node;
                (cell.x, cell.y, cell.width)
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(
        cells(root.children[0]),
        [(0., 0., 160.), (160., 0., 160.), (0., 20., 160.)]
    );
    assert_eq!(cells(root.children[1]), [(0., 0., 100.)]);
}
