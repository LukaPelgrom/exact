use super::*;

#[test]
fn seeded_field_hit_uses_bytes_and_the_whole_cluster() {
    let value = "àe\u{301}界";
    assert_eq!(cursor_byte(value, 0, 1), Some(2));
    assert_eq!(cursor_byte(value, 2, 0), Some(2));
    assert_eq!(cursor_byte(value, 2, 2), Some(5));
    assert_eq!(cursor_byte(value, 5, 1), Some(8));
    assert_eq!(cursor_byte(value, 8, 0), Some(8));
    assert_eq!(cursor_byte(value, 1, 0), None);
    assert_eq!(cursor_byte(value, 8, 1), None);
    assert_eq!(cursor_byte(value, -1, 0), None);
}

#[test]
fn seeded_click_maps_the_visible_composition_to_the_stored_selection() {
    let hit = |shown: &str, i| committed_hit("aé😀c", shown, Some(("仮名", 1, 7)), i);
    let value = "aé😀c";
    let unchanged = |i| committed_hit(value, value, Some(("é😀", 1, 7)), i);
    assert_eq!(
        (unchanged(3), unchanged(7), hit(value, 3)),
        (Some(1), Some(7), None)
    );
    assert_eq!(hit("a仮名c", 0), Some(0));
    assert_eq!(hit("a仮名c", 4), Some(1));
    assert_eq!(hit("a仮名c", 7), Some(7));
    assert_eq!(hit("a仮名c", 8), Some(8));
    assert_eq!(hit("a仮名c", 2), None);
    assert_eq!(hit("a仮称c", 7), None);
    assert_eq!(hit("b仮名c", 0), None);
    assert_eq!(hit("a仮名d", 8), None);
    assert_eq!(
        committed_hit("ac", "a仮名c", Some(("仮名", 1, 1)), 8),
        Some(2)
    );
    assert_eq!(committed_hit("ac", "a仮名c", None, 8), None);
    assert_eq!(committed_hit("ac", "ac", None, 1), Some(1));
}

fn placed(layout: &pango::Layout, value: &str) -> Vec<(usize, accesskit::Node)> {
    Field {
        layout: layout.clone(),
        x: -8,
        y: 3,
    }
    .locate(value)
    .unwrap_or_default()
}

#[test]
fn seeded_long_words_place_each_run_from_its_own_leading_edge() {
    let canvas = cairo::ImageSurface::create(cairo::Format::Rgb24, 240, 40).unwrap();
    let ctx = Canvas::new(&canvas).unwrap();
    let layout = layout(&ctx);
    for (letter, rtl) in [("H", false), ("א", true)] {
        let value = letter.repeat(256);
        layout.set_text(&value);
        let runs = placed(&layout, &value);
        assert_eq!(runs.len(), 2);
        for ((_, run), count) in runs.iter().zip([255, 1]) {
            let positions = run.character_positions().unwrap();
            assert_eq!(positions.len(), count);
            assert_eq!(positions[0], 0.);
            assert_eq!(run.character_widths().unwrap().len(), count);
        }
        let first = runs[0].1.bounds().unwrap();
        let last = runs[1].1.bounds().unwrap();
        let (left, right) = if rtl { (last, first) } else { (first, last) };
        assert_eq!(left.x0, -8.);
        assert_eq!(left.x1, right.x0);
        assert!(right.x1 > right.x0);
    }
}

#[test]
fn seeded_accessible_characters_respect_direction_and_reject_old_text() {
    let canvas = cairo::ImageSurface::create(cairo::Format::Rgb24, 240, 40).unwrap();
    let ctx = Canvas::new(&canvas).unwrap();
    let layout = layout(&ctx);
    for (value, rtl) in [("abcé", false), ("שלום", true)] {
        layout.set_text(value);
        let runs = placed(&layout, value);
        assert_eq!(runs.len(), 1);
        let run = &runs[0].1;
        assert_eq!(run.bounds().unwrap().x0, -8.);
        assert_eq!(run.character_widths().unwrap().len(), value.chars().count());
        assert_eq!(
            run.text_direction(),
            Some(if rtl {
                accesskit::TextDirection::RightToLeft
            } else {
                accesskit::TextDirection::LeftToRight
            })
        );
    }
    layout.set_text("abcאב");
    assert!(placed(&layout, "old").is_empty());
    assert!(placed(&layout, "abcבא").is_empty());
}

