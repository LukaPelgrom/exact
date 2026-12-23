use super::*;
use crate::seeds::HARNESS;

const TRACKS: &str = r#"<link rel="stylesheet" href="/fonts/ahem.css">
    <style>
      .grid { display:grid; position:relative; width:fit-content; place-content:start; font:10px/1 Ahem }
      .vertical { writing-mode:vertical-lr }
    </style>
    <body onload="document.fonts.ready.then(() => { change(); })">
    <div id="first" class="grid"><div id="across">AAA BB CC D</div></div>
    <div id="second" class="grid"><div id="down" class="vertical">AAA BB CC D</div></div>"#;

const MEASURE: &str = r#"<script>
    setup({explicit_done:true});
    function tracks(id, rows, columns) {
        var grid = document.getElementById(id);
        grid.style.gridTemplateRows = rows;
        grid.style.gridTemplateColumns = columns;
    }
    function measure(data) {
        var item = document.getElementById(data.id);
        item.setAttribute("data-expected-width", data.width);
        item.setAttribute("data-expected-height", data.height);
        checkLayout(".grid", false);
    }
    function change() {
        tracks("first", "none", "fit-content(30px)");
        measure({id:"across", width:"30", height:"40"});
        tracks("first", "none", "fit-content(60px)");
        measure({id:"across", width:"60", height:"20"});
        tracks("second", "fit-content(30px)", "none");
        measure({id:"down", width:"40", height:"30"});
        tracks("second", "fit-content(60px)", "none");
        measure({id:"down", width:"20", height:"60"});
        done();
    }
</script>"#;

#[test]
fn fit_content_track_edits_recheck_the_previous_grids_too() {
    for script in [
        MEASURE.to_string(),
        MEASURE.replace("setup({explicit_done:true});", ""),
    ] {
        let run = fixture(TRACKS, &script, HARNESS);
        assert!(matches!(run.outcome, Outcome::Matched), "{:?}", run.outcome);
        let r = run.reading;
        assert_eq!(
            (r.calls, r.harness_tests, r.elements, r.expectations),
            (4, 8, 6, 12)
        );
    }
    for (before, after, got) in [
        ("width:\"30\"", "width:\"31\"", "30"),
        ("height:\"20\"", "height:\"21\"", "20"),
        ("height:\"30\"", "height:\"31\"", "30"),
        ("width:\"20\"", "width:\"21\"", "20"),
    ] {
        let run = fixture(TRACKS, &MEASURE.replace(before, after), HARNESS);
        assert!(matches!(run.outcome, Outcome::Differs(d) if d.got == got));
    }
    let stale = MEASURE.replace(
        "tracks(\"second\", \"fit-content(30px)\"",
        "tracks(\"first\", \"none\", \"fit-content(30px)\"); tracks(\"second\", \"fit-content(30px)\"",
    );
    let run = fixture(TRACKS, &stale, HARNESS);
    assert!(matches!(run.outcome, Outcome::Differs(d)
        if d.attribute == "data-expected-width" && d.expected == "60" && d.got == "30"));
}

