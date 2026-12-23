use super::*;

#[test]
fn keys_preserve_clusters_and_selection_edges() {
    let (left, right, back, delete) = (0xff51, 0xff53, 0xff08, 0xffff);
    for cluster in ["e\u{301}", "👩🏽‍💻", "🇯🇵", "क्‍ष"] {
        let text = format!("a{cluster}z");
        let end = 1 + cluster.len();
        let inside = 1 + cluster.chars().next().unwrap().len_utf8();
        let key = |a, c, k, shift| key_range(&text, a, c, k, shift, false, None);
        assert_eq!(key(1, 1, right, false), (end, end));
        assert_eq!(key(end, end, left, true), (end, 1));
        assert_eq!(key(end, end, back, false), (1, end));
        assert_eq!(key(1, 1, delete, false), (1, end));
        for k in [back, delete] {
            assert_eq!(key(inside, inside, k, false), (1, end));
            assert_eq!(key(1, inside, k, false), (1, inside));
        }
        assert_eq!(key(0, end, left, false), (0, 0));
        assert_eq!(key(end, 0, right, false), (end, end));
        assert_eq!(key(end, 1, left, true), (end, 0));
    }
    assert_eq!(key_range("", 0, 0, back, false, false, None), (0, 0));
    assert_eq!(key_range("z", 1, 1, delete, false, false, None), (1, 1));
}

const FIELD: Target = Target {
    visit: 1,
    node: 2,
    generation: 3,
};

#[test]
fn seeded_field_selection_only_invalidates_changed_endpoints() {
    let mut editor = Editor {
        target: FIELD,
        session: 1,
        sent: 0,
        value: "aé".into(),
        anchor: 3,
        cursor: 3,
        scroll: Default::default(),
        history: Default::default(),
        compose: Default::default(),
        mark: None,
        reset: false,
        caret: Default::default(),
    };
    assert!(!editor.select(3, 3));
    assert!(editor.select(1, 3));
    assert!(!editor.select(1, 3));
    assert!(editor.select(3, 1));
    assert!(editor.select(3, 3));
    assert!(!editor.select(3, 3));
    let (a, c) = key_range(&editor.value, 3, 3, 0xffff, false, false, None);
    assert!(!editor.select(a, c));
}
const REPLACEMENT: Target = Target {
    generation: 4,
    ..FIELD
};

#[test]
fn seeded_tab_keeps_only_unacknowledged_edits() {
    assert!(keep_draft(7, 6, false));
    assert!(!keep_draft(7, 7, false));
    assert!(!keep_draft(7, 8, false));
    assert!(keep_draft(7, 7, true));
}

#[test]
fn seeded_keyboard_return_checks_field_and_value() {
    let current = |target, value, serial| resumable((FIELD, "abc"), (target, value), serial < 7);
    assert!(current(FIELD, "abc", 7));
    assert!(current(FIELD, "ab", 6));
    assert!(!current(FIELD, "", 7));
    assert!(!current(REPLACEMENT, "abc", 6));
}

#[test]
fn seeded_paging_keeps_the_destination_visible_without_wrapping() {
    let page = |k, top, i| page_rows(k, top, 600, 48, 1000, i).unwrap();
    assert_eq!(page(HOME, 47400, Some(999)), (0, 0));
    assert_eq!(page(END, 0, None), (47400, 999));
    assert_eq!(page(PAGE_DOWN, 0, None), (528, 11));
    assert_eq!(page(PAGE_DOWN, 0, Some(6)), (528, 17));
    assert_eq!(page(PAGE_UP, 528, Some(17)), (0, 6));
    assert_eq!(page(PAGE_UP, 0, Some(0)), (0, 0));
    assert_eq!(page(PAGE_DOWN, 47400, Some(999)), (47400, 999));
    assert_eq!(page(PAGE_DOWN, 569, Some(6)), (1097, 23));
    assert_eq!(page_rows(END, 0, 600, 48, 0, None), None);
    assert_eq!(page_rows(END, 0, 600, 48, 3, None), Some((0, 2)));
    assert_eq!(page_rows(PAGE_DOWN, 0, 36, 48, 3, None), Some((48, 1)));
    assert_eq!(page_rows(END, 0, 36, 48, 3, None), Some((108, 2)));
    assert_eq!(page_rows(PAGE_DOWN, 8, 36, 48, 3, Some(0)), Some((48, 1)));
    for h in [1, 36, 48, 65, 96, 181, 600] {
        for top in [0, 13, 48, 71, 102, 242] {
            for row in 0..13 {
                for key in [HOME, END, PAGE_UP, PAGE_DOWN] {
                    let (y, i) = page_rows(key, top, h, 48, 13, Some(row)).unwrap();
                    let screen = i as i32 * 48 - y;
                    assert!(i < 13 && (0..=624 - h).contains(&y));
                    // A taller row fills the viewport. End exposes its bottom.
                    let spare = h - 48;
                    assert!((spare.min(0)..=spare.max(0)).contains(&screen));
                }
            }
        }
    }
}

