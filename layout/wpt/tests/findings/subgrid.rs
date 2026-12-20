use super::*;

#[test]
fn shared_columns_keep_the_standalone_rows_baseline() {
    let page = format!(
        r#"{AHEM}<style>
          body {{margin:0;font:15px/1 Ahem}}
          #t {{display:inline-grid;position:relative;grid-template-columns:repeat(2,auto)}}
          #t div {{display:grid;grid-template-columns:subgrid;align-items:baseline}}
        </style>
        <div id="t" data-expected-width="75"><div style="grid-column:1 / -1">
          <div data-expected-width="45" data-offset-y="12">AAA</div>
          <div style="font-size:30px" data-offset-x="45" data-offset-y="0">B</div>
        </div></div>"#
    );
    admit(&page, READY);
    let load = page.replace(
        r#"<div id="t""#,
        r#"<body onload="checkLayout('#t')"><div id="t""#,
    );
    let run = fixture(&load, "", crate::seeds::HARNESS);
    assert!(matches!(run.outcome, Outcome::Matched) && run.check_ahem_at_load);
    refuse(&load.replace(AHEM, ""), "", "font");
    refuse(&page, CHECK, "font");
    let unused = format!(
        r#"{AHEM}<style>.unused {{grid-template-columns:subgrid}}</style>
        <body onload="checkLayout('#t')">
        <div id="t" style="font:15px/1 Ahem" data-expected-height="15">A</div>"#
    );
    refuse(&unused, "", "font");
    for invalid in [
        page.replace("grid-column:1 / -1", "grid-column:1"),
        page.replace("AAA", "<div>AAA</div>"),
    ] {
        refuse(&invalid, READY, "subgrid contribution");
    }
    refuse(&page.replace("AAA", "A A"), READY, "subgrid text");
    for changed in [page.replace("AAA", "AA"), page.replace("baseline", "start")] {
        let run = fixture(&changed, READY, crate::seeds::HARNESS);
        assert!(matches!(run.outcome, Outcome::Differs(_)));
    }
    refuse(
        &page.replace("</style>", "#t>div>div {grid-template-rows:20px}</style>"),
        READY,
        "subgrid row sizing",
    );
    let fractional = page
        .replace("15px/1", "10.25px/1")
        .replace("30px", "25px")
        .replace("grid-column:1 / -1", "grid-column:1 / -1;padding:1.5px");
    refuse(&fractional, READY, "subgrid text");
    let rounded = page
        .replace("15px/1", "8px/1")
        .replace("30px", "12px")
        .replace("75", "36")
        .replace("45", "24")
        .replace(r#"y="12""#, r#"y="4""#);
    refuse(&rounded, READY, "subgrid text");
    refuse(&page.replace("15px/1", "15px/12px"), READY, "subgrid text");
    refuse(
        &page.replace(">AAA", r#" style="margin-bottom:4px">AAA"#),
        READY,
        "subgrid row sizing",
    );
}

const NESTED: &str = r#"<div id="t" style="position:relative;display:grid;
    grid-template:80px 90px / 70px 70px 70px;gap:4px">
  <div style="display:grid;grid-template:subgrid / subgrid;grid-column:1 / span 2;
      grid-row:1 / span 2;margin:3px;border:2px solid;padding:5px;gap:12px">
    <div style="display:grid;grid-template:subgrid / subgrid;grid-column:1 / span 2;
        grid-row:1;padding-top:3px">
      <div style="align-self:baseline;height:18px;margin-top:2px" data-offset-y="15"></div>
      <div data-offset-x="78" data-expected-width="56" data-expected-height="63"></div>
    </div>
    <div style="align-self:last baseline;height:24px;margin-bottom:4px" data-offset-y="136"></div>
    <div data-offset-y="88" data-expected-height="76"></div>
  </div>
  <div style="align-self:baseline;height:12px" data-offset-y="21"></div>
  <div style="align-self:last baseline;height:10px" data-offset-y="150"></div>
</div>"#;

#[test]
fn nested_subgrids_share_both_baselines_across_different_gutters() {
    admit(NESTED, CHECK);
    for changed in [
        NESTED.replace("padding-top:3px", "padding-top:0"),
        NESTED.replace("gap:12px", "gap:4px"),
        NESTED.replace("margin-bottom:4px", "margin-bottom:0"),
    ] {
        let run = fixture(&changed, CHECK, crate::seeds::HARNESS);
        assert!(matches!(run.outcome, Outcome::Differs(_)));
    }
}

#[test]
fn subgridded_axes_stretch_even_with_explicit_self_alignment() {
    admit(
        r#"<div id="t" style="display:grid;position:relative;grid-template-columns:120px;
            grid-auto-rows:70px">
          <div style="display:grid;grid-template:subgrid / subgrid;place-self:baseline center;
              border:2px solid;margin:5px;padding:3px">
            <div data-offset-x="10" data-expected-width="100"></div>
          </div>
          <div style="display:grid;grid-template:subgrid / subgrid;place-self:end start;
              border:2px solid;margin:5px;padding:3px">
            <div data-offset-y="80" data-expected-height="50"></div>
          </div>
        </div>"#,
        CHECK,
    );
}

const REVERSED: &str = r#"<div id="t" style="position:relative;display:grid;grid-template:60px / 80px 100px;gap:8px">
  <div style="display:grid;direction:rtl;grid-template:subgrid / subgrid;grid-column:span 2;gap:12px;padding:6px">
    <div style="width:25px" data-offset-x="157"></div>
    <div style="width:18px;justify-self:end" data-offset-x="6"></div>
  </div>
</div>"#;

#[test]
fn reversed_subgrid_counts_tracks_and_aligns_from_its_own_start() {
    admit(REVERSED, CHECK);
    let collapsed = REVERSED
        .replace("width:25px", "margin-inline:60px")
        .replace("157", "122");
    refuse(&collapsed, CHECK, "subgrid direction");
    for value in ["center", "baseline", "last baseline"] {
        refuse(
            &REVERSED.replace("justify-self:end", &format!("justify-self:{value}")),
            CHECK,
            "subgrid direction",
        );
    }
}

#[test]
fn negative_lines_count_from_the_inherited_end_with_a_smaller_gap() {
    admit(
        r#"<div id="t" style="position:relative;display:grid;grid-template:60px / 80px 100px;gap:8px">
          <div style="display:grid;grid-template:subgrid / subgrid;grid-column:span 2;column-gap:4px;padding:6px">
            <div style="grid-row:1;grid-column:1 / -1" data-expected-width="176"></div>
            <div style="grid-row:1;grid-column:-2" data-offset-x="86" data-expected-width="96"></div>
          </div>
        </div>"#,
        CHECK,
    );
}

#[test]
fn shared_tracks_require_static_items_and_resolved_numeric_lines() {
    for (declaration, reason) in [
        ("position:absolute", "subgrid child"),
        ("grid-column:area", "subgrid line name"),
        ("grid-column:3", "subgrid projection"),
        ("grid-row:2", "subgrid projection"),
        ("width:50%", "subgrid item"),
    ] {
        refuse(&REVERSED.replace("width:25px", declaration), CHECK, reason);
    }
    refuse(
        &REVERSED.replace("subgrid / subgrid", "20px / subgrid"),
        CHECK,
        "subgrid axes",
    );
}

#[test]
fn zero_size_spaces_between_inline_grids_keep_their_break_opportunities() {
    let page = r#"<style>
        body { margin:0; font-size:0 }
        .row { display:inline-grid; grid-template:50px / 80px }
        .row > div { display:grid; grid-template:subgrid / subgrid; padding:4px }
        </style>
        <div class="row"><div><div></div></div></div>
        <div id="t" class="row"><div><div data-offset-x="84" data-offset-y="4" data-expected-width="72"></div></div></div>"#;
    admit(page, CHECK);
    let wrapped = page
        .replace("margin:0", "margin:0;width:150px")
        .replace("x=\"84\"", "x=\"4\"")
        .replace("y=\"4\"", "y=\"54\"");
    admit(&wrapped, CHECK);
    refuse(
        &page.replace("font-size:0", "font-size:16px"),
        CHECK,
        "font",
    );
    refuse(
        &page.replace("font-size:0", "font-size:0;white-space:nowrap"),
        CHECK,
        "font",
    );
}

#[test]
fn intrinsic_tracks_need_individual_contributions_at_both_edges() {
    let page = r#"<div id="t" style="display:grid;position:relative;grid-template:70px / auto auto auto;width:360px">
        <div style="display:grid;grid-template:subgrid / subgrid;grid-column:span 2;padding:12px;gap:6px">
            <div style="width:32px"></div>
            <div style="width:64px"></div>
        </div>
        <div data-offset-x="282"></div>
    </div>"#;
    admit(page, CHECK);
    let sparse = page.replace(r#"<div style="width:64px"></div>"#, "");
    refuse(&sparse.replace("282", "260"), CHECK, "subgrid contribution");
    let span = sparse.replace("width:32px", "width:32px;grid-column:span 2");
    refuse(&span.replace("282", "259"), CHECK, "subgrid contribution");
}

#[test]
fn inline_grid_exports_its_first_subgridded_item_baseline() {
    let page = r#"<style>
        body {margin:0;font-size:0}
        .row {display:inline-grid;grid-template:60px / 90px}
        .row > div {display:grid;grid-template:subgrid / subgrid;padding:4px}
        </style>
        <div id="t" class="row" data-offset-y="24"><div><div style="height:18px" data-offset-y="28"></div></div></div>
        <div class="row"><div><div style="height:42px"></div></div></div>"#;
    admit(page, CHECK);
    let changed = page.replace("42px", "18px");
    let run = fixture(&changed, CHECK, crate::seeds::HARNESS);
    assert!(matches!(run.outcome, Outcome::Differs(_)));
}

#[test]
fn sparse_subgrids_export_both_baselines_from_the_occupied_cell() {
    for align in ["baseline", "last baseline"] {
        for (cell, first, peer) in [("1 / 2", 25, 0), ("2 / 1", 0, 21)] {
            admit(
                &format!(
                    r#"<style>.grid {{display:grid;grid-template:50px 60px / 55px 65px}}</style>
                    <div id="t" style="display:flex;position:relative;align-items:{align}">
                      <div class="grid" data-offset-y="{first}">
                        <div style="display:grid;grid-template:subgrid/subgrid;grid-area:1/1/-1/-1;padding:4px">
                          <div style="grid-area:{cell};height:13px"></div>
                        </div>
                      </div>
                      <div class="grid" data-offset-y="{peer}"><div style="height:42px"></div></div>
                    </div>"#
                ),
                CHECK,
            );
        }
    }
}

#[test]
fn an_outer_baseline_can_depend_on_the_whole_subgrid_area() {
    let page = r#"<div id="t" style="display:flex;position:relative;align-items:baseline">
        <div style="display:grid;grid-template:50px 60px / 55px 65px">
          <div style="display:grid;grid-template:subgrid/subgrid;grid-area:1/1/-1/-1;margin:3px">
            <div style="grid-row:2;height:10px"></div>
          </div>
          <div style="grid-row:1;grid-column:1;height:23px"></div>
        </div>
        <div data-offset-y="18" style="height:42px"></div>
    </div>"#;
    refuse(page, CHECK, "subgrid baseline");
    let empty = page
        .replace(r#"<div style="grid-row:2;height:10px"></div>"#, "")
        .replace(
            r#"<div style="grid-row:1;grid-column:1;height:23px"></div>"#,
            "",
        )
        .replace(r#"y="18""#, r#"y="65""#);
    refuse(&empty, CHECK, "subgrid baseline");
}

#[test]
fn projected_margins_are_private_to_static_layout() {
    refuse(
        &NESTED.replace(r#"data-offset-x="78""#, r#"data-expected-margin-left="0""#),
        CHECK,
        "subgrid checks",
    );
    refuse(
        NESTED,
        "<script>t.style.width = '420px'; checkLayout('#t');</script>",
        "subgrid checks",
    );
}

#[test]
fn shared_gutters_require_known_spacing_and_in_flow_descendants() {
    refuse(
        &NESTED.replace("gap:4px", "gap:4px;justify-content:space-between"),
        CHECK,
        "subgrid container",
    );
    refuse(
        &NESTED.replace(
            r#"data-offset-y="15"></div>"#,
            r#"data-offset-y="15"><div style="position:fixed;bottom:3px"></div></div>"#,
        ),
        CHECK,
        "subgrid child",
    );
}

#[test]
fn fixed_edge_tracks_must_fit_their_subgrid_edges() {
    let page = r#"<div id="t" style="display:grid;position:relative;grid-template:70px / 1px 1px">
        <div style="display:grid;grid-template:subgrid / subgrid;grid-column:span 2;padding:4px;border:3px solid" data-expected-width="2">
            <div style="width:40px" data-offset-x="7"></div>
            <div style="width:75px" data-offset-x="1"></div>
        </div>
    </div>"#;
    let fits = page
        .replace("1px 1px", "8px 8px")
        .replace(r#"width="2""#, r#"width="16""#)
        .replace(r#"x="1""#, r#"x="8""#);
    admit(&fits, CHECK);
    refuse(page, CHECK, "subgrid edges");
    let rows = r#"<div id="t" style="display:grid;position:relative;grid-template:1px 1px / 70px">
        <div style="display:grid;grid-template:subgrid / subgrid;grid-row:span 2;padding:4px;border:3px solid" data-expected-height="14">
            <div style="height:40px" data-offset-y="7"></div>
            <div style="height:75px" data-offset-y="1"></div>
        </div>
    </div>"#;
    refuse(rows, CHECK, "subgrid edges");
}

#[test]
fn a_smaller_gap_can_change_the_minimum_of_an_automatic_track() {
    let page = r#"<div id="t" style="display:grid;position:relative;grid-template:70px / auto auto;width:45px;gap:20px">
        <div style="display:grid;grid-template:subgrid / subgrid;grid-column:span 2;padding:2px;gap:0" data-expected-width="54">
            <div style="width:40px"></div>
            <div data-offset-x="42" data-expected-width="10"></div>
        </div>
    </div>"#;
    refuse(page, CHECK, "subgrid contribution");
}

#[test]
fn shared_margins_do_not_set_the_minimum_of_a_mixed_span() {
    let page = r#"<div id="t" style="display:grid;position:relative;width:10px;grid-template:120px / auto 1px">
        <div style="display:grid;grid-template:subgrid / subgrid;grid-column:span 2;margin:20px">
            <div data-expected-width="0"></div><div data-offset-x="20"></div>
        </div>
    </div>"#;
    refuse(page, CHECK, "subgrid tracks");
}

#[test]
fn shared_row_baseline_includes_the_subgrids_outer_edges() {
    let page = format!(
        r#"{AHEM}<style>
          body {{font:16px/1 Ahem;margin:0}}
          #t {{display:inline-grid;position:relative;grid-template-columns:auto auto;border:2px solid}}
          .rows {{display:grid;grid-template-rows:subgrid;margin-top:4px;padding:5px;border:3px solid}}
          .item {{align-self:baseline}}
        </style>
        <div id="t" data-expected-width="68" data-expected-height="40">
          <div class="item" data-offset-y="12">A</div>
          <div class="rows" data-offset-x="16" data-expected-width="48" data-expected-height="32">
            <div class="item" data-offset-x="24" data-offset-y="12">BB</div>
          </div>
        </div>"#
    );
    admit(&page, READY);
    let shorter = page.replace("margin-top:4px", "margin-top:1px");
    let run = fixture(&shorter, READY, crate::seeds::HARNESS);
    assert!(matches!(run.outcome, Outcome::Differs(_)));
    refuse(
        &page.replace("margin-top:4px", "margin-top:4px;justify-self:end"),
        READY,
        "subgrid stretch",
    );
}

#[test]
fn a_shared_row_aligns_words_across_standalone_columns() {
    let page = format!(
        r#"{AHEM}<style>
          body {{margin:0;font:15px/1 Ahem}}
          #t {{display:inline-grid;position:relative;grid-template-columns:repeat(2,auto)}}
          .columns {{display:grid;grid-template-columns:subgrid;grid-column:1 / -1;
                     grid-template-rows:minmax(2rem,auto) auto}}
          .rows {{display:grid;grid-template-rows:subgrid;grid-row:1 / -1;
                  grid-template-columns:repeat(2,auto);align-items:baseline}}
        </style>
        <div id="t" data-expected-width="80" data-expected-height="32"><div class="columns">
          <div class="rows" data-expected-width="45">
            <div data-offset-y="12">A</div><div style="font-size:30px" data-offset-y="0">B</div>
          </div>
          <div class="rows" data-offset-x="45" data-expected-width="35">
            <div style="font-size:20px" data-offset-y="8">C</div><div data-offset-y="12">D</div>
          </div>
        </div></div>"#
    );
    admit(&page, READY);
    let unaligned = page.replacen(
        r#"class="rows""#,
        r#"class="rows" style="align-items:start""#,
        1,
    );
    let run = fixture(&unaligned, READY, crate::seeds::HARNESS);
    assert!(matches!(run.outcome, Outcome::Differs(d) if d.attribute == "data-offset-y"));
    for edge in [
        "padding-bottom:30px",
        "padding-top:50px",
        "margin-bottom:45px",
    ] {
        refuse(
            &page.replace("grid-row:1 / -1", &format!("grid-row:1 / -1;{edge}")),
            READY,
            "subgrid edges",
        );
    }
    refuse(
        &page.replace("font-size:20px", "font-size:20px;line-height:17.5px"),
        READY,
        "subgrid text",
    );
}

#[test]
fn standalone_fixed_columns_preserve_the_shared_rows_size() {
    let page = format!(
        r#"{AHEM}<style>
          body {{font:15px/1 Ahem;margin:0}}
          #t {{display:inline-grid;position:relative;grid-template:45px / 80px;align-items:baseline}}
          #t > div {{display:grid;grid-template:subgrid / 30px 50px;align-items:baseline}}
          #t > div > div {{display:grid;grid-template:auto / subgrid}}
        </style>
        <div id="t"><div data-expected-height="45">
          <div data-expected-width="30" data-offset-y="12">A</div>
          <div style="font-size:30px" data-offset-x="30" data-expected-width="50">B</div>
        </div></div>"#
    );
    admit(&page, READY);
    refuse(
        &page.replace("subgrid / 30px 50px", "subgrid / 30px 49px"),
        READY,
        "subgrid tracks",
    );
    let changed = page.replace("30px 50px", "40px 40px");
    let run = fixture(&changed, READY, crate::seeds::HARNESS);
    assert!(matches!(run.outcome, Outcome::Differs(_)));
}

fn fixed_words(peer: &str, height: i32, top: i32) -> String {
    format!(
        r#"{AHEM}<style>
          body {{margin:0;font:15px/1 Ahem}}
          #t {{display:inline-grid;position:relative;grid-template-columns:repeat(3,auto);
               grid-template-rows:min-content}}
          .share {{display:grid;grid-template-columns:subgrid;grid-column:1 / -1;
                   align-items:baseline;border:2px solid;grid-template-rows:min-content min-content}}
          .box {{display:grid;grid-template-rows:subgrid;grid-row:1 / -1;width:40px}}
        </style>
        <div id="t" data-expected-width="128" data-expected-height="{height}">
          <div class="share">{peer}
            <div class="share" style="grid-template-rows:minmax(2rem,auto) auto">
              <div class="box" data-offset-x="4" data-offset-y="{top}" data-expected-width="40">ABCD</div>
              <div class="box" data-offset-x="44" data-offset-y="{top}" data-expected-height="32">2</div>
              <div class="box" data-offset-x="84" data-offset-y="{top}">3</div>
            </div>
          </div>
        </div>"#
    )
}

#[test]
fn a_word_wider_than_its_standalone_column_overflows_inside_the_row_subgrid() {
    let page = fixed_words("", 40, 4);
    admit(&page, READY);
    let wider = page.replace("width:40px", "width:45px");
    assert!(matches!(
        fixture(&wider, READY, crate::seeds::HARNESS).outcome,
        Outcome::Differs(_)
    ));
    for extra in ["padding-left:5px", "grid-template-columns:20px 20px"] {
        refuse(
            &page.replace("width:40px", &format!("width:40px;{extra}")),
            READY,
            "subgrid width",
        );
    }
}

#[test]
fn a_full_width_word_uses_the_same_span_at_either_baseline() {
    let page = fixed_words(
        r#"<div style="grid-column:1 / -1" data-offset-x="2" data-offset-y="2" data-expected-width="124">A</div>"#,
        55,
        19,
    );
    admit(&page, READY);
    admit(&page.replace("baseline", "last baseline"), READY);
    let moved = page.replace("15px/1", "20px/1");
    assert!(matches!(
        fixture(&moved, READY, crate::seeds::HARNESS).outcome,
        Outcome::Differs(_)
    ));
    let partial = page.replace("style=\"grid-column:1 / -1\"", "style=\"grid-column:2\"");
    refuse(&partial, READY, "subgrid contribution");
}

#[test]
fn a_full_subgrid_inherits_the_standalone_rows_and_their_names() {
    let page = format!(
        r#"{AHEM}<style>
          body {{margin:0;font:15px/1 Ahem}}
          #t {{display:inline-grid;position:relative;grid-template-columns:repeat(2,auto)}}
          .stage {{display:grid;grid-template-columns:subgrid;grid-column:1 / -1;
                   grid-template-rows:[head] 18px [word-start] min-content [word-end] 12px}}
          .both {{display:grid;grid-template:subgrid/subgrid;grid-area:1/1/-1/-1}}
          .columns {{display:grid;grid-column:1/-1;grid-row:word;
                     grid-template-columns:subgrid;align-items:baseline}}
          .columns>div {{display:grid;grid-template-columns:subgrid}}
        </style>
        <div id="t" data-expected-width="75" data-expected-height="60">
          <div class="stage"><div class="both" data-expected-height="60">
            <div class="columns" data-offset-y="18">
              <div data-offset-y="30">AAA</div>
              <div style="font-size:30px" data-offset-x="45" data-offset-y="18">B</div>
            </div>
          </div></div>
        </div>"#
    );
    admit(&page, READY);
    let moved = page.replace("18px", "22px").replace("12px", "8px");
    let run = fixture(&moved, READY, crate::seeds::HARNESS);
    assert!(matches!(run.outcome, Outcome::Differs(d) if d.attribute == "data-offset-y"));
    for partial in ["2/1/-1/-1", "1/1/-1/-1;padding:2px"] {
        refuse(
            &page.replace("1/1/-1/-1", partial),
            READY,
            "subgrid inheritance",
        );
    }
    refuse(
        &page.replace("grid-row:word", "grid-row:missing"),
        READY,
        "subgrid inheritance",
    );
}

#[test]
fn words_above_a_column_subgrid_use_its_interior_lines() {
    let page = format!(
        r#"{AHEM}<style>
          body {{margin:0;font:15px/1 Ahem}}
          #t {{display:inline-grid;position:relative;grid-template-columns:auto auto;
               grid-template-rows:[first] min-content [next] min-content}}
          .both {{display:grid;grid-template:subgrid/subgrid;grid-area:1/1/-1/-1;align-items:baseline}}
          .columns {{display:grid;grid-column:1/-1;grid-row:next;grid-template-columns:subgrid;
                     grid-template-rows:min-content min-content}}
          .bottom {{display:grid;grid-column:1/-1;grid-template-columns:subgrid;
                    grid-template-rows:minmax(32px,auto) auto}}
          .rows {{display:grid;grid-row:1/-1;grid-template-rows:subgrid;
                  grid-template-columns:auto auto;align-items:baseline}}
        </style>
        <div id="t" data-expected-width="95" data-expected-height="57"><div class="both">
          <div style="grid-column:1;grid-row:first;font-size:25px">W</div>
          <div style="grid-column:2;grid-row:first" data-offset-x="45" data-offset-y="8">X</div>
          <div class="columns" data-offset-y="25" data-expected-height="32">
            <div class="bottom" data-offset-y="25" data-expected-width="95">
              <div class="rows" data-expected-width="45">
                <div data-offset-y="37">A</div><div style="font-size:30px">B</div>
              </div>
              <div class="rows" data-offset-x="45" data-expected-width="50">
                <div style="font-size:20px" data-offset-y="33">C</div><div data-offset-x="65">DD</div>
              </div>
            </div>
          </div>
        </div></div>"#
    );
    admit(&page, READY);
    let changed = page.replace(">A<", ">AA<").replace(">DD<", ">D<");
    let run = fixture(&changed, READY, crate::seeds::HARNESS);
    assert!(matches!(run.outcome, Outcome::Differs(d)
        if d.attribute == "data-offset-x" && d.got == "60"));
    let implicit = page
        .replace("grid-row:1/-1", "grid-row:3")
        .replace(r#"height="57""#, r#"height="87""#)
        .replace(r#"height="32""#, r#"height="62""#)
        .replace(r#"y="37""#, r#"y="69""#)
        .replace(r#"y="33""#, r#"y="65""#);
    admit(&implicit, READY);
    for invalid in [
        page.replace("grid-row:next", "grid-row:next;border:2px solid"),
        page.replace(
            "grid-template-rows:min-content min-content",
            "grid-template-rows:18px min-content",
        ),
        page.replace("grid-row:first", "grid-row:next"),
    ] {
        refuse(&invalid, READY, "subgrid contribution");
    }
}

#[test]
fn independent_grids_can_share_different_axes_in_one_document() {
    let page = format!(
        r#"{AHEM}<body style="margin:0;font:15px/1 Ahem">
          <div class="grid" style="display:inline-grid;grid-template-columns:auto">
            <div style="display:grid;grid-template-columns:subgrid" data-expected-width="45">YYY</div>
          </div>
          <div class="grid" style="display:grid;position:relative;grid-template:23px / 65px">
            <div style="display:grid;grid-template:subgrid/subgrid;padding:4px">
              <div data-offset-x="4" data-expected-width="57"></div>
            </div>
          </div>"#
    );
    let ready = "<script>document.fonts.ready.then(()=>checkLayout('.grid'))</script>";
    admit(&page, ready);
    let changed = page.replace("padding:4px", "padding:5px");
    assert!(matches!(
        fixture(&changed, ready, crate::seeds::HARNESS).outcome,
        Outcome::Differs(_)
    ));
}
