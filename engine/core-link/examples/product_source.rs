mod fixture;

fixture::product!("products/source", |session| {
    let [call] = session
        .take_calls()
        .try_into()
        .ok()
        .expect("one source call");
    let answer = exact_plan::Value::Number(42.);
    session
        .settle_work(call.capability, Some(answer.clone()))
        .unwrap();
    assert_eq!(session.resource_value(0), Some(&answer));
});
