//! A live `SlotDelta` commits what a full rebuild would, at a cost set by the slots it patches.

#[path = "../../../layout/api/tests/support/allocations.rs"]
mod allocations;

use allocations::measure;
use exact_core::scene_delta::TextNode;
use exact_core::sub_arena::{SubArenaId, SubArenaQuota};
use exact_sdui_host::ffi::{
    exact_sdui_copy_arena_projected_scene_bin, exact_sdui_copy_last_texts_json,
    exact_sdui_deliver_x3rs_frame, exact_sdui_host_create, exact_sdui_host_destroy,
    exact_sdui_register_component, exact_sdui_remote_push_begin, exact_sdui_remote_push_feed,
    exact_sdui_remote_set_island_number, exact_sdui_unmount_arena, ExactSduiHost,
    SDUI_ERR_BUDGET_EXCEEDED, SDUI_ERR_BUFFER_TOO_SMALL, SDUI_OK,
};
use exact_sdui_host::{ProjectedScene, RemoteRegion, WidgetHost};
use exact_sdui_wire::{
    encode_frame, encode_stream_frame, FormulaExpr, Frame, NodeAction, NodeAttr, NodeKind, Profile,
    ScalarValue, WireError, WireNode, MAX_SLOT_DELTA_PATCHES,
};

const ARENA: u32 = 1;
const SKELETON: u64 = 9;
const STREAM: u64 = 2;
const PATCHABLE: [NodeKind; 4] = [
    NodeKind::Text,
    NodeKind::Kpi,
    NodeKind::Button,
    NodeKind::DeferredSlot,
];

fn node(parent: u16, kind: NodeKind, sinks: &[(u8, &str)]) -> WireNode {
    WireNode {
        parent,
        kind,
        template_id: 1,
        style_rule: 0,
        attrs: sinks
            .iter()
            .map(|&(sink, text)| NodeAttr::TextSink {
                sink,
                expr: FormulaExpr::Lit(ScalarValue::Str(text.into())),
            })
            .collect(),
        action: NodeAction::None,
    }
}

fn island(component: &str, slot: &str, fallback_node: Option<u16>) -> WireNode {
    let mut out = node(0, NodeKind::ComponentIsland, &[]);
    out.attrs.push(NodeAttr::IslandRef {
        component_id: component.into(),
        slot_name: slot.into(),
        fallback_node,
    });
    out
}

/// A column of `count` nodes in all, the rest patchable leaves.
fn list(count: usize) -> Vec<WireNode> {
    let mut nodes = vec![node(u16::MAX, NodeKind::Column, &[])];
    nodes.extend((1..count).map(|i| {
        let kind = PATCHABLE[i % PATCHABLE.len()];
        node(
            0,
            kind,
            &[(u8::from(kind == NodeKind::Button), "Row label")],
        )
    }));
    nodes
}

/// Every patchable kind outside an island, inside a mounted and a degraded one, and under a
/// hidden and a shown fallback.
fn islands_screen() -> Vec<WireNode> {
    let mut nodes = vec![
        node(u16::MAX, NodeKind::Column, &[]),
        island("Mounted", "main", Some(4)),
        // The later of two islands that share a key owns it.
        island("Mounted", "main", None),
        island("Missing", "alt", Some(5)),
        node(0, NodeKind::Card, &[]),
        node(0, NodeKind::Card, &[]),
    ];
    for parent in 0..6 {
        nodes.extend([
            node(parent, NodeKind::Text, &[(0, "text"), (1, "label")]),
            node(parent, NodeKind::Kpi, &[(0, "kpi"), (2, "value")]),
            node(
                parent,
                NodeKind::Button,
                &[(0, "face"), (1, "press"), (4, "aria")],
            ),
            node(parent, NodeKind::DeferredSlot, &[(3, "hint")]),
        ]);
    }
    nodes
}

fn skeleton(nodes: Vec<WireNode>) -> Vec<u8> {
    encode_frame(
        Profile::FirstParty,
        &Frame::Skeleton {
            skeleton_id: SKELETON,
            version: 1,
            cells: vec![],
            tables: vec![],
            calcs: vec![],
            series: vec![],
            nodes,
            style_ir: vec![],
        },
    )
}

fn delta_frame(seq: u64, patches: Vec<(u16, ScalarValue)>) -> Vec<u8> {
    encode_frame(
        Profile::FirstParty,
        &Frame::SlotDelta {
            skeleton_id: SKELETON,
            seq,
            patches,
        },
    )
}

