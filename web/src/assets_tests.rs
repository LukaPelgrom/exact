use super::*;

#[test]
fn conditional_photos_visit_each_instruction_once() {
    let compiled = contract::compile(
        r#"component App:
  state dark = false
  state v = 1
  derive photos = [
    dark ? "assets/a" : "assets/b",
    `assets/c${`${(dark ? "?v=" : "assets/b?v=")}${v}`}`,
    `assets/d${`${(dark ? "assets/a?v=" : "?v=")}${v}`}`
  ]
  view:
    column:
      for photo in photos key=photo:
        image photo alt=photo width=40 height=40
"#,
    )
    .unwrap();
    let plan = Plan::new(&compiled);
    let flow = analyze_flow(&plan, plan.derives[0].body).unwrap();
    assert_eq!(
        flow.returned.strings,
        ["assets/a", "assets/b", "assets/c", "assets/d"]
            .map(String::from)
            .into()
    );
}

#[derive(Debug, Default, PartialEq)]
pub(super) struct Visits {
    pub(super) handlers: usize,
    pub(super) action_slots: usize,
    pub(super) uses: usize,
}

fn walk_images(source: &str) -> (Vec<String>, Visits) {
    let compiled = contract::compile_at_tier(source, contract::ComponentTier::Frames).unwrap();
    let plan = Plan::new(&compiled);
    let seeds: Vec<_> = plan
        .view_bindings()
        .filter(|b| b.kind == BindingKind::Prop && b.id == PropId::ImageSource as u16)
        .map(|b| (b.expr, None))
        .collect();
    let mut walker = AssetWalker::new(&plan, &seeds);
    (walker.run(), walker.visits)
}

#[test]
fn action_params_visit_only_their_own_handlers() {
    const N: usize = 200;
    let mut source = String::from("component App:\n  state selected = \"assets/none.svg\"\n");
    for i in 0..N {
        source += &format!("  action pick{i}(next: string):\n    selected = next\n");
    }
    source += "  view:\n    column:\n      image selected alt=\"Selected\" width=32 height=32\n";
    for i in 0..N {
        source += &format!(
            "      button press=pick{i}(\"assets/p{i}.svg\"):\n        text \"Pick {i}\"\n"
        );
    }
    let (found, visits) = walk_images(&source);
    let mut expected: Vec<_> = (0..N).rev().map(|i| format!("assets/p{i}.svg")).collect();
    expected.push("assets/none.svg".into());
    assert_eq!(found, expected);
    assert_eq!(visits.handlers, N);
}

#[test]
fn repeated_calls_keep_asset_order_and_skip_unrelated_uses() {
    // A record field keeps Card compiled once. A bare image prop would inline each use.
    let (found, visits) = walk_images(
        r#"type Photo = { file: string }
component App:
  state selected = "assets/start"
  state caption = ""
  action pick(next: string):
    selected = next
  action label(next: string):
    caption = next
  view:
    column:
      image selected alt=caption width=32 height=32
      button "One" press=pick("assets/one")
      Card(photo=Photo(file="assets/a"), tap=pick("assets/first"))
      Label(tap=label("assets/unused"))
      button "Two" press=pick("assets/two")
      Card(photo=Photo(file="assets/b"), tap=pick("assets/second"))
      Label(tap=label("assets/other"))

component Card(photo: Photo, tap: action()):
  view:
    button press=tap:
      image photo.file alt="Card" width=32 height=32

component Label(tap: action()):
  view:
    button "Label" press=tap
"#,
    );
    assert_eq!(
        found,
        [
            "assets/b",
            "assets/a",
            "assets/second",
            "assets/first",
            "assets/two",
            "assets/one",
            "assets/start",
        ]
    );
    assert_eq!(
        visits,
        Visits {
            handlers: 2,
            action_slots: 2,
            uses: 2,
        }
    );
}

#[test]
fn a_slot_and_its_writers_keep_each_field_and_case_selection() {
    let (found, _) = walk_images(
        r#"type Photo = { caption: string, file: string }
component App:
  state selected = Photo(caption="assets/unused", file="assets/Initial")
  action pick(next: Photo):
    selected = next
  view:
    column:
      image selected.file alt="Original" width=32 height=32
      image selected.file.toLowerCase() alt="Lower" width=32 height=32
      button "Pick" press=pick(Photo(caption="assets/ignored", file="assets/Next"))
"#,
    );
    assert_eq!(
        found,
        [
            "assets/next",
            "assets/initial",
            "assets/Next",
            "assets/Initial"
        ]
    );
}

#[test]
fn action_prop_calls_supply_the_bound_images() {
    let (mut found, _) = walk_images(
        r#"component App:
  state selected = "assets/start"
  state label = ""
  action pick(path: string):
    selected = path
  action rename(path: string):
    label = path
  view:
    column:
      image selected alt=label width=32 height=32
      Card(path="assets/chosen", choose=pick)
      Card(path="assets/unused", choose=rename)
component Card(path: string, choose: action(string)):
  action tap:
    choose(path)
  view:
    button "Pick" press=tap
"#,
    );
    found.sort();
    assert_eq!(found, ["assets/chosen", "assets/start"]);
}