#[test]
fn a_track_series_needs_expectations_on_each_call_and_every_selected_grid() {
    let extra = format!(r#"{TRACKS}<div class="grid"></div>"#);
    refuse(&extra, MEASURE, "unchecked target");
    let first = MEASURE.split("tracks(\"second\"").next().unwrap();
    refuse(
        TRACKS,
        &format!("{first}done(); }}</script>"),
        "unchecked target",
    );
    let no_checks = MEASURE.replace(
        "tracks(\"first\", \"none\", \"fit-content(30px)\");",
        "checkLayout('.grid', false);",
    );
    refuse(TRACKS, &no_checks, "unchecked target");
    let empty = MEASURE.replace(r#"width:"20", height:"60""#, r#"width:"", height:"""#);
    refuse(TRACKS, &empty, "unchecked target");
    let partial = MEASURE
        .replace(
            "function change()",
            r##"function finish(data) {
                var item = document.getElementById(data.id);
                item.setAttribute("data-expected-width", data.width);
                checkLayout("#second", false);
            }
            function change()"##,
        )
        .replace("done();", r#"finish({id:"down", width:"20"}); done();"#);
    refuse(TRACKS, &partial, "unchecked target");
    refuse(
        &TRACKS.replace("id=\"down\"", "id=\"down\" data-expected-wdith=\"30\""),
        MEASURE,
        "expectation data-expected-wdith",
    );
}

#[test]
fn pending_grids_need_stable_positions_under_the_body() {
    for page in [
        TRACKS.replace("position:relative", "position:static"),
        TRACKS.replace("position:relative", "position:relative; margin:1px"),
        TRACKS.replace("position:relative", "position:relative; float:left"),
        TRACKS.replace("<div id=\"second\"", "<section><div id=\"second\"") + "</section>",
    ] {
        refuse(&page, MEASURE, "unchecked target");
    }
}

#[test]
fn later_track_checks_need_room_for_the_progress_line() {
    let height = |h| TRACKS.replace("display:grid;", &format!("display:grid; height:{h}px;"));
    // A 566 px body, two 8 px margins and the 18 px status line fit exactly.
    admit(&height(283), MEASURE);
    refuse(&height(284), MEASURE, "scrollbar geometry");
}

#[test]
fn staged_template_changes_cannot_restyle_the_appended_log() {
    for rule in [
        "#log { display:none }",
        "#log { width:900px }",
        "body { line-height:600px }",
    ] {
        refuse(
            &TRACKS.replace("</style>", &format!("{rule}</style>")),
            MEASURE,
            "unchecked target",
        );
    }
}

#[test]
fn a_named_grid_handler_can_declare_completion_before_its_helpers() {
    let page = r#"<body onload="resizeGrid()">
        <div id="board" style="display:grid"><div data-expected-width="40"></div></div>"#;
    let script = r#"<script>
        setup({explicit_done:true});
        function resize(track) {
            var board = document.getElementById("board");
            board.style.gridTemplateColumns = track;
            checkLayout('#board', false);
        }
        function resizeGrid() { resize("40px"); done(); }
    </script>"#;
    admit(page, script);
    for edit in [
        script.replace("true", "false"),
        script.replace("true", "true,timeout_multiplier:2"),
        script.replace("});\n        function", "})function"),
        script.replace("done();", ""),
        script.replace("setup(", "setup({explicit_done:true});setup("),
    ] {
        refuse(page, &edit, "script");
    }
    let setup = "<script>setup({explicit_done:true});</script>";
    refuse(page, &format!("{setup}{script}"), "script order");
}

#[test]
fn a_named_handler_cannot_hide_an_arbitrary_setup_argument() {
    let page = r#"<body onload="setWidth()">
        <div id="t" data-expected-width="40" data-expected-height="0"></div>"#;
    let script = r#"<script>setup({explicit_done:true});
        function setWidth() { t.style.width = "40px"; checkLayout('#t'); }
    </script>"#;
    admit(page, script);
    refuse(
        page,
        &script.replace("{explicit_done:true}", "t.style.height='90px'"),
        "script",
    );
}

#[test]
fn flexible_rows_follow_changes_in_height_definiteness() {
    let page = r#"<style>
        .grid { display:grid; grid:minmax(4px,1fr) minmax(4px,2fr) / 60px }
        #shrink { height:120px }
        </style>
        <p>Definite height</p>
        <div style="height:20px"><div id="grow" class="grid"><div data-expected-height="36"></div>
            <div data-expected-height="72"></div></div></div>
        <hr style="margin-top:30px">
        <p>Automatic height</p>
        <div style="height:20px"><div id="shrink" class="grid"><div data-expected-height="4"></div>
            <div data-expected-height="8"></div></div></div>"#;
    let script = r#"<script>
        document.body.offsetHeight;
        document.getElementById("grow").style.height = "108px";
        document.getElementById("shrink").style.height = "auto";
        checkLayout(".grid");
    </script>"#;
    let run = fixture(page, script, HARNESS);
    assert!(matches!(run.outcome, Outcome::Matched), "{:?}", run.outcome);
    assert_eq!(
        (run.reading.harness_tests, run.reading.expectations),
        (2, 4)
    );
    let reading = run.html.unwrap();
    assert!(reading.contains("margin-top:30px;") && !reading.contains("</hr>"));
    for (from, to, got) in [("108px", "auto", "4"), ("auto", "120px", "40")] {
        let stale = fixture(page, &script.replace(from, to), HARNESS);
        assert!(matches!(stale.outcome, Outcome::Differs(d) if d.got == got));
    }
}

#[test]
fn horizontal_rules_use_logical_margins_and_accept_author_overrides() {
    let page = r#"<div id="t" style="position:relative;width:200px;border:1px solid">
        <hr data-expected-width="200" data-expected-height="2" data-offset-y="8">
        <hr style="font-size:24px;width:100px" data-expected-width="102"
            data-offset-x="49" data-offset-y="22">
        <hr style="writing-mode:vertical-rl;height:30px" data-expected-width="2"
            data-expected-height="32" data-offset-x="8">
        <hr style="border:none" data-expected-height="0"></div>"#;
    admit(page, CHECK);
    let visible = page.replace("border:none", "border:none;overflow:visible");
    let run = fixture(&visible, CHECK, HARNESS);
    assert!(run.html.unwrap().contains("overflow:visible;"));
    refuse(
        &page.replacen("<hr ", "<hr size=4 ", 1),
        CHECK,
        "attribute hr.size",
    );
}

pub(crate) const AUTO_REPEAT: &str = r#"<style>
    .board { display:grid; min-width:28px; position:relative }
    .wide { width:max-content }
    .narrow { width:min-content }
    </style>
    <div>Track widths after an edit</div><div id="log"></div>
    <div class="board wide" id="sheet">
        <div id="bar" style="grid-column:1/-1"></div>
        <div id="cell" style="position:absolute;grid-column:2/3;width:100%;height:4px"></div>
    </div>"#;

pub(crate) const RESIZE: &str = r#"
    function tracks(id, cols) {
        const target = document.getElementById(id);
        target.style.gridTemplateColumns = cols;
    }
    function size(id, width) {
        const bar = document.getElementById(id);
        bar.style.width = width;
    }
    function measure(rows) {
        var count = rows.length;
        for (i = 0; i < count; ++i) {
            var node = document.getElementById(rows[i].key);
            node.setAttribute('data-expected-width', rows[i].width);
            node.setAttribute('data-offset-x', rows[i].left);
        }
        checkLayout('.board', false);
    }
    function update() {
        tracks('sheet', 'repeat(auto-fill, 16px) minmax(min-content, 32px)');
        size('bar', '96px');
        measure([{key:'bar', width:'96', left:'0'}, {key:'cell', width:'16', left:'16'}]);
        size('bar', '12px');
        measure([{key:'bar', width:'12', left:'0'}, {key:'cell', width:'32', left:'16'}]);
        var board = document.getElementById('sheet');
        board.className = board.className.replace('wide', 'narrow');
        measure([{key:'bar', width:'12', left:'0'}, {key:'cell', width:'12', left:'16'}]);
        done();
    }
    window.addEventListener("load", update, false);
"#;

#[test]
fn remeasure_auto_fill_after_an_item_resize_and_a_change_of_intrinsic_width() {
    let script = format!("<script>{RESIZE}</script>");
    let run = fixture(AUTO_REPEAT, &script, HARNESS);
    assert!(matches!(run.outcome, Outcome::Matched), "{:?}", run.outcome);
    assert_eq!((run.reading.calls, run.reading.harness_tests), (3, 3));
    assert_eq!((run.reading.elements, run.reading.expectations), (6, 12));
    assert!(run.html.unwrap().contains(RESIZE));
    for (from, to, got) in [
        ("'96px'", "'80px'", "80"),
        ("width:'32'", "width:'16'", "32"),
        ("width:'12', left:'16'", "width:'32', left:'16'", "12"),
    ] {
        let wrong = fixture(AUTO_REPEAT, &script.replace(from, to), HARNESS);
        assert!(matches!(wrong.outcome, Outcome::Differs(d) if d.got == got));
    }
}

#[test]
fn the_width_change_must_preserve_every_other_rule_and_target() {
    let script = format!("<script>{RESIZE}</script>");
    for rule in [
        ".narrow #cell { height:8px }",
        ".wide + div { width:10px }",
        ".wide::before { content:'' }",
        ".narrow { width:fit-content!important }",
        ".narrow { padding:5px }",
        ".board { inline-size:40px }",
        ".board[data-expected-width] { width:100px }",
        "div:last-child { width:100px }",
    ] {
        let page = format!("<style>{rule}</style>{AUTO_REPEAT}<div></div>");
        refuse(&page, &script, "script");
    }
    for page in [
        AUTO_REPEAT.replace("board wide", "board wider wide"),
        AUTO_REPEAT.replace("board wide", "board narrow wide"),
        AUTO_REPEAT.replace("board wide", "board wide exact-before-1"),
        AUTO_REPEAT.replace("width:min-content", "width:45px"),
        format!(r#"{AUTO_REPEAT}<div id="sheet"></div>"#),
        format!(r#"{AUTO_REPEAT}<div id="bar"></div>"#),
    ] {
        refuse(&page, &script, "script");
    }
    refuse(
        &AUTO_REPEAT.replace("narrow", "exact-before-1"),
        &script.replace("narrow", "exact-before-1"),
        "script",
    );
    for page in [
        AUTO_REPEAT.replace("position:relative", "position:static"),
        AUTO_REPEAT.replace("position:absolute", "position:fixed"),
        AUTO_REPEAT.replace("<div>Track", "<div data-expected-height='18'>Track"),
        AUTO_REPEAT.replace("id=\"log\">", "id=\"log\">Notice"),
        AUTO_REPEAT.replace(".wide {", "body { width:fit-content } .wide {"),
        AUTO_REPEAT.replace(
            ".wide {",
            ".board::before { content:''; display:block } .wide {",
        ),
    ] {
        refuse(&page, &script, "grid resize context");
    }
}

#[test]
fn load_listeners_keep_the_script_character_restriction() {
    let page = format!("<meta charset=utf-8>{AUTO_REPEAT}");
    let script = |space| {
        let source = RESIZE.replace("var count", &format!("var{space}count"));
        format!("<script>{source}</script>")
    };
    refuse(&page, &script('\u{a0}'), "script characters");
    for line in ['\u{2028}', '\u{2029}'] {
        admit(&page, &script(line));
    }
}

#[test]
fn indexed_grid_checks_keep_the_loop_bounds_and_bindings() {
    let no_log = AUTO_REPEAT.replace("<div id=\"log\"></div>", "");
    for (from, to) in [
        ("var count", "var rows"),
        ("rows.length", "other.length"),
        ("i = 0", "i = 1"),
        ("i < count", "i <= count"),
        ("++i", "i++"),
        ("rows[i].width", "rows[0].width"),
        ("rows[i].key", "rows[j].key"),
        ("var node", "var i"),
        ("rows[i].left", "rows[i].left + 1"),
        ("key:'bar'", "key:'sheet'"),
        ("width:'32'", "height:'32'"),
        ("width:'32'", "width:'32',width:'33'"),
        ("tracks", "i"),
        ("var board", "var size"),
        ("'sheet', 'repeat", "'cell', 'repeat"),
        ("size('bar'", "size('sheet'"),
        ("bar.style.width", "bar.style.gridRow"),
        ("gridTemplateColumns", "gridTemplateAreas"),
        ("'narrow'", "'narrow.other'"),
        ("'.board'", "'.wide'"),
        ("'.board'", "'.board:last-of-type'"),
        ("'.board'", "'.board,#log'"),
        (r#""load""#, r#""error""#),
        ("update, false", "size, false"),
        ("done();", "done(); update();"),
    ] {
        let changed = RESIZE.replace(from, to);
        assert_ne!(changed, RESIZE);
        let run = fixture(&no_log, &format!("<script>{changed}</script>"), HARNESS);
        assert!(
            matches!(&run.outcome, Outcome::Unsupported(r) if r == "script"),
            "{from} to {to}: {:?}",
            run.outcome
        );
    }
    let write = "size('bar', '96px');";
    let copies = |n| {
        format!(
            "<script>{}</script>",
            RESIZE.replace(write, &write.repeat(n))
        )
    };
    // The rest of the handler expands to 18 writes and checks.
    admit(&no_log, &copies(238));
    refuse(&no_log, &copies(239), "script");
}

const EDGES: &str = r#"<div id="t" class="sheet" style="display:grid;width:200px;height:140px;
        grid-template-columns:80px 120px;grid-template-rows:40px 100px">
    <div style="width:0;height:0;padding:25%"
        data-expected-padding-top="20" data-expected-padding-right="20"></div>
    <div style="width:0;height:0;margin:25%"
        data-expected-margin-bottom="30" data-expected-margin-left="30"></div>
    <div style="grid-column:1/3;width:0;height:0;padding:5%;margin:10%"
        data-expected-padding-left="10" data-expected-margin-top="20"></div>
    </div>"#;

#[test]
fn percentage_edges_use_the_inline_size_of_each_grid_area() {
    admit(EDGES, CHECK);
    admit(
        &EDGES
            .replace("margin:25%", "margin:-5%")
            .replace("\"30\"", "\"-6\""),
        CHECK,
    );
    admit(
        r#"<div id="t" style="display:grid;writing-mode:vertical-rl;width:100px;height:100px;
            grid-template-columns:80px;grid-template-rows:40px">
            <div style="writing-mode:horizontal-tb;width:0;height:0;padding-top:10%;margin-right:25%"
                data-expected-padding-top="8" data-expected-margin-right="20"></div></div>"#,
        CHECK,
    );
    for (attr, got) in [("padding-top", "20"), ("margin-bottom", "30")] {
        let wrong = EDGES.replace(&format!("{attr}=\"{got}\""), &format!("{attr}=\"{got}.0\""));
        let run = fixture(&wrong, CHECK, HARNESS);
        assert!(matches!(run.outcome, Outcome::Differs(d) if d.got == got));
    }
}

#[test]
fn percent_edges_need_a_visible_grid_item_and_whole_used_pixels() {
    for (name, value) in [("padding", "25%"), ("margin", "-25%")] {
        let reason = format!("{name} serialization");
        let page = |grid: &str, style: &str| {
            format!(
                r#"<div id="t" style="{grid}">
            <div style="width:0;height:0;{name}:{value};{style}"
                data-expected-{name}-top="10"></div></div>"#
            )
        };
        let grid = "display:grid;grid-template-columns:40px";
        refuse(&page(grid, "display:none"), CHECK, &reason);
        refuse(&page(grid, "position:absolute"), CHECK, &reason);
        refuse(&page("width:40px", ""), CHECK, &reason);
        refuse(
            &page("display:grid;grid-template-columns:41px", ""),
            CHECK,
            &reason,
        );
    }
}

#[test]
fn track_edits_replace_the_percentage_basis_on_both_axes() {
    let initial = EDGES
        .replace("80px 120px", "100px 100px")
        .replace("40px 100px", "70px 70px");
    let page = format!(
        r#"<script>
        function edit() {{
            var grid = document.getElementsByClassName('sheet')[0];
            grid.offsetLeft;
            grid.style.gridTemplateColumns = '80px 120px';
            grid.style.gridTemplateRows = '40px 100px';
            checkLayout('.sheet');
        }}
        </script><body onload="edit()"><p>New track sizes</p>{initial}"#
    );
    let run = fixture(&page, "", HARNESS);
    assert!(matches!(run.outcome, Outcome::Matched), "{:?}", run.outcome);
    assert_eq!((run.reading.elements, run.reading.expectations), (3, 6));
    refuse(
        &page.replace(r#"onload="edit()"#, r#"onload="&nbsp;edit()"#),
        "",
        "script characters",
    );
    let stale = fixture(&page.replace("80px 120px", "100px 100px"), "", HARNESS);
    assert!(matches!(stale.outcome, Outcome::Differs(d) if d.got == "25"));
    for (before, after) in [
        ("[0]", "[1]"),
        ("'sheet'", "'sheet other'"),
        ("'sheet'", "'exact-before-1'"),
        ("'sheet'", "'unknown'"),
        ("'.sheet'", "'.sheet:last-child'"),
        ("grid.offsetLeft;", ""),
        ("gridTemplateRows", "gridAutoRows"),
        ("checkLayout('.sheet');", "checkLayout('.sheet'); edit();"),
    ] {
        refuse(&page.replace(before, after), "", "script");
    }
    for other in [
        page.replace("var grid", "var checkLayout")
            .replace("grid.", "checkLayout."),
        format!(r#"{page}<div class="sheet"></div>"#),
        page.replace(r#"class="sheet""#, r#"class="sheet exact-before-1""#),
        format!("{page}<style>div:last-child {{ width:0 }}</style>"),
        format!("{page}<style>[style] {{ width:0 }}</style>"),
    ] {
        refuse(&other, "", "script");
    }
    for other in [
        page.replace("<p>", "<p data-expected-height='18'>"),
        page.replace("data-expected-padding-top", "data-offset-y"),
        page.replace("display:grid", "display:grid;float:left"),
        page.replace("<p>", "<div style='width:max-content'><p>") + "</div>",
    ] {
        refuse(&other, "", "grid resize context");
    }
}
