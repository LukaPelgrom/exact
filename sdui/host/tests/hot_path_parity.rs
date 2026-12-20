//! Byte-exact parity and edge-case tests for SDUI JSON serialization, `PRJ1`
//! full/delta encoding, remote fallback visibility, atomic commits, and wire framing.

use exact_core::scene_delta::StringProperty;
use exact_core::sub_arena::{SubArenaId, SubArenaProfile, SubArenaQuota, SubArenaTable};
use exact_core::{CoreSession, SlotId};
use exact_engine_wire::CumulativeBudget;
use exact_sdui_host::scene_project::{
    build_remote_nodes, commit_projected_scene, semantic_tag, ProjectedAction, ProjectedChartSpec,
    ProjectedNode, ProjectedScene,
};
use exact_sdui_wire::{
    compute_skeleton_id, decode_x3wd, encode_frame, try_encode_frame, AssignOp, CellDef,
    FormulaExpr, Frame, NodeAction, NodeAttr, NodeKind, NumFmt, Profile, ScalarValue,
    StylePresetTable, WireError, WireNode,
};
use std::collections::{BTreeMap, BTreeSet};

fn reference_to_json_bytes(scene: &ProjectedScene) -> Vec<u8> {
    let arr: Vec<serde_json::Value> = scene
        .nodes
        .iter()
        .map(|n| {
            let mut obj = serde_json::Map::new();
            obj.insert("nodeIdx".into(), serde_json::Value::from(n.node_idx));
            obj.insert(
                "parentIdx".into(),
                n.parent_idx
                    .map(serde_json::Value::from)
                    .unwrap_or(serde_json::Value::Null),
            );
            obj.insert("slot".into(), serde_json::Value::from(n.slot_id.slot));
            obj.insert("tag".into(), serde_json::Value::from(n.semantic_tag));
            if n.style != 0 {
                obj.insert("style".into(), serde_json::Value::from(n.style));
            }
            if !n.text.is_empty() {
                obj.insert("text".into(), serde_json::Value::from(n.text.as_str()));
            }
            if let Some(label) = &n.label {
                obj.insert("label".into(), serde_json::Value::from(label.as_str()));
            }
            if let Some(value) = &n.value {
                obj.insert("value".into(), serde_json::Value::from(value.as_str()));
            }
            if let Some(nv) = n.number_value {
                if nv.is_finite() {
                    obj.insert("numberValue".into(), serde_json::Value::from(nv));
                }
            }
            if let Some(bv) = n.bool_value {
                obj.insert("boolValue".into(), serde_json::Value::from(bv));
            }
            if let Some(ph) = &n.placeholder {
                obj.insert("placeholder".into(), serde_json::Value::from(ph.as_str()));
            }
            if let Some(aria) = &n.aria_label {
                obj.insert("ariaLabel".into(), serde_json::Value::from(aria.as_str()));
            }
            if let Some(cell) = n.bound_cell {
                obj.insert("boundCell".into(), serde_json::Value::from(cell));
            }
            if let Some(min) = n.min {
                obj.insert("min".into(), serde_json::Value::from(min));
            }
            if let Some(max) = n.max {
                obj.insert("max".into(), serde_json::Value::from(max));
            }
            if let Some(step) = n.step {
                obj.insert("step".into(), serde_json::Value::from(step));
            }
            if let Some((comp, slot)) = &n.island {
                obj.insert(
                    "island".into(),
                    serde_json::json!({ "component": comp, "slot": slot }),
                );
            }
            if let Some(chart) = n.chart {
                obj.insert(
                    "chart".into(),
                    serde_json::json!({ "mark": chart.mark, "seriesIdx": chart.series_idx }),
                );
            }
            if let Some(chart_idx) = n.chart_index {
                obj.insert("chartIndex".into(), serde_json::Value::from(chart_idx));
            }
            match &n.action {
                ProjectedAction::None => {}
                ProjectedAction::Local {
                    assignment_count,
                    emit_action,
                } => {
                    obj.insert(
                        "action".into(),
                        serde_json::json!({
                            "kind": "local",
                            "assignments": assignment_count,
                            "emit": emit_action,
                        }),
                    );
                }
                ProjectedAction::ServerAction { action_name } => {
                    obj.insert(
                        "action".into(),
                        serde_json::json!({
                            "kind": "server",
                            "name": action_name,
                        }),
                    );
                }
            }
            serde_json::Value::Object(obj)
        })
        .collect();
    serde_json::to_vec(&serde_json::json!({
        "arenaId": scene.arena_id.0,
        "profile": scene.profile,
        "skeletonId": scene.skeleton_id.to_string(),
        "revision": scene.revision,
        "nodes": arr,
    }))
    .unwrap()
}

