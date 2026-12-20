//! A persisted root state saved by one window reaches the app's other windows
//! without a reopen (`LLP 1172.009` E7).

use exact_core_engine::{CoreEngine, ExactApp, HostInputs};
use exact_core_plan::{RootSettings, StyleColumn as Column};
use exact_engine_api::{
    Answered, Cause, Engine, Event, Metrics, Question, StyledPlatform, Verdict, Viewport,
};
use exact_plan::{Plan, SlotsId, Value};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

struct FixedPlatform;
impl StyledPlatform for FixedPlatform {
    fn measure(&self, r: &exact_scene::text::Measurement<'_>) -> Metrics {
        let chars: usize = r.runs.iter().map(|run| run.text.chars().count()).sum();
        Metrics::new(chars as f32 * 8.0, 19.0, 13.0)
    }
}

/// What a platform store can hold for one key.
#[derive(Clone, Debug, PartialEq)]
enum Kept {
    Text(String),
    Number(f64),
    /// Bytes the slot's decoder refuses.
    Undecodable,
}

#[derive(Default)]
struct Store {
    kept: Mutex<BTreeMap<String, Kept>>,
    saves: AtomicUsize,
}

impl Store {
    fn get(&self, name: &str) -> Option<Kept> {
        self.kept.lock().unwrap().get(name).cloned()
    }

    fn put(&self, name: &str, kept: Option<Kept>) {
        let mut all = self.kept.lock().unwrap();
        match kept {
            Some(kept) => all.insert(name.into(), kept),
            None => all.remove(name),
        };
    }

    fn text(&self, name: &str) -> String {
        match self.get(name) {
            Some(Kept::Text(text)) => text,
            other => panic!("{name} holds {other:?}"),
        }
    }
}

impl RootSettings for Store {
    fn load(&self, plan: &Plan, id: SlotsId) -> Option<Value> {
        match self.get(plan.str(plan.slot(id).name))? {
            Kept::Text(text) => Some(Value::str(&text)),
            Kept::Number(n) => Some(Value::Number(n)),
            Kept::Undecodable => None,
        }
    }

    fn save(&self, plan: &Plan, id: SlotsId, value: &Value) {
        self.saves.fetch_add(1, Ordering::SeqCst);
        let kept = match value {
            Value::Number(n) => Kept::Number(*n),
            text => Kept::Text(text.as_str().expect("a string or number slot").into()),
        };
        self.put(plan.str(plan.slot(id).name), Some(kept));
    }
}

const APP: &str = r#"component App
  state draft = "" persist
  state count = 0 persist
  state local = ""
  derive shout = `${draft}!`
  action addA
    draft = draft + "A"
  action addB
    draft = draft + "B"
  action clear
    draft = ""
  action more
    count = count + 1
  action note
    local = local + "x"
  view
    column
      text `Saved [${draft}] ${shout} ${count} ${local}` testId="saved"
      button "A" testId="a" press=addA
      button "B" testId="b" press=addB
      button "Clear" testId="clear" press=clear
      button "More" testId="more" press=more
      button "Note" testId="note" press=note
"#;

struct Window {
    engine: CoreEngine,
    wakes: Arc<AtomicUsize>,
}

impl Window {
    fn open(app: &Arc<ExactApp>, store: &Arc<Store>, id: u64) -> Self {
        let host = HostInputs {
            viewport: Viewport {
                width: 400.0,
                height: 600.0,
                font: 16.0,
            },
            platform: Box::new(FixedPlatform),
            column: Column::Web,
        };
        let mut engine = CoreEngine::new(app.plan(), id, host).expect("engine");
        engine.set_root_settings(store.clone());
        let wakes = Arc::new(AtomicUsize::new(0));
        let woken = wakes.clone();
        engine.attach_app(app.clone(), id == 1, move || {
            woken.fetch_add(1, Ordering::SeqCst);
        });
        engine.open("/").expect("open");
        Self { engine, wakes }
    }

    fn node(&mut self, test_id: &str) -> u32 {
        let test_id = test_id.into();
        match self.engine.sync(Question::Find { test_id }) {
            Ok(Answered::Node(Some(node))) => node,
            other => panic!("no node: {other:?}"),
        }
    }

    fn press(&mut self, test_id: &str) {
        let node = self.node(test_id);
        assert_eq!(self.engine.post(Event::Press { node }), Verdict::Queued);
        assert_eq!(self.engine.run(), Verdict::Accepted);
    }

    /// What the host does when the app wakes it: drain, then read the scene.
    fn wake(&mut self) {
        self.engine.take_window_intents();
    }

    fn saved(&mut self) -> String {
        let node = self.node("saved");
        match self.engine.sync(Question::Text { node }) {
            Ok(Answered::Texts(texts)) => texts.concat(),
            other => panic!("no text: {other:?}"),
        }
    }
}

fn app() -> Arc<ExactApp> {
    let plan = contract::compile(APP).expect("compiles");
    ExactApp::new(Plan::decode(&plan.encode()).expect("decodes"))
}

