use super::*;

#[test]
fn the_timestamp_pool_adapts_to_larger_frames() {
    let raw = MTLCreateSystemDefaultDevice().unwrap();
    if ffi::timestamp_counter_set(&raw).is_none() {
        return;
    }
    let mut pool = Timestamps::new(&raw).unwrap();
    // Return three small slots before requesting a frame beyond their capacity.
    let small = (0..3)
        .map(|_| pool.begin(&raw, 1).unwrap())
        .collect::<Vec<_>>();
    let no_pass = |_, _| panic!("no passes were encoded");
    for slot in small {
        pool.finish_into(&raw, slot, no_pass);
    }
    let large = pool.begin(&raw, 65).unwrap();
    let buffer = large.buffer.clone();
    let passes = large.passes.as_ptr();
    pool.finish_into(&raw, large, no_pass);
    let next = pool.begin(&raw, 65).unwrap();
    assert!(std::ptr::eq(&*buffer, &*next.buffer));
    assert_eq!(passes, next.passes.as_ptr());
}
