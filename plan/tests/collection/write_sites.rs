use super::*;

#[test]
fn site_count_is_independent_of_the_turn_limit() {
    let (mut plan, mut decl) = notes(false);
    for mut site in decl.sites.clone().into_iter().cycle().take(6) {
        let action = plan.action(site.action).clone();
        site.action = ActionsId(plan.actions.len() as u32);
        plan.actions.push(action);
        decl.sites.push(site);
    }
    assert_eq!(decl.sites.len(), 9);
    let bytes = CollectionPlan::encode(&plan, std::slice::from_ref(&decl)).unwrap();
    assert_eq!(
        CollectionPlan::decode(&bytes, Admission::Open)
            .unwrap()
            .declaration(),
        &decl
    );
}

#[test]
fn a_fifth_named_write_keeps_all_result_and_pending_slots_exclusive() {
    let (mut plan, mut decl) = notes(false);
    for _ in 0..4 {
        let mut site = decl.sites[1].clone();
        plan.actions.push(plan.action(site.action).clone());
        site.action = ActionsId(plan.actions.len() as u32 - 1);
        for id in [&mut site.result, &mut site.pending] {
            plan.slots.push(plan.slot(id.unwrap()).clone());
            *id = Some(SlotsId(plan.slots.len() as u32 - 1));
        }
        decl.sites.push(site);
    }
    let wire = CollectionPlan::encode(&plan, std::slice::from_ref(&decl)).unwrap();
    let (_, body) = split(&wire);
    let open =
        |d| CollectionPlan::decode(&envelope(&declaration_block(&[d]), body), Admission::Open);
    assert_eq!(open(decl.clone()).unwrap().declaration(), &decl);
    for i in [1, 6] {
        let mut conflict = decl.clone();
        conflict.sites[5].pending = decl.sites[i].pending;
        assert_eq!(open(conflict), Err(named(Refusal::ResultSlot)));
        plan.writes[0].slot = decl.sites[i].result.unwrap();
        assert_eq!(
            CollectionPlan::encode(&plan, std::slice::from_ref(&decl)),
            Err(named(Refusal::ResultSlot))
        );
    }
}
