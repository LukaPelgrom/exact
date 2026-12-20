use super::*;

fn paint(g: &mut Definition) -> Gradient {
    g.paint(Matrix::IDENTITY, 1., &mut Allowance::unlimited())
        .unwrap()
}

#[test]
fn seeded_premultiplied_interpolation_does_not_match_canvas() {
    let mut g = Definition::new(Kind::Linear {
        from: [0., 0.],
        to: [1., 0.],
    });
    g.add(0., [1., 0., 0., 0.]);
    g.add(1., [0., 0., 1., 1.]);
    let expected = [0.25, 0., 0.25, 0.5];
    let check = |color| color == expected;
    assert!(check(paint(&mut g).color(0, 0)));
    assert!(!check([0., 0., 0.5, 0.5]));
}

#[test]
fn duplicate_stop_order_and_mutation_preserve_earlier_draws() {
    let mut g = Definition::new(Kind::Linear {
        from: [0., 0.],
        to: [1., 0.],
    });
    let red = [1., 0., 0., 1.];
    let green = [0., 1., 0., 1.];
    g.add(0.5, red);
    let before = paint(&mut g);
    let same = paint(&mut g);
    assert!(Arc::ptr_eq(&before.stops, &same.stops));
    g.add(0.5, green);
    assert_eq!(paint(&mut g).color(0, 0), green);
    assert_eq!(before.color(0, 0), red);
}

#[test]
fn radial_paints_the_latest_circle_and_no_color_outside_the_cone() {
    let radial = Kind::Radial {
        from: [0., 0., 1.],
        to: [4., 0., 1.],
    };
    // Pixel centres (0.5, 0.5) and (0.5, 2.5) at paint points (1, 0) and (1, 2).
    let inverse = Matrix::new(1., 0., 0., 1., 0.5, -0.5);
    let prepared = PreparedKind::new(radial, inverse);
    assert_eq!(prepared.offset(0, 0), Some(0.5));
    assert_eq!(prepared.offset(0, 2), None);
}

#[test]
fn seeded_global_alpha_scales_a_gradient_after_interpolation() {
    let mut g = Definition::new(Kind::Linear {
        from: [0., 0.],
        to: [2., 0.],
    });
    g.add(0., [1., 0., 0., 0.5]);
    g.add(1., [0., 0., 1., 1.]);
    let faint = g
        .paint(Matrix::IDENTITY, 0.25, &mut Allowance::unlimited())
        .unwrap();
    let check = |c: Rgba| c == [0.117_187_5, 0., 0.039_062_5, 0.156_25];
    assert!(check(faint.color(0, 0)), "{:?}", faint.color(0, 0));
    // Dropping the global alpha.
    assert!(!check(paint(&mut g).color(0, 0)));
}

/// One 8-bit channel as the store rounds it.
fn byte(v: f32) -> u8 {
    (v * 255.).round() as u8
}

#[test]
fn seeded_the_dither_matrix_offsets_each_of_64_pixels_once() {
    let mut seen: Vec<_> = (0..64)
        .map(|i| (dither(i % 8, i / 8) * 128.).round() as i32)
        .collect();
    seen.sort();
    assert_eq!(seen, (0..64).map(|m| 2 * m - 63).collect::<Vec<_>>());
    // The pattern repeats every eight pixels in each direction.
    assert_eq!(dither(3, 5), dither(11, 13));
    // A pixel the pinned browser stores as red 78 (radial, red to blue, at
    // 9,7): undithered it rounds to 79.
    let mut g = Definition::new(Kind::Radial {
        from: [24., 20., 4.],
        to: [29., 28., 35.],
    });
    g.add(0., [1., 0., 0., 1.]);
    g.add(1., [0., 0., 1., 1.]);
    let g = paint(&mut g);
    assert_eq!(byte(g.sample(9, 7)[0]), 78);
    assert_eq!(byte(g.color(9, 7)[0]), 79, "the seed: no dither");
}

