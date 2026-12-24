#[test]
fn advisory_updates_use_the_selected_property() {
    let plan = contract::compile(
        r#"component App:
  state count = 0
  state hint = "First"
  state enabled = true
  action step:
    hint = count == 0 ? "Second" : ""
    count = count + 1
  view:
    column:
      button "Share" testId="button" title=(count == 0 ? "Share" : "Send") aria-description=hint press=step
      input aria-label="Name" testId="field" title="Editor" aria-description=hint
      input type="checkbox" switch bind=enabled aria-label="Daily reminder" testId="switch" aria-description=hint
      text "Guide" href="/guide" testId="link" aria-description=hint
      column role="img" aria-label="Chart" testId="image" aria-description=hint
      image "symbol:star" alt="Star" testId="star" aria-description=hint
      image "symbol:star" alt="" testId="decoration" aria-description=hint
"#,
    )
    .unwrap();
    let names = [
        "button",
        "field",
        "switch",
        "link",
        "image",
        "star",
        "decoration",
    ];
    let (mut engine, mut scene, nodes) = mount(plan, &names);
    for (step, hint) in [Some("First"), Some("Second"), None]
        .into_iter()
        .enumerate()
    {
        if step > 0 {
            assert_eq!(
                engine.post(Event::Press { node: nodes[0] }),
                Verdict::Queued
            );
            assert_eq!(engine.run(), Verdict::Accepted);
            apply_next(&mut engine, &mut scene);
        }
        for (&node, name) in nodes.iter().zip(names) {
            let expected = match name {
                "decoration" => None,
                _ if cfg!(exact_advisory) => hint,
                "button" => Some(if step == 0 { "Share" } else { "Send" }),
                "field" => Some("Editor"),
                _ => None,
            };
            let actual = scene
                .row::<exact_scene::AdvisoryTitle>(node)
                .map(|r| r.1.as_str());
            assert_eq!(actual, expected, "{name} at step {step}");
        }
    }
}

#[test]
fn slider_value_text_follows_the_page_and_clears_without_moving_the_thumb() {
    use exact_scene::{FormControl, Text};
    let plan = contract::compile(
        r#"component Seek:
  state page = 2
  state describe = true
  action choose(n: number):
    page = n
  action clear:
    describe = false
  view:
    column:
      input type="range" min=1 max=5 step=1 value=page input=choose aria-label="Page" aria-valuetext=(describe ? `${page} of 5` : "") testId="page"
      button "Clear" press=clear testId="clear"
"#,
    ).unwrap();
    let (mut engine, mut scene, ids) = mount(plan, &["page", "clear"]);
    let page = scene.item(ids[0]).unwrap().node;
    assert_eq!(scene.row::<Text>(page.node).unwrap().1, "2 of 5");
    let choose = Event::Native {
        target: Target::new(scene.header.revision, page.node, page.generation),
        kind: NativeEvent::ControlInput,
        request: 0,
        value: "3".into(),
    };
    let clear = Event::Press { node: ids[1] };
    for (event, expected) in [(choose, Some("3 of 5")), (clear, None)] {
        assert_eq!(engine.post(event), Verdict::Queued);
        assert_eq!(engine.run(), Verdict::Accepted);
        apply_next(&mut engine, &mut scene);
        let text = scene.row::<Text>(page.node).map(|r| r.1.as_str());
        assert_eq!(text, expected);
        assert_eq!(scene.row::<FormControl>(page.node).unwrap().0.value, 3.);
    }
}
