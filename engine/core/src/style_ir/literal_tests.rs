#[test]
fn flex_factors_preserve_the_nonnegative_single_precision_range() {
    use literal::{value, Literal};
    let third = 1. / 3.;
    let remainder = 100. - third * 100. / third;
    for property in [StylePropId::FLEX_GROW, StylePropId::SHRINK] {
        let parse = |n| value(property, Literal::Number(n));
        for n in [0., remainder, f64::from(f32::MAX)] {
            assert_eq!(parse(n), Some(StyleValue::Factor((n as f32).to_bits())));
        }
        for n in [-f64::MIN_POSITIVE, f64::NAN, f64::INFINITY, f64::MAX] {
            assert_eq!(parse(n), None);
        }
    }
}

#[test]
fn letter_spacing_literals_parse_signed_lengths() {
    use literal::{value, Literal};
    use StyleValue as V;
    let factor = |n: f32| Some(V::Factor(n.to_bits()));
    let ls = |l| value(StylePropId::LETTER_SPACING, l);
    assert_eq!(ls(Literal::Str("normal")), factor(0.));
    assert_eq!(ls(Literal::Number(-0.5)), factor(-0.5));
    assert_eq!(ls(Literal::Str("2px")), factor(2.));
    assert_eq!(ls(Literal::Str("0.1em")), Some(V::Em(0.1f32.to_bits())));
    assert_eq!(ls(Literal::Str("0.2rem")), Some(V::Rem(0.2f32.to_bits())));
    assert_eq!(ls(Literal::Str(" -.5PX ")), factor(-0.5));
    assert_eq!(
        ls(Literal::Str("-0.2REM")),
        Some(V::Rem((-0.2f32).to_bits()))
    );
    assert_eq!(ls(Literal::Str("-2em")), Some(V::Em((-2f32).to_bits())));
    assert_eq!(ls(Literal::Str("2.px")), None);
    assert_eq!(ls(Literal::Number(f64::MAX)), None);
    assert_eq!(ls(Literal::Str("wide")), None);
}
