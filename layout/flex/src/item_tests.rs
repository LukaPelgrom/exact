use super::*;

#[test]
fn walking_a_parent_preserves_a_fixed_width_childs_classification() {
    let mut tree = SimpleTree::default();
    let flex = BoxStyle {
        display: Display::Flex,
        ..BoxStyle::default()
    };
    let parent = tree.insert(None, flex.clone());
    let child = tree.insert(
        Some(parent),
        BoxStyle {
            size: [LengthValue::Px(17.), LengthValue::Auto],
            ..flex
        },
    );
    tree.insert(
        Some(child),
        BoxStyle {
            display: Display::Block,
            ..Default::default()
        },
    );
    let arena = FragmentArena::default();
    assert!(!natural_width_item(&tree, &arena, child, tree.style(child)));
    assert!(natural_width_item(
        &tree,
        &arena,
        parent,
        tree.style(parent)
    ));
    assert!(!natural_width_item(&tree, &arena, child, tree.style(child)));
}

#[test]
fn intrinsic_children_require_a_width_measurement() {
    let mut tree = SimpleTree::default();
    let column = tree.insert(
        None,
        BoxStyle {
            display: Display::Flex,
            flex_direction: FlexDirection::Column,
            ..Default::default()
        },
    );
    let block = BoxStyle {
        display: Display::Block,
        ..Default::default()
    };
    let child = tree.insert(Some(column), block.clone());
    let arena = FragmentArena::default();
    let eligible = |tree: &SimpleTree| natural_width_item(tree, &arena, column, tree.style(column));
    assert!(eligible(&tree));
    let intrinsic = [
        LengthValue::Keyword(SizeKeyword::MinContent),
        LengthValue::Auto,
    ];
    for style in [
        BoxStyle {
            size: intrinsic,
            ..block.clone()
        },
        BoxStyle {
            min_size: intrinsic,
            ..block.clone()
        },
        BoxStyle {
            max_size: intrinsic,
            ..block
        },
    ] {
        tree.set_style(child, style);
        assert!(!eligible(&tree));
    }
}

#[test]
fn a_column_refit_needs_a_measured_minimum_even_when_max_content_fits() {
    use LengthValue::{Auto, Percent, Px};
    let parent = BoxStyle {
        display: Display::Flex,
        flex_direction: FlexDirection::Column,
        align_items: AlignItems::FlexStart,
        size: [Px(200.), Auto],
        ..Default::default()
    };
    let mut tree = SimpleTree::default();
    let root = tree.insert(None, parent.clone());
    let space = ConstraintSpace::root([Available::MaxContent; 2], EnvRevision(0));
    for (minimum, maximum, max_only) in [
        (Auto, Auto, true),
        (Auto, Px(100.), true),
        (Auto, Percent(0.8), false),
        (Percent(0.2), Auto, false),
    ] {
        let style = BoxStyle {
            flex_wrap: FlexWrap::Balance,
            size: [Auto; 2],
            min_size: [Auto, minimum],
            max_size: [Auto, maximum],
            ..parent.clone()
        };
        let node = tree.insert(Some(root), style.clone());
        let calc = tree.calc_table();
        let c = Container::new(&parent, &space, calc).unwrap();
        let item = Item::new(node, &parent, &style, &c, calc, false).unwrap();
        assert_eq!(
            item.fit_reads_max_content_first(&style, &c, calc),
            max_only,
            "{minimum:?} {maximum:?}"
        );
    }
}