fn delta(seq: u64, patches: Vec<(u16, ScalarValue)>) -> Vec<u8> {
    encode_stream_frame(&delta_frame(seq, patches))
}

/// The same pushes through a region of its own and through the C ABI.
struct Pushed {
    host: WidgetHost,
    region: RemoteRegion,
    abi: *mut ExactSduiHost,
}

impl Pushed {
    fn mount(nodes: Vec<WireNode>) -> Self {
        let abi = exact_sdui_host_create(1, 7, 800.0);
        let mut out = Self {
            host: WidgetHost::new(1),
            region: RemoteRegion::new(SubArenaId(ARENA), 7, ["Mounted".into()], []),
            abi,
        };
        out.region.begin_push_connection(STREAM, 5).unwrap();
        out.register_abi("Mounted");
        let rc = unsafe { exact_sdui_remote_push_begin(abi, ARENA, STREAM, 5) };
        assert_eq!(rc, SDUI_OK);
        out.deliver(&skeleton(nodes));
        out
    }

    fn register_abi(&self, name: &str) {
        let rc = unsafe { exact_sdui_register_component(self.abi, name.as_ptr(), name.len()) };
        assert_eq!(rc, SDUI_OK);
    }

    /// Deliver one frame outside the push stream.
    fn deliver(&mut self, frame: &[u8]) {
        let texts = self
            .region
            .deliver_frame(&mut self.host.session, &mut self.host.arenas, STREAM, frame)
            .unwrap();
        assert_eq!(texts, self.region.projected.visible_texts());
        self.host.acknowledge_committed_revision();
        assert_eq!(self.deliver_abi(frame), SDUI_OK);
    }

    fn deliver_abi(&self, frame: &[u8]) -> i32 {
        unsafe {
            exact_sdui_deliver_x3rs_frame(self.abi, ARENA, STREAM, frame.as_ptr(), frame.len())
        }
    }

    fn push_region(&mut self, chunk: &[u8]) -> Result<(usize, usize), WireError> {
        let out = self.region.feed_push_chunk(
            &mut self.host.session,
            &mut self.host.arenas,
            STREAM,
            chunk,
        );
        self.host.acknowledge_committed_revision();
        out
    }

    fn push_abi(&self, chunk: &[u8]) -> (i32, u32) {
        let (mut applied, mut keepalives) = (0, 0);
        let rc = unsafe {
            exact_sdui_remote_push_feed(
                self.abi,
                ARENA,
                STREAM,
                chunk.as_ptr(),
                chunk.len(),
                &mut applied,
                &mut keepalives,
            )
        };
        (rc, applied)
    }

    /// Copy the scene as `PRJ1`, answering the status and the length it needs.
    fn copy_scene(&self, since: u32, out: &mut [u8]) -> (i32, usize) {
        let mut len = 0;
        let rc = unsafe {
            exact_sdui_copy_arena_projected_scene_bin(
                self.abi,
                ARENA,
                since,
                out.as_mut_ptr(),
                out.len(),
                &mut len,
            )
        };
        (rc, len)
    }

    fn scene_bytes(&self, since: u32) -> Vec<u8> {
        read_sized(|out| self.copy_scene(since, out))
    }

    fn copy_texts(&self, out: &mut [u8]) -> (i32, usize) {
        let mut len = 0;
        let rc = unsafe {
            exact_sdui_copy_last_texts_json(self.abi, out.as_mut_ptr(), out.len(), &mut len)
        };
        (rc, len)
    }

    fn texts(&self) -> Vec<String> {
        let json = read_sized(|out| self.copy_texts(out));
        serde_json::from_slice(&json).unwrap()
    }

    /// Compare with a region that builds the same skeleton and slot values from nothing.
    fn assert_matches_rebuild(&self) {
        let mut host = WidgetHost::new(1);
        let mut want = RemoteRegion::new(SubArenaId(ARENA), 7, ["Mounted".into()], []);
        let texts = want
            .restore_keep_snapshot(
                &mut host.session,
                &mut host.arenas,
                &self.region.save_keep_snapshot(),
            )
            .unwrap();
        host.acknowledge_committed_revision();
        let got = &self.region;
        assert_eq!(got.projected.nodes, want.projected.nodes);
        assert_eq!(got.mounted_slots, want.mounted_slots);
        assert_eq!(got.degraded_islands, want.degraded_islands);
        assert_eq!(island_children(got), island_children(&want));
        assert_eq!(got.visible_texts(), texts);
        assert_eq!(self.texts(), texts);
        assert_eq!(committed(&self.host, got), committed(&host, &want));
        assert_eq!(
            self.host.arenas.bytes_used(got.arena_id),
            host.arenas.bytes_used(want.arena_id)
        );
    }
}

