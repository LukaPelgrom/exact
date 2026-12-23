use super::{
    wire::{wl_registry, Surface},
    xrgb,
};

wayland_client::delegate_noop!(Surface: ignore wl_registry::WlRegistry);

#[test]
fn seeded_xrgb_rejects_swapped_channels_and_an_extra_frame_copy() {
    let pixels = [0xff12_3456, 0xff98_76ab];
    let expected = [0x56, 0x34, 0x12, 0xff, 0xab, 0x76, 0x98, 0xff];
    let accepts = |bytes: &[u8]| {
        bytes == expected
            && (cfg!(target_endian = "big") || bytes.as_ptr() == pixels.as_ptr().cast())
    };
    assert!(!accepts(&pixels.map(u32::to_be_bytes).concat()));
    if cfg!(target_endian = "little") {
        assert!(!accepts(&expected));
    }
    assert!(accepts(&xrgb(&pixels)));
    assert!(xrgb(&[]).is_empty());
}

#[test]
fn seeded_disabled_repeat_removes_the_wake_deadline() {
    use std::time::{Duration, Instant};

    let mut held = Some((103, Instant::now()));
    let period = (Duration::from_millis(300), Duration::from_millis(40));
    assert_eq!(super::repeat_info(25, 300, &mut held), Some(period));
    assert!(held.is_some());
    assert_eq!(super::repeat_info(0, 300, &mut held), None);
    assert!(
        held.is_none(),
        "a past deadline makes an idle display poll continuously"
    );
    assert_eq!(super::repeat_info(25, 300, &mut held), Some(period));
    assert!(held.is_none(), "re-enabling repeat resurrected the old key");
}

// Drive the real pointer dispatcher with a private socket. The server never
// advertises cursor shapes. Each entry serial must still get an image.
#[test]
fn seeded_pointer_without_shapes_gets_a_cursor_on_each_entry() {
    use super::{wire::*, Output};
    use std::io::Read;
    use std::os::unix::net::UnixStream;
    use wayland_client::Proxy;

    let (client, mut server) = UnixStream::pair().unwrap();
    let conn = Connection::from_socket(client).unwrap();
    let q = conn.new_event_queue::<Surface>();
    let h = q.handle();
    let registry = conn.display().get_registry(&h, ());
    let compositor: wl_compositor::WlCompositor = registry.bind(1, 4, &h, ());
    let shm = registry.bind(2, 1, &h, ());
    let base = registry.bind(3, 1, &h, ());
    let seat: wl_seat::WlSeat = registry.bind(4, 5, &h, ());
    let pointer = seat.get_pointer(&h, ());
    let window = compositor.create_surface(&h, ());
    let shell = Shell {
        compositor,
        shm,
        base,
        shapes: None,
    };
    let output = Output {
        waiting: false,
        scale: 1,
        shown_scale: 1,
    };
    let mut state = Surface::open("Test", "app.test", shell, window.clone(), output, &h);
    for serial in [7, 19] {
        let enter = wl_pointer::Event::Enter {
            serial,
            surface: window.clone(),
            surface_x: 20.,
            surface_y: 24.,
        };
        Surface::event(&mut state, &pointer, enter, &(), &conn, &h);
        let leave = wl_pointer::Event::Leave {
            serial: serial + 1,
            surface: window.clone(),
        };
        Surface::event(&mut state, &pointer, leave, &(), &conn, &h);
    }
    conn.flush().unwrap();
    server.set_nonblocking(true).unwrap();
    let mut bytes = Vec::new();
    let error = server.read_to_end(&mut bytes).unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::WouldBlock);
    let words = bytes
        .chunks_exact(4)
        .map(|x| u32::from_ne_bytes(x.try_into().unwrap()))
        .collect::<Vec<_>>();
    let mut cursors = Vec::new();
    let mut attached = Vec::new();
    let mut committed = Vec::new();
    let mut words = &words[..];
    while !words.is_empty() {
        let size = (words[1] >> 16) as usize / 4;
        let message = &words[..size];
        match (message[0], message[1] & 65535) {
            (id, 0) if id == pointer.id().protocol_id() => cursors.push((message[2], message[3])),
            (surface, 1) if size == 5 && message[2] != 0 => attached.push(surface),
            (surface, 6) if size == 2 && attached.contains(&surface) => committed.push(surface),
            _ => {}
        }
        words = &words[size..];
    }
    assert_eq!(cursors.len(), 2);
    let surface = cursors[0].1;
    assert_ne!(surface, 0);
    assert_ne!(surface, window.id().protocol_id());
    assert_eq!(committed, [surface]);
    assert_eq!(cursors, [(7, surface), (19, surface)]);
}
