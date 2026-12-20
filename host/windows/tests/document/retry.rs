use crate::{file::Document as App, plan, EXPORT};
use exact_plan::Value;
use exact_windows::{Answer, Calls, Display, Held, Input, Sources};
use std::{sync::mpsc, time::Duration};

pub struct Interrupted {
    app: App,
    fail_at: usize,
}

impl Sources for Interrupted {
    const NAMES: &'static [&'static str] = App::NAMES;
    const MANIFEST: Option<&'static str> = App::MANIFEST;
    const SINGLE_INPUT: bool = App::SINGLE_INPUT;
    const TEXT_EXPORT: bool = App::TEXT_EXPORT;
    #[cfg(feature = "embedded-pictures")]
    fn preview(&self) -> Option<&exact_windows::PicturePreview> {
        self.app.preview()
    }
}

impl Calls for Interrupted {
    fn call(&mut self, name: &str, args: &[Value], answer: Answer) {
        if name == EXPORT && self.fail_at > 0 {
            assert!(
                !args[0].as_str().unwrap().is_empty(),
                "the worker ran before its input arrived"
            );
            self.fail_at -= 1;
            if self.fail_at == 0 {
                answer.give(Err("Calculation interrupted".into()));
                return;
            }
        }
        self.app.call(name, args, answer);
    }
}

pub fn run(
    input: impl crate::file::Snapshot,
    fail_at: usize,
    prepare: impl FnOnce(&mut Display<Interrupted>),
) -> Display<Interrupted> {
    let plan = plan().unwrap();
    let calls = Interrupted {
        app: App::new(&plan, input).unwrap(),
        fail_at,
    };
    let (tx, rx) = mpsc::channel();
    let mut display = Display::with_calls(plan, calls, (640, 480), 96, move || {
        let _ = tx.send(());
    })
    .unwrap();
    let settle = |app: &mut Display<Interrupted>| {
        while app.host.unanswered() != 0 {
            rx.recv_timeout(Duration::from_secs(10)).unwrap();
            app.dispatch(Input::Tick, |f, _| Ok(f)).unwrap();
        }
    };
    display.dispatch(Input::Expose, |f, _| Ok(f)).unwrap();
    settle(&mut display);
    prepare(&mut display);
    settle(&mut display);
    assert!(display.host.find("failed").is_some());
    display
        .host
        .on_text_export(|_, _| panic!("exported a stale document"));
    let save = Held {
        control: true,
        shift: true,
        ..Held::default()
    };
    display
        .dispatch(Input::Stroke("s", save, false), |f, _| Ok(f))
        .unwrap();
    assert!(display.host.find("export").is_none());
    assert!(display.host.find("copy").is_none());
    let retry = display.host.find("retry").expect("retry the same snapshot");
    display.host.press(retry).unwrap();
    display.dispatch(Input::Tick, |f, _| Ok(f)).unwrap();
    settle(&mut display);
    assert!(display.host.find("failed").is_none());
    assert!(display.host.find("retry").is_none());
    display
}