#[test]
fn seeded_single_run_preserves_caption_pixels_and_declines_clipping() {
    let run = text::Run::opening(16, 0xacead1ff);
    for scale in [1., 1.25, 2.] {
        let image = || cairo::ImageSurface::create(cairo::Format::Rgb24, 800, 96).unwrap();
        let (mut expected, mut drawn) = (image(), image());
        {
            let a = Canvas::new(&expected).unwrap();
            let b = Canvas::new(&drawn).unwrap();
            for c in [&a, &b] {
                c.scale(scale, scale);
            }
            let label = layout(&a);
            label.set_attributes(Some(&run.attributes()));
            let probe = layout(&b);
            probe.set_attributes(Some(&run.attributes()));
            let mut latin = Latin::new(&probe, run).unwrap();
            let narrow = Rect::new(0, 0, 3, 48);
            let wide = Rect::new(0, 0, 399, 48);
            assert!(Latin::new(&probe, text::Run::opening(16, 0xfacede80)).is_none());
            for title in ["A valid title 9", "Checking ffi 44", "AV T 145"] {
                assert!(!latin.draw(&b, narrow, true, title));
                let integral = latin.glyphs.width() % pango::SCALE == 0;
                let reused = latin.draw(&b, wide, false, title);
                assert_eq!(reused, integral);
                if !reused {
                    probe.set_width(wide.w * pango::SCALE);
                    probe.set_text(title);
                    caption(&b, &probe, wide);
                }
                label.set_width(wide.w * pango::SCALE);
                label.set_text(title);
                caption(&a, &label, wide);
            }
        }
        assert!(drawn.data().unwrap()[..] == expected.data().unwrap()[..]);
    }
}

#[test]
fn seeded_row_slots_share_analysis_but_keep_caption_state_local() {
    let image = ImageSurface::create(Rgb24, 800, 96).unwrap();
    let ctx = Canvas::new(&image).unwrap();
    let run = text::Run::opening(16, 0xacead1ff);
    for count in [2, 16] {
        let mut next = row_slots(&ctx, run);
        let first = next();
        first.layout.set_width(48 * pango::SCALE);
        first.layout.set_text("א");
        for _ in 1..count {
            let mut row = next();
            assert_eq!(row.layout.context(), first.layout.context());
            assert_ne!(row.layout, first.layout);
            assert!(row.layout.text().is_empty());
            assert_eq!(row.layout.width(), -1);
            let latin = row.latin.as_mut().unwrap();
            assert_eq!(latin.glyphs.num_glyphs(), 0);
            assert!(latin.draw(&ctx, Rect::new(0, 0, 799, 48), true, "First ffi 5"));
            assert!(latin.glyphs.num_glyphs() > 0);
        }
        assert_eq!(first.layout.text().as_str(), "א");
        assert_eq!(first.latin.unwrap().glyphs.num_glyphs(), 0);
        let other = row_slots(&ctx, run)();
        assert_ne!(other.layout.context(), first.layout.context());
        first.layout.context().changed();
        assert_ne!(first.layout.context().serial(), first.serial);
        assert_eq!(other.layout.context().serial(), other.serial);
    }
}

#[test]
fn seeded_accessible_characters_place_both_directions_on_one_line() {
    let canvas = cairo::ImageSurface::create(cairo::Format::Rgb24, 240, 40).unwrap();
    let ctx = Canvas::new(&canvas).unwrap();
    let layout = layout(&ctx);
    let value = "abcאב";
    layout.set_text(value);
    let runs = placed(&layout, value);
    assert_eq!(runs.iter().map(|r| r.0).collect::<Vec<_>>(), [0, 3]);
    let left = &runs[0].1;
    let right = &runs[1].1;
    assert_eq!(left.bounds().expect("Latin range").x0, -8.);
    assert_eq!(left.bounds().unwrap().x1, right.bounds().unwrap().x0);
    assert_eq!(left.character_widths().unwrap().len(), 3);
    assert_eq!(right.character_widths().unwrap().len(), 2);
    assert_eq!(
        left.text_direction(),
        Some(accesskit::TextDirection::LeftToRight)
    );
    assert_eq!(
        right.text_direction(),
        Some(accesskit::TextDirection::RightToLeft)
    );
}
