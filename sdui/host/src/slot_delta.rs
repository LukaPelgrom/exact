//! Commit live `SlotDelta` edits and record their effect on the native projection (`P1`).

use crate::remote_runtime::{reconcile_islands_pure, validate_patchable_slot, RemoteRegion};
use crate::scene_project::{slot_field, write_changed_fields, ProjectedScene, SlotField};
use exact_core::sub_arena::{SubArenaProfile, SubArenaQuota, SubArenaTable};
use exact_core::CoreSession;
use exact_sdui_wire::{NodeKind, ScalarValue, WireError, MAX_SLOT_DELTA_PATCHES};
use std::collections::{BTreeMap, BTreeSet};

impl RemoteRegion {
    /// Commit one live delta, answering whether it advanced the stream's sequence.
    pub(crate) fn apply_live_slot_delta(
        &mut self,
        session: &mut CoreSession,
        arenas: &mut SubArenaTable,
        skeleton_id: u64,
        seq: u64,
        patches: Vec<(u16, ScalarValue)>,
        next_rev: &mut impl FnMut() -> u32,
    ) -> Result<bool, WireError> {
        if !self.has_skeleton || skeleton_id != self.skeleton_id {
            return Err(WireError::InvalidTag);
        }
        if patches.len() > MAX_SLOT_DELTA_PATCHES {
            return Err(WireError::BudgetExceeded);
        }
        if seq <= self.last_seq {
            return Ok(false);
        }
        for (slot_idx, _) in &patches {
            validate_patchable_slot(&self.nodes, *slot_idx)?;
        }
        if patches
            .iter()
            .any(|(idx, val)| self.slot_values.get(idx) != Some(val))
        {
            let rev = next_rev();
            // A component registered since the last projection can show or hide any node.
            if self.components_changed {
                self.rebuild_with_patches(session, arenas, rev, patches)?;
            } else {
                self.commit_patched_nodes(session, arenas, rev, patches)?;
            }
        }
        self.last_seq = seq;
        Ok(true)
    }

    fn commit_patched_nodes(
        &mut self,
        session: &mut CoreSession,
        arenas: &mut SubArenaTable,
        revision: u32,
        patches: Vec<(u16, ScalarValue)>,
    ) -> Result<(), WireError> {
        let mut staged = BTreeMap::new();
        let mut patches_island_child = false;
        for (slot_idx, value) in &patches {
            let parent = self.nodes[usize::from(*slot_idx)].parent;
            patches_island_child |= self
                .nodes
                .get(usize::from(parent))
                .is_some_and(|node| node.kind == NodeKind::ComponentIsland);
            // A hidden fallback keeps its slot value and has no projected node.
            let nodes = &self.projected.nodes;
            if let Ok(pos) = nodes.binary_search_by_key(slot_idx, |node| node.node_idx) {
                let node = staged.entry(pos).or_insert_with(|| nodes[pos].clone());
                match slot_field(node.kind) {
                    Some(SlotField::Text) => node.text = value.to_display(),
                    Some(SlotField::Label) => node.label = Some(value.to_display()),
                    None => {}
                }
            }
        }
        arenas
            .run_turn(
                session,
                self.arena_id,
                SubArenaProfile::FirstParty,
                |turn| {
                    turn.set_quota(SubArenaQuota::FIRST_PARTY_DEFAULT)?;
                    for (&pos, node) in &staged {
                        let prev = &self.projected.nodes[pos];
                        write_changed_fields(turn, node.slot_id, Some(prev), node)?;
                    }
                    Ok(())
                },
            )
            .map_err(|_| WireError::BudgetExceeded)?;
        if let Some(changed) = &mut self.changed_nodes {
            changed.extend(staged.keys());
        }
        for (pos, node) in staged {
            self.projected.nodes[pos] = node;
        }
        self.projected.revision = revision;
        self.revision = revision;
        self.slot_values.extend(patches);
        if patches_island_child {
            (self.islands, self.degraded_islands) = reconcile_islands_pure(
                &self.islands,
                &self.registered_components,
                &self.nodes,
                &self.slot_values,
            );
        }
        Ok(())
    }

    fn rebuild_with_patches(
        &mut self,
        session: &mut CoreSession,
        arenas: &mut SubArenaTable,
        revision: u32,
        patches: Vec<(u16, ScalarValue)>,
    ) -> Result<(), WireError> {
        let mut slot_values = self.slot_values.clone();
        slot_values.extend(patches);
        let (islands, degraded_islands) = reconcile_islands_pure(
            &self.islands,
            &self.registered_components,
            &self.nodes,
            &slot_values,
        );
        let (slots, projected) = self.stage_commit_projection(
            session,
            arenas,
            self.skeleton_id,
            revision,
            &self.nodes,
            &slot_values,
            &self.style_presets,
        )?;
        self.slot_values = slot_values;
        self.adopt_projection(revision, islands, degraded_islands, slots, projected);
        Ok(())
    }
}

/// A live patch preserves topology. Once we know which nodes differ, only their
/// positions and the revision a reader can advance from are needed for `PRJ1`.
enum Previous {
    Scene(ProjectedScene),
    Patch {
        revision: u32,
        positions: Vec<usize>,
    },
}

pub(crate) struct RecordedScene {
    cur: ProjectedScene,
    prev: Option<Previous>,
}

impl RecordedScene {
    pub(crate) fn new(scene: ProjectedScene) -> Self {
        Self {
            cur: scene,
            prev: None,
        }
    }

    pub(crate) fn scene(&self) -> &ProjectedScene {
        &self.cur
    }

    pub(crate) fn replace(&mut self, scene: ProjectedScene) {
        self.prev = Some(Previous::Scene(std::mem::replace(&mut self.cur, scene)));
    }

    pub(crate) fn patch(&mut self, scene: &ProjectedScene, changed: BTreeSet<usize>) {
        let revision = self.cur.revision;
        let mut positions = Vec::with_capacity(changed.len());
        for pos in changed {
            // Several deltas in one push can restore a node to its original value.
            if self.cur.nodes[pos] != scene.nodes[pos] {
                self.cur.nodes[pos] = scene.nodes[pos].clone();
                positions.push(pos);
            }
        }
        self.cur.revision = scene.revision;
        self.prev = Some(Previous::Patch {
            revision,
            positions,
        });
    }

    pub(crate) fn to_prj1_bytes(&self, since: u32) -> Result<Vec<u8>, WireError> {
        match &self.prev {
            Some(Previous::Scene(prev)) => self.cur.to_prj1_bytes(Some(prev), since),
            Some(Previous::Patch {
                revision,
                positions,
            }) if since != 0 && since == *revision => self.cur.patched_prj1_bytes(positions),
            _ => self.cur.to_prj1_bytes(None, since),
        }
    }
}
