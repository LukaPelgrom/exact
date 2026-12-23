use super::*;

#[test]
#[ignore = "drives the virtual list in an offscreen AppKit window"]
fn reorder_virtual_rows_by_key() {
    let ws = workspace_root();
    exercise_window(
        &ws.join("apps/apple-gestures"),
        &ws.join("target/macos-reorder"),
        "AppleGestures",
        include_str!("Window.swift"),
        false,
    );
}

#[test]
#[ignore = "moves a row beyond its mounted window on the direct AppKit session"]
fn reorder_past_recycled_rows() {
    let ws = workspace_root();
    let app = tempfile::tempdir().unwrap();
    // The example's twelve rows can fit in the reserve on either side of the clip.
    let more = (13..=32)
        .map(|i| format!(r#", "t{i}""#))
        .collect::<String>();
    let source = fs::read_to_string(ws.join("apps/apple-gestures/app.contract")).unwrap();
    fs::write(
        app.path().join("app.contract"),
        source
            .replace(r#""t12"]"#, &format!(r#""t12"{more}]"#))
            .replace("  action showGestures:", r#"  state selected = ""
  state pointer = ""
  action start(e: PointerEvent):
    pointer = "down"
  action moving(e: PointerEvent):
    pointer = pointer + "-move"
  action finish(e: PointerEvent):
    pointer = pointer + "-up"
  action pick(item: string):
    selected = selected == item ? "" : item

  action showGestures:"#)
            .replace("2. Group Board", "${pointer} Group Board")
            .replace(
                "reorderdrop=onSingleDrop",
                r#"reorderdrop=onSingleDrop reorderGroup=(selected == "t3" ? "board" : "")"#,
            )
            .replace(
                r#"column reorderFor="single-list""#,
                r#"button reorderFor="single-list" cursor="crosshair" pointerdown=start pointermove=moving pointerup=finish press=pick(item) aria-selected=(selected == item) disabled=(item == "t2" && selected == "t1")"#,
            ),
    )
    .unwrap();
    fs::write(
        app.path().join("app.json"),
        r#"{"app":{"name":"Tasks","id":"org.example.tasks"},"host":{"macos":{"workerEngine":false}}}"#,
    )
    .unwrap();
    exercise_window(
        app.path(),
        &ws.join("target/macos-reorder-direct"),
        "Tasks",
        include_str!("Window.swift"),
        false,
    );
}
