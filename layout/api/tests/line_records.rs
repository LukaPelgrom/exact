use exact_layout::*;

/// Interns `records` whole: every poll of the lookup, under an unlimited budget.
fn intern(arena: &FragmentArena, records: Vec<LineRecord>) -> LinesId {
    let mut lookup = LineIntern::of(records);
    loop {
        if let Some(id) = arena.poll_lines(&mut lookup, &mut Budget::new(u32::MAX)) {
            return id;
        }
    }
}

#[test]
fn typed_lines_preserve_the_canonical_payload_and_refuse_changed_fields() {
    let u = LayoutUnit::from_raw;
    let mut record = LineRecord {
        bytes: 1..2,
        source: 3..4,
        origin: LayoutPoint { x: u(5), y: u(6) },
        height: u(7),
        baseline: u(8),
        used: u(9),
        forced: true,
        text_ranges: vec![],
        selection_extension: None,
        glyphs: vec![LineGlyph {
            glyph: Glyph {
                id: 11,
                cluster: 12,
                advance: 13.,
                x_offset: -0.,
                y_offset: 15.,
            },
            face: 16,
            source: 17..18,
            position: LayoutPoint { x: u(19), y: u(20) },
        }],
        inline_extent: [u(-21), u(22)],
        atomics: vec![LineAtomic {
            node: NodeKey {
                index: 23,
                generation: 24,
            },
            source: 25..26,
            bounds: LayoutRect {
                x: u(27),
                y: u(28),
                width: u(29),
                height: u(30),
            },
        }],
    };
    let mut bytes = Vec::new();
    for n in [1u64, 2, 3, 4] {
        bytes.extend(n.to_le_bytes());
    }
    for n in [5i32, 6, 7, 8, 9] {
        bytes.extend(n.to_le_bytes());
    }
    bytes.push(1);
    bytes.extend(1u64.to_le_bytes());
    for n in [
        11,
        12,
        16,
        13f32.to_bits(),
        (-0f32).to_bits(),
        15f32.to_bits(),
    ] {
        bytes.extend(n.to_le_bytes());
    }
    for n in [17u64, 18] {
        bytes.extend(n.to_le_bytes());
    }
    for n in [19i32, 20, -21, 22] {
        bytes.extend(n.to_le_bytes());
    }
    bytes.extend(1u64.to_le_bytes());
    for n in [23u32, 24] {
        bytes.extend(n.to_le_bytes());
    }
    for n in [25u64, 26] {
        bytes.extend(n.to_le_bytes());
    }
    for n in [27i32, 28, 29, 30] {
        bytes.extend(n.to_le_bytes());
    }
    let encode = |line: &LineRecord| {
        let mut out = Vec::new();
        line.encode_into(&mut out);
        out
    };
    assert_eq!(encode(&record), bytes);
    let mut extended = record.clone();
    extended.selection_extension = Some(LineSelectionExtension {
        source: 3..4,
        advance: u(-32),
    });
    let mut extension_bytes = bytes.clone();
    extension_bytes[52] |= 4;
    extension_bytes.extend(3u64.to_le_bytes());
    extension_bytes.extend(4u64.to_le_bytes());
    extension_bytes.extend((-32i32).to_le_bytes());
    assert_eq!(encode(&extended), extension_bytes);
    let mut with_break = record.clone();
    with_break.text_ranges.push(LineTextRange {
        character: '\n',
        source: 30..31,
        position: LayoutPoint { x: u(32), y: u(33) },
        width: u(0),
    });
    let mut extended = bytes.clone();
    extended[52] |= 2;
    extended.extend(1u64.to_le_bytes());
    extended.extend(u32::from('\n').to_le_bytes());
    extended.extend(30u64.to_le_bytes());
    extended.extend(31u64.to_le_bytes());
    for n in [32i32, 33, 0] {
        extended.extend(n.to_le_bytes());
    }
    assert_eq!(encode(&with_break), extended);
    for change in [0, 1, 2] {
        let mut wrong = record.clone();
        match change {
            0 => wrong.glyphs[0].source.start += 1,
            1 => wrong.atomics[0].bounds.y = u(0),
            _ => wrong.atomics.clear(),
        }
        assert_ne!(encode(&wrong), bytes);
    }
    let arena = FragmentArena::default();
    let first = intern(&arena, vec![record.clone()]);
    record.glyphs[0].glyph.x_offset = 0.;
    assert_ne!(
        intern(&arena, vec![record]),
        first,
        "signed zero is a different bit pattern"
    );
}

