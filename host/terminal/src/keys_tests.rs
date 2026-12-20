use super::*;

#[test]
fn kitty_replies_and_releases_do_not_move_focus() {
    let mut decoder = Decoder::new();
    assert!(decoder.feed(b"\x1b[?9u\x1b[9;2:3u\x1b[1;1:3B").is_empty());
    let back = [TermInput::Key(Key::BackTab)];
    assert_eq!(decoder.feed(b"\x1b[9;2:1u"), back);
    assert_eq!(decoder.feed(b"\x1b[27;2;9~"), back);
    assert_eq!(
        decoder.feed(b"\x1b[1;1:2B"),
        [TermInput::Key(Key::Named("ArrowDown"))]
    );
}

#[test]
fn a_sideways_wheel_is_no_click_and_held_modifiers_keep_the_wheel_direction() {
    let mut decoder = Decoder::new();
    for button in [66, 67, 66 + 4, 67 + 16] {
        let events = decoder.feed(format!("\x1b[<{button};5;3M").as_bytes());
        assert!(events.is_empty(), "button {button} decoded as {events:?}");
    }
    for (button, kind) in [
        (64 + 8, MouseKind::WheelUp),
        (65 + 16, MouseKind::WheelDown),
        (4, MouseKind::Down),
    ] {
        assert_eq!(
            decoder.feed(format!("\x1b[<{button};5;3M").as_bytes()),
            [TermInput::Mouse(MouseEvent {
                col: 4,
                row: 2,
                kind
            })],
            "button {button}"
        );
    }
}

#[test]
fn decoder_handles_trailing_escape_split_csi_and_ss3() {
    let mut dec = Decoder::new();
    let mut evs = dec.feed(b"iAB\x7f!\r\x1b");
    assert!(dec.has_pending_escape(), "trailing 0x1b waits for timeout");
    evs.extend(dec.flush_escape());
    assert!(!dec.has_pending_escape());
    assert_eq!(
        evs,
        vec![
            TermInput::Key(Key::Char('i')),
            TermInput::Key(Key::Char('A')),
            TermInput::Key(Key::Char('B')),
            TermInput::Key(Key::Named("Backspace")),
            TermInput::Key(Key::Char('!')),
            TermInput::Key(Key::Named("Enter")),
            TermInput::Key(Key::Named("Escape")),
        ]
    );

    // Split CSI across reads: `0x1b` then `[A` -> ArrowUp (no spurious Escape).
    assert!(dec.feed(b"\x1b").is_empty());
    assert!(dec.has_pending_escape());
    assert_eq!(dec.feed(b"[A"), vec![TermInput::Key(Key::Named("ArrowUp"))]);
    assert!(!dec.has_pending_escape());

    // Double Escape + timeout -> 2 Escapes.
    let mut dbl = dec.feed(b"\x1b\x1b");
    dbl.extend(dec.flush_escape());
    assert_eq!(
        dbl,
        vec![
            TermInput::Key(Key::Named("Escape")),
            TermInput::Key(Key::Named("Escape")),
        ]
    );

    // SS3 application-mode arrow keys and F1..F4 (no literal P/Q/R/S leaked).
    assert_eq!(
        dec.feed(b"\x1bOA\x1bOB\x1bOP\x1bOQ\x1bOR\x1bOS\x1bOZ"),
        vec![
            TermInput::Key(Key::Named("ArrowUp")),
            TermInput::Key(Key::Named("ArrowDown")),
            TermInput::Key(Key::Named("F1")),
            TermInput::Key(Key::Named("F2")),
            TermInput::Key(Key::Named("F3")),
            TermInput::Key(Key::Named("F4")),
        ]
    );

    // CSI 1;2R is Shift+F3 when no cursor-position query is pending, and CursorPos when expected.
    assert_eq!(
        dec.feed(b"\x1b[1;2R"),
        vec![TermInput::Key(Key::Chord("Shift+F3".into()))]
    );
    dec.set_expect_cursor_pos(true);
    assert_eq!(
        dec.feed(b"\x1b[1;2R"),
        vec![TermInput::CursorPos { row: 1, col: 2 }]
    );
    dec.set_expect_cursor_pos(false);

    // Single-chunk bracketed paste containing ESC ESC and ESC CR must not emit Escape or Alt+Enter.
    let pasted = dec.feed(b"\x1b[200~hi\x1b\x1b\x1b\rbye\x1b[201~");
    assert_eq!(pasted, vec![TermInput::Paste("hi\nbye".into())]);

    // Unterminated huge paste is capped at MAX_PASTE_BYTES.
    let mut dec2 = Decoder::new();
    let mut huge = Vec::from(&b"\x1b[200~"[..]);
    huge.resize(huge.len() + MAX_PASTE_BYTES + 1024, b'x');
    huge.extend_from_slice(b"\x1b[201~");
    let capped = dec2.feed(&huge);
    match capped.as_slice() {
        [TermInput::Paste(s)] => assert_eq!(s.len(), MAX_PASTE_BYTES),
        other => panic!("expected single capped paste, got {other:?}"),
    }
}

