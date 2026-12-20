use super::*;

#[test]
fn checking_early_write_sites_does_not_cache_cold_pages() {
    let (mut plan, decl) = notes(false);
    plan.code.to_mut().resize(64 * 1024, Opcode::Return as u8);
    let wire = CollectionPlan::encode(&plan, &[decl]).unwrap();
    let opened = CollectionPlan::decode(&wire, Admission::Open).unwrap();
    let fixed =
        CollectionPlan::decode_product::<false, false, false>(&wire, Admission::Open).unwrap();
    assert!(!fixed.plan().is_code_paged());
    assert_eq!(fixed.plan(), opened.plan());
    assert!(opened.plan().is_code_paged());
    assert!(opened.plan().code_cache_pages() <= 1);
    assert!(!opened.plan().is_code_materialized());
}

#[test]
fn checking_a_paged_source_leaves_unrelated_actions_out_of_the_dispatch_cache() {
    let (mut plan, decl) = notes_with(false, true);
    plan.code.to_mut().resize(64 * 1024, Opcode::Return as u8);
    plan.actions[0].body = Code {
        offset: 32 * 1024,
        len: 1,
    };
    let paging = exact_plan::collection::Paging::new(2, None);
    let (_, bytes) = CollectionPlan::from_plan_paged(plan, decl, &paging).unwrap();
    let (opened, settings) = CollectionPlan::decode_paged(&bytes, Admission::Open).unwrap();
    assert_eq!(settings, paging);
    assert!(opened.plan().is_code_paged());
    assert!(opened.plan().code_cache_pages() <= 1);
    assert!(!opened.plan().is_code_materialized());
}
