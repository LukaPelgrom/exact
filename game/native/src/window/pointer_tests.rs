use super::*;
use std::cell::Cell;
use std::panic::{catch_unwind, AssertUnwindSafe};

struct Screen {
    grab: Cell<CursorGrabMode>,
    visible: Cell<bool>,
    refuse_all: Cell<bool>,
    refuse_locked: bool,
    skip_restore: bool,
}
impl Screen {
    fn available() -> Self {
        Self {
            grab: Cell::new(CursorGrabMode::None),
            visible: Cell::new(true),
            refuse_all: Cell::new(false),
            refuse_locked: false,
            skip_restore: false,
        }
    }
}
impl Cursor for &Screen {
    type Error = ();
    fn grab(&self, mode: CursorGrabMode) -> Result<(), ()> {
        if (mode != CursorGrabMode::None && self.refuse_all.get())
            || (mode == CursorGrabMode::Locked && self.refuse_locked)
        {
            return Err(());
        }
        self.grab.set(mode);
        Ok(())
    }
    fn show(&self, visible: bool) {
        if !visible || !self.skip_restore {
            self.visible.set(visible);
        }
    }
}
fn restores(skip_restore: bool) -> bool {
    for refuse_locked in [false, true] {
        for unwind in [false, true] {
            let side = Screen {
                grab: Cell::new(CursorGrabMode::None),
                visible: Cell::new(true),
                refuse_all: Cell::new(false),
                refuse_locked,
                skip_restore,
            };
            let done = catch_unwind(AssertUnwindSafe(|| {
                let _grab = Grab::take(&side).unwrap();
                assert!(!side.visible.get());
                assert_ne!(side.grab.get(), CursorGrabMode::None);
                if unwind {
                    panic!("end the window");
                }
            }));
            assert_eq!(done.is_err(), unwind);
            if !side.visible.get() || side.grab.get() != CursorGrabMode::None {
                return false;
            }
        }
    }
    true
}
#[test]
fn dropping_or_unwinding_restores_the_cursor() {
    assert!(restores(false));
}
#[test]
#[cfg(debug_assertions)]
fn keeping_the_cursor_hidden_is_refused() {
    assert!(!restores(true));
}
#[test]
fn raw_motion_reaches_only_the_owner_in_callback_units() {
    let table = include_str!("../../../session/tests/fixtures/pointer-travel.txt");
    for row in table.lines().filter(|s| !s.starts_with('#')) {
        for pair in row.split('|').skip(1) {
            let mut values = pair.split_whitespace().map(|v| v.parse::<f64>().unwrap());
            let delta = (values.next().unwrap(), values.next().unwrap());
            let event = Raw::MouseMotion { delta };
            assert_eq!(motion(&event, false), None);
            assert_eq!(
                motion(&event, true),
                Some(Capture::Motion([delta.0, delta.1]))
            );
        }
    }
}
// Demand, ownership and the open contact are independent. Every prefix checks
// the actual platform grab, cursor visibility and contact ends from Side.
#[derive(Clone, Copy, Debug)]
enum Letter {
    Want,
    Withdraw,
    Click,
    Deny,
    Left,
    Up,
    Move,
    Replace,
}
fn grab_word(word: &[Letter], skip_cancel: bool) {
    use Letter::*;
    let screen = Screen::available();
    let (tx, rx) = mpsc::channel();
    let mut side = Side::new(tx, None, shared::<()>(), &screen);
    let mut grab = WindowCapture::default();
    let (mut wanted, mut owned, mut contact, mut left) = (false, false, false, false);
    let mut position = [1., 2.];
    let mut epoch = 0;
    for &e in word {
        let mut expected = vec![];
        match e {
            Want | Withdraw | Replace => {
                if matches!(e, Replace) {
                    epoch += 1;
                    if contact {
                        expected.push((position, Phase::Cancel));
                    }
                    contact = false;
                    owned = false;
                } else {
                    wanted = matches!(e, Want);
                    owned &= wanted;
                }
                grab.demand(&mut side, wanted, epoch, position);
            }
            Click | Deny => {
                let denied = matches!(e, Deny);
                screen.refuse_all.set(denied);
                let attempted = wanted && !owned;
                if attempted && !denied {
                    owned = true;
                    if contact {
                        expected.push((position, Phase::Cancel));
                        contact = false;
                    }
                }
                if skip_cancel {
                    side.contact = false;
                }
                assert_eq!(
                    grab.press(&mut side, true, position).is_err(),
                    attempted && denied
                );
            }
            Left | Up => {
                let down = matches!(e, Left);
                if down && !left && !owned {
                    expected.push((position, Phase::Down));
                    contact = true;
                }
                if !down && left && contact {
                    expected.push((position, Phase::Up));
                    contact = false;
                }
                left = down;
                side.pointer_button(PointerButton::Left, down, position, grab.owned());
            }
            Move => {
                position[0] += 1.;
                if !owned {
                    expected.push((position, Phase::Move));
                    side.moved(position);
                }
            }
        }
        let mut edges = vec![];
        for event in rx.try_iter() {
            if let Event::Pointer(at, phase) = event {
                edges.push((at, phase));
            }
        }
        assert_eq!(edges, expected, "contact ends: {word:?}");
        assert_eq!(grab.owned(), owned, "{word:?}");
        assert_eq!(screen.visible.get(), !owned, "{word:?}");
        assert_eq!(screen.grab.get() != CursorGrabMode::None, owned, "{word:?}");
        assert_eq!(side.state.2 != 0, left, "{word:?}");
    }
}
#[test]
fn window_grab_words_through_four_events() {
    use Letter::*;
    const LETTERS: [Letter; 8] = [Want, Withdraw, Click, Deny, Left, Up, Move, Replace];
    for word in 0..8usize.pow(4) {
        let events = std::array::from_fn::<_, 4, _>(|i| LETTERS[(word >> (3 * i)) & 7]);
        grab_word(&events, false);
    }
}
#[test]
#[cfg(debug_assertions)]
#[should_panic(expected = "contact ends")]
fn dropping_the_open_contact_before_grant_is_refused() {
    use Letter::*;
    grab_word(&[Left, Move, Want, Click], true);
}