#[test]
fn to_json_bytes_matches_serde_json_dom_byte_for_byte() {
    let scene = ProjectedScene {
        arena_id: SubArenaId(42),
        profile: "first_party",
        skeleton_id: u64::MAX - 17,
        revision: 9,
        nodes: vec![
            ProjectedNode {
                node_idx: 0,
                parent_idx: None,
                slot_id: SlotId {
                    slot: 10,
                    generation: 1,
                },
                kind: NodeKind::Card,
                semantic_tag: semantic_tag(NodeKind::Card),
                style: 0,
                text: String::new(),
                label: None,
                value: None,
                number_value: None,
                bool_value: None,
                placeholder: None,
                aria_label: None,
                bound_cell: None,
                min: None,
                max: None,
                step: None,
                action: ProjectedAction::None,
                island: None,
                chart: None,
                chart_index: None,
            },
            ProjectedNode {
                node_idx: 1,
                parent_idx: Some(0),
                slot_id: SlotId {
                    slot: 11,
                    generation: 0,
                },
                kind: NodeKind::Slider,
                semantic_tag: semantic_tag(NodeKind::Slider),
                style: 7,
                text: "Quote \" \\ \x08 \x0c \n \r \t \x00 \x1f 🚀".into(),
                label: Some("Rate\n%".into()),
                value: Some("42.5".into()),
                number_value: Some(42.5),
                bool_value: Some(true),
                placeholder: Some("Enter \"value\"".into()),
                aria_label: Some("Accessible\tlabel".into()),
                bound_cell: Some(3),
                min: Some(-10.25),
                max: Some(f64::INFINITY),
                step: Some(f64::NAN),
                action: ProjectedAction::Local {
                    assignment_count: 2,
                    emit_action: Some("apply\"1".into()),
                },
                island: Some(("ChartCard".into(), "body\\main".into())),
                chart: Some(ProjectedChartSpec {
                    mark: 3,
                    series_idx: 1,
                    fmt: NumFmt::Usd,
                    series_hash: 99,
                }),
                chart_index: Some(0),
            },
            ProjectedNode {
                node_idx: 2,
                parent_idx: Some(0),
                slot_id: SlotId {
                    slot: 12,
                    generation: 0,
                },
                kind: NodeKind::Button,
                semantic_tag: semantic_tag(NodeKind::Button),
                style: 2,
                text: "Refresh".into(),
                label: None,
                value: None,
                number_value: Some(f64::NAN),
                bool_value: Some(false),
                placeholder: None,
                aria_label: None,
                bound_cell: None,
                min: None,
                max: None,
                step: None,
                action: ProjectedAction::Local {
                    assignment_count: 0,
                    emit_action: None,
                },
                island: None,
                chart: None,
                chart_index: None,
            },
            ProjectedNode {
                node_idx: 3,
                parent_idx: Some(0),
                slot_id: SlotId {
                    slot: 13,
                    generation: 0,
                },
                kind: NodeKind::Button,
                semantic_tag: semantic_tag(NodeKind::Button),
                style: 0,
                text: String::new(),
                label: Some("Run".into()),
                value: None,
                number_value: None,
                bool_value: None,
                placeholder: None,
                aria_label: None,
                bound_cell: None,
                min: None,
                max: None,
                step: None,
                action: ProjectedAction::ServerAction {
                    action_name: "server/run\"now".into(),
                },
                island: None,
                chart: None,
                chart_index: None,
            },
        ],
    };

    assert_eq!(scene.to_json_bytes(), reference_to_json_bytes(&scene));
}

