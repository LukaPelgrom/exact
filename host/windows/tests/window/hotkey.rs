use exact_windows::{Answer, Calls, Display, Sources};

const GRANTED: usize = 0;
const NO_GRANT: usize = 1;
const NO_COMMANDS: usize = 2;
const WRONG_CHORD: usize = 3;
const SCROLLED: usize = 4;
#[cfg(feature = "fields")]
const TWO_INPUTS: usize = 5;

struct App<const CASE: usize>;

impl<const CASE: usize> Calls for App<CASE> {
    fn call(&mut self, _: &str, _: &[exact_plan::Value], _: Answer) {
        unreachable!()
    }
}

impl<const CASE: usize> Sources for App<CASE> {
    const NAMES: &'static [&'static str] = &[];
    const COMMAND_BUTTONS: bool = CASE != NO_COMMANDS;
    const SCROLL_BUTTONS: bool = CASE == SCROLLED;
    #[cfg(feature = "slider")]
    const RANGE_CONTROLS: bool = true;
    #[cfg(feature = "fields")]
    const INPUTS: usize = if CASE == TWO_INPUTS { 2 } else { 0 };
    const MANIFEST: Option<&'static str> = match CASE {
        NO_GRANT => Some(r#"{"grants":["net.fetch"]}"#),
        _ => Some(r#"{"grants":["device.global-shortcuts"]}"#),
    };
    const GLOBAL_SHORTCUT: Option<&'static str> = Some(match CASE {
        WRONG_CHORD => "Control+PrintScreen",
        _ => "PrintScreen",
    });
}

fn open<const CASE: usize>(view: &str) -> Result<Display<App<CASE>>, String> {
    let source = format!(
        r#"component App:
  state count = 0
  state keys = ""
  action add:
    keys = `F${{count}}`
    count = count + 1
  view:
    column:
      text "Press PrintScreen"
{view}
"#
    );
    let plan = contract::compile(&source).unwrap();
    Display::with_calls(plan, App, (320, 240), 96, || {})
}

fn boot<const CASE: usize>(shortcuts: &str) -> Result<Display<App<CASE>>, String> {
    open(&format!(
        r#"      button "Add" press=add aria-keyshortcuts={shortcuts}"#
    ))
}

fn refusal<const CASE: usize>(shortcuts: &str) -> String {
    boot::<CASE>(shortcuts).err().unwrap()
}

#[test]
fn seeded_a_global_shortcut_needs_a_grant_and_a_command_before_a_window() {
    let named = r#""F5 PrintScreen""#;
    boot::<GRANTED>(named).unwrap();
    open::<GRANTED>(
        r#"      button "Add" press=add appearance="none" aria-keyshortcuts="PrintScreen""#,
    )
    .unwrap();
    boot::<GRANTED>(r#"(count == 0 ? "PrintScreen" : "F5")"#).unwrap();
    // An action can still supply this name.
    boot::<GRANTED>("keys").unwrap();
    for other in [r#""F5""#, r#""Control+Shift+PrintScreen""#] {
        let unused = refusal::<GRANTED>(other);
        assert!(unused.contains("aria-keyshortcuts"), "{unused}");
    }
    let grant = refusal::<NO_GRANT>(named);
    assert!(grant.contains("device.global-shortcuts"), "{grant}");
    let commands = refusal::<NO_COMMANDS>(named);
    assert!(commands.contains("COMMAND_BUTTONS"), "{commands}");
    let chord = refusal::<WRONG_CHORD>(r#""Control+PrintScreen""#);
    assert!(chord.contains("GLOBAL_SHORTCUT"), "{chord}");
    let scrolled = r#"      scroll height=40:
        button "Add" press=add aria-keyshortcuts="PrintScreen""#;
    let nested = r#"      scroll height=40:
        if count == 0:
          button "Add" press=add aria-keyshortcuts="PrintScreen""#;
    let listed = r#"      list height=40:
        for n in [1, 2] key=n:
          button "Add" press=add aria-keyshortcuts="PrintScreen""#;
    for view in [scrolled, nested, listed] {
        let hidden = open::<GRANTED>(view).err().unwrap();
        assert!(hidden.contains("aria-keyshortcuts"), "{hidden}");
        open::<SCROLLED>(view).unwrap();
    }
    let inert = r#"      button "Add" aria-keyshortcuts="PrintScreen""#;
    let radio = r#"      button "Add" press=add role="radio" aria-keyshortcuts="PrintScreen""#;
    let link = r#"      link "Add" press=add aria-keyshortcuts="PrintScreen""#;
    let unfocused =
        r#"      row role="button" press=add aria-label="Add" aria-keyshortcuts="PrintScreen""#;
    for view in [inert, radio, link, unfocused] {
        let other = open::<GRANTED>(view).err().unwrap();
        assert!(other.contains("aria-keyshortcuts"), "{other}");
    }
    for role in ["button", "Button", "button link"] {
        open::<GRANTED>(&format!(
            r#"      row role="{role}" tabindex=0 press=add aria-label="Add" aria-keyshortcuts="PrintScreen""#
        ))
        .unwrap();
    }
    #[cfg(feature = "fields")]
    {
        let inputs = refusal::<TWO_INPUTS>(named);
        assert!(inputs.contains("at most one input"), "{inputs}");
    }
}

#[test]
fn seeded_a_global_shortcut_runs_the_one_enabled_button_that_names_it() {
    let source = r#"component App:
  state count = 0
  action first:
    count = count + 1
  action second:
    count = count + 10
  view:
    column:
      text `${count}` testId="count"
      button "First" press=first aria-keyshortcuts=(count == 0 ? "F7 PrintScreen" : "F7")
      button "Second" press=second aria-keyshortcuts=(count == 0 ? "Control+PrintScreen" : "PrintScreen") disabled=(count == 21)
      if count == 11:
        button "Third" press=second aria-keyshortcuts="PrintScreen"
"#;
    // A slider runs no command, so its name cannot compete with a button's.
    let slider = r#"      input type="range" min=0 max=9 value=1 aria-label="Level" aria-keyshortcuts="PrintScreen""#;
    let slider = if cfg!(feature = "slider") { slider } else { "" };
    let plan = contract::compile(&format!("{source}{slider}\n")).unwrap();
    let mut app = Display::with_calls(plan, App::<GRANTED>, (320, 240), 96, || {}).unwrap();
    let show = |frame, _| Ok(frame);
    let watch = app.targets().watch_buttons();
    app.dispatch(exact_windows::Input::Expose, show).unwrap();
    let key = || watch.shortcut("PrintScreen");
    assert!(watch.shortcut("Shift").is_none());
    let count = |app: &Display<App<GRANTED>>| app.host.text("count").unwrap();
    let (press, late) = (key().unwrap(), key().unwrap());
    app.deliver(press, show).unwrap();
    assert_eq!(count(&app), "1");
    // The name has moved to the second button. A press of the earlier picture
    // runs neither.
    app.deliver(late, show).unwrap();
    assert_eq!(count(&app), "1");
    app.deliver(key().unwrap(), show).unwrap();
    assert_eq!(count(&app), "11");
    assert!(key().is_none(), "two buttons name the key");
    app.deliver(watch.invoke(watch.current()[1].id).unwrap(), show)
        .unwrap();
    assert_eq!(count(&app), "21");
    assert!(key().is_none(), "the button is disabled");
}
