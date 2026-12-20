use super::*;
use crate::incremental::{Chunked, CHUNK};

#[test]
fn the_last_bookmark_releases_its_table() {
    let arena = FragmentArena::default();
    let mut marks = Bookmarks::default();
    let node = NodeKey {
        index: 1,
        generation: 0,
    };
    marks.keep(&arena, node, FragmentId(0), 1);
    assert!(marks.get(&node).is_some());
    marks.remove(&arena, &node);
    assert!(marks.0.is_none());
}

#[test]
fn settling_a_bulk_list_releases_both_buffers() {
    let mut list = Chunked::default();
    for i in 0..CHUNK * (CHUNK + 2) {
        list.push(i);
    }
    while list.pop().is_some() {}
    list.settle();
    assert_eq!((list.full.capacity(), list.top.capacity()), (0, 0));
}
