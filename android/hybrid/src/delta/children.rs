//! Project each parent's children from the settled snapshot.
use super::{push_ids, push_u32};
use exact_scene::{Revision, Snapshot, Table};
use std::collections::HashMap;

// The packager reads this export from the stripped library before signing.
#[cfg(target_os = "android")]
#[no_mangle]
pub static EXACT_CHILD_ORDER: u8 = 1;

// A rank edit can leave every node and every structural child list unchanged.
pub(super) fn restack(
    snapshot: &Snapshot,
    rev: &Revision,
    sent: &mut HashMap<u32, Vec<u32>>,
    mut changed: impl FnMut(u32, u8),
) {
    // Replacing a node also drops its old rank without a separate side-row removal.
    let cleared = rev
        .removals
        .iter()
        .filter(|r| matches!(Table::of(r.table), Some(Table::PaintOrder | Table::Node)));
    for child in rev
        .stacking
        .iter()
        .map(|r| r.node)
        .chain(cleared.map(|r| r.key as u32))
    {
        if let Some(parent) = snapshot.parent(child) {
            if sent.remove(&parent).is_some() {
                changed(parent, super::MASK_CHILDREN);
            }
        }
    }
}

pub(super) fn encode(buf: &mut Vec<u8>, snapshot: &Snapshot, children: &[u32]) {
    if let Some(ranked) = snapshot.rank_children(children, &mut [(0, 0); 16], &mut Vec::new()) {
        // The high bit marks two lists of the same length, paint first and reading second.
        push_u32(buf, children.len() as u32 | (1 << 31));
        for &(_, id) in ranked {
            push_u32(buf, id);
        }
        for &id in children {
            push_u32(buf, id);
        }
        return;
    }
    push_ids(buf, children);
}
