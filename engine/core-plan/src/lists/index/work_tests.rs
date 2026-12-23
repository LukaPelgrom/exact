// Test-only observation of logical entries read or copied in a size index.
use std::{
    cell::Cell,
    ops::{Deref, DerefMut, Index, IndexMut},
    slice::SliceIndex,
};

#[cfg(test)]
thread_local! {
    static ENTRIES: Cell<u64> = const { Cell::new(0) };
}

pub(crate) fn count(n: usize) {
    ENTRIES.with(|v| v.set(v.get() + n as u64));
}
pub(crate) fn entries() -> u64 {
    ENTRIES.with(Cell::get)
}

#[derive(Debug, PartialEq)]
pub(super) struct Entries<T>(Vec<T>);

impl<T> From<Vec<T>> for Entries<T> {
    fn from(v: Vec<T>) -> Self {
        Self(v)
    }
}
impl<T: Clone> Clone for Entries<T> {
    fn clone(&self) -> Self {
        count(self.len());
        Self(self.0.clone())
    }
}
impl<T> Deref for Entries<T> {
    type Target = Vec<T>;
    fn deref(&self) -> &Vec<T> {
        &self.0
    }
}
impl<T> DerefMut for Entries<T> {
    fn deref_mut(&mut self) -> &mut Vec<T> {
        &mut self.0
    }
}
impl<T> Entries<T> {
    pub(super) fn get(&self, i: usize) -> Option<&T> {
        let entry = self.0.get(i);
        count(usize::from(entry.is_some()));
        entry
    }
}
impl<T, I: SliceIndex<[T]>> Index<I> for Entries<T> {
    type Output = I::Output;
    fn index(&self, i: I) -> &Self::Output {
        let read = &self.0[i];
        count(std::mem::size_of_val(read) / size_of::<T>());
        read
    }
}
impl<T, I: SliceIndex<[T]>> IndexMut<I> for Entries<T> {
    fn index_mut(&mut self, i: I) -> &mut Self::Output {
        &mut self.0[i]
    }
}

/// The position table's entries are copied by a full index clone.
#[derive(Debug, Default, PartialEq)]
pub(super) struct Positions(super::HashMap<super::Rc<str>, usize>);

impl From<super::HashMap<super::Rc<str>, usize>> for Positions {
    fn from(map: super::HashMap<super::Rc<str>, usize>) -> Self {
        Self(map)
    }
}
impl Clone for Positions {
    fn clone(&self) -> Self {
        count(self.len());
        Self(self.0.clone())
    }
}
impl Deref for Positions {
    type Target = super::HashMap<super::Rc<str>, usize>;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}
impl DerefMut for Positions {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl super::SizeIndex {
    pub fn replace_keys(
        &mut self,
        keys: Vec<super::Rc<str>>,
        anchor: Option<&mut super::Anchor>,
    ) -> Result<(), super::IndexError> {
        self.replace_key_strs(keys.iter().map(super::Rc::as_ref), anchor)
            .map(drop)
    }

    /// Everything a membership change decides, for comparing two paths.
    pub(crate) fn fingerprint(&self) -> String {
        let rows: Vec<_> = (0..self.len())
            .map(|i| self.members.get(i).unwrap())
            .collect();
        let positions: std::collections::BTreeMap<_, _> = self
            .members
            .positions
            .iter()
            .map(|(k, &v)| (k, v.wrapping_sub(self.members.origin)))
            .collect();
        format!(
            "{rows:?} {positions:?} {} {} {} {:?} {:?}",
            self.next_generation,
            self.epoch,
            self.tree.epoch_base,
            self.tree.sums,
            self.tree.measured
        )
    }

    pub fn has_measured_height_at(&self, index: usize) -> bool {
        index < self.len() && self.tree.leaf(index).epoch != 0
    }

    pub fn is_measured_at(&self, index: usize) -> bool {
        index < self.len() && self.tree.leaf(index).epoch == self.tree.pack_epoch(self.epoch)
    }

