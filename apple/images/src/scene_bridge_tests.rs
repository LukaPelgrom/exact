use super::*;
use exact_core_scene as core;

#[test]
fn companion_moves_text_and_preserves_every_shared_side() {
    struct Fill(core::Sides);
    impl core::Visit for Fill {
        fn side<R: core::Side>(&mut self) {
            R::of_mut(&mut self.0).insert(1, (R::default(), R::TABLE.name().to_owned()));
        }
    }
    let mut fill = Fill(core::Sides::default());
    core::each_side(&mut fill);
    let mut core = core::Tables {
        sides: fill.0,
        ..Default::default()
    };
    core.sides.roles.get_mut(&1).unwrap().0.state = 5;
    for (id, _) in core::Kind::SPELLINGS.split(' ').enumerate() {
        let node = core::Node {
            node: id as u32,
            kind: id as u32,
            x: 1.25,
            ..Default::default()
        };
        core.items.push(core::Item {
            node,
            children: vec![7],
        });
    }
    let text = core.sides.texts[&1].1.as_ptr();
    let expected = serde_json::to_value(&core.sides).unwrap();
    let shown = convert_tables(core, vec![], &[], true);
    assert_eq!(shown.items.len(), core::Kind::SPELLINGS.split(' ').count());
    for (item, name) in shown.items.iter().zip(core::Kind::SPELLINGS.split(' ')) {
        assert_eq!(scene::Kind::of(item.node.kind).unwrap().name(), name);
        assert_eq!(item.node.x, 1.25);
        assert_eq!(item.children, [7]);
    }
    let actual = serde_json::to_value(&shown.sides).unwrap();
    for (name, rows) in expected.as_object().unwrap() {
        assert_eq!(&actual[name], rows, "{name}");
    }
    assert_eq!(shown.sides.texts[&1].1.as_ptr(), text, "copied text");
}
