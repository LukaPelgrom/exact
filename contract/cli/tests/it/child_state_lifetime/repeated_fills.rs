//! What children own when a component draws them twice.

use super::boot;

/// `Twice` draws its fill twice and starts its own state from a prop, which cannot expand
/// when the prop reads a view `let`. The page compiles, the calls beside it keep what they
/// own behind their arms, and a card that holds such a call is not copied at each use.
#[test]
fn a_fill_drawn_twice_leaves_the_rest_of_the_page_as_it_is() {
    let page = |calls: &str| {
        format!(
            r#"type P = {{
  n: number,
}}
component App:
  view:
    let seed = 1 + 1
    column:
{calls}
component Twice(start: number):
  slot
  state n = start
  view:
    column:
      text `${{n}}`
      row:
        children
      column:
        children
component Counter:
  state n = 0
  action up:
    n = n + 1
  view:
    button `${{n}}` press=up appearance="none"
component Card(start: number):
  view:
    column:
{}      Twice(start=start):
        Counter()
component Deck(start: number):
  view:
    column:
{}component Fold(start: bool):
  slot
  state open = start
  action turn:
    open = !open
  view:
    column:
      button "turn" press=turn appearance="none"
      if open:
        children
component Ask:
  resource rows = wait() as shape P[]
  view:
    text `${{rows.length}}`
"#,
            "      text \"line\"\n".repeat(90),
            "      Card(start=start)\n".repeat(10),
        )
    };
    let twice = "      Twice(start=seed):\n        Counter()\n";
    let ask = "      Fold(start=false):\n        Ask()\n";
    for uses in [2, 8] {
        let src = page(&[ask, twice].concat().repeat(uses));
        assert!(boot(&src).take_requests().is_empty(), "{uses} closed folds");
        let plan = contract::compile(&page(&"      Card(start=seed)\n".repeat(uses))).unwrap();
        assert_eq!(plan.component_uses.len(), uses + 2);
    }
    let plan = contract::compile(&page(&"      Deck(start=seed)\n".repeat(10))).unwrap();
    let bytes = plan.encode().len();
    assert!(bytes < 8_192, "{bytes} bytes");
}
