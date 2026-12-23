use super::*;
use crate::seeds::HARNESS;

pub(crate) const COPIES: &str = r#"<style>
    .item {width:max-content;height:max-content;border:1px solid}
    .item::before {content:'';display:block;width:110px;height:90px}
    .measure {contain:size}
    .tall {contain-intrinsic-height:27px}
    .wide {contain-intrinsic-inline-size:43px}
    .sized {contain-intrinsic-size:43px 27px}
    .done .item {content-visibility:hidden}
    </style><div id="log"></div><div id="boxes">
    <div></div><button></button><select multiple><option>Example</option></select>
    </div>
    <script>
    addEventListener("load", async function() {
        const host = document.getElementById("boxes");
        const batch = new DocumentFragment();
        for (let box of host.children) {
            box.classList.add("item");
            const x = box.cloneNode(true);
            const y = box.cloneNode(true);
            x.classList.add("wide");
            y.classList.add("tall");
            box.classList.add("measure");
            const w = box.clientWidth;
            const h = box.clientHeight;
            box.classList.add("sized");
            const sw = box.clientWidth;
            const sh = box.clientHeight;
            x.dataset.expectedClientWidth = sw;
            x.dataset.expectedClientHeight = h;
            y.dataset.expectedClientWidth = w;
            y.dataset.expectedClientHeight = sh;
            batch.append(y, x);
        }
        host.textContent = "";
        host.appendChild(batch);
        host.classList.add("done");
        await new Promise(requestAnimationFrame);
        checkLayout(".item");
    });
    </script>"#;

#[test]
fn copied_client_sizes_come_from_each_templates_two_layouts() {
    let run = fixture(COPIES, "", HARNESS);
    assert!(matches!(run.outcome, Outcome::Matched), "{:?}", run.outcome);
    let reading = run.reading;
    assert_eq!(
        (
            reading.calls,
            reading.harness_tests,
            reading.elements,
            reading.expectations
        ),
        (1, 6, 6, 12)
    );
    let html = run.html.unwrap();
    assert_eq!(html.matches("<option>").count(), 1);
    assert!(html.contains(COPIES.split_once("<script>").unwrap().1.trim_end()));
    assert!(!html.contains("data-expected-client"));
    for (edit, attr, expected, got) in [
        (
            COPIES.replace("size:43px 27px", "size:42px 27px"),
            "width",
            "42",
            "43",
        ),
        (
            COPIES.replace("height:27px", "height:29px"),
            "height",
            "27",
            "29",
        ),
        (
            COPIES.replace("Width = w;", "Width = sw;"),
            "width",
            "43",
            "0",
        ),
        (
            COPIES.replace("Height = h;", "Height = sh;"),
            "height",
            "27",
            "0",
        ),
    ] {
        let changed = fixture(&edit, "", HARNESS);
        assert!(
            matches!(&changed.outcome, Outcome::Differs(d)
            if d.attribute == format!("data-expected-client-{attr}")
                && d.expected == expected && d.got == got),
            "{:?}",
            changed.outcome
        );
    }
}

#[test]
fn the_template_loop_requires_independent_boxes_and_complete_writes() {
    for edit in [
        COPIES.replace("async function", "async\nfunction"),
        COPIES.replace("batch", "Promise"),
        COPIES.replace("batch", "DocumentFragment"),
        COPIES.replace("host", "requestAnimationFrame"),
        COPIES.replace("const sw", "const w"),
        COPIES.replace("const x", "const box"),
        COPIES.replace("cloneNode(true)", "cloneNode(false)"),
        COPIES.replace("sw = box.clientWidth", "sw = x.clientWidth"),
        COPIES.replace("Width = sw;", "Width = sh;"),
        COPIES.replace(
            "x.dataset.expectedClientHeight",
            "x.dataset.expectedClientWidth",
        ),
        COPIES.replace("append(y, x)", "append(y, y)"),
        COPIES.replace("append(y, x)", "append(y)"),
        COPIES.replace("host.textContent", "host.clientWidth; host.textContent"),
        COPIES.replace("await new Promise(requestAnimationFrame);", ""),
        COPIES.replace("checkLayout(\".item\")", "checkLayout(\".tall\")"),
        COPIES.replace("id=\"log\"", "id=\"boxes\""),
        COPIES.replace("<div></div>", "<div id=log></div>"),
        COPIES.replace("<div></div>", "<div class=measure></div>"),
        COPIES.replace("<div></div>", "<div><div></div></div>"),
        COPIES.replace("<div></div>", "<div data-expected-client-width=0></div>"),
        COPIES.replace("<option>", "<option class=item>"),
        COPIES.replace("<style>", "<style>.measure + .item {padding:1px}"),
        COPIES.replace("<style>", "<style>[class] {padding:1px}"),
        COPIES.replace("</style>", ".sized::before {width:120px}</style>"),
        COPIES.replace(".sized {", ".sized {padding:7px;"),
        COPIES.replace("contain:size", "contain:none"),
        COPIES.replace("content-visibility:hidden", "contain:none"),
    ] {
        let outcome = fixture(&edit, "", HARNESS).outcome;
        assert!(
            matches!(outcome, Outcome::Unsupported(_)),
            "{outcome:?} for {edit}"
        );
    }
}

#[test]
fn template_reads_and_expanded_nodes_have_separate_limits() {
    let group = "<div></div><button></button><select multiple><option>Example</option></select>";
    let many = |count| {
        COPIES
            .replace(group, &"<div></div>".repeat(count))
            .replace("27px", "1px")
    };
    // Four reads, five class changes, four expectation writes and one
    // append per template. With eight fixed actions, 17 fit and 18 do not.
    admit(&many(17), "");
    refuse(&many(18), "", "script");
    let comments = |n| COPIES.replace(group, &format!("<div>{}</div>", "<!--x-->".repeat(n)));
    admit(&comments(127), "");
    refuse(&comments(128), "", "script");
}
