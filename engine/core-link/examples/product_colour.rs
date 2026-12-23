//! The release product of `tests/fixtures/colour.contract`, linked with its emitted links.
mod fixture;

fixture::product!("products/colour", |session| {
    let row = session.reader().node_at(0).unwrap();
    let [_, _, width, height] = session.core().host_frame(&row);
    let paint = session
        .style_reader()
        .paint(0, &row, [width, height])
        .unwrap();
    assert_eq!(paint.borders[0], Some([0x334455ff; 2]));
    assert_eq!(paint.corners[3], [4.; 2]);
});
