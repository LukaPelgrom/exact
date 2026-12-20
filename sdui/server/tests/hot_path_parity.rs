//! Bit-exact parity tests for SDUI JSONL compilation, streaming expression
//! parsing, and single-encode skeleton sealing.

use exact_engine_wire::DecodeBudget;
use exact_sdui_server::{parse_formula, JsonlCompiler, ParseCtx};
use exact_sdui_wire::{
    codec::try_seal_widget_skeleton, compute_skeleton_id, decode_x3wd, try_encode_frame, Frame,
    Profile, ScalarValue, StaticTable, WireError, MAX_TABLE_ROWS_TOTAL,
};
use std::collections::BTreeMap;

#[test]
fn sealed_skeleton_bytes_match_full_reencode_byte_for_byte() {
    let doc = r#"
{"op":"init","id":"calc","title":"Loan Calculator"}
{"op":"cell","id":"principal","kind":"number","value":250000}
{"op":"cell","id":"rate","kind":"number","value":0.055}
{"op":"cell","id":"years","kind":"number","value":15}
{"op":"table","id":"tiers","cols":["label","min"]}
{"op":"row","table":"tiers","vals":["Standard",0]}
{"op":"row","table":"tiers","vals":["Jumbo",750000]}
{"op":"calc","id":"monthly","expr":"principal * (rate / 12) / (1 - pow(1 + rate / 12, -years * 12))"}
{"op":"calc","id":"tier","expr":"principal >= tiers[1].min ? tiers[1].label : tiers[0].label"}
{"op":"series","id":"balance","var":"m","from":1,"to":"years","max":60,"x":"m","y":"principal * (1 - m / years)"}
{"op":"node","id":"root","parent":"","kind":"column","gap":"md","style":{"surface":"card","padding":"md"}}
{"op":"node","id":"hdr","parent":"root","kind":"kpi","label":"Monthly ({tier})","ref":"monthly","fmt":"USD"}
{"op":"node","id":"ch","parent":"root","kind":"chart","mark":"line","series":"balance"}
{"op":"done"}
"#;
    let (frames, degraded) = JsonlCompiler::compile_document(doc).unwrap();
    assert_eq!(degraded, 0);
    let skel_bytes = &frames[frames.len() - 2].bytes;
    let done_bytes = &frames[frames.len() - 1].bytes;

    let mut budget = DecodeBudget::sandboxed_widget().track();
    let mut decoded = decode_x3wd(skel_bytes, &mut budget).unwrap();
    let reference_sealed = try_encode_frame(Profile::Sandboxed, &decoded).unwrap();
    assert_eq!(skel_bytes, &reference_sealed);
    assert_eq!(
        try_seal_widget_skeleton(&decoded),
        Err(WireError::InvalidTag),
        "a sealed frame cannot be hashed again"
    );
    let Frame::Skeleton { skeleton_id, .. } = &mut decoded else {
        panic!("expected Frame::Skeleton");
    };
    let actual_id = std::mem::take(skeleton_id);
    let provisional_bytes = try_encode_frame(Profile::Sandboxed, &decoded).unwrap();
    let expected_id = compute_skeleton_id(&provisional_bytes);
    assert_eq!(actual_id, expected_id);

    let mut done_budget = DecodeBudget::sandboxed_widget().track();
    assert_eq!(
        decode_x3wd(done_bytes, &mut done_budget).unwrap(),
        Frame::Done {
            skeleton_id: expected_id
        }
    );
}

