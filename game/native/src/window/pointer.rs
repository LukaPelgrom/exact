//! A guard owns the platform grab, including during the event loop's unwind.
use super::*;

pub(super) trait Cursor {
    type Error;
    fn grab(&self, mode: CursorGrabMode) -> Result<(), Self::Error>;
    fn show(&self, visible: bool);
}
impl Cursor for Arc<Window> {
    type Error = winit::error::ExternalError;
    fn grab(&self, mode: CursorGrabMode) -> Result<(), Self::Error> {
        self.set_cursor_grab(mode)
    }
    fn show(&self, visible: bool) {
        self.set_cursor_visible(visible);
    }
}

pub(super) struct Grab<W: Cursor = Arc<Window>>(W);
impl<W: Cursor> Grab<W> {
    pub fn take(window: W) -> Result<Self, W::Error> {
        window
            .grab(CursorGrabMode::Locked)
            .or_else(|_| window.grab(CursorGrabMode::Confined))?;
        window.show(false);
        Ok(Self(window))
    }
}
impl<W: Cursor> Drop for Grab<W> {
    fn drop(&mut self) {
        let released = self.0.grab(CursorGrabMode::None);
        self.0.show(true);
        if released.is_err() {
            eprintln!("cursor release failed; fix: close the window");
        }
    }
}

pub(super) struct WindowCapture<W: Cursor> {
    grab: Option<Grab<W>>,
    wanted: bool,
}
impl<W: Cursor> Default for WindowCapture<W> {
    fn default() -> Self {
        Self {
            grab: None,
            wanted: false,
        }
    }
}
impl<W: Cursor> WindowCapture<W> {
    pub(super) fn owned(&self) -> bool {
        self.grab.is_some()
    }
    pub(super) fn release(&mut self) -> bool {
        self.grab.take().is_some()
    }
    pub(super) fn demand<B>(
        &mut self,
        side: &mut Side<W, B>,
        wanted: bool,
        epoch: u32,
        at: [f64; 2],
    ) {
        let replaced = side.epoch != epoch;
        self.wanted = wanted;
        if (replaced || !wanted) && self.release() {
            side.capture_event(Capture::Lock(false));
        }
        if replaced {
            side.world(epoch, at);
        }
    }
    pub(super) fn press<B>(
        &mut self,
        side: &mut Side<W, B>,
        focused: bool,
        at: [f64; 2],
    ) -> Result<bool, W::Error>
    where
        W: Clone,
    {
        if !self.wanted || self.owned() || !focused {
            return Ok(false);
        }
        self.grab = Some(Grab::take(side.window().clone())?);
        side.suspend(false);
        side.focus(true);
        side.captured(at);
        Ok(true)
    }
}

pub(super) fn motion(event: &Raw, captured: bool) -> Option<Capture> {
    match event {
        Raw::MouseMotion { delta: (x, y) } if captured => Some(Capture::Motion([*x, *y])),
        _ => None,
    }
}

/// Window scroll deltas describe content displacement, opposite to wheel travel on a page.
pub(super) fn wheel(delta: MouseScrollDelta, scale: f64) -> Capture {
    match delta {
        MouseScrollDelta::LineDelta(x, y) => Capture::Wheel([-f64::from(x), -f64::from(y)], 1.),
        MouseScrollDelta::PixelDelta(p) => Capture::Wheel([-p.x, -p.y], scale * 16.0),
    }
}

#[cfg(test)]
#[path = "pointer_tests.rs"]
mod tests;

#[cfg(test)]
mod schedules {
    use super::*;
    use crate::{live_world, Bindings, Options, Start};
    use exact_game_core::Player;
    use exact_game_web_fixture::{Args, Drift, IDENTITY};
    use std::sync::mpsc;
    fn capture_edges(seed: Option<Seed>) {
        let (tx, rx) = mpsc::channel();
        let mut side = Side::new(tx, None, crate::shared::<()>(), ());
        side.seed = seed;
        side.button(PointerButton::Left, true, [1., 2.]);
        side.moved([7., 9.]);
        side.captured([7., 9.]);
        side.pointer_button(PointerButton::Right, true, [7., 9.], true);
        for b in [PointerButton::Left, PointerButton::Right] {
            side.pointer_button(b, false, [7., 9.], true);
        }
        assert_eq!(
            rx.try_iter().collect::<Vec<_>>(),
            [
                Event::Pointer([1., 2.], Phase::Down),
                Event::Button(PointerButton::Left, true),
                Event::Pointer([7., 9.], Phase::Move),
                Event::Pointer([7., 9.], Phase::Cancel),
                Event::Captured(0, Capture::Lock(true)),
                Event::Button(PointerButton::Right, true),
                Event::Button(PointerButton::Left, false),
                Event::Button(PointerButton::Right, false),
            ],
            "capture must forward every button edge and end the contact once"
        );
    }

    #[test]
    fn capture_during_a_press_cancels_where_the_cursor_last_moved() {
        capture_edges(None);
    }

    #[test]
    #[cfg(debug_assertions)]
    #[should_panic(expected = "capture must forward every button edge")]
    fn dropping_the_right_release_after_capture_is_refused() {
        capture_edges(Some(Seed::DropRightRelease));
    }
    fn rebind_demand(seed: Option<Seed>) {
        let mut look = Bindings::new();
        look.bind_axis(Player(0), "look", "PointerMotion", Default::default())
            .unwrap();
        let options = Options {
            title: "grab",
            start: Start::<Drift>::new(IDENTITY, Args::default()),
            bindings: Some(look.clone()),
            size: [64.; 2],
        };
        let mut world = live_world(&options, Box::new(()), options.size, 1., seed).unwrap();
        let (tx, rx) = mpsc::channel();
        for e in [
            Event::PointerLock(true),
            Event::Rebind(Bindings::new()),
            Event::Rebind(look),
            Event::Close,
        ] {
            tx.send(e).unwrap();
        }
        let mut notes = vec![];
        world.run_notifying(rx, |(on, _)| notes.push(on));
        assert_eq!(notes, [true, false, true], "publish both rebinds");
    }
    #[test]
    fn rebinds_publish_the_withdrawal_inside_the_batch() {
        rebind_demand(None);
    }
    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "publish both rebinds")]
    fn coalescing_rebinds_strands_the_grab() {
        rebind_demand(Some(Seed::SkipBatchDemand));
    }
    #[test]
    fn replacement_represses_only_physical_controls() {
        let (tx, rx) = mpsc::channel();
        let mut side = Side::new(tx, None, crate::shared::<()>(), ());
        side.key("KeyW".into(), true);
        side.button(PointerButton::Left, true, [1., 2.]);
        rx.try_iter().for_each(drop);
        side.world(1, [1., 2.]);
        assert_eq!(
            rx.try_iter().collect::<Vec<_>>(),
            [
                Event::Pointer([1., 2.], Phase::Cancel),
                Event::Key("KeyW".into(), true),
                Event::Button(PointerButton::Left, true)
            ]
        );
        assert!(!side.contact);
        side.key("KeyW".into(), false);
        side.button(PointerButton::Left, false, [1., 2.]);
        rx.try_iter().for_each(drop);
        side.world(2, [1., 2.]);
        assert!(rx.try_iter().next().is_none());
    }
}