#[test]
fn kitty_keypad_and_function_keys_are_named_and_never_typed() {
    let mut decoder = Decoder::new();
    for (bytes, key) in [
        ("\x1b[57414u", Key::Named("Enter")),
        ("\x1b[57417u", Key::Named("ArrowLeft")),
        ("\x1b[57418u", Key::Named("ArrowRight")),
        ("\x1b[57419u", Key::Named("ArrowUp")),
        ("\x1b[57420u", Key::Named("ArrowDown")),
        ("\x1b[57421u", Key::Named("PageUp")),
        ("\x1b[57422u", Key::Named("PageDown")),
        ("\x1b[57423u", Key::Named("Home")),
        ("\x1b[57424u", Key::Named("End")),
        ("\x1b[57426;5u", Key::Chord("Control+Delete".into())),
        ("\x1b[P", Key::Named("F1")),
        ("\x1b[1;2Q", Key::Chord("Shift+F2".into())),
        ("\x1b[11~", Key::Named("F1")),
        ("\x1b[12~", Key::Named("F2")),
        ("\x1b[13~", Key::Named("F3")),
        ("\x1b[14~", Key::Named("F4")),
        ("\x1b[S", Key::Named("F4")),
    ] {
        assert_eq!(
            decoder.feed(bytes.as_bytes()),
            [TermInput::Key(key)],
            "{bytes:?}"
        );
    }
    // Menu has no name here.
    assert!(decoder.feed(b"\x1b[57363u").is_empty());
}

/// Alacritty sends kitty key numbers even for keypad digits.
#[test]
fn kitty_keypad_digits_and_signs_type_their_text() {
    let typed = |bytes: &str| Decoder::new().feed(bytes.as_bytes());
    for (code, c) in (57399..).zip("0123456789./*-+".chars()) {
        assert_eq!(
            typed(&format!("\x1b[{code}u")),
            [TermInput::Key(Key::Char(c))]
        );
    }
    for (bytes, key) in [
        ("\x1b[57415u", Key::Char('=')),
        ("\x1b[57416u", Key::Char(',')),
        // Num Lock leaves the text unchanged on press and repeat.
        ("\x1b[57404;129u", Key::Char('5')),
        ("\x1b[57404;129:2u", Key::Char('5')),
        ("\x1b[57404;5u", Key::Ctrl('5')),
        ("\x1b[57413;3u", Key::Chord("Alt++".into())),
    ] {
        assert_eq!(typed(bytes), [TermInput::Key(key)], "{bytes:?}");
    }
    // A release types nothing.
    assert_eq!(typed("\x1b[57404;1:3u"), []);
}

#[test]
fn xterm_private_cursor_sequences_keep_their_modifiers() {
    assert_eq!(
        Decoder::new().feed(b"\x1b[>1;5A\x1b[>6;2~"),
        [
            TermInput::Key(Key::Chord("Control+ArrowUp".into())),
            TermInput::Key(Key::Chord("Shift+PageDown".into())),
        ]
    );
}

#[test]
fn xterm_graphics_replies_and_scroll_commands_are_not_f4() {
    assert_eq!(Decoder::new().feed(b"\x1b[?1;0;256S\x1b[2S"), []);
}

#[test]
fn xterm_modify_other_keys_preserves_private_use_text() {
    assert_eq!(
        Decoder::new().feed(b"\x1b[27;1;57414~"),
        [TermInput::Key(Key::Char('\u{e046}'))]
    );
}
