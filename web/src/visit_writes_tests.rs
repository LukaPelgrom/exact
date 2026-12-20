use super::*;

#[test]
fn credential_classification_bounds_eighteen_choices() {
    let mut source = String::from("component App\n  state draft = \"\"\n");
    for index in 0..18 {
        source.push_str(&format!("  state flag{index} = false\n"));
    }
    let alternatives = (0..18)
        .map(|index| format!(r#"(flag{index} ? "a" : "b")"#))
        .collect::<Vec<_>>()
        .join(" + ");
    source.push_str(&format!(
        r#"  action edit(value: string)
    draft = value
  view
    input autocomplete=({alternatives}) input=edit aria-label="Draft"
"#
    ));
    let raw = contract::compile(&source).unwrap();
    let (site, node) = raw
        .nodes
        .iter()
        .enumerate()
        .find(|(_, node)| address_payloads::control(node))
        .unwrap();
    let start = std::time::Instant::now();
    let failures = &mut vec![None; raw.regions.len()];
    let is_credential = credential(&raw, &OnceCell::new(), failures, site, &node);
    let elapsed = start.elapsed();
    eprintln!(
        "Eighteen credential choices: {:.3} ms",
        elapsed.as_secs_f64() * 1_000.
    );
    assert!(!is_credential);
    assert!(elapsed.as_millis() < 50, "{elapsed:?} exceeds 50 ms");
}

#[test]
fn seeded_visit_graph_follows_arguments_branches_and_continuations() {
    let source = r#"
type Reply = {
  value: string,
}
source write(value: string) -> Reply:
  url "https://routes.example/write/{value}"
  method "POST"
  body json
component App:
  state draft = ""
  state viaArgument = ""
  state viaBranch = ""
  state viaReply = ""
  state viaPaste = false
  state ordinary = ""
  mutation reply as shape Reply then finish
  action edit(value: string):
    draft = value
  action record(value: string):
    viaArgument = value
    if value.length > 0 && value != "":
      viaBranch = "filled"
    ordinary = "ordinary"
  action argument:
    openURL(viaArgument)
  action inspect:
    openURL(viaBranch)
  action request:
    send reply = write(draft)
  action finish:
    viaReply = match reply { case some(answer) => answer.value, case none => "" }
  action response:
    openURL(viaReply)
  action pasted:
    viaPaste = true
  action clipboard:
    openURL(`${viaPaste}`)
  view:
    column:
      input type="password" input=edit paste=pasted aria-label="Password"
      button press=record(draft):
        text "Record"
      button press=inspect:
        text "Inspect"
      button press=request:
        text "Request"
"#;
    let read = |source: &str| {
        let plan = contract::compile(source).unwrap();
        let mut actions: Vec<_> = addresses(&plan)
            .unwrap()
            .into_iter()
            .map(|(_, sink)| match sink {
                Sink::Command { action, .. } | Sink::Mutation { action, .. } => {
                    plan.str(plan.actions[action].name).to_owned()
                }
                _ => panic!("unexpected address sink"),
            })
            .collect();
        actions.sort();
        actions
    };
    // The branch condition, the paste event and the response carry no field value.
    assert_eq!(read(source), ["argument", "request"]);
    let ordinary = source.replace("send reply = write(draft)", "send reply = write(ordinary)");
    assert_eq!(read(&ordinary), ["argument"]);
    let carried = source
        .replace("viaBranch = \"filled\"", "viaBranch = value")
        .replace("openURL(viaReply)", "openURL(viaReply + draft)")
        .replace("openURL(`${viaPaste}`)", "openURL(draft)");
    assert_eq!(
        read(&carried),
        ["argument", "clipboard", "inspect", "request", "response"]
    );
}

#[test]
fn seeded_unknown_type_keeps_path_protection_without_refusing_addresses() {
    let source = r#"
routes nav
  home "/"
    item "/items/:id"
component App
  state draft = ""
  state kind = "text"
  action edit(value: string)
    draft = value
  action next
    nav = push(nav, path("item", draft))
  view
    column
      input type="text" input=edit value=draft aria-label="Draft"
      text kind
      button press=next
        text "Next"
"#;
    let mut compiled = contract::compile(source).unwrap();
    let plan = Plan::new(&compiled);
    let (site, node) = plan
        .nodes
        .iter()
        .enumerate()
        .find(|(_, node)| node.node_type == NodeType::TextInput as u8)
        .unwrap();
    let type_binding = node
        .bindings
        .iter()
        .find(|&id| plan.binding(id).id == PropId::Type as u16)
        .unwrap();
    assert!(props::binding(&plan, site, PropId::Autocomplete).is_none());
    assert_eq!(first_sensitive_field(&plan), None);
    let unknown = plan
        .bindings
        .iter()
        .find(|binding| {
            binding.id == PropId::Text as u16
                && exact_plan::bytecode::instructions(plan.code(binding.expr))
                    .flatten()
                    .any(|op| op.op == Opcode::LoadSlot)
        })
        .unwrap()
        .expr;
    compiled.bindings.to_mut()[type_binding.0 as usize].expr = unknown;
    let plan = Plan::new(&compiled);
    assert_eq!(first_sensitive_field(&plan), Some(site));
    assert!(addresses(&plan).unwrap().is_empty());

    let known = source.replace("type=\"text\"", "type=\"password\"");
    let compiled = contract::compile(&known).unwrap();
    assert_eq!(addresses(&Plan::new(&compiled)).unwrap().len(), 1);
}

#[test]
fn action_props_carry_field_values_to_the_bound_parameter() {
    let plan = contract::compile_at_tier(
        r#"component App:
  state draft = ""
  action edit(value: string):
    draft = value
  action visit(prefix: string, value: string):
    openURL(prefix + value)
  view:
    column:
      input type="password" input=edit aria-label="Password"
      Link(value=draft, follow=visit("https://a.example/"))
      Link(value=draft, follow=visit("https://b.example/"))
component Link(value: string, follow: action(string)):
  action submit:
    follow(value)
  view:
    button "Visit" press=submit
"#,
        contract::ComponentTier::Frames,
    )
    .unwrap();
    assert_eq!(plan.component_defs.len(), 1);
    assert_eq!(addresses(&plan).unwrap().len(), 1);
}
