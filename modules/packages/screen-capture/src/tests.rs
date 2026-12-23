use super::*;

#[test]
fn seeded_negative_origin_is_not_a_pixel_offset() {
    let left = Rect {
        left: -2560,
        top: -90,
        right: 0,
        bottom: 1350,
    };
    assert_eq!(left.pixel(-1, 0), Some((2559, 90)));
    assert_eq!(left.pixel(0, 0), None);
}

#[test]
fn seeded_selection_crosses_a_mixed_dpi_seam() {
    let stills = [
        Still {
            bounds: Rect {
                left: -6,
                top: -1,
                right: 0,
                bottom: 2,
            },
            dpi: 144,
            bgra: vec![],
        },
        Still {
            bounds: Rect {
                left: 0,
                top: 0,
                right: 4,
                bottom: 2,
            },
            dpi: 96,
            bgra: vec![],
        },
    ];
    assert_eq!(stills[0].desktop_edge(2.0, 2.0), Some((-3, 2)));
    assert_eq!(stills[1].desktop_edge(2.0, 2.0), Some((2, 2)));
    assert_eq!(stills[1].desktop_edge(f64::NAN, 0.0), None);
    let selection = Rect {
        left: -2,
        top: 0,
        right: 3,
        bottom: 1,
    };
    assert_eq!(
        stills[0].bounds.crop(selection),
        Some(Rect {
            left: 4,
            top: 1,
            right: 6,
            bottom: 2
        })
    );
    assert_eq!(
        stills[1].bounds.crop(selection),
        Some(Rect {
            left: 0,
            top: 0,
            right: 3,
            bottom: 1
        })
    );
}
