//! `timeline Name` and `animation-timeline=Name` (LLP 1055.002 D1, D2): the
//! row reads `-exact-clock(Name)`, its animations stay on the clock, and two
//! declarations of one name meet as a refusal, never as one shared phase.

use crate::exact_runner::Kernel;
use crate::exact_runner::{DataError, DataSource, Runner};
use exact_kernel_style::StyleId;
use exact_plan::{Plan, Value as PlanValue};
use std::path::PathBuf;

struct NoData;
impl DataSource for NoData {
    fn query(&mut self, source: &str, _: &[PlanValue]) -> Result<PlanValue, DataError> {
        Err(DataError::UnknownSource(source.into()))
    }
}

const SOURCE: &str = "timeline Pending

keyframes pending
  from opacity=0.4
  to opacity=1

style Waiting
  animation=\"pending 800ms ease-in-out infinite alternate\"
  animation-timeline=Pending

component App
  view
    column
      text \"Unlocking\" testId=\"lock\" animation=\"pending 800ms ease-in-out infinite alternate\" animation-timeline=Pending
      text \"Starting\" testId=\"engine\" class=Waiting
      text \"Alone\" testId=\"alone\" animation=\"pending 800ms infinite\"
";

fn clock(r: &Runner<NoData>, test_id: &str) -> Option<String> {
    let k = r.kernel();
    let node = k.node_by_key(k.find_by_test_id(test_id)[0]).unwrap();
    assert!(node.style.mask.has(StyleId::Animation) || test_id == "alone");
    node.style
        .rare
        .animation_timeline
        .clock()
        .map(str::to_owned)
}

#[test]
fn a_named_clock_timeline_reaches_the_row_and_keeps_an_infinite_animation() {
    let plan = contract::compile(SOURCE).unwrap();
    let r = Runner::boot(
        Plan::decode(&plan.encode()).unwrap(),
        NoData,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    assert_eq!(clock(&r, "lock").as_deref(), Some("Pending"));
    assert_eq!(clock(&r, "engine").as_deref(), Some("Pending"));
    assert_eq!(clock(&r, "alone"), None);
}

#[test]
fn a_style_naming_no_timeline_is_refused() {
    let e = contract::compile(
        "style S\n  animation-timeline=Nope\ncomponent App\n  view\n    text \"x\" class=S\n",
    )
    .unwrap_err();
    assert_eq!(e.id, "contract-timeline-unknown");
}

#[test]
fn a_style_row_reads_a_parameter_by_its_bare_name() {
    let source = |row: &str| {
        format!(
            "style Tile(w: number)\n  {row}\ncomponent App\n  view\n    text \"x\" testId=\"x\" style=[Tile(120)]\n"
        )
    };
    let plan = contract::compile(&source("width=w")).unwrap();
    let r = Runner::boot(
        Plan::decode(&plan.encode()).unwrap(),
        NoData,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let k = r.kernel();
    let node = k.node_by_key(k.find_by_test_id("x")[0]).unwrap();
    assert_eq!(
        node.style.width,
        exact_kernel_style::Dimension::Points(120.0)
    );
    // Any other name is refused where it is written: a declared timeline's too,
    // which only `animation-timeline` takes.
    for (declared, name) in [("", "wide"), ("timeline wide\n", "wide")] {
        let source = format!("{declared}{}", source(&format!("width={name}")));
        let e = contract::compile(&source).unwrap_err();
        assert_eq!(
            (e.id.as_str(), e.message.as_str()),
            ("type-unknown-name", "unknown name `wide` in `style Tile`: a bare name here is a parameter (`w`); a CSS keyword is quoted, as in `display=\"flex\"`")
        );
        assert_eq!(
            &source.lines().nth(e.span.line as usize - 1).unwrap()[e.span.col as usize - 1..],
            "wide"
        );
    }
    let e = contract::compile(
        "style Tile():\n  width=wide\ncomponent App:\n  view:\n    box style=Tile\n",
    )
    .unwrap_err();
    assert_eq!(
        (e.id.as_str(), e.message.as_str()),
        ("type-unknown-name", "unknown name `wide` in `style Tile`, which takes no parameters; a CSS keyword is quoted, as in `display=\"flex\"`")
    );
    let e = contract::compile(&source("animation-timeline=wide")).unwrap_err();
    assert_eq!(
        (e.id.as_str(), e.message.as_str()),
        (
            "contract-timeline-unknown",
            "`animation-timeline=wide` in `style Tile`: no `timeline wide` is declared or used"
        )
    );
}

/// A `use` line cannot bring a style's parameter, so the check offers none.
#[test]
fn an_unknown_name_in_a_style_row_adds_no_use_line() {
    let app = App::new("style-row-use");
    let source = "style Tile(w: number)\n  width=wide\ncomponent App\n  view\n    text \"x\" style=[Tile(120)]\n";
    let path = app.write("app.contract", source);
    app.write("sizes.contract", "fn wide() -> number = 120\n");
    let (report, _) = contract::check_and_fix_path(&path).unwrap();
    let found = &report.diagnostics[0];
    assert_eq!(found.error.id, "type-unknown-name");
    assert!(found.fixes.is_empty(), "{:?}", found.fixes);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), source);
}