#[test]
fn a_save_in_one_window_reaches_the_other_before_its_next_write() {
    let (app, store) = (app(), Arc::new(Store::default()));
    let mut main = Window::open(&app, &store, 1);
    main.press("a");
    let mut editor = Window::open(&app, &store, 2);
    assert_eq!(editor.saved(), "Saved [A] A! 0 ");
    assert_eq!(main.wakes.load(Ordering::SeqCst), 0);

    editor.press("b");
    assert_eq!(store.text("draft"), "AB");
    assert_eq!(main.wakes.load(Ordering::SeqCst), 1);
    assert_eq!(editor.wakes.load(Ordering::SeqCst), 0);
    let turns = main.engine.turns(0).len();
    let saves = store.saves.load(Ordering::SeqCst);
    main.wake();
    // The reader and the derived value follow, in one recorded turn that saves nothing.
    assert_eq!(main.saved(), "Saved [AB] AB! 0 ");
    assert_eq!(store.saves.load(Ordering::SeqCst), saves);
    assert_eq!(editor.wakes.load(Ordering::SeqCst), 0);
    let new = main.engine.turns(turns as u64);
    assert_eq!(new.len(), 1);
    assert!(matches!(new[0].cause, Cause::Open(_)));
    assert_eq!(new[0].verdict, Verdict::Accepted);
    assert_eq!(new[0].writes.len(), 1);
    assert_eq!(new[0].writes[0].slot, "draft");
    // A second drain has nothing left to adopt.
    main.wake();
    assert_eq!(main.engine.turns(turns as u64).len(), 1);

    // The next write builds on the adopted value. Posting it also syncs, with no wake.
    main.press("a");
    assert_eq!(store.text("draft"), "ABA");
    editor.press("b");
    assert_eq!(store.text("draft"), "ABAB");
    main.wake();
    assert_eq!(main.saved(), "Saved [ABAB] ABAB! 0 ");
}

#[test]
fn windows_converge_on_the_last_save_and_keep_what_the_store_cannot_give() {
    let (app, store) = (app(), Arc::new(Store::default()));
    let mut one = Window::open(&app, &store, 1);
    let mut two = Window::open(&app, &store, 2);
    let mut three = Window::open(&app, &store, 3);

    // Both presses are posted before either runs. A run reads the other
    // window's save first, so neither write is lost.
    let a = one.node("a");
    let b = two.node("b");
    assert_eq!(one.engine.post(Event::Press { node: a }), Verdict::Queued);
    assert_eq!(two.engine.post(Event::Press { node: b }), Verdict::Queued);
    assert_eq!(one.engine.run(), Verdict::Accepted);
    assert_eq!(two.engine.run(), Verdict::Accepted);
    assert_eq!(store.text("draft"), "AB");
    for window in [&mut one, &mut two, &mut three] {
        window.wake();
        assert_eq!(window.saved(), "Saved [AB] AB! 0 ");
    }

    // Unsaved state stays in its window, and another slot's save leaves it alone.
    one.press("note");
    two.press("more");
    assert_eq!(store.get("count"), Some(Kept::Number(1.)));
    one.wake();
    three.wake();
    assert_eq!(one.saved(), "Saved [AB] AB! 1 x");
    assert_eq!(three.saved(), "Saved [AB] AB! 1 ");

    // An empty value is a value.
    three.press("clear");
    one.wake();
    assert_eq!(one.saved(), "Saved [] ! 1 x");

    // A removed, undecodable or mistyped stored value leaves the reader's value alone.
    two.wake();
    for kept in [None, Some(Kept::Undecodable), Some(Kept::Number(7.))] {
        two.press("a");
        one.wake();
        let before = one.saved();
        two.press("a");
        store.put("draft", kept);
        let turns = one.engine.turns(0).len();
        one.wake();
        assert_eq!(one.saved(), before);
        assert_eq!(one.engine.turns(0).len(), turns);
        // The reader's next write replaces what the store held.
        one.press("b");
        two.wake();
        assert_eq!(
            two.saved(),
            before.replace("] ", "B] ").replace("! 1 x", "B! 1 ")
        );
    }
}

#[test]
fn apps_and_unattached_sessions_stay_independent() {
    let store = Arc::new(Store::default());
    let (first, second) = (app(), app());
    let mut one = Window::open(&first, &store, 1);
    let mut other = Window::open(&second, &store, 1);
    one.press("a");
    assert_eq!(other.wakes.load(Ordering::SeqCst), 0);
    other.wake();
    assert_eq!(other.saved(), "Saved [] ! 0 ");

    // A window that closed is not woken, and its registration is gone.
    let closed = Window::open(&first, &store, 2);
    let wakes = closed.wakes.clone();
    drop(closed);
    one.press("a");
    assert_eq!(wakes.load(Ordering::SeqCst), 0);
    assert_eq!(first.window_count(), 1);
}
