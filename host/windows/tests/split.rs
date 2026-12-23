#![cfg(debug_assertions)]
use exact_windows::{Display, Held, Input, Input::*, Program};

#[path = "../../linux/tests/support/panes.rs"]
mod panes;

struct Driver(Display);

impl std::ops::Deref for Driver {
    type Target = Display;
    fn deref(&self) -> &Display {
        &self.0
    }
}

impl std::ops::DerefMut for Driver {
    fn deref_mut(&mut self) -> &mut Display {
        &mut self.0
    }
}

impl Driver {
    fn launch(source: &str, url: &str, width: u32) -> Self {
        let program = Program::admit(contract::compile(source).unwrap(), url).unwrap();
        let mut d = Self(Display::open(&program, (width, 200), 96, || {}).unwrap());
        d.show();
        d
    }

    fn send(&mut self, event: Input) {
        self.dispatch(event, |f, _| Ok(f)).unwrap();
    }

    fn show(&mut self) {
        self.send(Expose);
    }

    fn key(&mut self, key: &'static str) {
        self.send(Stroke(key, Held::default(), false));
    }

    fn click(&mut self, x: i32, y: i32) {
        self.send(Down(x, y));
        self.send(Up(x, y));
    }

    fn width(&mut self, width: u32) {
        self.send(Resize((width, 200), 96));
    }

    fn wheel(&mut self, x: i32, y: i32) {
        self.send(Wheel(x, y, 30.));
    }
}

#[test]
fn split_placeholder_at_double_scale() {
    let plan = contract::compile(include_str!("../../linux/tests/split.contract")).unwrap();
    let mut d = Driver(Display::with_calls(plan, (), (1334, 400), 192, || {}).unwrap());
    d.show();
    let add = d.host.find("add").unwrap();
    d.send(Resize((1198, 400), 192));
    assert!(!d.host.snapshot().reading_order().contains(&add));
    d.send(Resize((1334, 400), 192));
    assert!(d.host.snapshot().reading_order().contains(&add));
    d.send(Resize((1198, 400), 192));
    for key in ["Tab", "Tab", "Enter"] {
        d.key(key);
    }
    assert_eq!(d.host.url(), "/item");
}
