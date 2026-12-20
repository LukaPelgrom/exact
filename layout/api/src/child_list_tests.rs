use super::*;

#[test]
fn collection_stops_at_the_first_end_and_sizes_the_first_chunk() {
    let input = [Some(ZERO_PLACED), None, Some(ZERO_PLACED)];
    let list: ChildList = input.into_iter().map_while(|child| child).collect();
    assert_eq!(list.len(), 1);
    let list: ChildList = [ZERO_PLACED; 6].into_iter().collect();
    let Chunks::One { chunk, .. } = &list.0 else {
        panic!("six children fit in one chunk")
    };
    assert_eq!(chunk.values.capacity(), 6);
}

#[test]
fn one_chunk_keeps_the_input_vector() {
    for len in [INLINE_LIST_CAP + 1, CHUNK_SIZE] {
        let children = vec![ZERO_PLACED; len];
        let start = children.as_ptr();
        let list = ChildList::from(children);
        assert_eq!(list.len(), len);
        assert_eq!(list.chunk_slice(0).as_ptr(), start);
    }
}
