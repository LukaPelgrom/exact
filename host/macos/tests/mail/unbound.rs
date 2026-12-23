#[test]
#[ignore = "types in fields that no handler reads on the worker"]
fn unbound_fields_on_appkit() {
    exercise_unbound(true);
}

#[test]
#[ignore = "types in fields that no handler reads with the worker disabled"]
fn unbound_fields_on_main() {
    exercise_unbound(false);
}

fn exercise_unbound(worker: bool) {
    super::exercise_list_fixture(
        worker,
        "Unbound",
        r#"component App:
  state rows = range(40)
  state keys = ""
  state held = "held"
  state turns = 0
  action pressed(k: string):
    keys = keys + k
  action turn:
    turns = turns + 1
  action swap:
    turns = turns + 1
    held = "swapped"
  view:
    column:
      input keydown=pressed aria-label="Free" testId="free" width=(180 + turns) height=30
      input keydown=pressed value="set" aria-label="Literal" testId="literal" width=(180 + turns) height=30
      textarea keydown=pressed aria-label="Area" testId="area" width=(180 + turns) height=40
      input type="password" keydown=pressed aria-label="Secret" testId="secret" width=(180 + turns) height=30
      input type="email" multiple=true keydown=pressed aria-label="Copies" testId="copies" width=(180 + turns) height=30
      input keydown=pressed value=held readonly=false aria-label="Draft" testId="draft" width=(180 + turns) height=30
      input keydown=pressed value=held aria-label="Shown" testId="shown" width=(180 + turns) height=30
      input keydown=pressed readonly=true aria-label="Fixed" testId="fixed" width=(180 + turns) height=30
      button press=turn testId="turn":
        text "Turn"
      button press=swap testId="swap":
        text "Swap"
      text(keys, testId="keys")
      text(`${turns}`, testId="turns")
      list virtualized=true width=320 height=120:
        for i in rows key=i:
          row height=40:
            text `Row ${i}`
"#,
        include_str!("UnboundWindow.swift"),
    );
    super::exercise_list_fixture(
        worker,
        "UnboundSearch",
        r#"routes nav:
  home "/"
component App:
  state rows = range(40)
  state turns = 0
  action turn:
    turns = turns + 1
  action follow(url: string):
    nav = push(nav, url)
  view:
    main navigationBack="back" navigationKey=`${top(nav).id}` navigate=follow width="100%" height="100%":
      for e in stack(nav) key=e.id:
        column navigationKey=`${e.id}` position="absolute" inset=0:
          header:
            h2 "Mail"
            input type="search" placeholder=`Find ${turns}` aria-label="Find mail" testId="search"
          button press=turn testId="turn":
            text "Turn"
          list virtualized=true width=320 height=120:
            for i in rows key=i:
              row height=40:
                text `Row ${i}`
"#,
        include_str!("UnboundSearch.swift"),
    );
}
