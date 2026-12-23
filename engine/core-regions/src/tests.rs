use super::*;
use alloc::rc::Rc;
use exact_core::layout_seam::LayoutKind;
use exact_plan::{asm::Asm, builder::PlanBuilder, RegionKind, SlotsId, TypeKind};

struct ListScope {
    list: Value,
}
impl Scope for ListScope {
    fn slot(&mut self, _: SlotsId, _: usize) -> Result<Value, Trap> {
        Ok(self.list.clone())
    }
    fn executable(&self, _: u32) -> Option<Rc<[exact_core_eval::Step]>> {
        None
    }
    fn cut(&self, _: Option<u32>) -> Option<u16> {
        None
    }
}

fn keyed_region_plan(field: Option<u16>) -> (Plan, u32) {
    let mut b = PlanBuilder::new(1, 1);
    let root = b.node(0, None, None, 0, &[], &[], None);
    let ty = b.primitive(TypeKind::Unit);
    let init = b.constant(&Value::Unit);
    let slot = b.slot("items", ty, init);
    let mut subject = Asm::new();
    subject.load_slot(slot);
    let subject = b.code(subject);
    let mut key = Asm::new();
    key.load_item(0);
    if let Some(i) = field {
        key.field(i);
    }
    let key = b.code(key);
    let (region, _) = b.region(RegionKind::Each, Some(root), None, 0, subject, key, 1);
    (b.finish().unwrap(), region.0)
}

#[test]
fn direct_item_key_fast_path_evaluates_fields_errors_and_budget() {
    let (p, region) = keyed_region_plan(Some(1));
    let forest = template::Template::declared(
        &p,
        Vec::new(),
        None,
        |_, _| Some(LayoutKind::Container),
        |_, _| Ok(None),
    )
    .unwrap()
    .lower_forest(&p, exact_core_eval::lower)
    .unwrap();
    let reg = forest.region_exec(&p, region).unwrap();
    assert_eq!(reg.key.as_ref().unwrap().direct_item0(), Some(Some(1)));

    // Direct item-0 field key extracts field 1, rejects missing fields with BadField at pc=3,
    // rejects non-key types at return_pc=6, and enforces the MAX_STRING key budget.
    let mut scope = ListScope {
        list: Value::list(vec![
            Value::record(vec![Value::Number(0.), Value::str("alpha")]),
            Value::record(vec![Value::Number(1.), Value::str("alpha")]),
            Value::record(vec![Value::Number(2.), Value::str("beta")]),
        ]),
    };
    let occ = forest
        .occurrences(region, &p, &mut scope, &template::Fresh)
        .unwrap();
    let ids: Vec<&str> = occ.keyed.iter().map(|(_, r)| r.identity.as_str()).collect();
    assert_eq!(ids, vec!["s:alpha", "d1:s:alpha", "s:beta"]);
    assert!(occ.keyed.iter().all(|(_, r)| r.own));

    scope.list = Value::list(vec![Value::record(vec![Value::Number(0.)])]);
    let bad_field = forest
        .occurrences(region, &p, &mut scope, &template::Fresh)
        .err()
        .expect("expected BadField error");
    assert!(
        matches!(
            bad_field,
            Trap::Reader { ref cause, .. }
                if matches!(**cause, Trap::BadField { pc: 3, index: 1 })
        ),
        "expected BadField at pc 3, got {bad_field:?}"
    );

    scope.list = Value::list(vec![Value::record(vec![Value::Number(0.), Value::Unit])]);
    let bad_type = forest
        .occurrences(region, &p, &mut scope, &template::Fresh)
        .err()
        .expect("expected TypeMismatch error");
    assert!(
        matches!(
            bad_type,
            Trap::Reader { ref cause, .. }
                if matches!(**cause, Trap::TypeMismatch { pc: 6, .. })
        ),
        "expected TypeMismatch at key return_pc 6, got {bad_type:?}"
    );

    let huge = Value::str(&"k".repeat(exact_plan::strings::MAX_STRING / 2));
    scope.list = Value::list(vec![
        Value::record(vec![Value::Number(0.), huge.clone()]),
        Value::record(vec![Value::Number(1.), huge]),
    ]);
    let too_large = forest
        .occurrences(region, &p, &mut scope, &template::Fresh)
        .err()
        .expect("expected ValueTooLarge error");
    assert!(
        matches!(
            too_large,
            Trap::Reader { ref cause, .. }
                if matches!(**cause, Trap::ValueTooLarge { pc: 6 })
        ),
        "expected ValueTooLarge at key return_pc 6, got {too_large:?}"
    );

    // Bare `key=item` (field=None) also takes the direct item-0 path and preserves duplicate numbering.
    let (p_bare, region_bare) = keyed_region_plan(None);
    let forest_bare = template::Template::declared(
        &p_bare,
        Vec::new(),
        None,
        |_, _| Some(LayoutKind::Container),
        |_, _| Ok(None),
    )
    .unwrap()
    .lower_forest(&p_bare, exact_core_eval::lower)
    .unwrap();
    let reg_bare = forest_bare.region_exec(&p_bare, region_bare).unwrap();
    assert_eq!(reg_bare.key.as_ref().unwrap().direct_item0(), Some(None));
    let mut bare_scope = ListScope {
        list: Value::list(vec![Value::str("z"), Value::str("z"), Value::Number(7.)]),
    };
    let bare_occ = forest_bare
        .occurrences(region_bare, &p_bare, &mut bare_scope, &template::Fresh)
        .unwrap();
    let bare_ids: Vec<&str> = bare_occ
        .keyed
        .iter()
        .map(|(_, r)| r.identity.as_str())
        .collect();
    assert_eq!(bare_ids, vec!["s:z", "d1:s:z", "n:7"]);
}
