use exact_layout::Pages;

#[test]
fn a_lookup_after_a_removal_moves_a_page_reads_the_page_it_names() {
    // Slot 5 of pages 0, 1 and 2. Emptying page 1 moves page 2 into its place, and a key
    // on page 1 must not read it.
    let mut pages: Pages<u32> = Pages::default();
    [5u32, 261, 517].map(|key| pages.insert(key, key));
    assert_eq!(pages.remove(&261u32), Some(261));
    assert_eq!((pages.get(&261u32), pages.get(&517u32)), (None, Some(&517)));
    assert!(pages.get_mut(&261u32).is_none() && pages.remove(&261u32).is_none());
    assert_eq!(*pages.get_or_insert_with(261u32, || 2), 2);
}
