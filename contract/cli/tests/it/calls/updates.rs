use super::{boot, press, refused, text_of};
use exact_plan::{bytecode::instructions, Opcode};

const DRAFT: &str = include_str!("../../../../../apps/web-fixture/turn/draft/app.contract");

#[test]
fn nested_edits_keep_locals_in_their_own_component() {
    let mut runner = boot(include_str!(
        "../../../../../semantics/corpus/actions/calls/record-locals.contract"
    ));
    press(&mut runner, "go");
    assert_eq!(text_of(&runner, "result"), "[FRONT][BACK]");
}

#[test]
fn exclusive_edits_share_one_component_frame() {
    for choice in [
        "if label == \"one\":\n      first()\n    else:\n      second()",
        "match selected:\n      some(value):\n        first()\n      none:\n        second()",
    ] {
        let source = DRAFT
            .replace(
                "  action edit:",
                "  state selected: string? = none\n  action edit:",
            )
            .replace("first()\n    second()", choice);
        let plan = contract::compile_at_tier(&source, contract::ComponentTier::Frames).unwrap();
        assert_eq!(plan.component_def_frames.len(), 1, "{choice}");
        assert_eq!(plan.component_uses.len(), 2);
    }
}

#[test]
fn helpers_publish_one_record_on_the_taken_path() {
    for button in ["clean", "reverse", "nested", "one", "two"] {
        let mut runner = boot(DRAFT);
        press(&mut runner, button);
        assert_eq!(text_of(&runner, "result"), "[Cat][猫]", "{button}");
    }
    let mut runner = boot(DRAFT);
    press(&mut runner, "choose");
    press(&mut runner, "clean");
    assert_eq!(text_of(&runner, "result"), "[Dog][猫]");

    let plan = contract::compile(DRAFT).unwrap();
    for (name, stores) in [("clean", 1), ("nested", 2), ("choose", 1)] {
        let action = plan
            .actions
            .iter()
            .find(|a| plan.str(a.name) == name)
            .unwrap();
        let ops = || instructions(plan.code(action.body)).map(Result::unwrap);
        if name == "clean" {
            assert_eq!(ops().filter(|i| i.op == Opcode::LoadSlot).count(), 2);
            assert!(!ops().any(|i| i.op == Opcode::BindLocal));
        }
        for op in [Opcode::StoreSlot, Opcode::Record] {
            assert_eq!(
                ops().filter(|i| i.op == op).count(),
                stores,
                "{name} {op:?}"
            );
        }
    }
}

#[test]
fn conflicting_helpers_name_both_calls_and_the_repair() {
    for edit in ["front: draft.front.trim()", "back: draft.front.trim()"] {
        let error = refused(&DRAFT.replace("back: draft.back.trim()", edit));
        assert_eq!(error.id, "analyze-read-after-assign");
        assert_eq!(error.span.line, 8);
        assert_eq!(error.related[0].span.line, 6);
        for phrase in ["trimFront", "trimBack", "single `with`"] {
            assert!(error.message.contains(phrase), "{error}");
        }
    }
}

#[test]
fn unrelated_calls_keep_their_own_locals_between_edits() {
    let source = include_str!("../../../../../semantics/corpus/actions/calls/record.contract");
    let mut runner = boot(source);
    press(&mut runner, "clean");
    assert_eq!(text_of(&runner, "result"), "[Cat][猫][animals][Dog]");

    let plan = runner.plan();
    let action = plan
        .actions
        .iter()
        .find(|a| plan.str(a.name) == "clean")
        .unwrap();
    let mut locals = 0;
    let mut stores = Vec::new();
    for op in instructions(plan.code(action.body)).map(Result::unwrap) {
        match op.op {
            Opcode::BindLocal => locals += 1,
            Opcode::DropLocal => locals -= 1,
            Opcode::StoreSlot => stores.push(locals),
            _ => {}
        }
    }
    // Each save needs only the pending front and its own trimmed value.
    assert_eq!(stores, [2, 2, 2]);
    let lean = contract::lean::lean(source, "SaveDraft").unwrap();
    assert_eq!(lean.matches("(.call \"save\"").count(), 2);
}

/// `key=` needs a frame, and separate frame dispatches would lose the first edit.
#[test]
fn a_keyed_component_cannot_edit_one_record_through_two_props() {
    let source = DRAFT
        .replace("  state draft =", "  state editor = \"a\"\n  state draft =")
        .replace("second=trimBack)", "second=trimBack) key=editor");
    assert_eq!(refused(&source).id, "lower-component-key");
}