fn released_before_hover(seed: Option<Seed>) {
    use crate::{live_world, Bindings, Options, Start};
    use exact_game_web_fixture::{Args, Drift, IDENTITY};

    let options = Options {
        title: "contact",
        start: Start::<Drift>::new(IDENTITY, Args::default()),
        bindings: Some(Bindings::new()),
        size: [64.; 2],
    };
    let mut world = live_world(&options, Box::new(()), options.size, 1., None).unwrap();
    let (tx, rx) = mpsc::channel();
    let screen = Screen::available();
    let mut side = Side::new(tx, None, crate::shared::<()>(), &screen);
    let mut grab = WindowCapture::default();
    side.seed = seed;
    let at = [3., 5.];
    side.button(PointerButton::Left, true, at);
    for event in rx.try_iter() {
        world.apply(event).unwrap();
    }
    assert!(world
        .held()
        .iter()
        .any(|h| matches!(h, crate::Held::Contact(_))));
    let epoch = world.session.device_epoch();
    assert_ne!(side.epoch, epoch);
    grab.demand(&mut side, world.session.wants_pointer(), epoch, at);
    side.button(PointerButton::Left, false, at);
    side.moved([11., 13.]);
    for event in rx.try_iter() {
        world.apply(event).unwrap();
    }
    assert!(
        !world
            .held()
            .iter()
            .any(|h| matches!(h, crate::Held::Contact(_))),
        "hover kept the released contact"
    );
}
#[test]
fn first_generation_notice_between_down_and_up_leaves_hover_free() {
    released_before_hover(None);
}
#[test]
#[cfg(debug_assertions)]
#[should_panic(expected = "hover kept the released contact")]
fn forgetting_the_contact_at_the_notice_is_refused() {
    released_before_hover(Some(Seed::ForgetContact));
}