fn glyph(id: u32) -> LineGlyph {
    LineGlyph {
        glyph: Glyph {
            id,
            cluster: 0,
            advance: 1.,
            x_offset: 0.,
            y_offset: 0.,
        },
        face: 0,
        source: 0..1,
        position: LayoutPoint::default(),
    }
}

/// One line of the glyphs `ids`.
fn line(ids: impl Iterator<Item = u32>) -> Vec<LineRecord> {
    vec![LineRecord {
        glyphs: ids.map(glyph).collect(),
        ..Default::default()
    }]
}

/// A lookup's candidate and its place in it are the arena's it began in, and its polls
/// are all that arena's (LLP 1186 §3.1): a development build refuses the first poll in
/// another, so a caller that alternates two arenas is told at once.
#[test]
#[cfg(debug_assertions)]
fn a_lookup_is_polled_in_the_arena_it_began_in() {
    let (first, second) = (FragmentArena::default(), FragmentArena::default());
    intern(&first, line(0..600));
    intern(&second, line(0..600));
    let mut lookup = LineIntern::of(line(0..600));
    assert!(first.poll_lines(&mut lookup, &mut Budget::new(1)).is_none());
    assert!(first.poll_lines(&mut lookup, &mut Budget::new(1)).is_none());
    let call = std::panic::AssertUnwindSafe(|| {
        let _ = second.poll_lines(&mut lookup, &mut Budget::new(1));
    });
    let refusal = std::panic::catch_unwind(call).expect_err("nothing refused the call");
    assert_eq!(
        refusal.downcast_ref(),
        Some(&"a lookup of lines polled in another arena than it began in")
    );
}

/// A hash that has taken one part of a line with no glyph is no longer the empty
/// one, and says so: a block that moves its lines after hashing a part of them
/// starts the hash again by that answer.
#[test]
fn a_hash_that_has_taken_a_part_of_a_glyphless_line_is_not_empty() {
    let record = LineRecord {
        text_ranges: vec![
            LineTextRange {
                character: '\n',
                source: 0..1,
                position: LayoutPoint::default(),
                width: LayoutUnit::ZERO,
            };
            3
        ],
        ..Default::default()
    };
    let mut hash = LinesHash::default();
    assert!(hash.is_empty());
    let mut one = 1;
    assert!(!hash.add_part(&record, &mut one));
    assert_ne!(hash.finish(), LinesHash::default().finish());
    assert!(!hash.is_empty());
}

/// A poll of a lookup takes one charge whatever budget it is offered (LLP 1186 §3.1),
/// and leaves the rest unspent: a line of 1,000 glyphs offered without its hash,
/// 1,002 parts to take at 256 a charge, is interned in four polls offered every unit
/// as it is offered one.
#[test]
fn a_poll_of_a_lookup_takes_one_charge_whatever_its_budget() {
    let polls = |units: u32| {
        let arena = FragmentArena::default();
        let mut lookup = LineIntern::of(line(0..1_000));
        let mut taken = 0;
        loop {
            taken += 1;
            let mut budget = Budget::new(units);
            let found = arena.poll_lines(&mut lookup, &mut budget);
            assert_eq!(budget.remaining, units - 1);
            if found.is_some() {
                return taken;
            }
        }
    };
    assert_eq!((polls(1), polls(u32::MAX)), (4, 4));
}

#[test]
fn shape_paragraph_from_matches_char_by_char_push_hash_and_eq() {
    let cases = [
        "",
        "a",
        "Plain ASCII paragraph with punctuation: -123, a/b, 100%!",
        &"The quick brown fox jumps over the lazy dog. ".repeat(64),
        "Mixed café naïve 日本語 한국어 🚀\r\n\t",
    ];
    for text in cases {
        let mut pushed = ShapeParagraph::with_capacity(text.len());
        for ch in text.chars() {
            pushed.push(ch);
        }
        let from_str = ShapeParagraph::from(text);
        let from_string = ShapeParagraph::from(text.to_owned());
        assert_eq!(from_str.hash(), pushed.hash(), "str hash for {text:?}");
        assert_eq!(
            from_string.hash(),
            pushed.hash(),
            "String hash for {text:?}"
        );
        assert_eq!(from_str, pushed);
        assert_eq!(from_string, pushed);
        assert_eq!(from_str.as_str(), text);
    }
}