#[test]
fn seeded_conic_angles_follow_the_browser_polynomial() {
    for (x, y) in [
        (1., 0.),
        (1., 1.),
        (0., 1.),
        (-1., 1.),
        (-1., -2.),
        (3., -1.),
    ] {
        let exact =
            (y as f64).atan2(x as f64).rem_euclid(std::f64::consts::TAU) / std::f64::consts::TAU;
        assert!((f64::from(unit_angle(x, y)) - exact).abs() < 3e-5);
    }
    // A pixel the pinned browser stores as blue 69 (conic from 2/3 radian
    // at 32,32, red to blue, at 13,49); the exact angle rounds to 70.
    let mut g = Definition::new(Kind::Conic {
        angle: 2. / 3.,
        center: [32., 32.],
    });
    g.add(0., [1., 0., 0., 1.]);
    g.add(1., [0., 0., 1., 1.]);
    let g = paint(&mut g);
    assert_eq!(byte(g.sample(13, 49)[2]), 69);
    let exact = ((49.5f64 - 32.).atan2(13.5 - 32.) - 2. / 3.).rem_euclid(std::f64::consts::TAU)
        / std::f64::consts::TAU;
    let seed = (exact as f32 + dither(13, 49) / 255.) * 255.;
    assert_eq!(seed.round() as u8, 70, "the seed: the exact angle");
}

#[test]
fn a_zero_length_linear_gradient_paints_nothing() {
    let mut g = Definition::new(Kind::Linear {
        from: [20., 20.],
        to: [20., 20.],
    });
    g.add(0., [1., 0., 0., 1.]);
    g.add(1., [0., 0., 1., 1.]);
    assert_eq!(paint(&mut g).sample(3, 4), [0.; 4]);
}

#[test]
fn seeded_an_unbounded_operator_samples_the_gradient_as_an_8_bit_layer() {
    let mut g = Definition::new(Kind::Linear {
        from: [0., 0.],
        to: [50., 0.],
    });
    g.add(0., [1., 0.2, 0., 0.3]);
    g.add(1., [0., 0.5, 1., 0.9]);
    let mut shade = paint(&mut g);
    let stepped = |shade: &Gradient| {
        (0..50).all(|x| shade.sample(x, 3).iter().all(|c| (c * 255.).fract() == 0.))
    };
    assert!(!stepped(&shade), "the seed: no layer");
    shade.layer = true;
    assert!(stepped(&shade));
}

#[test]
fn seeded_a_line_whose_squared_length_overflows_single_precision_keeps_its_parameter() {
    let mut g = Definition::new(Kind::Linear {
        from: [-1e20, 0.],
        to: [1e20, 0.],
    });
    g.add(0., [1., 0., 0., 1.]);
    g.add(1., [0., 0., 1., 1.]);
    // Pixels near the origin sit at the line's middle: purple.
    let [r, _, b, _] = paint(&mut g).color(3, 3);
    assert!((r - 0.5).abs() < 0.01 && (b - 0.5).abs() < 0.01, "{r} {b}");
    // The seed: the squared length in single precision is infinite, so its
    // reciprocal is zero and every pixel would take the first stop.
    let (dx, dy) = (2e20f32, 0f32);
    assert_eq!(1. / (dx * dx + dy * dy).sqrt(), 0.);
}

#[test]
fn seeded_a_pixel_centre_on_a_radius_zero_circle_takes_its_parameter() {
    let mut g = Definition::new(Kind::Radial {
        from: [10.5, 10.5, 5.],
        to: [10.5, 10.5, 20.],
    });
    g.add(0., [1., 0., 0., 1.]);
    g.add(1., [0., 0., 1., 1.]);
    // The pixel whose centre is the circles' centre is the padded first
    // stop, as the browser paints it; the seed, a root of radius zero
    // dropped, would leave it transparent.
    assert_eq!(paint(&mut g).color(10, 10), [1., 0., 0., 1.]);
    assert_ne!(paint(&mut g).color(10, 10), [0.; 4]);
}