fn split_wheel(scale: f64, callbacks: usize, history: &str, divide_early: bool) -> Vec<String> {
    use crate::{live_world, Bindings, Options, Start};
    use exact_game_core::{InputKind, Player};
    use exact_game_web_fixture::{Args, Drift, IDENTITY};
    let mut bindings = Bindings::new();
    bindings
        .bind_action(Player(0), "cycle", "WheelDown")
        .unwrap();
    let options = Options {
        title: "wheel",
        start: Start::<Drift>::new(IDENTITY, Args::default()),
        bindings: Some(bindings),
        size: [64.0; 2],
    };
    let mut world = live_world(&options, Box::new(()), options.size, 1.0, None).unwrap();
    world.apply(Event::PointerLock(true)).unwrap();
    let total = (scale * 16.0) as usize;
    for i in 0..callbacks {
        if i == callbacks / 2 {
            world.session.advance(1).unwrap();
            if history == "load" {
                let bytes = world.session.save().unwrap();
                world.session.load(&bytes).unwrap();
            } else if history == "rewind" {
                world.session.hold().unwrap();
                world.apply(Event::Wheel([0.0, 9.0])).unwrap();
                world.session.rewind().unwrap();
            }
            world.apply(Event::PointerLock(true)).unwrap();
        }
        let pixels = ((i + 1) * total / callbacks - i * total / callbacks) as f64;
        let p = winit::dpi::PhysicalPosition::new(0.0, -pixels);
        let event = if divide_early {
            Event::Wheel([0.0, pixels / (16.0 * scale)])
        } else {
            Event::Captured(
                world.session.device_epoch(),
                wheel(MouseScrollDelta::PixelDelta(p), scale),
            )
        };
        world.apply(event).unwrap();
    }
    let _record = world.sim().record_inputs();
    world.session.advance(1).unwrap();
    world
        .sim()
        .inputs_queued(0)
        .unwrap()
        .into_iter()
        .filter_map(|(_, e)| match e.kind {
            InputKind::Pressed(name) => Some(name),
            _ => None,
        })
        .collect()
}

#[test]
fn fractional_scale_wheel_splits_give_one_step() {
    for scale in [1.0, 1.25, 1.5, 1.75, 2.0, 3.0] {
        for callbacks in [1, 3, 7, 10] {
            for history in ["live", "load", "rewind"] {
                assert_eq!(
                    split_wheel(scale, callbacks, history, false),
                    if history == "live" || callbacks == 1 {
                        vec!["cycle"]
                    } else {
                        vec![]
                    },
                    "{scale} {callbacks} {history}"
                );
            }
        }
    }
}

#[test]
#[cfg(debug_assertions)]
fn dividing_three_eight_pixel_callbacks_misses_the_step() {
    assert!(split_wheel(1.5, 3, "live", true).is_empty());
}

#[test]
fn wheel_table_pixels_keep_their_physical_distance() {
    let table = include_str!("../../../session/tests/fixtures/wheel-travel.txt");
    for row in table.lines().filter(|s| !s.starts_with('#')) {
        for pixel in row.split('|').skip(1).flat_map(str::split_whitespace) {
            let value: f64 = pixel.parse().unwrap();
            for scale in [1.0, 2.0] {
                let p = winit::dpi::PhysicalPosition::new(0.0, -value * scale);
                assert_eq!(
                    wheel(MouseScrollDelta::PixelDelta(p), scale),
                    Capture::Wheel([0.0, value * scale], 16.0 * scale)
                );
            }
        }
    }
}

#[test]
fn wheel_units_name_their_direction_and_distance() {
    for scale in [1.0, 2.0] {
        let units = MouseScrollDelta::LineDelta(2.0, -1.5);
        let p = winit::dpi::PhysicalPosition::new(32.0 * scale, -24.0 * scale);
        assert_eq!(wheel(units, scale), Capture::Wheel([-2.0, 1.5], 1.));
        assert_eq!(
            wheel(MouseScrollDelta::PixelDelta(p), scale),
            Capture::Wheel([-32.0 * scale, 24.0 * scale], 16.0 * scale)
        );
    }
}
