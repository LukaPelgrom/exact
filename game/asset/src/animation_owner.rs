//! Owned bytes and the section ranges established by model admission.

use super::AnimatedModel;
use crate::model::ModelRecord;
use crate::Refused;

/// A model validated once, with immutable owned bytes and plain section ranges.
/// Moving the owner preserves its views' meaning without storing a self-borrow.
#[derive(Debug)]
pub struct OwnedAnimatedModel {
    bytes: Vec<u8>,
    geometry: [(usize, usize); 6],
    sections: [(usize, usize); 8],
}

impl OwnedAnimatedModel {
    /// Takes a record, refusing exactly what `AnimatedModel::read` refuses.
    pub fn read(bytes: Vec<u8>) -> Result<Self, Refused> {
        let checked = AnimatedModel::read(&bytes)?;
        let mut at = if bytes[5] == 1 { 40 } else { 80 };
        let mut range = |b: &[u8]| {
            let first = at;
            at += b.len();
            (first, at)
        };
        let geometry = checked.geometry.sections.map(&mut range);
        let sections = checked.sections.map(range);
        Ok(Self {
            bytes,
            geometry,
            sections,
        })
    }

    /// Borrows the checked sections without validation or allocation.
    pub fn view(&self) -> AnimatedModel<'_> {
        self.borrow_with(|| {})
    }

    fn borrow_with(&self, mut visit: impl FnMut()) -> AnimatedModel<'_> {
        let mut section = |(first, end)| {
            visit();
            &self.bytes[first..end]
        };
        AnimatedModel {
            geometry: ModelRecord {
                sections: self.geometry.map(&mut section),
            },
            sections: self.sections.map(section),
        }
    }

    /// The immutable record, retained without copying the supplied allocation.
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::animation::{self, Binding, Joint, Motion, RigNode};
    use crate::model::{self, ModelRecord, NONE};
    use crate::skeleton::Matrix;
    use exact_game_core::math::Pose;

    fn recorded() -> Vec<u8> {
        let text = include_str!("../../clips/tests/fixtures/indexed.hex");
        text.split_whitespace()
            .flat_map(|line| {
                (0..line.len())
                    .step_by(2)
                    .map(move |i| u8::from_str_radix(&line[i..i + 2], 16).unwrap())
            })
            .collect()
    }

    fn geometry() -> Vec<u8> {
        let bytes = recorded();
        let n = u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize;
        bytes[40..40 + n].to_vec()
    }

    fn fixture(count: usize) -> Vec<u8> {
        let bytes = geometry();
        let m = ModelRecord::read(&bytes).unwrap();
        let (words, _) = m.indices().as_chunks::<4>();
        let indices: Vec<_> = words.iter().map(|b| u32::from_le_bytes(*b)).collect();
        let geometry = model::write(
            m.vertices(),
            &indices,
            &[m.part(0).unwrap()],
            &[m.material(0).unwrap()],
            &vec![m.node(0).unwrap(); count],
            &[],
        )
        .unwrap();
        animation::write(
            &geometry,
            Motion {
                nodes: &vec![
                    RigNode {
                        parent: NONE,
                        source: 0,
                        name: "node",
                        rest: Pose::IDENTITY,
                    };
                    count
                ],
                joints: &(0..count)
                    .map(|i| Joint {
                        node: i as u32,
                        parent: NONE,
                        inverse_bind: Matrix::IDENTITY,
                    })
                    .collect::<Vec<_>>(),
                clips: &[],
                bindings: &[Binding {
                    node: 0,
                    weights: NONE,
                }],
                weights: &[],
            },
        )
        .unwrap()
    }

    fn agrees(owner: &OwnedAnimatedModel, expected: &[u8]) -> bool {
        let before = AnimatedModel::read(expected).unwrap();
        let after = owner.view();
        before.geometry.sections == after.geometry.sections && before.sections == after.sections
    }

    #[test]
    fn moving_the_owner_preserves_every_checked_section() {
        for bytes in [geometry(), recorded(), fixture(8), fixture(64)] {
            let expected = bytes.clone();
            let allocation = bytes.as_ptr();
            let owner = OwnedAnimatedModel::read(bytes).unwrap();
            let moved = Box::new(owner);
            assert_eq!(moved.bytes().as_ptr(), allocation);
            assert!(agrees(&moved, &expected));
            assert_eq!(
                moved.view().geometry.vertices().as_ptr(),
                vertex_pointer(moved.bytes())
            );
        }
    }

    fn vertex_pointer(bytes: &[u8]) -> *const u8 {
        bytes[if bytes[5] == 1 { 40 } else { 80 }..].as_ptr()
    }

    #[test]
    #[cfg(debug_assertions)]
    fn malformed_records_are_refused_before_ownership() {
        let bytes = fixture(8);
        for end in [0, 5, 39, 40, bytes.len() - 1] {
            let broken = bytes[..end].to_vec();
            assert_eq!(
                OwnedAnimatedModel::read(broken.clone()).unwrap_err(),
                AnimatedModel::read(&broken).unwrap_err()
            );
        }
    }

    #[test]
    #[cfg(debug_assertions)]
    fn seeded_lost_section_is_refused_by_the_same_view_judge() {
        let bytes = fixture(8);
        let mut owner = OwnedAnimatedModel::read(bytes.clone()).unwrap();
        assert!(agrees(&owner, &bytes));
        owner.sections[0].1 -= 56;
        assert!(!agrees(&owner, &bytes));
    }

    #[test]
    #[cfg(debug_assertions)]
    fn views_visit_fourteen_ranges_and_never_read_record_fields() {
        for count in [8, 64] {
            let mut owner = OwnedAnimatedModel::read(fixture(count)).unwrap();
            // Only this private test can invalidate bytes after admission.
            owner.bytes[..40].fill(0);
            let mut visits = 0;
            let view = owner.borrow_with(|| visits += 1);
            assert_eq!(view.node_count(), count as u32);
            assert_eq!(visits, 14);
            assert!(
                AnimatedModel::read(owner.bytes()).is_err(),
                "revalidation seed refuses"
            );
        }
    }
}
