use exact_vector::record::*;
use exact_windows_raster::{draw, Inks};

const RED: u32 = 0xff0000ff;
const BLUE: u32 = 0x0000ffff;

fn shape(geometry: Geometry) -> Shape {
    Shape {
        geometry,
        fill: Paint::None,
        fill_opacity: 1.,
        even_odd: false,
        stroke: Paint::None,
        stroke_opacity: 1.,
        width: 1.,
        cap: Cap::Butt,
        join: Join::Miter,
        miter: 4.,
        dashes: vec![],
        dash_offset: 0.,
    }
}

fn node(parent: Option<u16>, opacity: f32, shape: Option<Shape>) -> Node {
    Node {
        parent,
        transform: None,
        opacity,
        shape,
    }
}

fn record(nodes: Vec<Node>) -> Record {
    Record {
        view_box: Some([0., 0., 24., 24.]),
        nodes,
        ..Record::default()
    }
}

fn square(x: f32, y: f32, side: f32) -> Vec<Seg> {
    use Seg::*;
    let (r, b) = (x + side, y + side);
    vec![Move(x, y), Line(r, y), Line(r, b), Line(x, b), Close]
}

fn inks() -> Inks {
    Inks {
        current: BLUE,
        ..Inks::default()
    }
}

/// The colour at a point of the 24-unit view box, at `scale` pixels to a unit.
fn at(pixels: &[u32], scale: u32, x: f32, y: f32) -> u32 {
    let side = 24 * scale;
    pixels[((y * scale as f32) as u32 * side + (x * scale as f32) as u32) as usize]
}

#[test]
fn seeded_fill_stroke_dash_and_hole_cover_the_same_points_at_both_scales() {
    let mut ring = square(2., 2., 8.);
    ring.extend(square(4., 4., 4.));
    let hole = Shape {
        fill: Paint::Color {
            light: RED,
            dark: BLUE,
        },
        even_odd: true,
        ..shape(Geometry::Path(ring))
    };
    let line = |y, dashes| Shape {
        stroke: Paint::Current,
        width: 2.,
        dashes,
        ..shape(Geometry::Path(vec![Seg::Move(2., y), Seg::Line(22., y)]))
    };
    let art = record(vec![
        node(None, 1., Some(hole)),
        node(None, 1., Some(line(14., vec![]))),
        node(None, 1., Some(line(20., vec![4., 4.]))),
    ]);
    for scale in [1, 2] {
        let pixels = draw(&art, &inks(), (24 * scale, 24 * scale)).unwrap();
        let at = |x, y| at(&pixels, scale, x, y);
        assert_eq!((at(3., 3.), at(6., 6.), at(11., 3.)), (RED, 0, 0));
        assert_eq!((at(5., 13.), at(5., 14.), at(5., 15.5)), (BLUE, BLUE, 0));
        // Four units drawn, four left out.
        assert_eq!((at(4., 20.), at(8., 20.), at(12., 20.)), (BLUE, 0, BLUE));
        let covered: f32 = pixels.iter().map(|p| (p & 255) as f32 / 255.).sum();
        let area = covered / (scale * scale) as f32;
        assert!((area - (48. + 40. + 24.)).abs() < 0.5, "{area}");
    }
}

#[test]
fn seeded_a_colour_change_leaves_the_shape_alone() {
    let mark = |fill| {
        record(vec![node(
            None,
            1.,
            Some(Shape {
                fill,
                ..shape(ellipse())
            }),
        )])
    };
    fn ellipse() -> Geometry {
        Geometry::Ellipse {
            cx: 12.,
            cy: 12.,
            rx: 9.,
            ry: 9.,
        }
    }
    let coverage = |pixels: Vec<u32>| pixels.iter().map(|p| p & 255).collect::<Vec<_>>();
    let one = draw(&mark(Paint::Current), &inks(), (48, 48)).unwrap();
    assert_eq!(one[24 * 48 + 24], BLUE);
    let pair = Paint::Color {
        light: BLUE,
        dark: RED,
    };
    let night = Inks {
        dark: true,
        ..inks()
    };
    let two = draw(&mark(pair), &night, (48, 48)).unwrap();
    assert_eq!(two[24 * 48 + 24], RED);
    let bound = Inks {
        bound: vec![RED],
        ..inks()
    };
    let three = draw(&mark(Paint::Row(0)), &bound, (48, 48)).unwrap();
    assert_eq!(three, two);
    assert_eq!(coverage(one), coverage(two));
}

#[test]
fn seeded_a_group_fades_as_one_layer_and_moves_its_children() {
    let red = Shape {
        fill: Paint::Current,
        ..shape(Geometry::Path(square(0., 0., 8.)))
    };
    let mut group = node(None, 0.5, None);
    group.transform = Some([1., 0., 0., 1., 8., 8.]);
    let art = record(vec![
        group,
        node(Some(0), 1., Some(red.clone())),
        node(Some(0), 1., Some(red.clone())),
        node(None, 1., Some(red)),
    ]);
    let pixels = draw(&art, &inks(), (24, 24)).unwrap();
    let alpha = |x, y| at(&pixels, 1, x, y) & 255;
    // The two squares in the group overlap, so separate fades would give three quarters.
    assert_eq!((alpha(4., 4.), alpha(20., 20.)), (255, 0));
    assert!((127..=128).contains(&alpha(12., 12.)));
}

#[test]
fn a_view_box_fits_its_box() {
    let fill = Shape {
        fill: Paint::Current,
        ..shape(Geometry::Path(square(0., 0., 24.)))
    };
    let mut art = record(vec![node(None, 1., Some(fill))]);
    let covered = |art: &Record| {
        let pixels = draw(art, &inks(), (48, 24)).unwrap();
        pixels[..48].iter().filter(|&&p| p == BLUE).count()
    };
    assert_eq!(covered(&art), 24);
    art.align = Align::None;
    assert_eq!(covered(&art), 48);
    art.view_box = Some([0., 0., 0., 24.]);
    assert_eq!(draw(&art, &inks(), (48, 24)), None);
}
