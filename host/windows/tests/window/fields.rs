use super::*;
use exact_windows::{Answer, Calls, Sources};

struct Pair;

impl Calls for Pair {
    fn call(&mut self, _: &str, _: &[exact_plan::Value], _: Answer) {
        unreachable!()
    }
}

impl Sources for Pair {
    const NAMES: &'static [&'static str] = &[];
    const INPUTS: usize = 2;
}

const TWO: &str = r#"component App:
  state draft = ""
  state query = ""
  state found = ""
  action change(value: string):
    draft = value
  action update(value: string):
    query = value
  action search:
    found = query
  action fill:
    setRangeText("draft", "Tea")
  view:
    column:
      textarea id="draft" value=draft input=change aria-label="Draft" maxlength=80 height=42
      input id="query" value=query input=update submit=search aria-label="Find" maxlength=30 height=32
      button "Fill" press=fill testId="fill" height=32
      text found testId="result"
"#;

fn open(source: &str) -> Result<Display<Pair>, String> {
    Display::with_calls(
        contract::compile(source).unwrap(),
        Pair,
        (360, 200),
        96,
        || {},
    )
}

#[test]
fn seeded_only_two_independent_permanent_fields_are_admitted() {
    let mut app = open(TWO).unwrap();
    app.dispatch(Expose, |f, _| Ok(f)).unwrap();
    assert!(Display::boot(contract::compile(TWO).unwrap(), (360, 200), 96).is_err());
    let one = TWO
        .lines()
        .filter(|line| !line.contains("textarea"))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(open(&one).err().unwrap().contains("two permanent inputs"));
    for invalid in [
        TWO.replace("value=query", "value=draft").replace("query = value", "draft = value"),
        TWO.replace("found = query", "draft = query"),
        TWO.replace("query = value", "query = value\n    draft = \"\""),
        TWO.replace("      input", "      if found == \"\":\n        input"),
        TWO.replace("      text found", "      input value=query input=update aria-label=\"Third\" maxlength=5\n      text found"),
    ] {
        assert!(open(&invalid).is_err(), "{invalid}");
    }
}

#[test]
fn seeded_autofocus_chooses_once_in_reading_order() {
    let show = |frame, _| Ok(frame);
    let second = TWO.replace("value=query", "autofocus=true value=query");
    let mut app = open(&second).unwrap();
    app.dispatch(Expose, show).unwrap();
    let first = app.input_face().unwrap().0.field;
    let search = app.input_face_at(1).unwrap().0.field;
    assert_eq!(app.host.focus(), Some(search.node));
    app.deliver(app.targets().field_tab(search, true), show)
        .unwrap();
    app.dispatch(Expose, show).unwrap();
    assert_eq!(app.host.focus(), Some(first.node));
    let both = second.replace("value=draft", "autofocus=true value=draft");
    let mut app = open(&both).unwrap();
    app.dispatch(Expose, show).unwrap();
    assert_eq!(
        app.host.focus(),
        Some(app.input_face().unwrap().0.field.node)
    );
    let mut app = open(&second.replace("autofocus=true", "autofocus=false")).unwrap();
    app.dispatch(Expose, show).unwrap();
    assert_eq!(app.host.focus(), None);
    let dynamic = second.replace("autofocus=true", "autofocus=(draft == \"\")");
    assert!(open(&dynamic).err().unwrap().contains("autofocus"));
}

#[test]
fn seeded_field_events_follow_their_editor_even_at_equal_revisions() {
    use exact_windows_editor::Document;
    let show = |f, _| Ok(f);
    let mut app = open(TWO).unwrap();
    app.dispatch(Expose, show).unwrap();
    let targets = app.targets();
    let (a, frame) = app.input_face().unwrap();
    let b = app.input_face_at(1).unwrap().0;
    let mut draft = Document::new(a.field, frame, "").unwrap();
    let mut query = Document::new(b.field, frame, "").unwrap();
    let old = targets.capture(Down(10, 82));
    let up = targets.capture(Up(10, 82));
    let first = query.replace(0..0, "B").unwrap().unwrap();
    app.deliver(targets.edit(first), show).unwrap();
    let edit = draft.replace(0..0, "A").unwrap().unwrap();
    let next = query.replace(1..1, "2").unwrap().unwrap();
    let mut pending = None;
    let mut after = Some(targets.edit(next));
    let message = app
        .sample(targets.edit(edit), &mut pending, || after.take())
        .unwrap();
    app.deliver(message, show).unwrap();
    assert_eq!(app.host.field_text(a.field.node), "A");
    assert_eq!(app.host.field_text(b.field.node), "B");
    app.deliver(old, show).unwrap();
    app.deliver(up, show).unwrap();
    assert!(app.take_field_replacement().is_none());
    app.deliver(targets.field_focus(a.field, true), show)
        .unwrap();
    app.deliver(targets.field_tab(a.field, false), show)
        .unwrap();
    assert_eq!(app.host.focus(), Some(b.field.node));
    app.deliver(targets.field_focus(a.field, false), show)
        .unwrap();
    app.deliver(targets.field_tab(a.field, false), show)
        .unwrap();
    assert_eq!(app.host.focus(), Some(b.field.node));
    app.deliver(pending.unwrap(), show).unwrap();
    app.deliver(targets.submit(b.field, frame, 1), show)
        .unwrap();
    assert_ne!(app.host.text("result").as_deref(), Some("B2"));
    app.deliver(targets.submit(b.field, frame, 2), show)
        .unwrap();
    assert_eq!(app.host.text("result").as_deref(), Some("B2"));
    app.host.press(app.host.find("fill").unwrap()).unwrap();
    let (field, revision, request) = app.take_field_replacement().unwrap();
    assert_eq!((field, revision), (a.field, 1));
    assert_eq!(request.text, "Tea");
    app.host.press(app.host.find("fill").unwrap()).unwrap();
    let edit = query.replace(2..2, "3").unwrap().unwrap();
    app.deliver(targets.edit(edit), show).unwrap();
    assert!(app.take_field_replacement().is_none());
    assert_eq!(app.host.field_text(a.field.node), "A");
}

#[test]
fn seeded_overlapping_editors_fail_before_display() {
    let mut app = open(&TWO.replace(
        "input id",
        "input position=\"absolute\" top=0 left=0 width=120 id",
    ))
    .unwrap();
    let error = app
        .dispatch(Expose, |_, _| panic!("presented overlapping text controls"))
        .unwrap_err();
    assert!(error.contains("separate rectangles"), "{error}");
}
