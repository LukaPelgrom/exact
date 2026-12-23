use super::*;

#[test]
fn seeded_compose_consumes_only_complete_text_in_its_editor() {
    unsafe extern "C" {
        fn xkb_compose_table_new_from_buffer(
            context: Handle,
            data: *const u8,
            len: usize,
            locale: *const std::ffi::c_char,
            format: u32,
            flags: u32,
        ) -> Option<Handle>;
    }
    // Isolate these sequences from the user's locale and Compose file.
    let rules = "<dead_acute> <e> : \"é\"\n<Multi_key> <o> <e> : \"œλ\"\n";
    // SAFETY: XKB reads this bounded UTF-8 buffer before returning its own table.
    let state = unsafe {
        let ctx = xkb_context_new(0).unwrap();
        let table = xkb_compose_table_new_from_buffer(
            ctx,
            rules.as_ptr(),
            rules.len(),
            c"C".as_ptr(),
            1,
            0,
        );
        xkb_context_unref(ctx);
        let table = table.unwrap();
        let state = xkb_compose_state_new(table, 0);
        xkb_compose_table_unref(table);
        Compose {
            state: Some(state.unwrap()),
            accent: None,
        }
    };
    let mut slot = state;
    let key = |symbol| Key {
        symbol,
        text: char::from_u32(symbol).filter(|_| symbol < 0xfe00),
        shift: false,
        control: false,
        reserved: false,
    };
    let mut feed = |symbol| slot.feed(&key(symbol));
    assert_eq!(feed(0xfe51).as_deref(), Some(""));
    assert_eq!(feed(0xffe1), None);
    let mut other = Compose::default();
    assert_eq!(other.feed(&key(101)), None);
    assert!(other.state.is_none());
    assert_eq!(feed(101).as_deref(), Some("é"));
    assert_eq!(feed(101), None);
    for (symbol, consumed) in [(0xff1b, true), (0xff08, true), (0xff50, false)] {
        assert_eq!(feed(0xfe51).as_deref(), Some(""));
        assert_eq!(feed(symbol).as_deref(), consumed.then_some(""));
        assert_eq!(feed(101), None);
    }
    for (symbol, expected) in [
        (120, "x\u{301}"),
        (113, "q\u{301}"),
        (97, "á"),
        (0xe9, "é\u{301}"),
    ] {
        assert_eq!(feed(0xfe51).as_deref(), Some(""));
        assert_eq!(feed(0xffe1), None);
        assert_eq!(feed(symbol).as_deref(), Some(expected));
        assert_eq!(feed(101), None);
    }
    assert_eq!(feed(0xff20).as_deref(), Some(""));
    assert_eq!(feed(113).as_deref(), Some(""));
    assert_eq!(feed(101), None);
    assert_eq!(feed(0xff20).as_deref(), Some(""));
    assert_eq!(feed(111).as_deref(), Some(""));
    assert_eq!(feed(101).as_deref(), Some("œλ"));
    assert_eq!(feed(0xfe51).as_deref(), Some(""));
    let table_state = slot.state;
    slot.cancel();
    assert_eq!(slot.feed(&key(101)), None);
    assert_eq!(slot.state, table_state);
    assert_eq!(slot.feed(&key(0xfe51)).as_deref(), Some(""));
    assert_eq!(slot.feed(&key(101)).as_deref(), Some("é"));
}