impl Drop for Pushed {
    fn drop(&mut self) {
        unsafe { exact_sdui_host_destroy(self.abi) };
    }
}

fn read_sized(copy: impl Fn(&mut [u8]) -> (i32, usize)) -> Vec<u8> {
    let (rc, len) = copy(&mut []);
    assert_eq!(rc, SDUI_ERR_BUFFER_TOO_SMALL);
    let mut out = vec![0; len];
    assert_eq!(copy(&mut out), (SDUI_OK, len));
    out
}

fn island_children(region: &RemoteRegion) -> Vec<(&(String, String), &[String])> {
    let islands = region.islands.iter();
    islands
        .map(|(key, island)| (key, island.remote_children_texts.as_slice()))
        .collect()
}

/// The nodes the session holds for `region`.
fn committed(host: &WidgetHost, region: &RemoteRegion) -> Vec<TextNode> {
    let reader = host.session.reader();
    let nodes = region.projected.nodes.iter();
    nodes.map(|n| reader.get(n.slot_id).unwrap()).collect()
}

struct Random(u64);

impl Random {
    fn below(&mut self, limit: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % limit as u64) as usize
    }
}

#[test]
fn a_live_delta_matches_a_full_rebuild() {
    let nodes = islands_screen();
    let slots: Vec<u16> = (0..nodes.len() as u16)
        .filter(|&i| PATCHABLE.contains(&nodes[usize::from(i)].kind))
        .collect();
    let values = [
        ScalarValue::Str(String::new()),
        ScalarValue::Str("one".into()),
        ScalarValue::Str("a longer value".into()),
        ScalarValue::Str("label".into()),
        ScalarValue::Number(12.5),
        ScalarValue::Bool(true),
    ];
    let check = &|seed: u64| {
        let mut random = Random(seed);
        let mut pushed = Pushed::mount(nodes.clone());
        pushed
            .region
            .set_island_local_state("Mounted", "main", "clicks", ScalarValue::Number(3.0))
            .unwrap();
        let mut seq = 0;
        let mut previous = None;
        for step in 0..60 {
            let before = pushed.region.projected.clone();
            let mut patches = || {
                // One delta in four repeats the last sequence and is dropped.
                seq += u64::from(random.below(4) > 0);
                let patches = (0..=random.below(5))
                    .map(|_| {
                        (
                            slots[random.below(slots.len())],
                            values[random.below(values.len())].clone(),
                        )
                    })
                    .collect();
                (seq, patches)
            };
            if step == 30 {
                pushed.deliver(&skeleton(nodes.clone()));
                seq = 0;
            } else if step % 4 == 0 {
                let (seq, patches) = patches();
                pushed.deliver(&delta_frame(seq, patches));
            } else {
                let mut chunk = Vec::new();
                for _ in 0..step % 4 {
                    let (seq, patches) = patches();
                    chunk.extend(delta(seq, patches));
                }
                let (applied, _) = pushed.push_region(&chunk).unwrap();
                assert_eq!(pushed.push_abi(&chunk), (SDUI_OK, applied as u32));
            }

            let after = &pushed.region.projected;
            if before.revision != after.revision {
                previous = Some(before);
            }
            let base = previous.as_ref().map_or(0, |scene| scene.revision);
            for since in [0, base, after.revision, base.saturating_sub(1)] {
                assert_eq!(
                    pushed.scene_bytes(since),
                    after.to_prj1_bytes(previous.as_ref(), since).unwrap(),
                    "seed {seed} step {step} since {since}"
                );
            }
            pushed.assert_matches_rebuild();
        }
        let island = &pushed.region.islands[&("Mounted".into(), "main".into())];
        assert_eq!(island.local_state["clicks"], ScalarValue::Number(3.0));

        let texts = pushed.texts();
        let rc = unsafe { exact_sdui_unmount_arena(pushed.abi, ARENA) };
        assert_eq!(rc, SDUI_OK);
        assert_eq!(pushed.texts(), texts);
    };
    std::thread::scope(|scope| {
        for seed in 1..=8 {
            scope.spawn(move || check(seed));
        }
    });
}