#[test]
fn seeded_word_keys_skip_punctuation_and_preserve_selections() {
    let s = "abc  def.ghi jkl";
    let (left, right, back, delete) = (0xff51, 0xff53, 0xff08, 0xffff);
    let word = |a, c, k, shift| key_range(s, a, c, k, shift, true, None);
    for (from, to) in [(15, 13), (13, 9), (9, 5), (5, 0), (0, 0)] {
        assert_eq!(word(from, from, left, false), (to, to));
        assert_eq!(word(from, from, back, false), (to, from));
    }
    for (from, to) in [(0, 3), (3, 8), (8, 12), (12, 16), (16, 16)] {
        assert_eq!(word(from, from, right, false), (to, to));
        assert_eq!(word(from, from, delete, false), (from, to));
    }
    assert_eq!(word(16, 13, left, true), (16, 9));
    assert_eq!(word(16, 9, right, true), (16, 12));
    assert_eq!(word(16, 13, left, false), (13, 13));
    assert_eq!(word(13, 16, right, false), (16, 16));
    assert_eq!(word(16, 13, delete, false), (16, 13));
    assert_eq!(word(3, 8, back, false), (3, 8));
}

#[test]
fn seeded_word_keys_follow_native_boundaries_in_utf8() {
    let s = "🚀 ok e\u{301}cole";
    let end = s.len();
    let start = "🚀 ok ".len();
    assert_eq!(
        key_range(s, end, end, 0xff08, false, true, None),
        (start, end)
    );
    assert_eq!(
        key_range(s, start, start, 0xff51, true, true, None),
        (start, "🚀 ".len())
    );
    assert_eq!(
        key_range(s, 0, 0, 0xffff, false, true, None),
        (0, "🚀 ok".len())
    );
    assert_eq!(
        key_range(s, start + 1, start + 1, 0xffff, false, true, None),
        (start, start + 3)
    );
    let text = "שלום עולם";
    let split = "שלום".len();
    assert_eq!(
        key_range(text, 0, 0, 0xff51, false, true, None),
        (split, split)
    );
    assert_eq!(key_range(text, 0, 0, 0xffff, false, true, None), (0, split));
    assert_eq!(
        key_range(text, text.len(), text.len(), 0xff08, false, true, None),
        (split + 1, text.len())
    );
}

#[test]
fn seeded_shift_click_extends_only_the_current_field() {
    let hit = Some(Hit::Control(FIELD));
    assert!(!extend_field(hit, FIELD, false, false));
    assert!(!extend_field(hit, FIELD, true, true));
    assert!(!extend_field(hit, REPLACEMENT, false, true));
    assert!(!extend_field(None, FIELD, false, true));
    assert!(extend_field(hit, FIELD, false, true));
}

