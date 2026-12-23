use super::*;

fn output(waiting: usize, urgent: bool) -> Output {
    Output {
        #[cfg(feature = "wayland-fields")]
        clipboard: None,
        viewport: None,
        waiting,
        urgent,
        parallel: false,
    }
}

#[test]
fn seeded_opening_keeps_the_first_worker_response_ready() {
    let mut normal = output(0, false);
    assert!(normal.request_frame(false));
    assert!(normal.request_frame(true));
    let mut parallel = output(0, false);
    parallel.parallel = true;
    assert!(!parallel.request_frame(true));
    assert!(!parallel.request_frame(true));
    assert!(!parallel.request_frame(false));
    assert!(parallel.request_frame(false));
    parallel.waiting = 2;
    assert!(!parallel.request_frame(false));
}

#[test]
fn seeded_click_combines_focus_and_reply_without_stalling() {
    assert!(output(0, false).defer_focus(true, false, false));
    assert!(!output(0, false).defer_focus(false, false, false));
    assert!(!output(1, false).defer_focus(true, false, false));
    assert!(!output(0, false).defer_focus(true, true, false));
    assert!(!output(0, false).defer_focus(true, false, true));
    assert!(!output(0, true).defer_focus(true, false, false));
    // An idle compositor can fire a callback before the action returns.
    // During that gap a reply, scroll or timeout can draw, but focus alone waits.
    assert!(!output(0, false).ready(true, false));
    assert!(output(0, false).ready(true, true));
    assert!(output(0, true).ready(true, false));
    assert!(output(0, false).ready(false, false));
    assert!(!output(1, false).ready(true, true));
    assert!(!output(1, false).ready(false, true));
    assert!(!output(1, false).ready(true, false));
    assert!(output(1, true).ready(false, false));
    assert!(!output(2, true).ready(false, true));
    assert!(!output(2, true).ready(true, true));
}

#[test]
fn seeded_edit_reply_can_follow_the_local_field_frame() {
    let mut output = output(1, false);
    output.on_reply(8, 8, false);
    assert!(!output.ready(false, true));
    output.on_reply(8, 0, false);
    assert!(!output.urgent);
    output.on_reply(8, 9, true);
    assert!(!output.ready(false, true));
    output.on_reply(8, 9, false);
    assert!(output.ready(false, true));
    output.on_reply(9, 9, true);
    assert!(output.urgent);
    output.waiting = 2;
    assert!(!output.ready(false, true));
}

#[test]
fn seeded_redraw_erases_old_controls_only_on_matching_pages() {
    let size = (800, 600);
    let old = Some(((0, 8, size), Rect::new(20, 5, 80, 10)));
    let moved = Rect::new(10, 20, 50, 20);
    let next = Some(((0, 8, size), moved));
    assert_eq!(redraw(old, next, size), Some(Rect::new(10, 5, 90, 35)));
    assert_eq!(redraw(old, Some(((1, 8, size), moved)), size), None);
    assert_eq!(redraw(old, Some(((0, 9, size), moved)), size), None);
    assert_eq!(redraw(old, None, size), None);
    assert_eq!(redraw(None, next, size), None);
}

#[test]
fn seeded_damage_covers_fractional_edges_and_rejects_a_changed_viewport() {
    let key = (1, 7, (641, 479));
    let a = Some((key, Rect::new(51, 33, 120, 77)));
    let moved = Rect::new(17, 51, 22, 80);
    let b = Some((key, moved));
    let size = (802, 599);
    let damage = redraw(a, b, size).unwrap();
    assert!(damage.x <= 21 && damage.y <= 41);
    assert!(damage.x + damage.w >= 214 && damage.y + damage.h >= 164);
    assert!(damage.w < 200 && damage.h < 130);
    let resized = Some(((1, 7, size), moved));
    assert_eq!(redraw(a, resized, size), None);
    let double = redraw(a, b, (1282, 958)).unwrap();
    assert!(double.contains(34, 66) && double.contains(341, 261));
    assert!(double.w < 320 && double.h < 204);
}

#[test]
fn seeded_damage_includes_the_header_and_the_visible_part_of_each_control() {
    use super::super::Placed;
    let header = Rect::new(0, 0, 800, 34);
    let field = Placed {
        index: 1,
        rect: Rect::new(-20, 34, 440, 60),
        clip: Rect::new(0, 34, 420, 34),
    };
    let hidden = Placed {
        index: 2,
        rect: Rect::new(0, 650, 20, 80),
        clip: Rect::new(0, 650, 20, 0),
    };
    assert_eq!(controls(&[], Rect::default()), None);
    assert_eq!(
        controls(&[field, hidden], header),
        Some(Rect::new(0, 0, 800, 68))
    );
}

delegate_noop!(Surface: ignore wl_registry::WlRegistry);

