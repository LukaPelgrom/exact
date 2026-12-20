use super::*;
use crate::CoreTextShaper;
use exact_layout::{FontStyle, Shaper};

#[test]
fn a_variable_face_takes_each_weight_on_its_wght_axis() {
    let bytes = include_bytes!("../../../web/tests/fixtures/InterVariable.ttf");
    let mut shaper = CoreTextShaper::default();
    let fonts = &mut shaper.fonts;
    let base = CtFont::from_bytes(bytes, 16.).unwrap();
    // Preload the source in place of an app bundle. The shaper resolves every instance.
    let plain = fonts.push(base.postscript_name(), base);
    let source = "inter.ttf";
    fonts.bundled_face_ids.insert(source.into(), Some(plain.0));
    for (stack, alias, weight, weight_max) in [(8, "Brand", 350, 650), (9, "Pinned", 525, 525)] {
        fonts.register_custom_stack(stack, vec![StackMember::Family(alias.into())]);
        fonts.register_bundled_family(
            alias.into(),
            vec![BundledFaceSpec {
                source: source.into(),
                weight,
                weight_max,
                italic: false,
            }],
        );
    }

    let width = |fonts: &mut Fonts, id| {
        let attrs = CfDictionary::text_attributes(fonts.font(id), None);
        CtLine::from_attributed(&CfAttributedString::new(&CfString::of("Weight"), &attrs)).width()
    };
    for size in [16., 27.] {
        let mut face = |stack, weight| {
            let style = FontStyle {
                font: FontId::custom_stack(stack, false),
                weight,
                size,
                ..Default::default()
            };
            shaper.fallback("Weight", &style, Lang(0))[0].1
        };
        let ids = [350, 400, 525, 600, 650].map(|weight| face(8, weight));
        assert_eq!(face(8, 0), ids[1]);
        assert_eq!(face(8, 100), ids[0]);
        assert_eq!(face(8, 900), ids[4]);
        assert_eq!(face(9, 700), ids[2]);
        let widths = ids.map(|id| width(&mut shaper.fonts, id));
        assert_eq!(width(&mut shaper.fonts, plain.at_size(size)), widths[1]);
        assert!(
            widths.windows(2).all(|pair| pair[0] < pair[1]),
            "{widths:?}"
        );
        assert_eq!(shaper.fonts.variations.len(), 5);
        shaper.reset_session_caches();
    }
}