#[test]
fn seeded_arrows_follow_the_field_direction_without_reversing_deletion() {
    let (left, right, back, delete) = (0xff51, 0xff53, 0xff08, 0xffff);
    for cluster in ["ש", "שׁ", "نَ"] {
        let text = format!("א{cluster}ב");
        let a = "א".len();
        let b = a + cluster.len();
        let end = text.len();
        let key =
            |anchor, cursor, k, shift| key_range(&text, anchor, cursor, k, shift, false, None);
        assert_eq!(key(end, end, right, false), (b, b));
        assert_eq!(key(b, b, right, false), (a, a));
        assert_eq!(key(a, a, left, true), (a, b));
        assert_eq!(key(b, b, right, true), (b, a));
        for (anchor, cursor) in [(a, b), (b, a)] {
            assert_eq!(key(anchor, cursor, left, false), (b, b));
            assert_eq!(key(anchor, cursor, right, false), (a, a));
        }
        assert_eq!(key(a, a, delete, false), (a, b));
        assert_eq!(key(b, b, back, false), (a, b));
        assert_eq!(key(end, end, left, false), (end, end));
        assert_eq!(key(0, 0, right, false), (0, 0));
    }
}

#[test]
fn seeded_arrows_follow_visual_stops_across_digits() {
    let canvas = cairo::ImageSurface::create(cairo::Format::Rgb24, 240, 40).unwrap();
    let ctx = cairo::Context::new(&canvas).unwrap();
    let line = pangocairo::functions::create_layout(&ctx);
    for (value, order) in [("ש123ד", [7, 5, 3, 4, 2, 0]), ("aאבגz", [0, 1, 5, 3, 7, 8])] {
        line.set_text(value);
        let key = |a, b, k, shift| key_range(value, a, b, k, shift, false, Some(&line));
        let (left, right) = (0xff51, 0xff53);
        for stops in order.windows(2) {
            let (a, b) = (stops[0], stops[1]);
            assert!(line.cursor_pos(a as i32).0.x() < line.cursor_pos(b as i32).0.x());
            assert_eq!(key(a, a, right, false), (b, b));
            assert_eq!(key(b, b, left, false), (a, a));
            assert_eq!(key(a, a, right, true), (a, b));
            assert_eq!(key(b, b, left, true), (b, a));
            for (anchor, cursor) in [(a, b), (b, a)] {
                assert_eq!(key(anchor, cursor, left, false), (a, a));
                assert_eq!(key(anchor, cursor, right, false), (b, b));
            }
            assert_eq!(key(a, b, 0xffff, false), (a, b));
        }
        let first = order[0];
        let last = order[5];
        assert_eq!(key(first, first, left, false), (first, first));
        assert_eq!(key(last, last, right, false), (last, last));
    }
}

#[test]
fn seeded_visual_stops_keep_clusters_and_track_unpainted_input() {
    let canvas = cairo::ImageSurface::create(cairo::Format::Rgb24, 240, 40).unwrap();
    let ctx = cairo::Context::new(&canvas).unwrap();
    let line = pangocairo::functions::create_layout(&ctx);
    for cluster in ["e\u{301}", "👩🏽‍💻", "🇯🇵", "क्‍ष"] {
        let text = format!("x{cluster}z");
        line.set_text(&text);
        let end = cluster.len() + 1;
        let go = |i, k| key_range(&text, i, i, k, false, false, Some(&line));
        assert_eq!(go(1, 0xff53), (end, end));
        assert_eq!(go(end, 0xff51), (1, 1));
    }
    line.set_text("old");
    let key = |at| key_range("ש123ד", at, at, 0xff53, false, false, Some(&line));
    assert_eq!(key(5), (3, 3));
    assert_eq!(key(3), (4, 4));
    assert_eq!(line.text().as_str(), "old");
}

#[test]
fn seeded_history_requires_an_unambiguous_shortcut() {
    for (symbol, mask, redo) in [
        ('z', 4, false),
        ('Z', 5, true),
        ('z', 5, true),
        ('Y', 4, true),
    ] {
        assert_eq!(history_key(symbol as u32, mask), Some(redo));
        for extra in [8, 64, 128] {
            assert_eq!(history_key(symbol as u32, mask | extra), None);
        }
    }
    for (symbol, mask) in [('z', 0), ('Z', 1), ('Y', 5), ('a', 4)] {
        assert_eq!(history_key(symbol as u32, mask), None);
    }
}
