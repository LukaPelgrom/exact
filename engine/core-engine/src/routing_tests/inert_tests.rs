//! Scrolls below an `inert` element while the host holds a revision.
use super::*;

/// An edit that sets or clears `inert` around a list decides its next scroll at once, before
/// a revision carries the edit and while the host holds one, with declared tabs or without.
/// So does an edit in the same turn as a route change.
#[test]
fn a_scroll_follows_live_inertness_while_a_revision_is_held() {
    for tab in ["tab ", ""] {
        let source = format!(
            r#"routes nav:
  {tab}home "/":
    item "/item"
component App:
  state blocked = true
  action turn:
    blocked = !blocked
  action leave:
    blocked = true
    nav = push(nav, "/item")
  view:
    main navigationKey=`${{top(nav).id}}`:
      button "Turn" press=turn testId="turn"
      button "Leave" press=leave testId="leave"
      for e in stack(nav) key=e.id:
        column navigationKey=`${{e.id}}`:
          column inert=blocked:
            list height=40 overflow-y="auto" testId=`rows-${{e.name}}`:
              view height=400
"#
        );
        let mut h = Host::new(&contract::compile(&source).unwrap());
        h.engine.open("/").unwrap();
        h.apply(&Op::Present);
        let mut scroll = |step: Op, taken: bool| {
            let said = h.apply(&step);
            let answer = if taken { "Accepted" } else { "Dropped" };
            let scrolled = h.apply(&Op::Scroll("rows-home"));
            assert!(
                scrolled.contains(answer),
                "{tab:?} {step:?}, {said}: {scrolled}"
            );
        };
        scroll(Op::Clock(0.), false);
        scroll(Op::Press("turn"), true);
        scroll(Op::Take, true);
        scroll(Op::Press("turn"), false);
        scroll(Op::Press("turn"), true);
        scroll(Op::Present, true);
        scroll(Op::Press("leave"), false);
        let top = h.apply(&Op::Scroll("rows-item"));
        assert!(top.contains("Dropped"), "{tab:?}: {top}");
    }
}