#[test]
fn a_sized_text_read_encodes_once_and_unmount_preserves_unread_texts() {
    let pushed = Pushed::mount(list(2));
    let (rc, len) = pushed.copy_texts(&mut []);
    assert_eq!(rc, SDUI_ERR_BUFFER_TOO_SMALL);
    let mut out = vec![0; len];
    let (copied, allocations, _, _) = measure(|| pushed.copy_texts(&mut out));
    assert_eq!(copied, (SDUI_OK, len));
    assert_eq!(out, br#"["Row label"]"#);
    assert_eq!(allocations, 0);

    let change = delta(1, vec![(1, ScalarValue::Str("new".into()))]);
    assert_eq!(pushed.push_abi(&change), (SDUI_OK, 1));
    assert_eq!(
        unsafe { exact_sdui_unmount_arena(pushed.abi, ARENA) },
        SDUI_OK
    );
    assert_eq!(pushed.texts(), ["new"]);
}

#[test]
fn a_component_registered_after_the_skeleton_mounts_with_the_next_delta() {
    let pushed = Pushed::mount(islands_screen());
    let mounted = || unsafe {
        let ([component, slot, key], value) = (["Missing", "alt", "clicks"], 1.0);
        exact_sdui_remote_set_island_number(
            pushed.abi,
            ARENA,
            component.as_ptr(),
            component.len(),
            slot.as_ptr(),
            slot.len(),
            key.as_ptr(),
            key.len(),
            value,
        ) == SDUI_OK
    };
    let fallback = || {
        let (_, scene) = ProjectedScene::from_prj1_bytes(&pushed.scene_bytes(0)).unwrap();
        scene.nodes.iter().any(|n| n.node_idx == 5)
    };
    pushed.register_abi("Missing");
    assert!(!mounted() && fallback());
    for seq in 1..=2 {
        let chunk = delta(seq, vec![(6, ScalarValue::Number(seq as f64))]);
        assert_eq!(pushed.push_abi(&chunk), (SDUI_OK, 1));
        assert!(mounted() && !fallback());
    }
}

#[test]
fn seeded_refused_delta_leaves_the_region_and_the_recorded_scene_unchanged() {
    const FILL: usize = 1_000;
    const PATCHES: usize = 64;
    let mut pushed = Pushed::mount(list(2_240));
    let fill = |seq: u64| {
        let first = (seq as usize - 1) * PATCHES + 1;
        let patches = (first..first + PATCHES)
            .map(|slot| (slot as u16, ScalarValue::Str("x".repeat(FILL))))
            .collect();
        delta(seq, patches)
    };
    let bytes_used = |pushed: &Pushed| pushed.host.arenas.bytes_used(pushed.region.arena_id);
    let quota = SubArenaQuota::FIRST_PARTY_DEFAULT.max_bytes;
    let mut seq = 1;
    while bytes_used(&pushed) + PATCHES * FILL <= quota {
        pushed.push_region(&fill(seq)).unwrap();
        assert_eq!(pushed.push_abi(&fill(seq)), (SDUI_OK, 1));
        seq += 1;
    }

    // The next delta writes some of its nodes before one crosses the quota.
    let before = bytes_used(&pushed);
    assert!(before + FILL < quota);
    let scene = pushed.region.projected.clone();
    let snapshot = pushed.region.save_keep_snapshot();
    let nodes = committed(&pushed.host, &pushed.region);
    let recorded = [0, scene.revision - 1].map(|since| pushed.scene_bytes(since));
    let refused = pushed.push_region(&fill(seq));
    assert_eq!(refused, Err(WireError::BudgetExceeded));
    assert_eq!(pushed.push_abi(&fill(seq)), (SDUI_ERR_BUDGET_EXCEEDED, 0));
    assert_eq!(pushed.region.projected, scene);
    assert_eq!(pushed.region.revision, scene.revision);
    assert_eq!(pushed.region.save_keep_snapshot(), snapshot);
    assert_eq!(committed(&pushed.host, &pushed.region), nodes);
    assert_eq!(bytes_used(&pushed), before);
    assert_eq!(
        [0, scene.revision - 1].map(|since| pushed.scene_bytes(since)),
        recorded
    );

    // The refused sequence is still free for a delta that fits.
    let chunk = delta(seq, vec![(1, ScalarValue::Str("short".into()))]);
    pushed.push_region(&chunk).unwrap();
    assert_eq!(pushed.push_abi(&chunk), (SDUI_OK, 1));
    pushed.assert_matches_rebuild();
}

#[test]
fn a_live_delta_allocates_for_the_slots_it_patches() {
    let value = |seq: u64| ScalarValue::Str(format!("value {seq:06}"));
    let cost = |count: u16, pushes: bool| {
        let pushed = Pushed::mount(list(usize::from(count)));
        let encode = |seq, patches| {
            let frame = delta_frame(seq, patches);
            if pushes {
                encode_stream_frame(&frame)
            } else {
                frame
            }
        };
        let send = |bytes: &[u8]| {
            if pushes {
                pushed.push_abi(bytes).0
            } else {
                pushed.deliver_abi(bytes)
            }
        };
        let slot = count / 2;
        let mut out = vec![0; 1 << 12];
        let mut one = |seq, value, since| {
            let bytes = encode(seq, vec![(slot, value)]);
            let (rc, sends, send_bytes, _) = measure(|| send(&bytes));
            assert_eq!(rc, SDUI_OK);
            let (got, copies, copy_bytes, _) =
                measure(|| pushed.copy_scene(since as u32, &mut out));
            assert_eq!(got.0, SDUI_OK);
            [sends, send_bytes, copies, copy_bytes]
        };
        // The first edit can grow the core text pool's page directory. Compare allocation
        // counts there and both counts and bytes once the pool has space for an edit.
        let [first_sends, _, first_copies, first_copy_bytes] = one(1, value(1), 1);
        pushed.register_abi("Late");
        assert_eq!(send(&encode(2, vec![(slot, value(2))])), SDUI_OK);

        // Deliver all earlier edits in one push so the next call follows a large change.
        let mut seq = 2;
        let mut chunk = Vec::new();
        let slots: Vec<_> = (1..count).collect();
        for slots in slots.chunks(MAX_SLOT_DELTA_PATCHES) {
            seq += 1;
            let patches = slots.iter().map(|&slot| (slot, value(seq))).collect();
            let frame = encode(seq, patches);
            if pushes {
                chunk.extend(frame);
            } else {
                assert_eq!(send(&frame), SDUI_OK);
            }
        }
        if pushes {
            assert_eq!(send(&chunk), SDUI_OK);
        }
        // The skeleton is revision 1. Each changed frame advances it once.
        let later = [
            one(seq + 1, value(seq + 1), seq + 1),
            one(seq + 2, value(seq + 2), seq + 2),
            one(seq + 3, value(seq + 2), seq + 3),
            one(1, value(0), seq + 3),
        ];
        (first_sends, first_copies, first_copy_bytes, later)
    };
    for pushes in [true, false] {
        assert_eq!(cost(1_024, pushes), cost(64, pushes), "pushes: {pushes}");
    }
}

/// `cargo test --release -p exact-sdui-host --test slot_delta -- --ignored --nocapture`
#[test]
#[ignore = "timing: one patched slot at three screen sizes"]
fn time_one_patched_slot() {
    const SIZES: [usize; 3] = [64, 1_024, 4_096];
    let mut best = [[u128::MAX; 2]; SIZES.len()];
    let mut out = vec![0; 1 << 12];
    for _ in 0..5 {
        for (count, best) in SIZES.into_iter().zip(&mut best) {
            let pushed = Pushed::mount(list(count));
            let mut times = [const { Vec::new() }; 2];
            for seq in 1..=101 {
                let value = ScalarValue::Str(format!("value {seq:06}"));
                let chunk = delta(seq, vec![(count as u16 / 2, value)]);
                let (sent, _, _, push_ns) = measure(|| pushed.push_abi(&chunk));
                assert_eq!(sent, (SDUI_OK, 1));
                let ((rc, len), _, _, copy_ns) =
                    measure(|| pushed.copy_scene(seq as u32, &mut out));
                assert_eq!(rc, SDUI_OK);
                assert!(len > 25);
                times[0].push(push_ns);
                times[1].push(copy_ns);
            }
            for (times, best) in times.iter_mut().zip(best) {
                times.sort_unstable();
                *best = (*best).min(times[times.len() / 2]);
            }
        }
    }
    for (count, [push, copy]) in SIZES.into_iter().zip(best) {
        eprintln!("{count} nodes: push {push} ns, copy the PRJ1 delta {copy} ns");
    }
}
