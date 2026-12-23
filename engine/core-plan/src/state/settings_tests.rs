//! Root settings are read before dependents and written only after settlement.
use super::*;
use alloc::sync::Arc;
use std::sync::Mutex;

#[derive(Default)]
struct Store {
    reads: Mutex<Vec<String>>,
    writes: Mutex<Vec<(String, f64)>>,
}

impl hooks::RootSettings for Store {
    fn load(&self, plan: &Plan, id: SlotsId) -> Option<Value> {
        let name = plan.str(plan.slot(id).name);
        self.reads.lock().unwrap().push(name.into());
        match name {
            "effect" => Some(Value::str("blur(4px)")),
            "size" => Some(Value::Number(13.)),
            "wrong" => Some(Value::Bool(true)),
            "oversized" => Some(Value::List(vec![Value::str("a"), Value::str("b")].into())),
            _ => None,
        }
    }

    fn save(&self, plan: &Plan, id: SlotsId, value: &Value) {
        let Value::Number(size) = value else {
            panic!("unexpected write {value:?}")
        };
        self.writes
            .lock()
            .unwrap()
            .push((plan.str(plan.slot(id).name).to_owned(), *size));
    }
}

#[test]
fn a_restored_filter_is_open_but_can_select_a_literal_blur() {
    for (filter, closed) in [
        ("effect", false),
        ("alias", false),
        (r#"(effect.trim().isEmpty() ? "none" : "blur(2px)")"#, true),
    ] {
        let plan = contract::compile(&format!(
            r#"component App:
  state effect = "none" persist
  derive alias = effect
  view:
    text "Lake" filter={filter}
"#
        ))
        .unwrap();
        let mut links = crate::tests::DYNAMIC.in_column(crate::StyleColumn::Ios);
        links.native = Some(&crate::native_tables::NativeTables::UIKIT_TEST);
        let mut preview = Admitted::<true, { u32::MAX }>::new(&plan, links).unwrap();
        preview.set_root_settings(Arc::new(Store::default()));
        let session = preview
            .boot(1, Constraints::new(320 * 64, 640 * 64), "/", 0.)
            .unwrap();
        assert_eq!(session.slot(SlotsId(0)), Some(&Value::str("blur(4px)")));
        assert_eq!(exact_core_link::admit_ios(&plan, false).is_ok(), closed);
        assert_eq!(
            exact_core_link::emit_uikit(&plan, false, false, true, false).is_ok(),
            closed
        );
    }
}

#[test]
fn root_settings_arrive_before_initializers_and_follow_accepted_changes() {
    let plan = contract::compile(
        r#"component App:
  state size = 12 persist
  state next = size + 1
  state wrong = 7 persist
  state oversized: string[1] = [] persist
  state other = 0
  action larger():
    size = size + 1
    other = 1
  view:
    button press=larger:
      text `Size ${size} – ${next}`
"#,
    )
    .unwrap();
    let id = |name: &str| {
        SlotsId(
            plan.slots
                .iter()
                .position(|s| plan.str(s.name) == name)
                .unwrap() as u32,
        )
    };
    let mut admitted = Admitted::<true, { u32::MAX }>::new(&plan, crate::tests::DYNAMIC).unwrap();
    let space = Constraints::new(390 * 64, 800 * 64);
    let clean = admitted.boot(1, space, "/", 0.).unwrap();
    assert_eq!(clean.slot(id("next")), Some(&Value::Number(13.)));
    let store = Arc::new(Store::default());
    admitted.set_root_settings(store.clone());
    let mut s = admitted.boot(2, space, "/", 0.).unwrap();
    assert_eq!(s.slot(id("size")), Some(&Value::Number(13.)));
    assert_eq!(s.slot(id("next")), Some(&Value::Number(14.)));
    assert_eq!(s.slot(id("wrong")), Some(&Value::Number(7.)));
    assert_eq!(s.slot(id("oversized")), Some(&Value::List(vec![].into())));
    assert_eq!(*store.reads.lock().unwrap(), ["size", "wrong", "oversized"]);
    assert!(store.writes.lock().unwrap().is_empty());
    s.action(ActionsId(0), &[]).unwrap();
    assert_eq!(s.slot(id("size")), Some(&Value::Number(14.)));
    assert_eq!(s.slot(id("other")), Some(&Value::Number(1.)));
    s.write_slots(vec![(id("size"), Value::Number(14.))], vec![])
        .unwrap();
    assert!(s
        .write_slots(
            vec![
                (id("size"), Value::Number(15.)),
                (id("other"), Value::Bool(true))
            ],
            vec![]
        )
        .is_err());
    assert_eq!(s.slot(id("size")), Some(&Value::Number(14.)));
    assert_eq!(*store.writes.lock().unwrap(), [("size".into(), 14.)]);
}