#[test]
fn a_timeline_declared_twice_in_one_file_is_refused() {
    let e = contract::compile("timeline A\ntimeline A\ncomponent App\n  view\n    text \"x\"\n")
        .unwrap_err();
    assert_eq!(e.id, "syntax-duplicate-declaration");
}

struct App(PathBuf);
impl App {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("exact-clock-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
    fn write(&self, name: &str, source: &str) -> PathBuf {
        let path = self.0.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, source).unwrap();
        path
    }
}

#[test]
fn a_timeline_is_imported_by_name_and_two_files_of_one_name_are_two_timelines() {
    let app = App::new("imports");
    let spinner = "timeline Pending\nkeyframes p\n  to opacity=0\ncomponent Spinner\n  view\n    text \"…\" animation=\"p 1s infinite\" animation-timeline=Pending\n";
    app.write("lib/spinner.contract", spinner);
    let one = app.write(
        "one.contract",
        "use Spinner, Pending from \"./lib/spinner.contract\"\nkeyframes q\n  to opacity=0\ncomponent App\n  view\n    column\n      Spinner()\n      text \"x\" animation=\"q 1s infinite\" animation-timeline=Pending\n",
    );
    let plan = format!("{:?}", contract::compile_path(&one).unwrap());
    assert!(plan.contains("-exact-clock(Pending)"), "{plan}");
    assert!(!plan.contains("Pending__"), "{plan}");
    // The app's own `Pending` and `p` are not the spinner's: each file's
    // names mean its own declarations, and the spinner's are renamed where
    // they are written (LLP 1091 D4/D5).
    let two = app.write(
        "two.contract",
        "use Spinner from \"./lib/spinner.contract\"\ntimeline Pending\nkeyframes p\n  to opacity=1\ncomponent App\n  view\n    column\n      Spinner()\n      text \"x\" animation=\"p 1s\" animation-timeline=Pending\n",
    );
    let plan = format!("{:?}", contract::compile_path(&two).unwrap());
    for name in [
        "-exact-clock(Pending)",
        "-exact-clock(Pending__spinner)",
        "p__spinner 1s infinite",
    ] {
        assert!(plan.contains(name), "{name}: {plan}");
    }
    // A file sees no timeline it does not name.
    let three = app.write(
        "three.contract",
        "use Spinner from \"./lib/spinner.contract\"\ncomponent App\n  view\n    column\n      Spinner()\n      text \"x\" animation=\"p 1s\"\n",
    );
    let e = contract::compile_path(&three).unwrap_err();
    assert_eq!(e.id, "contract-use-missing", "{e:?}");
    let _ = std::fs::remove_dir_all(&app.0);
}

#[test]
fn a_local_binding_of_the_name_shadows_the_timeline() {
    let src = "timeline Pending\nkeyframes p\n  to opacity=0\ncomponent App\n  state Pending = \"--drag\"\n  view\n    column\n      text \"x\" testId=\"x\" animation=\"p 1s\" animation-timeline=Pending\n";
    let plan = contract::compile(src).unwrap();
    let r = Runner::boot(
        Plan::decode(&plan.encode()).unwrap(),
        NoData,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let k = r.kernel();
    let node = k.node_by_key(k.find_by_test_id("x")[0]).unwrap();
    let t = &node.style.rare.animation_timeline;
    assert_eq!((t.clock(), t.name()), (None, Some("--drag")));
}

#[test]
fn every_entry_point_sees_the_clock() {
    let app = App::new("entries");
    let src = "timeline Pending\nkeyframes p\n  to opacity=0\ncomponent App\n  view\n    text \"x\" animation=\"p 1s infinite\" animation-timeline=Pending\n";
    let path = app.write("app.contract", src);
    contract::lean::lean(src, "App").unwrap();
    contract::lean::lean_path(&path, "App").unwrap();
    contract::symbols_json(&path, None).unwrap();
    let _ = std::fs::remove_dir_all(&app.0);
}
