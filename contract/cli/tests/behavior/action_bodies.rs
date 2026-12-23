use super::exact_runner::{Event, Kernel, Runner};
use exact_plan::{bytecode::instructions, Opcode, Plan, Value};
use std::path::Path;

fn boot(plan: Plan) -> Runner {
    Runner::boot(plan, (), Kernel::with_monospace(), Default::default(), "/").unwrap()
}

fn press(runner: &mut Runner, button: &str) {
    let key = runner.kernel().find_by_test_id(button)[0];
    let view = runner.kernel().node_by_key(key).unwrap().id;
    runner.dispatch(view, Event::Press).unwrap();
}

#[test]
fn an_action_can_add_a_photo_to_a_picked_file_list() {
    let source = r#"component App:
  state taken: Picked[] = []
  action addTaken(p: Picked):
    taken = taken.concat([p with { name: "cover.jpg" }])
  action addOne(path: string):
    addTaken(Picked(name="a.jpg", path=path, type="image/jpeg", size=10, width=none, height=none, duration=none))
  view:
    button "Add" press=addOne("app:/tmp/a.jpg") testId="add"
"#;
    let mut runner = boot(contract::compile(source).unwrap());
    press(&mut runner, "add");
    let file = Value::record(vec![
        Value::str("app:/tmp/a.jpg"),
        Value::str("cover.jpg"),
        Value::str("image/jpeg"),
        Value::Number(10.),
        Value::Option(None),
        Value::Option(None),
        Value::Option(None),
    ]);
    assert_eq!(runner.slot("taken"), Some(&Value::list(vec![file])));

    let measurements = "width=none, height=none, duration=none";
    let short = source.replace(&format!(", {measurements}"), "");
    let error = contract::compile(&short).unwrap_err();
    assert_eq!(error.id, "type-record-missing", "{error}");
    assert!(error.message.contains(measurements), "{error}");
    let error = contract::compile(&short.replace(", size=10", "")).unwrap_err();
    assert!(error.message.contains("`size`"), "{error}");
    assert!(!error.message.contains("size=none"), "{error}");
}

