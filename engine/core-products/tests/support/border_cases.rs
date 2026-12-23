// Each block gives a case name, a source template and the expected result.
// A {guard} block runs once for membership and once for length.
const APP: &str = r#"component App:
  state picked = ["A"]
"#;
const ACTIONS: &str = r#"  action both:
    picked = ["A","B"]
  action other:
    picked = ["B"]
  action clear:
    picked = []
  action reset:
    picked = ["A"]
"#;
const BUTTONS: &str = r#"  view:
    column gap=4:
      button "both" press=both testId="both"
      button "other" press=other testId="other"
      button "clear" press=clear testId="clear"
      button "reset" press=reset testId="reset"
"#;

fn source(form: &str, body: &str) -> String {
    match form {
        "app" => body.into(),
        "loop" => format!(
            r#"{APP}  action pick(name: string):
    picked = [name]
  view:
    column gap=12 padding=48:
      for name in ["A", "B"] key=name:
        button press=pick(name) padding=16 {}:
          text name
"#,
            body.trim_end()
        ),
        "clear" | "override" => {
            let derive = if form == "override" {
                "  derive chosen = picked.includes(\"A\")\n"
            } else {
                ""
            };
            format!(
                r#"{APP}{derive}  action clear:
    picked = []
  view:
    button "Clear" press=clear {body}"#
            )
        }
        "view" => {
            format!("{APP}{ACTIONS}{BUTTONS}      view testId=\"probe\" width=90 height=16 {body}")
        }
        "rows" => format!("{APP}{ACTIONS}{BUTTONS}{body}"),
        "state" => {
            let (state, view) = body.split_once("      view ").unwrap();
            format!("{APP}{ACTIONS}{state}{BUTTONS}      view {view}")
        }
        _ => panic!("unknown template {form}"),
    }
}

pub fn matrix() -> impl Iterator<Item = (&'static str, &'static str, String)> {
    include_str!("borders.txt")
        .split('@')
        .skip(1)
        .flat_map(|block| {
            let (header, body) = block.split_once('\n').unwrap();
            let [name, form, expected] = header.split_whitespace().collect::<Vec<_>>()[..] else {
                panic!("{header}");
            };
            let body = body.replace("      {pairs}\n", include_str!("border_pairs.txt"));
            let guards = [r#"picked.includes("A")"#, "picked.length > 0"];
            guards
                .into_iter()
                .take(if body.contains("{guard}") { 2 } else { 1 })
                .map(move |guard| {
                    (
                        name,
                        expected,
                        source(form, &body.replace("{guard}", guard)),
                    )
                })
        })
}

#[cfg(not(test))]
pub fn products() -> impl Iterator<Item = (&'static str, exact_plan::Plan)> {
    matrix().filter_map(|(name, expected, src)| match expected {
        "invalid" | "refuse" => None,
        _ => Some((name, contract::compile(&src).unwrap())),
    })
}
