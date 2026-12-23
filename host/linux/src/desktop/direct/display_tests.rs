use super::*;

fn output(waiting: usize, urgent: bool) -> Pace {
    Pace {
        waiting,
        urgent,
        parallel: false,
    }
}

/// A window on a display that never answers.
fn window(registry: &wl_registry::WlRegistry, version: u32, h: &QueueHandle<Surface>) -> Surface {
    let compositor: wl_compositor::WlCompositor = registry.bind(1, version, h, ());
    let surface = compositor.create_surface(h, ());
    let shell = Shell {
        compositor,
        shm: registry.bind(2, 1, h, ()),
        base: registry.bind(3, 1, h, ()),
        shapes: None,
    };
    let parts = registry.bind(6, 1, h, ());
    let output = Output {
        asks: Vec::new(),
        mapped: false,
        seat: None,
        chrome: chrome::Chrome::new(&parts, &shell, None, &surface, h),
        clipboard: None,
        viewport: None,
        pace: Pace::default(),
    };
    Surface::open("Test", "app.test", shell, surface, output, h)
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
    let mut state = window(&registry, 4, &h);
    let seat: wl_seat::WlSeat = registry.bind(4, 5, &h, ());
    let pointer = seat.get_pointer(&h, ());
    let send = |state: &mut Surface, event| {
        Surface::event(state, &pointer, event, &(), &conn, &h);
    };
    let axis = |value| Event::Axis {
        time: 0,
        axis: WEnum::Value(Axis::VerticalScroll),
        value,
    };
    let source = |axis_source| Event::AxisSource {
        axis_source: WEnum::Value(axis_source),
    };
    let finger = || source(AxisSource::Finger);
    let notch = |discrete| Event::AxisDiscrete {
        axis: WEnum::Value(Axis::VerticalScroll),
        discrete,
    };
    let taken = |state: &mut Surface| match state.input.pop() {
        Some(Input::Scroll(x, y, travel)) => ((x, y), travel),
        _ => panic!("no scroll was reported"),
    };
    state.pointer = (3., 8.);
    send(&mut state, axis(48.));
    assert!(state.input.is_empty(), "axis delivered before its source");
    send(&mut state, finger());
    send(&mut state, Event::Frame);
    let touched = |pixels| Travel {
        pixels,
        finger: true,
        ..Travel::default()
    };
    assert_eq!(taken(&mut state), ((3., 8.), touched(48.)));
    send(&mut state, finger());
    send(&mut state, axis(-2.5));
    send(&mut state, axis(-0.25));
    send(&mut state, Event::Frame);
    assert_eq!(taken(&mut state).1, touched(-2.75));
    // A lifted finger is reported even when it no longer moves.
    send(&mut state, finger());
    send(
        &mut state,
        Event::AxisStop {
            time: 0,
            axis: WEnum::Value(Axis::VerticalScroll),
        },
    );
    send(&mut state, Event::Frame);
    let lifted = Travel {
        ended: true,
        ..touched(0.)
    };
    assert_eq!(taken(&mut state).1, lifted);
    send(&mut state, source(AxisSource::Wheel));
    send(&mut state, notch(-1));
    send(&mut state, axis(-15.));
    send(&mut state, Event::Frame);
    let wheel = Travel {
        pixels: -15.,
        notches: -1.,
        ..Travel::default()
    };
    assert_eq!(taken(&mut state).1, wheel);
    send(&mut state, finger());
    send(&mut state, Event::Frame);
    assert!(state.input.is_empty());
    // Old pointers have neither axis source nor a terminating frame event.
    let old: wl_seat::WlSeat = registry.bind(5, 4, &h, ());
    let old_mouse = old.get_pointer(&h, ());
    Surface::event(&mut state, &old_mouse, axis(2.), &(), &conn, &h);
    assert_eq!(taken(&mut state).1.pixels, 2.);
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
    let mut state = window(&registry, 6, &h);
    let retired = state.shell.compositor.create_surface(&h, ());
    let id = retired.id().protocol_id();
    retired.destroy();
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