#[test]
fn streaming_expr_parser_and_row_limit_edge_cases() {
    let mut cells = BTreeMap::new();
    cells.insert("a".into(), 0);
    cells.insert("b".into(), 1);
    let calcs = BTreeMap::new();
    let tables = vec![StaticTable {
        name: "t".into(),
        cols: vec!["name".into()],
        rows: vec![vec![ScalarValue::Str("alpha".into())]],
    }];
    let ctx = ParseCtx {
        cells: &cells,
        calcs: &calcs,
        tables: &tables,
        loop_var: Some("i"),
    };

    assert!(parse_formula(
        r#"a + b * 2 == 10 and not false ? fmt(i, "USD") : "hi\n\t\\é""#,
        &ctx
    )
    .is_ok());
    assert!(parse_formula(r#"count(t, name == "alpha") + 1"#, &ctx).is_ok());
    assert!(parse_formula(r#"t[0].name"#, &ctx).is_ok());
    assert!(parse_formula(r#""unterminated"#, &ctx).is_err());
    assert!(parse_formula("1 + @", &ctx).is_err());
    assert!(parse_formula("1 2", &ctx).is_err());
    for input in ["1 2 @", "missing + @"] {
        assert_eq!(
            parse_formula(input, &ctx).unwrap_err().0,
            "unexpected character `@`",
            "{input}"
        );
    }
    assert_eq!(
        parse_formula("missing + 'str", &ctx).unwrap_err().0,
        "unterminated string literal"
    );

    // Running row counter enforces MAX_TABLE_ROWS_TOTAL accurately.
    let mut c = JsonlCompiler::new();
    c.feed_line_checked(r#"{"op":"init","id":"w","title":"Rows"}"#)
        .unwrap();
    c.feed_line_checked(r#"{"op":"table","id":"t","cols":["x"]}"#)
        .unwrap();
    for i in 0..MAX_TABLE_ROWS_TOTAL {
        c.feed_line_checked(&format!(r#"{{"op":"row","table":"t","vals":[{i}]}}"#))
            .unwrap();
    }
    let err = c
        .feed_line_checked(r#"{"op":"row","table":"t","vals":[999]}"#)
        .unwrap_err();
    assert_eq!(err.code, "BUDGET_EXCEEDED");
}

#[test]
fn patch_keys_determine_style_indices_and_the_first_diagnostic() {
    let mut compiler = JsonlCompiler::new();
    for line in [
        r#"{"op":"init","id":"patch"}"#,
        r#"{"op":"node","id":"a","kind":"text","text":"A"}"#,
        r#"{"op":"node","id":"b","kind":"text","text":"B"}"#,
        r#"{"op":"done"}"#,
    ] {
        compiler.feed_line_checked(line).unwrap();
    }
    let mut other = compiler.clone();
    let ordered = compiler.feed_line_checked(
        r#"{"op":"patch","nodes":{"a":{"style":{"surface":"card"}},"b":{"style":{"tone":"success"}}}}"#,
    ).unwrap();
    let reversed = other.feed_line_checked(
        r#"{"op":"patch","nodes":{"b":null,"\u0062":{"style":{"tone":"success"}},"a":{"style":{"surface":"card"}}}}"#,
    ).unwrap();
    assert_eq!(ordered[1].bytes, reversed[1].bytes);
    assert_eq!(ordered[0].bytes, reversed[0].bytes);
    let err = other
        .feed_line_checked(r#"{"op":"patch","z":true,"c":false}"#)
        .unwrap_err();
    assert_eq!(err.field, "c");
}

#[test]
fn slot_batches_coalesce_before_encoding_and_refuse_stale_indices() {
    use exact_sdui_server::{ScreenSession, ScreenTemplate, StyleSpec};
    let mut template = ScreenTemplate::new("example", "Title", 0);
    template.column(StyleSpec::default(), |column| {
        column.slot_text("name", StyleSpec::default(), "initial");
    });
    let mut compiled = template.compile(1).unwrap();
    compiled.slots.insert("stale".into(), 99);
    let mut session = ScreenSession::new(compiled);
    for len in [16, 17] {
        let mut batch = vec![("name", ScalarValue::Str("temporary".into())); len];
        batch[len - 1].1 = ScalarValue::Str("initial".into());
        assert_eq!(session.diff(&batch).unwrap(), None);
    }
    let err = session
        .diff(&[("stale", ScalarValue::Number(1.0))])
        .unwrap_err();
    assert_eq!(err.code, "UNKNOWN_SLOT");
    assert_eq!(session.seq(), 0);
    assert!(session.checkpoint_deltas().unwrap().is_empty());
}