    pub fn window(
        &self,
        offset: f64,
        viewport: f64,
        pins: [Option<&str>; 2],
    ) -> Result<super::Window, super::IndexError> {
        self.window_led(offset, viewport, [viewport, viewport], pins)
    }
}

#[test]
fn confirming_an_estimate_stops_at_the_first_unchanged_minimum() {
    let mut index = super::SizeIndex::new(48.).unwrap();
    index
        .replace_keys((0..1024).map(|i| i.to_string().into()).collect(), None)
        .unwrap();
    let token = index.measurement_token_at(0).unwrap();
    index.arm();
    let before = entries();
    assert!(index.set_measured_height_at(0, token, 48.).unwrap());
    let visits = entries() - before;
    assert!(
        visits <= 12,
        "{visits} entries for a single leaf and its parent"
    );
    assert!(index.range_measured(0..1));
    assert!(!index.range_measured(0..2));
    index.rollback();
    assert!(!index.range_measured(0..1));

    for i in 0..index.len() {
        let token = index.measurement_token_at(i).unwrap();
        index.set_measured_height_at(i, token, 48.).unwrap();
    }
    assert!(index.range_measured(0..1024));
    let fresh = index.invalidate_row("0").unwrap();
    assert!(!index.range_measured(0..1024));
    assert!(!index.set_measured_height_at(0, token, 0.).unwrap());
    assert!(index.set_measured_height_at(0, fresh, 0.).unwrap());
    assert_eq!(index.total_height(), 1023. * 48.);
    assert!(index.range_measured(0..1024));
}

#[test]
fn window_band_detects_the_same_edges_as_mounted_rows() {
    for count in 0..=7 {
        for mask in 0..(1 << count) {
            let mut index = super::SizeIndex::new(20.25).unwrap();
            index
                .replace_keys((0..count).map(|i| i.to_string().into()).collect(), None)
                .unwrap();
            index.set_padding(17.5, 81.);
            for i in 0..count {
                if mask & (1 << i) != 0 {
                    let token = index.measurement_token_at(i).unwrap();
                    index.set_measured_height_at(i, token, 0.).unwrap();
                }
            }
            for raw in [-100., -0.5, 0., 20.25, 42., 150., 800.] {
                for h in [0., 1., 20.25, 75., 500.] {
                    for lead in [[0., 0.], [h, h], [8., 45.]] {
                        let rows = index.window_band(raw, h, lead).unwrap();
                        let window = index.window_led(raw, h, lead, [None, None]).unwrap();
                        let includes = |i| window.segments.iter().any(|r| r.contains(&i));
                        assert_eq!(rows.contains(&0), includes(0));
                        assert_eq!(
                            !rows.is_empty() && rows.end == count,
                            count.checked_sub(1).is_some_and(includes)
                        );
                        if lead == [h, h] {
                            assert_eq!(rows, index.host_band(raw + index.leading(), h).unwrap());
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn window_pins_merge_through_empty_rows() {
    let mut index = super::SizeIndex::new(48.).unwrap();
    index
        .replace_keys((0..7).map(|i| i.to_string().into()).collect(), None)
        .unwrap();
    for i in [1, 3, 4] {
        let token = index.measurement_token_at(i).unwrap();
        index.set_measured_height_at(i, token, 0.).unwrap();
    }
    let segments = |a, b| index.window(0., 400., [a, b]).unwrap().segments;
    assert_eq!(segments(None, None), [0..1, 2..3, 5..7]);
    assert_eq!(segments(Some("4"), Some("3")), [0..1, 2..7]);
    assert_eq!(segments(Some("1"), Some("1")), [0..3, 5..7]);
    assert_eq!(segments(Some("2"), Some("unknown")), [0..1, 2..3, 5..7]);
}

#[test]
fn capture_anchor_matches_prefix_bit_for_bit_in_one_tree_descent() {
    let mut index = super::SizeIndex::new(48.).unwrap();
    index
        .replace_keys((0..2048).map(|i| format!("k{i}").into()).collect(), None)
        .unwrap();
    index.set_padding(12.5, 24.25);
    for i in (0..2048).step_by(3) {
        let token = index.measurement_token_at(i).unwrap();
        let h = if i % 15 == 0 {
            0.0
        } else {
            33.125 + (i % 11) as f64 * 7.375
        };
        index.set_measured_height_at(i, token, h).unwrap();
    }

    for &follow_end in &[false, true] {
        for step in 0..80 {
            let raw = (step as f64) * 1733.375 - 10.0;
            let before = entries();
            let anchor = index.capture_anchor(raw, 640., follow_end).unwrap();
            let used = entries() - before;
            // A single O(log N) descent over 2048 leaves reads <= 32 tree slots (vs ~56 for two).
            assert!(
                used <= 38,
                "capture_anchor at raw={raw} used {used} tree entries (expected single descent)"
            );
            let clamped = raw.min(index.max_offset(640.)).max(0.0);
            let expected_row = if clamped <= 0.0 && !anchor.follows_end {
                None
            } else {
                index.row_at(clamped).unwrap()
            };
            let expected_prefix = expected_row.map_or(0.0, |i| index.prefix(i).unwrap());
            assert_eq!(anchor.row, expected_row, "row mismatch at raw={raw}");
            assert_eq!(
                anchor.prefix.to_bits(),
                expected_prefix.to_bits(),
                "prefix bits mismatch at raw={raw}"
            );
            assert_eq!(
                anchor.within.to_bits(),
                (clamped - expected_prefix).max(0.0).to_bits(),
                "within bits mismatch at raw={raw}"
            );
        }
    }
}

#[test]
fn growing_either_end_keeps_the_membership_in_place() {
    let mut index = super::SizeIndex::new(44.).unwrap();
    index.replace_keys(vec!["old".into()], None).unwrap();
    let key = index.members.get(0).unwrap().key.clone();
    let before = index.fingerprint();
    let owners = super::Rc::strong_count(&key);
    for push in [super::SizeIndex::push_back, super::SizeIndex::push_front] {
        index.arm();
        push(&mut index, super::Rc::from("new")).unwrap();
        assert_eq!(super::Rc::strong_count(&key), owners);
        index.rollback();
        assert_eq!(index.fingerprint(), before);
    }
    index
        .replace_keys(vec!["first".into(), "old".into()], None)
        .unwrap();
    assert!(super::Rc::ptr_eq(&key, &index.members.get(1).unwrap().key));
}

#[test]
fn compact_row_height_and_epoch_rebase_preserve_measurement_and_rollback() {
    assert!(core::mem::size_of::<super::RowHeight>() <= 24);
    assert!(core::mem::size_of::<super::Row>() <= 24);
    let mut index = super::SizeIndex::new(32.).unwrap();
    index
        .replace_keys((0..16).map(|i| format!("r{i}").into()).collect(), None)
        .unwrap();
    for i in 0..16 {
        let tok = index.measurement_token_at(i).unwrap();
        assert!(index
            .set_measured_height_at(i, tok, 32. + i as f64)
            .unwrap());
    }
    assert!(index.range_measured(0..16));
    index.epoch = u64::from(u32::MAX) - 1;
    let tok_before = index.measurement_token_at(0).unwrap();
    assert!(index.set_measured_height_at(0, tok_before, 40.).unwrap());
    assert!(index.is_measured_at(0));
    let snap = index.fingerprint();
    index.arm();
    index.invalidate_all().unwrap();
    assert_eq!(index.epoch, u64::from(u32::MAX));
    assert!(!index.range_measured(0..16));
    assert!(!index.is_measured_at(0));
    assert!(!index.set_measured_height_at(0, tok_before, 40.).unwrap());
    let tok_after = index.measurement_token_at(0).unwrap();
    assert!(index.set_measured_height_at(0, tok_after, 44.).unwrap());
    assert!(index.range_measured(0..1));
    assert!(!index.range_measured(0..2));
    index
        .replace_keys(vec!["r1".into(), "r0".into()], None)
        .unwrap();
    assert!(index.range_measured(1..2));
    assert!(!index.range_measured(0..1));
    index.rollback();
    assert_eq!(index.fingerprint(), snap);
    assert!(index.range_measured(0..1));
    assert!(!index.set_measured_height_at(0, tok_after, 44.).unwrap());
}

#[test]
fn journal_reuse_across_arm_disarm_rollback_and_window_pins() {
    let mut index = super::SizeIndex::new(30.).unwrap();
    index
        .replace_keys((0..10).map(|i| format!("k{i}").into()).collect(), None)
        .unwrap();
    index.arm();
    index.push_back("k10".into()).unwrap();
    let buffer = index.journal.as_ref().unwrap().undo.as_ptr();
    index.disarm();
    assert_eq!(
        index.journal.as_ref().map(|j| j.undo.as_ptr()),
        Some(buffer)
    );
    index.push_back("k11".into()).unwrap();
    assert!(index.journal.as_ref().unwrap().undo.is_empty());
    let committed = index.fingerprint();
    index.rollback();
    assert_eq!(index.fingerprint(), committed);
    index.arm();
    index.push_front("front".into()).unwrap();
    index.push_back("back".into()).unwrap();
    let tok = index.measurement_token_at(1).unwrap();
    assert!(index.set_measured_height_at(1, tok, 75.).unwrap());
    index.rollback();
    assert_eq!(index.fingerprint(), committed);
    assert_eq!(index.len(), 12);
    assert_eq!(index.journal.as_ref().unwrap().undo.as_ptr(), buffer);
    let w0 = index.window_led(0., 90., [0., 0.], [None, None]).unwrap();
    assert_eq!(w0.segments, vec![0..3]);
    let w2 = index
        .window_led(0., 90., [0., 0.], [Some("k10"), Some("k5")])
        .unwrap();
    assert_eq!(w2.segments, vec![0..3, 5..6, 10..11]);
}

#[test]
fn trimming_a_burst_preserves_measurements_and_can_roll_back() {
    let mut index = super::SizeIndex::new(24.).unwrap();
    for i in 0..256 {
        index.push_back(i.to_string().into()).unwrap();
    }
    let token = index.measurement_token_at(2).unwrap();
    index.set_measured_height_at(2, token, 0.).unwrap();
    let before = index.fingerprint();
    index.arm();
    for _ in 4..256 {
        index.pop(false);
    }
    index.compact_after_trim().unwrap();
    assert!(index.tree.base <= 16);
    assert!(index.members.suffix.capacity() <= 16);
    #[cfg(not(exact_core_no_std))]
    assert!(index.members.positions.capacity() <= 32);
    assert!(index.range_measured(2..3));
    assert_eq!(index.measurement_token_at(2), Some(token));
    index.pop(false);
    assert_eq!(index.total_height(), 48.);
    index.rollback();
    assert_eq!(index.fingerprint(), before);
}

#[test]
fn trimmed_leaves_restore_their_own_measurements_after_rebase() {
    let mut index = super::SizeIndex::new(21.).unwrap();
    index.push_back("a".into()).unwrap();
    index.push_front("b".into()).unwrap();
    index.epoch = u64::from(u32::MAX) - 1;
    for (i, height) in [0., 33.25].into_iter().enumerate() {
        let token = index.measurement_token_at(i).unwrap();
        index.set_measured_height_at(i, token, height).unwrap();
    }
    let before = index.fingerprint();
    index.arm();
    index.pop(true);
    index.invalidate_all().unwrap();
    index.pop(false);
    index.rollback();
    assert_eq!(index.fingerprint(), before);
    assert_eq!(index.height(0), Some(0.));
    assert_eq!(index.height(1), Some(33.25));
    assert_eq!(index.height(2), None);
    assert!(index.range_measured(0..2));
}

#[test]
fn replace_key_strs_tracks_only_measured_survivors_and_start_paging() {
    let mut index = super::SizeIndex::new(32.).unwrap();
    let initial: Vec<String> = (0..1000).map(|i| format!("s:row-{i}")).collect();
    let s0 = index
        .replace_key_strs(initial.iter().map(String::as_str), None)
        .unwrap();
    assert_eq!(s0.survived, 0);
    assert!(s0.survived_measured.is_empty());
    assert!(!s0.start_paged);

    // Measure only a small window [0..6]; rows 6..1000 remain unmeasured.
    for i in 0..6 {
        let tok = index.measurement_token_at(i).unwrap();
        assert!(index
            .set_measured_height_at(i, tok, 40. + i as f64)
            .unwrap());
    }

    // Filter to every third row (334 rows): only measured survivors (0, 3) are reported.
    let filtered: Vec<&str> = initial
        .iter()
        .enumerate()
        .filter(|(i, _)| i % 3 == 0)
        .map(|(_, k)| k.as_str())
        .collect();
    let s1 = index
        .replace_key_strs(filtered.iter().copied(), None)
        .unwrap();
    assert_eq!(s1.survived, 334);
    assert_eq!(s1.survived_measured, vec![(0, 0), (3, 1)]);
    assert!(!s1.start_paged);

    // Restoring the full list preserves measured rows (0->0, 1->3) and detects start_paged
    // because old row 0 stayed at 0 and new rows (row-1, row-2) were inserted strictly before old row 1 (at index 3).
    let s2 = index
        .replace_key_strs(initial.iter().map(String::as_str), None)
        .unwrap();
    assert_eq!(s2.survived, 334);
    assert_eq!(s2.survived_measured, vec![(0, 0), (1, 3)]);
    assert!(s2.start_paged);

    // Prepending new rows before old row 0 sets start_paged; placing a surviving row before old row 0 does not.
    let prepended = ["s:new-a", "s:new-b", "s:row-0", "s:row-1"];
    let s3 = index
        .replace_key_strs(prepended.iter().copied(), None)
        .unwrap();
    assert!(s3.start_paged);

    let reordered = ["s:row-1", "s:new-a", "s:new-b", "s:row-0"];
    let s4 = index
        .replace_key_strs(reordered.iter().copied(), None)
        .unwrap();
    assert!(!s4.start_paged);
}
