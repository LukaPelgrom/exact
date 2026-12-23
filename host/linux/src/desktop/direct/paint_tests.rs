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
fn seeded_list_cover_requires_every_pixel() {
    let port = Rect::new(0, 0, 300, 120);
    let cover = |scale, clip, top, rows| covers(port, scale, clip, top, 48, rows);
    assert!(cover(ONE, port, 24, 3));
    assert!(cover(2 * ONE, port, 0, 3));
    assert!(!cover(ONE, port, 25, 3));
    assert!(!cover(ONE, port, 0, 2));
    assert!(!cover(ONE, Rect::new(1, 0, 299, 120), 0, 3));
    assert!(!cover(ONE * 5 / 4, port, 0, 3));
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
fn seeded_strip_preserves_overlap_and_rejects_large_shifts() {
    for height in 1..=23i32 {
        let width = 7;
        let mut source = Vec::new();
        for i in 0..height * width * 4 {
            source.push((i % 251) as u8);
        }
        for delta in -height - 2..=height + 2 {
            let mut data = source.clone();
            assert!(shift(&mut data, width as u32, height as u32, delta, || false).is_none());
            assert_eq!(data, source);
            let strip = shift(&mut data, width as u32, height as u32, delta, || true);
            if delta == 0 || delta.abs() * 2 >= height {
                assert_eq!(data, source);
                assert!(strip.is_none());
                continue;
            }
            let (start, end) = strip.unwrap();
            for row in 0..height {
                let old = row + delta;
                assert_eq!((start..end).contains(&row), (0..height).contains(&old));
                if (0..height).contains(&old) {
                    let line = |i: i32| (i * width * 4) as usize..((i + 1) * width * 4) as usize;
                    assert_eq!(data[line(row)], source[line(old)]);
                }
            }
        }
    }
}

#[test]
fn seeded_strip_rejects_overhanging_or_stale_ink() {
    let image = cairo::ImageSurface::create(cairo::Format::Rgb24, 800, 96).unwrap();
    let ctx = Canvas::new(&image).unwrap();
    let run = text::Run::opening(16, 0xacead1ff);
    let label = layout(&ctx);
    label.set_attributes(Some(&run.attributes()));
    let mut latin = Latin::new(&label, run).unwrap();
    assert!(latin.draw(&ctx, Rect::new(0, 0, 399, 48), true, "Test gj"));
    let mut slot = Slot {
        run,
        serial: label.context().serial(),
        layout: label,
        latin: Some(latin),
        bounded: None,
    };
    assert!(slot.fits(48));
    slot.bounded = None;
    assert!(!slot.fits(4));
    slot.bounded = Some(false);
    assert!(!slot.fits(48));
    slot.bounded = None;
    assert!(slot.fits(48));
    slot.layout.context().changed();
    assert!(!slot.fits(48));
}

#[test]
fn seeded_strip_repaints_both_partial_rows() {
    // Moving the bottom of a large glyph on screen must also redraw its top.
    let top = Rect::new(0, -23, 800, 48);
    let whole = Rect::new(0, 481, 800, 48);
    let edge = Rect::new(0, 505, 800, 48);
    assert!(!retained(None, whole));
    let forward = Some((0, 529));
    assert!(!retained(forward, top));
    assert!(retained(forward, whole));
    assert!(!retained(forward, edge));
    let back = Some((71, 600));
    assert!(!retained(back, Rect::new(0, 48, 800, 48)));
    assert!(retained(back, Rect::new(0, 71, 800, 48)));
    assert!(!retained(back, Rect::new(0, 576, 800, 48)));
}

#[cfg(feature = "wayland-routes")]
#[test]
fn seeded_title_keeps_clear_of_back_without_drifting() {
    let title = |width| header_title(Rect::new(0, 0, width, LINE_HEIGHT), 80);
    let wide = title(800);
    assert_eq!(wide.x * 2 + wide.w, 800);
    assert_eq!(title(140), Rect::new(80, 0, 60, LINE_HEIGHT));
    assert!(title(80).is_empty());
}

#[test]
fn seeded_ground_owns_the_received_pixels() {
    let pixels = vec![34, 51, 68, 255, 17, 34, 51, 255];
    let source = pixels.as_ptr();
    let Ground::Image(image) = Ground::new(Background::Pixels(pixels), (2, 1)).unwrap() else {
        panic!("different colors require an image");
    };
    image
        .with_data(|data| assert_eq!(data.as_ptr(), source))
        .unwrap();
    let solid = Background::Pixels(vec![80, 90, 100, 255]);
    assert!(matches!(
        Ground::new(solid, (2, 1)),
        Ok(Ground::Solid([80, 90, 100, 255]))
    ));
    let short = Background::Pixels(vec![1; 7]);
    assert!(Ground::new(short, (2, 1)).is_err());
}

#[test]
fn seeded_control_layouts_share_only_the_paint_context() {
    let surface = ImageSurface::create(Rgb24, 320, 80).unwrap();
    let canvas = Canvas::new(&surface).unwrap();
    let mut template = None;
    let field = control_layout(&canvas, &mut template);
    field.set_single_paragraph_mode(true);
    field.set_text("Draft");
    let caption = control_layout(&canvas, &mut template);
    assert_eq!(caption.context(), field.context());
    assert!(caption.text().is_empty());
    assert!(!caption.is_single_paragraph_mode());
    caption.set_width(90 * pango::SCALE);
    caption.set_text("Updated");
    assert_eq!(field.width(), -1);
    assert_eq!(field.text().as_str(), "Draft");
    let next = control_layout(&canvas, &mut None);
    assert_ne!(field.context(), next.context());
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

#[test]
fn seeded_scaled_ground_covers_the_outer_pixels_on_every_repaint() {
    let pixel = 0xff74285du32.to_ne_bytes();
    let pixels = pixel.repeat(16);
    let ground = Ground::new(Background::Pixels(pixels), (4, 4)).unwrap();
    for n in [4, 5, 6, 8] {
        let canvas = ImageSurface::create(Rgb24, n, n).unwrap();
        let ctx = Canvas::new(&canvas).unwrap();
        ctx.scale(f64::from(n) / 4., f64::from(n) / 4.);
        for old in [0xff00ffff, 0xffffffff] {
            color(&ctx, old);
            ctx.paint().unwrap();
            ground.paint(&ctx, 0).unwrap();
            canvas
                .with_data(|data| {
                    for px in data.chunks_exact(4) {
                        assert_eq!(
                            u32::from_ne_bytes(px.try_into().unwrap()) & 0xffffff,
                            0x74285d
                        );
                    }
                })
                .unwrap();
        }
    }
}