#[test]
fn seeded_finger_distance_belongs_to_its_pointer_frame() {
    use std::os::unix::net::UnixStream;
    use wl_pointer::{Axis, AxisSource, Event};
    let (client, _server) = UnixStream::pair().unwrap();
    let conn = Connection::from_socket(client).unwrap();
    let q = conn.new_event_queue::<Surface>();
    let h = q.handle();
    let registry = conn.display().get_registry(&h, ());
    let compositor: wl_compositor::WlCompositor = registry.bind(1, 4, &h, ());
    let window = compositor.create_surface(&h, ());
    let shell = Shell {
        compositor,
        shm: registry.bind(2, 1, &h, ()),
        base: registry.bind(3, 1, &h, ()),
        shapes: None,
    };
    let seat: wl_seat::WlSeat = registry.bind(4, 5, &h, ());
    let pointer = seat.get_pointer(&h, ());
    let mut state = Surface::open("Test", "app.test", shell, window, output(0, false), &h);
    let send = |state: &mut Surface, event| {
        Surface::event(state, &pointer, event, &(), &conn, &h);
    };
    let axis = |value| Event::Axis {
        time: 0,
        axis: WEnum::Value(Axis::VerticalScroll),
        value,
    };
    let finger = || Event::AxisSource {
        axis_source: WEnum::Value(AxisSource::Finger),
    };
    state.pointer = (3., 8.);
    send(&mut state, axis(48.));
    assert!(state.input.is_empty(), "axis delivered before its source");
    send(&mut state, finger());
    send(&mut state, Event::Frame);
    assert!(matches!(
        state.input.pop(),
        Some(Input::Scroll(3., 8., 48., true))
    ));
    send(&mut state, finger());
    send(&mut state, axis(-2.5));
    send(&mut state, axis(-0.25));
    send(&mut state, Event::Frame);
    assert!(matches!(
        state.input.pop(),
        Some(Input::Scroll(_, _, -2.75, true))
    ));
    send(&mut state, axis(15.));
    send(&mut state, Event::Frame);
    assert!(matches!(
        state.input.pop(),
        Some(Input::Scroll(_, _, 15., false))
    ));
    send(&mut state, finger());
    send(&mut state, Event::Frame);
    send(
        &mut state,
        Event::AxisSource {
            axis_source: WEnum::Value(AxisSource::Wheel),
        },
    );
    send(&mut state, axis(-15.));
    send(&mut state, Event::Frame);
    assert!(matches!(
        state.input.pop(),
        Some(Input::Scroll(_, _, -15., false))
    ));
    // Old pointers have neither axis source nor a terminating frame event.
    let old: wl_seat::WlSeat = registry.bind(5, 4, &h, ());
    let old_mouse = old.get_pointer(&h, ());
    Surface::event(&mut state, &old_mouse, axis(2.), &(), &conn, &h);
    assert!(matches!(
        state.input.as_slice(),
        [Input::Scroll(_, _, 2., false)]
    ));
}

#[test]
fn seeded_display_survives_a_cleanup_only_read() {
    use std::io::Write;
    use std::os::unix::net::UnixStream;
    use wayland_client::Proxy;

    let (client, mut server) = UnixStream::pair().unwrap();
    let conn = Connection::from_socket(client).unwrap();
    let mut queue = conn.new_event_queue::<Surface>();
    let h = queue.handle();
    let registry = conn.display().get_registry(&h, ());
    let compositor: wl_compositor::WlCompositor = registry.bind(1, 6, &h, ());
    let window = compositor.create_surface(&h, ());
    let retired = compositor.create_surface(&h, ());
    let id = retired.id().protocol_id();
    retired.destroy();
    let shell = Shell {
        compositor,
        shm: registry.bind(2, 1, &h, ()),
        base: registry.bind(3, 1, &h, ()),
        shapes: None,
    };
    let mut state = Surface::open("Test", "app.test", shell, window, output(0, false), &h);
    let (_wake, woken) = UnixStream::pair().unwrap();
    let wait = Some(Duration::from_secs(1).try_into().unwrap());
    let mut event = |words: [u32; 3]| {
        server
            .write_all(&words.map(u32::to_ne_bytes).concat())
            .unwrap();
    };

    // The library consumes wl_display.delete_id without queuing an event.
    // Treating that empty read as a lost display would close the window.
    event([1, (12 << 16) | 1, id]);
    state.wait(&mut queue, &woken, wait).unwrap();
    assert!(!state.closed && state.input.is_empty());
    // A subsequent preferred_buffer_scale must reach the presenter.
    event([state.surface.id().protocol_id(), (12 << 16) | 2, 2]);
    state.wait(&mut queue, &woken, wait).unwrap();
    assert!(matches!(state.input.pop(), Some(Input::Scale(n)) if n == 2 * ONE));

    drop(server);
    assert!(state.wait(&mut queue, &woken, wait).is_err());
}

#[test]
fn seeded_finger_distance_is_measured_from_contact() {
    // Comparing consecutive samples turns a slow drag into a click.
    let mut touch = Contact::new(80., 100.);
    for i in 1..=16 {
        assert_eq!(touch.motion(80., 100. - i as f32 / 2.), None);
    }
    assert_eq!(touch.motion(80., 91.5), Some(8.5));
    assert_eq!(touch.motion(80., 91.), Some(0.5));
    assert_eq!(touch.motion(80., 100.), Some(-9.));
    assert_eq!(touch.motion(80., 100.5), Some(-0.5));
    assert_eq!(touch.down, (80., 100.));
    assert_eq!(touch.last, (80., 100.5));
}

#[test]
fn seeded_finger_distance_cancels_a_sideways_drag() {
    let mut touch = Contact::new(80., 100.);
    assert_eq!(touch.motion(85., 106.), None);
    assert_eq!(touch.last, (85., 106.));
    assert_eq!(touch.motion(86., 106.), Some(-6.));
    let mut horizontal = Contact::new(80., 100.);
    assert_eq!(horizontal.motion(89., 100.), Some(0.));
    assert_eq!(horizontal.motion(80., 100.), Some(0.));
    let mut next = Contact::new(80., 100.);
    assert_eq!(next.motion(80., 100.), None);
    assert_eq!(next.motion(80., 148.), Some(-48.));
}
