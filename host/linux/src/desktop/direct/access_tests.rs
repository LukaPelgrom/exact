use super::*;

fn plain_field(value: &str) -> Field {
    Field {
        run: NodeId(7),
        session: None,
        value: value.to_owned(),
        starts: unplaced(value)
            .into_iter()
            .map(|(i, _)| i)
            .chain([value.len()])
            .collect(),
    }
}

#[test]
fn seeded_scroll_updates_never_postpone_the_last_viewport() {
    let mut updates = ScrollUpdates::default();
    let start = Instant::now();
    let at = |ms| start + Duration::from_millis(ms);
    assert!(updates.publish(true, start));
    assert_eq!(updates.deadline(), None);
    for ms in [1, 8, 16, 31] {
        assert!(!updates.publish(true, at(ms)));
        assert_eq!(updates.deadline(), Some(at(32)));
    }
    assert!(updates.publish(true, at(32)));
    assert_eq!(updates.deadline(), None);
    assert!(!updates.publish(true, at(33)));
    assert!(updates.publish(false, at(34)));
    assert_eq!(updates.deadline(), None);
    assert!(updates.publish(true, at(35)));
}

#[test]
fn seeded_assistive_offsets_refuse_stale_and_partial_ranges() {
    let position = |id, n| TextPosition {
        node: NodeId(id),
        character_index: n,
    };
    let offsets =
        |anchor, focus| plain_field("aé😀c").selected_bytes(TextSelection { anchor, focus });
    assert_eq!(offsets(position(7, 3), position(7, 1)), Some((7, 1)));
    assert_eq!(offsets(position(7, 0), position(7, 4)), Some((0, 8)));
    assert_eq!(offsets(position(7, 2), position(7, 2)), Some((3, 3)));
    assert_eq!(offsets(position(6, 1), position(7, 3)), None);
    assert_eq!(offsets(position(7, 1), position(6, 3)), None);
    assert_eq!(offsets(position(7, 1), position(7, 5)), None);
}

#[test]
fn seeded_reading_words_uses_character_offsets_without_wrapping() {
    let starts = |s: &str| {
        let field = plain_field(s);
        let mut node = Node::new(Role::TextInput);
        let mut runs = Vec::new();
        field.expose(&mut node, None, unplaced(&field.value), &mut runs);
        let text = &runs[0].1;
        assert_eq!(text.character_lengths().len(), s.chars().count());
        text.word_starts().to_vec()
    };
    assert_eq!(starts("abc  def.ghi jkl"), [5, 9, 13]);
    assert_eq!(starts("🚀 ok e\u{301}cole  12"), [2, 5, 13]);
    assert_eq!(starts("שלום עולם"), [5]);
    assert!(starts("   ").is_empty());
    assert_eq!(starts(&format!("{} x", "é".repeat(253))), [254]);
}

#[test]
fn seeded_static_text_is_read_without_changing_button_or_field_names() {
    let text = named(Role::Label, "Hello world");
    assert_eq!(text.value(), Some("Hello world"));
    assert!(!text.supports_action(Request::Focus));
    let button = named(Role::Button, "Open");
    assert_eq!(button.label(), Some("Open"));
    assert!(button.supports_action(Request::Focus));
    assert!(button.supports_action(Request::Click));
    let mut field = named(Role::TextInput, "Title");
    field.set_value("草稿");
    assert_eq!(field.label(), Some("Title"));
    assert_eq!(field.value(), Some("草稿"));
    assert!(field.supports_action(Request::Focus));
    assert!(!field.supports_action(Request::Click));
}

#[test]
fn seeded_first_field_focus_is_distinct_from_window_updates() {
    let mut root = Node::new(Role::Window);
    root.set_bounds(accesskit::Rect::new(0., 0., 800., 600.));
    let controls = [NodeId(3), NodeId(4), NodeId(5)];
    root.set_children(controls);
    let mut nodes = Vec::new();
    group_fields(&mut root, &mut nodes, false);
    assert!(nodes.is_empty());
    assert_eq!(root.children(), controls);

    group_fields(&mut root, &mut nodes, true);
    assert_eq!(root.children(), [PANE]);
    assert_eq!(nodes.len(), 1);
    let (id, pane) = &nodes[0];
    assert_eq!(*id, PANE);
    assert_ne!(PANE, ROOT);
    assert_eq!(pane.role(), Role::Pane);
    assert_eq!(pane.children(), controls);
    assert_eq!(pane.bounds(), root.bounds());
    assert!(!pane.supports_action(Request::Focus));
}

#[test]
fn seeded_long_words_keep_offsets_across_accessible_runs() {
    let field = plain_field(&"Ideas ".repeat(64));
    let mut node = Node::new(Role::TextInput);
    let mut runs = Vec::new();
    field.expose(&mut node, None, unplaced(&field.value), &mut runs);
    assert_eq!(node.children(), [NodeId(7), NodeId(8)]);
    assert_eq!(runs[0].1.next_on_line(), Some(NodeId(8)));
    assert_eq!(runs[1].1.previous_on_line(), Some(NodeId(7)));
    assert_eq!(runs[0].1.word_starts().last(), Some(&252));
    assert_eq!(runs[1].1.word_starts().first(), Some(&3));
    let at = |id, n| TextPosition {
        node: NodeId(id),
        character_index: n,
    };
    let offsets = |anchor, focus| field.selected_bytes(TextSelection { anchor, focus });
    assert_eq!(offsets(at(7, 252), at(8, 3)), Some((252, 258)));
    assert_eq!(offsets(at(7, 256), at(8, 0)), None);
    assert_eq!(offsets(at(7, 1), at(9, 0)), None);
    let end = TextSelection {
        anchor: at(7, 255),
        focus: at(8, 0),
    };
    assert_eq!(plain_field(&"é".repeat(255)).selected_bytes(end), None);
    assert_eq!(
        plain_field(&"é".repeat(256)).selected_bytes(end),
        Some((510, 510))
    );
}

#[test]
fn seeded_mixed_selection_respects_each_run_and_its_neighbors() {
    let mut field = plain_field("abcאב");
    field.starts = vec![0, 3, 7];
    let span = |a, b| TextSelection {
        anchor: TextPosition {
            node: NodeId(8),
            character_index: a,
        },
        focus: TextPosition {
            node: NodeId(7),
            character_index: b,
        },
    };
    assert_eq!(field.selected_bytes(span(1, 1)), Some((5, 1)));
    assert_eq!(field.selected_bytes(span(0, 3)), Some((3, 3)));
    assert_eq!(field.selected_bytes(span(3, 1)), None);
    assert_eq!(field.selected_bytes(span(1, 4)), None);
}

#[test]
fn seeded_links_support_assistive_activation() {
    let link = pressable(exact_scene::Role::Link, "Read article");
    assert_eq!(link.role(), Role::Link);
    assert_eq!(
        pressable(exact_scene::Role::Button, "Open").role(),
        Role::Button
    );
    assert_eq!(link.label(), Some("Read article"));
    assert!(link.supports_action(Request::Focus));
    assert!(link.supports_action(Request::Click));
    let tab = pressable(exact_scene::Role::Tab, "Feed");
    assert!(tab.supports_action(Request::Click));
}