#[test]
fn picked_actions_still_bind_positional_arguments_beside_named_fields() {
    let source = r#"component App:
  state label = ""
  action Picked(prefix: string, file: Picked):
    label = prefix + file.name
  provide:
    save = Picked("Saved ")
  view:
    Form()
component Form:
  inject:
    save: action(Picked)
  view:
    Photo(Picked=save, path="app:/photo.jpg")
component Photo(Picked: action(Picked), path: string):
  view:
    button "Save" testId="save" press=Picked(Picked(path=path, name="b.jpg", type="image/jpeg", size=4, width=some(2), height=some(1), duration=none))
"#;
    let mut runner = boot(contract::compile(source).unwrap());
    press(&mut runner, "save");
    assert_eq!(runner.slot("label"), Some(&Value::str("Saved b.jpg")));
    let lean = contract::lean::lean_components(source, "photo").unwrap();
    assert!(lean.contains(r#"("save", (.call "Picked" ["#), "{lean}");
    assert!(lean.contains(r#"(.record "Picked" .none"#), "{lean}");
}

const NESTED: &str = r#"component App:
  state result = 0
  action accept(n: number):
    result = n
  view:
    column:
      Parent(value=2, callback=accept)
      Parent(value=7, callback=accept)

component Parent:
  props:
    value: number
    callback: action
  state count = 0
  action forward(n: number):
    let next = n + count
    count = count + 1
    callback(next)
  view:
    Child(value=value, callback=forward)

component Child:
  props:
    value: number
    callback: action
  action tap:
    callback(value)
  view:
    button press=tap testId=`tap-${value}`:
      text "Tap"
"#;

#[test]
fn lean_distinguishes_action_props_from_value_captures() {
    let typed = NESTED.replace("callback: action", "callback: action(number)");
    for source in [NESTED, &typed] {
        let emitted = contract::lean::lean_components(source, "nested").unwrap();
        assert_eq!(emitted.matches("action := true").count(), 2);
        assert_eq!(emitted.matches("action := false").count(), 2);
    }
}

#[test]
fn only_dispatchable_lifted_actions_need_their_own_bodies() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../corpus/nested.contract");
    let (plan, map) = contract::compile_path_source_mapped(&path, NESTED).unwrap();
    let plan = Plan::decode(&plan.encode()).unwrap();
    assert_eq!(plan.actions.len(), 3);
    let mut ranges = std::collections::HashSet::new();
    plan.each_code(&mut |code| {
        ranges.insert(code);
    });
    assert_eq!(
        ranges.iter().map(|c| c.len as usize).sum::<usize>(),
        plan.code.len()
    );
    assert_eq!(plan.str(plan.actions[0].name), "accept");
    for handler in &plan.handlers {
        let action = plan.action(handler.action);
        assert!(plan.str(action.name).starts_with("tap#"));
        let mut lines = Vec::new();
        for op in instructions(plan.code(action.body)).map(Result::unwrap) {
            if op.op == Opcode::StoreSlot {
                let pc = (u64::from(handler.action.0) << 32) | op.pc as u64;
                let (_, (start, _)) = map.write(pc).unwrap();
                lines.push(start.line);
            }
        }
        assert_eq!(lines, [17, 4]);
    }
    let mut runner = boot(plan);
    for (button, expected) in [("tap-2", 2.), ("tap-7", 7.), ("tap-2", 3.)] {
        press(&mut runner, button);
        assert_eq!(runner.slot("result"), Some(&Value::Number(expected)));
    }
}

#[test]
fn forwarded_parameters_do_not_need_a_second_local() {
    let source = NESTED
        .replace(
            "component App:",
            "fn twice(x: number) -> number = x * 2\ncomponent App:",
        )
        .replace("callback(value)", "callback(twice(value))");
    let plan = contract::compile(&source).unwrap();
    let action = plan.action(plan.handlers[0].action);
    let ops: Vec<_> = instructions(plan.code(action.body))
        .map(|op| op.unwrap().op)
        .collect();
    // The function result and the computed sum each need one binding.
    assert_eq!(
        ops.iter().filter(|&&op| op == Opcode::BindLocal).count(),
        2,
        "{ops:?}"
    );
}

#[test]
fn framed_handlers_and_local_calls_retain_their_lifted_targets() {
    let source = r#"component App:
  view:
    column:
      Panel(label="left")
      Panel(label="right")

component Panel:
  props:
    label: string
  state count = 0
  action unused:
    count = 100
  action bump:
    count = count + 1
  view:
    column role="group":
      Control(label=label, go=bump)
      text `${count}`

component Control:
  props:
    label: string
    go: action()
  action forward:
    go()
  view:
    column:
      button press=go testId=label:
        text label
      button "Forward" press=forward
"#;
    let plan = Plan::decode(&contract::compile(source).unwrap().encode()).unwrap();
    assert_eq!(plan.actions.len(), 4);
    assert_eq!(plan.component_use_actions.len(), 2);
    let prop = plan.handlers[0].action;
    assert!(plan.component_action_prop(prop).is_some());
    let forward = plan.action(plan.handlers[1].action);
    let call = instructions(plan.code(forward.body))
        .map(Result::unwrap)
        .find(|op| op.op == Opcode::CallActionProp)
        .unwrap();
    assert_eq!(call.args[0], u64::from(prop.0));
    for (index, arg) in plan.component_use_actions.iter().enumerate() {
        assert_eq!(
            plan.str(plan.action(arg.target).name),
            format!("bump#{}", index + 1)
        );
    }
}

#[test]
fn mutation_completions_and_send_locations_survive_compaction() {
    let source = r#"component App:
  view:
    column:
      Form(amount=2)
      Form(amount=3)
component Form:
  props:
    amount: number
  mutation saved as shape string then finish
  state count = 0
  action finish:
    count = count + amount
  action submit:
    send saved = save(amount)
  view:
    button press=submit:
      text `${count}`
"#;
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../corpus/form.contract");
    let (plan, map) = contract::SourceMap::compile_path_source_capturing(
        &path,
        source,
        contract_lower::CaptureSites::Admission,
    )
    .unwrap();
    let map = map.unwrap();
    let plan = Plan::decode(&plan.encode()).unwrap();
    assert_eq!(plan.actions.len(), 4);
    for (i, mutation) in plan.mutations.iter().enumerate() {
        let then = plan.action(mutation.then.unwrap());
        assert_eq!(plan.str(then.name), format!("@then:saved#{}", i + 1));
        let id = plan.handlers[i].action;
        let send = instructions(plan.code(plan.action(id).body))
            .map(Result::unwrap)
            .find(|op| op.op == Opcode::Send)
            .unwrap();
        assert_eq!(send.args[0] as usize, i);
        assert_eq!(map.command(id, send.pc).unwrap().1.line, 14);
    }
}

#[test]
fn lifted_actions_capture_only_the_inputs_their_calls_read() {
    let source = r#"component App:
  state result = ""
  action record(tag: string, value: number):
    result = `${tag}=${value}`
  provide:
    scale = 3
    unused = 99
  view:
    column:
      Panel(step=2, base=5, save=record("save"), reset=record("reset"))
      text result

component Panel:
  props:
    step: number
    base: number
    save: action
    reset: action
  inject:
    scale: number
    unused: number
  state count = 0
  derive scaled = base * scale
  derive total = scaled + 1
  action bump:
    count = count + step
  action submit:
    if total > 0:
      commit(total)
  action commit(base: number):
    bump()
    save(base)
  action clear:
    reset(0)
  view:
    column:
      button press=bump testId="bump":
        text `${count}` testId="count"
      Leaf(run=submit)
      button "Clear" press=clear testId="clear"
      button "Submit" press=submit
      button "Commit" press=commit(0)

component Leaf:
  props:
    run: action
  action go:
    run()
  view:
    button "Go" press=go testId="go"
"#;
    let plan = Plan::decode(&contract::compile(source).unwrap().encode()).unwrap();
    let params = |name: &str| {
        let action = plan
            .actions
            .iter()
            .find(|a| plan.str(a.name) == name)
            .unwrap();
        action
            .params
            .iter()
            .map(|id| plan.str(plan.param(id).name))
            .collect::<Vec<_>>()
    };
    assert_eq!(params("bump#1"), ["@capture:1:0"]);
    assert_eq!(
        params("submit#1"),
        [
            "@capture:1:0",
            "@capture:1:1",
            "@capture:1:2",
            "@capture:1:a2:0"
        ]
    );
    let commit = params("commit#1");
    assert_eq!(commit.len(), 3);
    assert_eq!(commit[..2], ["@capture:1:0", "@capture:1:a2:0"]);
    assert_eq!(params("clear#1"), ["@capture:1:a3:0"]);
    assert_eq!(params("go#2").len(), 4);
    assert_eq!(
        plan.handlers.iter().map(|h| h.args.len).collect::<Vec<_>>(),
        [1, 4, 1, 4, 3]
    );
    let mut runner = boot(plan);
    for (id, result) in [("bump", ""), ("go", "save=16"), ("clear", "reset=0")] {
        press(&mut runner, id);
        assert_eq!(runner.slot("result"), Some(&Value::str(result)));
    }
    assert_eq!(runner.slot("count#1"), Some(&Value::Number(4.0)));
}
