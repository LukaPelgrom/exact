mod fixture;

fixture::product!("products/fetch", |session| {
    let [work] = session
        .take_http()
        .try_into()
        .ok()
        .expect("one HTTP request");
    let answer = session
        .decode_http(work.capability, b"42")
        .expect("numeric HTTP reply");
    session
        .settle_work(work.capability, Some(answer.clone()))
        .unwrap();
    assert_eq!(session.resource_value(0), Some(&answer));
});
