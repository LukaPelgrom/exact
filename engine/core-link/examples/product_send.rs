mod fixture;

fixture::product!("products/send", |session| {
    session.action(exact_plan::ActionsId(0), &[]).unwrap();
    let [work] = session
        .take_calls()
        .try_into()
        .ok()
        .expect("one action call");
    assert_eq!(work.call.source, "read");
    let answer = exact_plan::Value::Number(42.);
    session
        .settle_work(work.capability, Some(answer.clone()))
        .unwrap();
    assert_eq!(
        session.slot(exact_plan::SlotsId(0)),
        Some(&exact_plan::Value::some(answer))
    );
});
