//! A cleared block's floor reaches its descendants in the same formatting
//! context: a grandchild whose negative margin would carry it above the
//! float's edge stops there, and one that stays below keeps its margin
//! (CSS 2.2 §§8.3.1 and 9.5.2). The child between them is already past the
//! floor by its own padding or border in most of these controls.
use super::inline::{browser_matches_capture, compare, matches_browser};
use crate::{
    document::Node,
    property::{Border, Extent, Length, Property as P, Size},
};
use exact_layout::{ClearSide, Direction, FloatSide};

const FAMILY: &str = "cleared-nested-negative-descendant";

pub(super) fn controls() -> Vec<(String, Node)> {
    let mut cases = Vec::new();
    for direction in [Direction::Ltr, Direction::Rtl] {
        for prior in [0, 23] {
            for padding in [0, 7] {
                for (name, between) in [
                    ("plain", vec![]),
                    ("40px padding", vec![P::PaddingTop(Extent::Px(40))]),
                    ("160px padding", vec![P::PaddingTop(Extent::Px(160))]),
                    ("3px border", vec![P::BorderTop(Border(3))]),
                ] {
                    for (top, height) in [(-3, 97), (-97, 19), (-179, 251)] {
                        let float = Node::default()
                            .with(P::Float(FloatSide::InlineStart))
                            .with(P::Width(Size::Px(53)))
                            .with(P::Height(Size::Px(143)));
                        let grandchild = Node::default()
                            .with(P::MarginTop(Length::Px(top)))
                            .with(P::Height(Size::Px(height)));
                        let mut child = Node {
                            children: vec![grandchild],
                            ..Node::default()
                        };
                        for rule in &between {
                            child.set(rule.clone());
                        }
                        let cleared = Node {
                            children: vec![child],
                            ..Node::default()
                        }
                        .with(P::Clear(ClearSide::InlineStart))
                        .with(P::PaddingTop(Extent::Px(padding)));
                        let root = Node {
                            children: vec![
                                float,
                                Node::default().with(P::Height(Size::Px(prior))),
                                cleared,
                                Node::default().with(P::Height(Size::Px(7))),
                            ],
                            ..Node::default()
                        }
                        .with(P::Width(Size::Px(367)))
                        .with(P::Direction(direction));
                        cases.push((
                            format!("{direction:?} {prior}px prior {padding}px padding {name} grandchild {top}px top {height}px"),
                            root,
                        ));
                    }
                }
            }
        }
    }
    cases
}

#[test]
#[ignore = "requires the pinned browser and font"]
fn browser_cleared_nested_negative_descendant_matches_capture() {
    browser_matches_capture(FAMILY, &controls());
}

#[test]
fn cleared_nested_negative_descendant_matches_browser() {
    matches_browser(FAMILY, &controls());
}

/// Seed: a grandchild below the floor whose negative margin is dropped.
#[test]
fn seeded_dropped_margin_below_the_floor_is_refused() {
    let cases = controls();
    let name = "Ltr 0px prior 0px padding 160px padding grandchild -97px top 19px";
    let index = std::cell::Cell::new(0);
    let differences = compare(FAMILY, &cases, |frames| {
        let current = index.get();
        index.set(current + 1);
        if cases[current].0 == name {
            frames[4].as_mut().unwrap().rect[1] += 97 * 64;
        }
    });
    let (_, result) = differences.iter().find(|(case, _)| case == name).unwrap();
    let edge = result.difference.as_ref().unwrap();
    assert_eq!((edge.node, edge.edge), (4, "y"));
}
