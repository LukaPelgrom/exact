use super::*;

#[test]
fn seeded_field_tail_stops_after_one_cell_of_overhang() {
    let tail = "Wi界é i";
    let text = format!("{}{tail}", "hidden ".repeat(8));
    for (secure, shown) in [(false, tail), (true, "******")] {
        let end = font::width(shown) as i32 + 1;
        assert_eq!(field_tail(&text, end - 16, secure), (tail, end));
        assert_eq!(field_tail(tail, end, secure), (tail, end));
    }
}

#[test]
fn seeded_bitmap_batch_falls_back_in_the_middle_of_a_line() {
    let mut frame = Frame::new(40, 18, GROUND);
    let clip = Clip::to(frame.bounds());
    let mut quads = Vec::new();
    let first = Rect {
        x: 0,
        y: 0,
        w: 1,
        h: 1,
    };
    assert!(solid(&mut quads, first, SQUARE, clip, INK));
    quads.resize(MAX_QUADS - 1, quads[0]);
    let mut expected = frame.clone();
    expected.fill(first, SQUARE, clip, INK);
    expected.text("AB", 2, 0, 1, clip, INK);
    let mut slot = Some(&mut quads);
    caption::<true>(&mut frame, &mut slot, "AB", (2, 0), 1, clip, INK);
    assert!(slot.is_none() && quads.is_empty());
    assert_eq!(frame, expected);
}

#[test]
fn seeded_distant_text_skips_wrap_but_keeps_visible_overflow() {
    let collect = |text: &str, white_space, scale, top, y, h| {
        let label = Label {
            id: 0,
            text,
            rect: Rect::new(0, top, 2, 1),
            width: 2,
            clip: Clip::to(Rect::new(0, y, 2, h)),
            ink: INK,
            button: false,
            white_space,
            break_words: false,
        };
        let mut lines = Vec::new();
        wrapped_for_paint(label, scale, |line, _, _| lines.push(line.to_owned()));
        lines
    };
    use exact_scene::text::WhiteSpace::*;
    let height = font::LINE as i32 * 2;
    for space in [Normal, Nowrap, Pre, PreLine, PreWrap] {
        for text in ["a b c", "\n\nA", " \n\n x  ", "ä 文 x", ""] {
            let mut lines = Vec::new();
            font::each_line(text, Some(1), space, false, &mut |line, _| {
                lines.push(line.to_owned());
                true
            });
            let last = lines.len() as i32 * height;
            assert_eq!(collect(text, space, 2, -last, -1, 1), lines);
            assert!(collect(text, space, 2, -400_000, 0, 1).is_empty());
            assert_eq!(collect(text, space, 2, 0, 0, height), lines[..1]);
            let two = &lines[..lines.len().min(2)];
            assert_eq!(collect(text, space, 2, 0, 0, height + 1), two);
        }
    }
    assert_eq!(collect("\n\nA", Pre, 2, -3 * height + 1, 0, 1).len(), 3);
    assert!(!collect("x", Pre, u32::MAX, i32::MIN, i32::MAX, 1).is_empty());
}
