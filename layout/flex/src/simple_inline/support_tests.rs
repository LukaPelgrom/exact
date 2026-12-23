use super::*;

#[test]
fn a_keyword_basis_stretch_size_or_intrinsic_limit_requires_general_sizing() {
    use LengthValue::{Auto, Keyword, Px};
    let stretch = Keyword(SizeKeyword::Stretch);
    let allowed = ALLOW_BLOCK | ALLOW_GRID | ALLOW_LEAF;
    for (width, min, max, basis, simple) in [
        (Px(100.), Auto, Auto, Auto, true),
        (stretch, Auto, Auto, Auto, false),
        (Px(100.), stretch, Auto, Auto, false),
        (
            Px(100.),
            Keyword(SizeKeyword::MinContent),
            Auto,
            Auto,
            false,
        ),
        (Px(100.), Auto, stretch, Auto, false),
        (Px(100.), Auto, Auto, stretch, false),
        (Px(100.), Auto, Auto, Keyword(SizeKeyword::Content), false),
    ] {
        let mut tree = SimpleTree::default();
        let flex = BoxStyle {
            display: Display::Flex,
            size: [width, Px(40.)],
            ..Default::default()
        };
        let root = tree.insert(None, flex.clone());
        let inner = tree.insert(
            Some(root),
            BoxStyle {
                size: [Px(40.), Px(20.)],
                min_size: [Auto, min],
                flex_basis: basis,
                ..flex
            },
        );
        tree.insert(
            Some(inner),
            BoxStyle {
                display: Display::Block,
                size: [Px(30.), Px(10.)],
                max_size: [max, Auto],
                ..Default::default()
            },
        );
        let arena = FragmentArena::default();
        let generation = tree.natural_gen().unwrap();
        let result = can_simple_flex_subtree(&tree, &arena, root, 32, allowed);
        assert_eq!(
            matches!(result, SubtreeCheck::Yes(_)),
            simple,
            "{width:?} {min:?} {max:?} {basis:?}"
        );
        assert_eq!(
            arena.natural_flag(root, generation, SIMPLE_FLEX_SLOT),
            Some(simple)
        );
        for node in [root, inner] {
            let arena = FragmentArena::default();
            let validate = |validated| {
                validate_flex_children(
                    &tree,
                    &arena,
                    node,
                    tree.style(node),
                    0,
                    tree.children(node),
                    None,
                    32,
                    allowed,
                    validated,
                    false,
                )
                .is_some()
            };
            let eligible = if node == root {
                min == Auto && basis == Auto
            } else {
                max == Auto
            };
            assert_eq!(validate(true), eligible);
            if width != stretch {
                let simple = if node == root { simple } else { max == Auto };
                assert_eq!(validate(false), simple);
                let kept = arena.natural_flag(node, generation, SIMPLE_FLEX_SLOT);
                assert_eq!(kept, Some(simple));
            }
        }
    }
}
