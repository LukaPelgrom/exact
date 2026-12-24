//! Pages whose component draws its `children` twice.

use super::{boot, snap_tree};

/// `Frame` draws its fill twice, and `Save` needs a copy of its action for each place. The
/// fill beside it keeps the style, the bounds and the label of each place, as it does
/// inline, and a page the expansion refuses is refused.
#[test]
fn a_fill_drawn_twice_keeps_what_each_place_gives_it() {
    let twice = "children\n      children";
    let styled = "with style(color=\"#112233\"):\n        children\n      children";
    let merged = "row a11y-merge=true:\n        children\n      children";
    for (places, fill, refusal) in [
        (styled, "Tag(name=\"x\")", None),
        (styled, "text \"x\"", None),
        (merged, "Save(done=add)", None),
        (twice, "Box():\n          Scrolls(done=add)", None),
        (
            twice,
            "scroll:\n          text \"long\"",
            Some("lower-scroll-unbounded"),
        ),
    ] {
        let src = format!(
            r#"component App:
  state count = 0
  action add:
    count = count + 1
  view:
    row height=90:
      Frame():
        Save(done=add)
      Frame():
        {fill}
      Frame():
        text "plain"

component Frame:
  slot
  state taps = 0
  action tap:
    taps = taps + 1
  view:
    column:
      button `${{taps}}` press=tap
      {places}

component Save(done: action):
  action send:
    done()
  view:
    row role="group" aria-label="save":
      button "Save" press=send

component Tag(name: string):
  view:
    row:
      text name

component Box:
  slot
  view:
    column height=90:
      children

component Scrolls(done: action):
  action send:
    done()
  view:
    scroll role="group" aria-label="s":
      button "Save" press=send
"#
        );
        let [shared, inline] =
            [contract::compile(&src), contract::compile_inline(&src)].map(|plan| {
                plan.map(|plan| snap_tree(&boot(plan.redecode().unwrap()).unwrap()))
                    .map_err(|e| e.id)
            });
        assert_eq!(shared, inline, "{fill} in {places}");
        assert_eq!(shared.err().as_deref(), refusal, "{fill} in {places}");
    }
}