#[test]
fn prj1_delta_full_and_same_rev_roundtrip_and_remote_fallbacks_hold() {
    let nodes = vec![
        WireNode {
            parent: u16::MAX,
            kind: NodeKind::Column,
            template_id: 1,
            style_rule: 0,
            attrs: vec![],
            action: NodeAction::None,
        },
        WireNode {
            parent: 0,
            kind: NodeKind::ComponentIsland,
            template_id: 2,
            style_rule: 0,
            attrs: vec![NodeAttr::IslandRef {
                component_id: "Registered".into(),
                slot_name: "main".into(),
                fallback_node: Some(2),
            }],
            action: NodeAction::None,
        },
        WireNode {
            parent: 0,
            kind: NodeKind::Card,
            template_id: 3,
            style_rule: 0,
            attrs: vec![],
            action: NodeAction::None,
        },
        WireNode {
            parent: 2,
            kind: NodeKind::Text,
            template_id: 4,
            style_rule: 0,
            attrs: vec![NodeAttr::TextSink {
                sink: 0,
                expr: FormulaExpr::Lit(ScalarValue::Str("Hidden child".into())),
            }],
            action: NodeAction::None,
        },
        WireNode {
            parent: 0,
            kind: NodeKind::ComponentIsland,
            template_id: 5,
            style_rule: 0,
            attrs: vec![NodeAttr::IslandRef {
                component_id: "Missing".into(),
                slot_name: "alt".into(),
                fallback_node: Some(5),
            }],
            action: NodeAction::None,
        },
        WireNode {
            parent: 0,
            kind: NodeKind::Text,
            template_id: 6,
            style_rule: 0,
            attrs: vec![NodeAttr::TextSink {
                sink: 0,
                expr: FormulaExpr::Lit(ScalarValue::Str("Shown fallback".into())),
            }],
            action: NodeAction::None,
        },
    ];
    let mut registered = BTreeSet::new();
    registered.insert("Registered".to_string());
    let presets = StylePresetTable::default();
    let built = build_remote_nodes(&nodes, &registered, &BTreeMap::new(), &presets);
    let ids: Vec<u16> = built.iter().map(|n| n.node_idx).collect();
    assert_eq!(ids, vec![0, 1, 4, 5]);

    let mut session = CoreSession::new(7);
    let mut arenas = SubArenaTable::default();
    let quota = SubArenaQuota {
        max_slots: 4,
        max_bytes: 65_536,
    };
    let mut unsorted = built;
    unsorted.reverse();
    let (slots, scene1) = commit_projected_scene(
        &mut session,
        &mut arenas,
        SubArenaId(1),
        SubArenaProfile::FirstParty,
        quota,
        100,
        1,
        &BTreeMap::new(),
        None,
        unsorted,
    )
    .unwrap();
    assert_eq!(slots.len(), 4);

    let mut scene2 = scene1.clone();
    scene2.revision = 2;
    scene2.nodes[0].text = "Changed".into();

    let same = scene2.to_prj1_bytes(Some(&scene1), 2).unwrap();
    let (is_delta_same, dec_same) = ProjectedScene::from_prj1_bytes(&same).unwrap();
    assert!(is_delta_same);
    assert!(dec_same.nodes.is_empty());

    let delta = scene2.to_prj1_bytes(Some(&scene1), 1).unwrap();
    let (is_delta, dec_delta) = ProjectedScene::from_prj1_bytes(&delta).unwrap();
    assert!(is_delta);
    assert_eq!(dec_delta.nodes.len(), 1);
    assert_eq!(dec_delta.nodes[0].text, "Changed");

    let full = scene2.to_prj1_bytes(None, 0).unwrap();
    let (is_delta_full, dec_full) = ProjectedScene::from_prj1_bytes(&full).unwrap();
    assert!(!is_delta_full);
    assert_eq!(dec_full.nodes.len(), scene2.nodes.len());
    // The first node's kind precedes its style and flags.
    let mut invalid = full[..25 + 9].to_vec();
    invalid[25 + 8] = u8::MAX;
    assert_eq!(
        ProjectedScene::from_prj1_bytes(&invalid),
        Err(WireError::InvalidTag)
    );

    // Replace one slot at quota while both projections are out of index order.
    let mut replacement = scene1.nodes.clone();
    replacement[2].node_idx = 4095;
    replacement[0].label = Some("Updated".into());
    let (kept, _) = commit_projected_scene(
        &mut session,
        &mut arenas,
        SubArenaId(1),
        SubArenaProfile::FirstParty,
        quota,
        100,
        2,
        &slots,
        Some(&scene1),
        replacement,
    )
    .unwrap();
    let reader = session.reader();
    assert!(reader.get(slots[&1]).is_none());
    assert_eq!(kept[&5], slots[&5]);
    for (index, property, expected) in [
        (4095, StringProperty::Id, "x3n-4095"),
        (5, StringProperty::Label, "Updated"),
    ] {
        let node = reader.get(kept[&index]).unwrap();
        assert_eq!(
            node.properties.owned(property).unwrap().as_deref(),
            Some(expected)
        );
    }
}

