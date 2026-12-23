use super::*;

fn hello() -> Vec<u8> {
    contract::compile("component App:\n  view:\n    text \"Hello world\"\n")
        .unwrap()
        .encode()
}

#[test]
fn window_admission_belongs_to_one_app_and_inset() {
    let bytes = hello();
    let app = || WindowProduct::new(decode::<INSPECTION_TABLES>(&bytes, false).unwrap());
    let first = app();
    let second = app();
    let read = |product: &WindowProduct, inset| {
        product.admitted(Some(inset), || {
            let mut links = LINKS.in_column(COLUMN);
            links.uikit_row_inset = Some(inset);
            Admission::new(product.app.plan_input(), links)
        })
    };
    let original = read(&first, 10).unwrap();
    assert_eq!(
        read(&first, 20).unwrap().selection().1.uikit_row_inset,
        Some(20)
    );
    let cached = first
        .admitted(Some(10), || panic!("repeated inspection"))
        .unwrap();
    assert!(std::ptr::eq(original.plan(), cached.plan()));
    assert!(!std::ptr::eq(
        original.plan(),
        read(&second, 10).unwrap().plan()
    ));
}

#[test]
fn window_workers_share_the_first_refusal() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    let product = WindowProduct::new(decode::<INSPECTION_TABLES>(&hello(), false).unwrap());
    let start = std::sync::Barrier::new(2);
    let inspections = AtomicUsize::new(0);
    let open = || {
        start.wait();
        let result = product.admitted(None, || {
            inspections.fetch_add(1, Ordering::Relaxed);
            Err("unlinked body".into())
        });
        assert_eq!(result.err().as_deref(), Some("unlinked body"));
    };
    std::thread::scope(|scope| {
        scope.spawn(open);
        open();
    });
    assert_eq!(inspections.into_inner(), 1);
}
