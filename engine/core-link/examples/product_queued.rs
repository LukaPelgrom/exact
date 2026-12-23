mod fixture;

fixture::product!("products/queued", |session| {
    let ask = exact_plan::ActionsId(0);
    session.action(ask, &[]).unwrap();
    session.action(ask, &[]).unwrap();
    for n in [1., 2.] {
        let [head] = session.take_http().try_into().ok().expect("one queue head");
        assert!(head.work.request.url.ends_with("/0"));
        let answer = session.decode_http(head.capability, b"7");
        session.settle_work(head.capability, answer).unwrap();
        assert_eq!(
            session.slot(exact_plan::SlotsId(0)),
            Some(&exact_plan::Value::Number(n))
        );
    }
});