#[test]
fn wire_pre_sized_encode_and_duplicate_assignment_check_match() {
    let dup_node = WireNode {
        parent: u16::MAX,
        kind: NodeKind::Button,
        template_id: 1,
        style_rule: 0,
        attrs: vec![],
        action: NodeAction::Local {
            assignments: vec![
                AssignOp {
                    target_cell: 0,
                    expr: FormulaExpr::Lit(ScalarValue::Number(1.0)),
                },
                AssignOp {
                    target_cell: 0,
                    expr: FormulaExpr::Lit(ScalarValue::Number(2.0)),
                },
            ],
            emit: None,
        },
    };
    let frame = Frame::Skeleton {
        skeleton_id: compute_skeleton_id(b"dup"),
        version: 1,
        cells: vec![CellDef {
            name: "x".into(),
            init: ScalarValue::Number(0.0),
        }],
        tables: vec![],
        calcs: vec![],
        series: vec![],
        nodes: vec![dup_node],
        style_ir: vec![],
    };
    let raw = encode_frame(Profile::Sandboxed, &frame);
    assert_eq!(
        try_encode_frame(Profile::Sandboxed, &frame),
        Err(WireError::DuplicateAssignTarget)
    );
    let mut budget = CumulativeBudget::sandboxed_widget();
    assert_eq!(
        decode_x3wd(&raw, &mut budget),
        Err(WireError::DuplicateAssignTarget)
    );

    let ok_node = WireNode {
        parent: u16::MAX,
        kind: NodeKind::Button,
        template_id: 1,
        style_rule: 0,
        attrs: vec![],
        action: NodeAction::Local {
            assignments: vec![
                AssignOp {
                    target_cell: 0,
                    expr: FormulaExpr::Lit(ScalarValue::Number(1.0)),
                },
                AssignOp {
                    target_cell: 1,
                    expr: FormulaExpr::Lit(ScalarValue::Number(2.0)),
                },
            ],
            emit: None,
        },
    };
    let ok_frame = Frame::Skeleton {
        skeleton_id: compute_skeleton_id(b"ok"),
        version: 1,
        cells: vec![
            CellDef {
                name: "x".into(),
                init: ScalarValue::Number(0.0),
            },
            CellDef {
                name: "y".into(),
                init: ScalarValue::Number(0.0),
            },
        ],
        tables: vec![],
        calcs: vec![],
        series: vec![],
        nodes: vec![ok_node],
        style_ir: vec![],
    };
    let ok_raw = encode_frame(Profile::Sandboxed, &ok_frame);
    let ok_checked = try_encode_frame(Profile::Sandboxed, &ok_frame).unwrap();
    assert_eq!(ok_raw, ok_checked);
    let mut ok_budget = CumulativeBudget::sandboxed_widget();
    let decoded = decode_x3wd(&ok_raw, &mut ok_budget).unwrap();
    assert_eq!(decoded, ok_frame);
}

#[test]
fn sdv1_rejects_excess_runs_before_reading_the_vector() {
    use exact_sdui_host::{encode_sdv1, LeafTextRun, LeafVectorScene, MAX_SDV1_RUNS};

    let run = LeafTextRun {
        x: 0.0,
        y: 0.0,
        width: 1.0,
        height: 1.0,
        font_size_pt: 12.0,
        flags: 0,
        text: String::new(),
    };
    let scene = LeafVectorScene {
        width: 1.0,
        height: 1.0,
        vector_wire: Vec::new(),
        runs: vec![run; MAX_SDV1_RUNS + 1],
    };
    assert_eq!(encode_sdv1(&scene), Err(WireError::BudgetExceeded));
}
