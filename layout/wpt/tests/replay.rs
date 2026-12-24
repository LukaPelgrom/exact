//! The browser replay: every admitted document and the converter's reading of
//! it, run in the pinned headless browser from the verified bytes alone.

use crate::{input, input::Files, reading};
use std::{
    ffi::OsStr,
    fs,
    io::Write,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

/// The headless browser named by `EXACT_WPT_BROWSER`, resolved once against
/// the workspace root, where the hourly prerequisite also tests it.
pub fn browser() -> Option<PathBuf> {
    let browser = std::env::var_os("EXACT_WPT_BROWSER")?;
    Some(resolve(&browser).unwrap_or_else(|reason| panic!("{reason}")))
}

fn resolve(browser: &OsStr) -> Result<PathBuf, String> {
    let path = input::checkout_path(Path::new(browser));
    let executable = fs::metadata(&path)
        .is_ok_and(|metadata| metadata.is_file() && metadata.permissions().mode() & 0o111 != 0);
    if executable {
        Ok(path)
    } else {
        Err(format!(
            "EXACT_WPT_BROWSER resolves to {}, which is not an executable file",
            path.display()
        ))
    }
}

pub struct Page<'a> {
    pub path: &'a str,
    pub html: &'a str,
    pub check_ahem_at_load: bool,
}

/// Replays each page and the converter's reading of it, serving the browser
/// nothing but `files` and the readings. Returns the replay's record.
pub fn replay(browser: &Path, files: &Files, pages: &[Page<'_>]) -> String {
    let mut stdin = Vec::new();
    let mut frame = |path: &str, bytes: &[u8]| {
        stdin.extend_from_slice(path.as_bytes());
        stdin.push(0);
        stdin.extend_from_slice(&(bytes.len() as u64).to_be_bytes());
        stdin.extend_from_slice(bytes);
    };
    for (path, bytes) in files {
        frame(path, bytes);
    }
    for page in pages {
        let served = reading::path(page.path);
        assert!(!files.contains_key(&served), "{served} is in the checkout");
        frame(&served, page.html.as_bytes());
    }
    let mut child = Command::new("bun")
        .arg("tests/browser.mjs")
        .arg(browser)
        .args(pages.iter().flat_map(|page| {
            [
                page.path,
                if page.check_ahem_at_load {
                    "check-ahem"
                } else {
                    "standard"
                },
            ]
        }))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start the browser replay with Bun");
    let mut pipe = child.stdin.take().unwrap();
    let writer = std::thread::spawn(move || pipe.write_all(&stdin));
    let output = child.wait_with_output().expect("browser replay output");
    writer
        .join()
        .unwrap()
        .expect("send the verified files to the replay");
    eprint!("{}", String::from_utf8_lossy(&output.stderr));
    assert!(output.status.success(), "browser replay failed");
    String::from_utf8(output.stdout).expect("UTF-8 replay record")
}

#[test]
fn seeded_browser_resolves_against_the_workspace_and_must_be_a_file() {
    let workspace = input::checkout_path(Path::new(""));
    let reason = resolve(OsStr::new("layout")).unwrap_err();
    assert!(reason.contains("not an executable file"), "{reason}");
    assert!(resolve(OsStr::new("layout/wpt/README.md")).is_err());
    let shell = workspace.join("scripts/gate");
    assert_eq!(resolve(OsStr::new("./scripts/gate")), Ok(shell));
}

#[cfg(test)]
mod seeds {
    use super::*;
    use crate::{evaluate, Font};

    const HARNESS: &str = concat!(
        r#"<script src="/resources/testharness.js"></script>"#,
        r#"<script src="/resources/testharnessreport.js"></script>"#,
        r#"<script src="/resources/check-layout-th.js"></script>"#,
    );
    const WIDE: &str = "css/css-flexbox/support/40x20-green.png";
    const SQUARE: &str = "css/support/60x60-green.png";
    const AHEM: &str = r#"<link rel="stylesheet" href="/fonts/ahem.css">"#;
    const READY: &str = "document.fonts.ready.then(()=>checkLayout('#t'))";

    struct Seed {
        name: &'static str,
        /// The document the browser grades.
        original: String,
        /// A document the converter reads as it read the original before the
        /// repair this seed stands for, so the seed outlives the repair.
        believed: String,
        /// A declaration the converter once emitted and now refuses: written
        /// into the believed reading, replacing exactly one occurrence.
        edit: Option<(&'static str, &'static str)>,
        status: &'static str,
    }

    fn page(root: &str, head: &str, body: &str, check: &str) -> String {
        format!("<!DOCTYPE html><html{root}>{HARNESS}{head}<body>{body}<script>{check}</script></body></html>")
    }

    fn seeds() -> Vec<Seed> {
        let simple = |head: &str, body: &str| page("", head, body, "checkLayout('#t')");
        let same = |name, original: String, status| Seed {
            name,
            believed: original.clone(),
            original,
            edit: None,
            status,
        };
        let percentage = format!(
            "<!doctype html>{HARNESS}{}",
            crate::findings::image_load::PERCENTAGE.replace("images/wide.png", WIDE)
        );
        let row = format!(
            "<!doctype html>{HARNESS}{}",
            crate::findings::image_load::growing_row()
                .replace("images/wide.png", &format!("/{WIDE}"))
                .replace("width=\"60\"", "width=\"40\"")
                .replace("height=\"30\"", "height=\"20\"")
        );
        let fieldset = simple("", &crate::findings::FLEX_FIELDSET.replace("column", "row"));
        let control = simple(
            "",
            r#"<div id="t" style="width:20px;height:10px" data-expected-width="20"></div>"#,
        );
        let legacy = simple(
            "",
            r#"<div style="position:relative;width:120px;text-align:-webkit-center">
            <div id="t" style="width:40px;text-align:left" data-offset-x="40">Label</div>
            </div>"#,
        );
        let subgrid = format!(
            r#"<!doctype html>{HARNESS}{AHEM}
            <body style="font:20px/1 Ahem" onload="checkLayout('#t')">
            <div id="t" style="display:inline-grid;grid-template-columns:auto auto">
                <div style="display:grid;grid-template-columns:subgrid;grid-column:1 / -1;align-items:baseline">
                    <div style="display:grid;grid-template-columns:subgrid" data-expected-height="20">XX</div>
                    <div style="display:grid;grid-template-columns:subgrid;font-size:30px" data-offset-x="48">Y</div>
                </div>
            </div>"#
        );
        let area = simple("", crate::findings::grid_position::AREA);
        let aligned = page("", AHEM, crate::findings::grid_position::ALIGNED, READY);
        let clamped = page(
            "",
            AHEM,
            &format!("<p>Label</p>{}", crate::findings::grid_position::LINES),
            READY,
        );
        let lines = simple("", crate::findings::first_line::GRID);
        let resized = format!(
            "<!doctype html>{HARNESS}{}{}",
            crate::findings::overflow::RESIZED,
            crate::findings::overflow::GROW
        );
        let measured = format!(
            "<!doctype html>{HARNESS}{}",
            crate::findings::overflow::MEASURED
        );
        let shifted_grid = simple("", crate::findings::overflow::SPANNING);
        let vertical = simple(
            "",
            r#"<div id="t" style="display:inline-flex" data-expected-width="22">
                <span style="writing-mode:vertical-rl;line-height:22px">Some text</span>
            </div>"#,
        );
        let relative = format!(
            "<!doctype html>{HARNESS}{AHEM}{}",
            crate::findings::flex_lines::RELATIVE_INLINE
        );
        let flex_after_break = simple(
            "",
            r#"First<br>Second<box-row id="t" style="display:flex;width:240px">
                <box-item style="position:relative;padding-left:25%">
                    <div style="width:40px;height:10px" data-offset-x="60"></div>
                </box-item>
            </box-row>"#,
        );
        let quirks = |body| simple("", body).replacen("<!DOCTYPE html>", "", 1);
        let ratio = quirks(crate::findings::flex_percentages::RATIO);
        let limits = quirks(crate::findings::flex_percentages::LIMITS);
        let wrappers = quirks(crate::findings::flex_percentages::WRAPPERS);
        let scripted = |body: &str| format!("<!doctype html>{HARNESS}{body}");
        let absolute = scripted(crate::findings::flex_relayout::ABSOLUTE);
        let field = scripted(crate::findings::flex_text_fields::CHANGE);
        let auto_height = scripted(crate::findings::flex_relayout::AUTO);
        let resized_column = scripted(crate::findings::flex_relayout::RESIZED_COLUMN);
        let columns = page(
            "",
            "",
            r#"<div id="log"></div>"#,
            &crate::findings::flex_lines::COLUMNS.replace(r#", "column-reverse""#, ""),
        );
        let minimums = scripted(crate::findings::flex_basis::MINIMUMS);
        let balanced = simple("", crate::findings::flex_balance::BALANCED);
        let reversed_scroll = simple("", crate::findings::flex_balance::REVERSED_SCROLL);
        let unsafe_center = simple("", crate::findings::flex_balance::UNSAFE_CENTER);
        let siblings = page(
            "",
            "",
            &crate::findings::flex_balance::BALANCED_ITEMS
                .replace("width:150px", "width:150px;height:11px"),
            "checkLayout('#t > div')",
        );
        let groups = scripted(&format!(
            "{}{}",
            crate::findings::block_in_inline::TEMPLATE,
            crate::findings::block_in_inline::COPY,
        ));
        let lost_edge = |name, class: &str| Seed {
            believed: groups.replace(
                "</style>",
                &format!(".{class} span {{ border-left-width:3px !important }}</style>"),
            ),
            ..same(name, groups.clone(), "reading-differs")
        };
        let clones = page(
            "",
            "",
            &crate::findings::flex_basis::CASES.replace(".unit {", ".unit { width:17px;"),
            &crate::findings::flex_basis::CLONES
                .replace(r#", "tall""#, "")
                .replace("false, ", "")
                .replace(r#""auto", "#, ""),
        );
        let empty_grid = scripted(crate::findings::grid_position::EMPTY);
        let lists = scripted(crate::findings::containment::LISTS);
        let copies = scripted(crate::findings::containment_copies::COPIES);
        let graphic = simple(
            "",
            r#"<div style="width:240px"><svg id="t" viewBox="0 0 6 1"
                data-expected-bounding-client-rect-height="40"><rect width="5" height="1"/></svg></div>"#,
        );
        let scroll_item = |overflow| {
            simple(
                "",
                &format!(
                    r#"<p>Flex item</p><div style="display:flex;width:40px">
                    <div id="t" style="overflow:{overflow}" data-expected-width="80">
                    <div style="width:80px;height:20px"></div></div></div>"#
                ),
            )
        };
        let auto_repeat = page(
            "",
            "",
            crate::findings::track_resizing::AUTO_REPEAT,
            crate::findings::track_resizing::RESIZE,
        );
        let static_position = page(
            "",
            AHEM,
            r#"<div style="position:relative;width:100px;font:10px/1 Ahem">12345<span id="t" style="position:absolute" data-offset-y="0">span</span>54321</div>"#,
            READY,
        );
        let gutter = page(
            r#" style="overflow-y:scroll;scrollbar-gutter:stable both-edges""#,
            "<style>body{margin:0}</style>",
            r#"<div id="t" style="width:calc(100vw - 6px)"></div>
               <div id="probe" style="overflow:scroll;width:200.5px;margin-left:0.5px;border-right:3px solid">
                 <div style="min-height:100px">Scrolling text</div></div>"#,
            "const gap = probe.offsetWidth - probe.clientWidth;
             let box = document.getElementById('t');
             box.setAttribute('data-expected-width', window.innerWidth - 2 * gap);
             checkLayout('#t');",
        );
        let viewport_query = simple(
            "<style>html{overflow-y:scroll}
             @media (width = 100vw) { #t { width:40px } }
             @media (height = 100vh) { #t { height:30px } }
             @media (width = 100vh) { #t { height:10px } }</style>",
            r#"<div id="t" data-expected-width="40" data-expected-height="30"></div>"#,
        );
        let empty_inline = |family: &str| {
            page(
                "",
                AHEM,
                &format!(
                    r#"<pre id="t" style="font:10px/1 Ahem" data-expected-width="784">X<span style="font:100px {family}"></span></pre>"#
                ),
                READY,
            )
        };
        let grid = |tracks: &str| {
            simple(
                "",
                &format!(
                    r#"<div style="display:grid;width:100px;grid-template-columns:{tracks}"><div id="t" data-expected-width="100"></div></div>"#
                ),
            )
        };
        // Both select two elements; the record tells one call from two.
        let pair = r#"<div class="t" style="height:10px" data-expected-height="10"></div><div class="t" id="u" data-expected-height="0"></div>"#;
        vec![
            same("control", control.clone(), "pass"),
            same(
                "late-body",
                format!("<!doctype html>{HARNESS}{}", crate::findings::LATE_BODY),
                "pass",
            ),
            same("loaded-ratio", percentage.clone(), "pass"),
            Seed {
                edit: Some((WIDE, SQUARE)),
                ..same("changed-natural-ratio", percentage, "reading-differs")
            },
            same("loaded-flex-item", row.clone(), "pass"),
            Seed {
                edit: Some(("&nbsp;", " ")),
                ..same("missing-anonymous-item", row, "reading-differs")
            },
            same("fieldset-row", fieldset.clone(), "pass"),
            Seed {
                edit: Some(("justify-content:center;", "justify-content:flex-start;")),
                ..same("lost-fieldset-alignment", fieldset, "reading-differs")
            },
            same("flex-minimums", minimums.clone(), "pass"),
            Seed {
                edit: Some(("width:32px;", "width:40px;")),
                ..same("changed-flex-offer", minimums, "reading-differs")
            },
            same("balanced-flex-lines", balanced.clone(), "pass"),
            Seed {
                edit: Some(("flex-wrap:balance;", "flex-wrap:wrap;")),
                ..same("greedy-flex-lines", balanced, "reading-differs")
            },
            same("reversed-flex-scroll", reversed_scroll.clone(), "pass"),
            Seed {
                edit: Some(("flex-wrap:wrap-reverse balance;", "flex-wrap:balance;")),
                ..same("lost-scroll-direction", reversed_scroll, "reading-differs")
            },
            same("unsafe-flex-center", unsafe_center.clone(), "pass"),
            Seed {
                edit: Some(("align-self:unsafe center;", "align-self:center;")),
                ..same("lost-flex-overflow", unsafe_center, "reading-differs")
            },
            same("flex-siblings", siblings.clone(), "pass"),
            Seed {
                edit: Some(("height:11px;", "height:12px;")),
                ..same("unmeasured-flex-item", siblings, "reading-differs")
            },
            same("split-inline-copy", groups.clone(), "pass"),
            lost_edge("original-inline-edge", "frame"),
            lost_edge("copied-inline-edge", "line"),
            Seed {
                edit: Some((
                    "body>:nth-child(3)>:nth-child(2)>:nth-child(1)>:nth-child(1){all:revert!important;",
                    "body>:nth-child(3)>:nth-child(2)>:nth-child(1)>:nth-child(1){all:revert!important;max-height:35px!important;",
                )),
                ..same("clamped-copy", groups, "reading-differs")
            },
            same("content-basis-clones", clones.clone(), "pass"),
            Seed {
                edit: Some(("flex-basis:content!important;", "flex-basis:auto!important;")),
                ..same("lost-content-basis", clones, "reading-differs")
            },
            same("constructed-columns", columns.clone(), "pass"),
            Seed {
                edit: Some((
                    "</head>",
                    r#"<script>window.addEventListener("load", () => {
                        const output = document.createElement("style");
                        output.textContent = "html{}\n";
                        document.head.appendChild(output);
                    });</script></head>"#,
                )),
                ..same("harness-output-styles", columns.clone(), "pass")
            },
            Seed {
                edit: Some((
                    "min-height:min-content!important;",
                    "min-height:min-content!important;width:bogus!important;",
                )),
                ..same("dropped-column-width", columns.clone(), "reading-differs")
            },
            Seed {
                edit: Some(("<style>body>", "<style>body>:nth-child(X){}body>")),
                ..same("dropped-column-rule", columns.clone(), "reading-differs")
            },
            Seed {
                name: "constructed-column-minimum",
                original: columns.clone(),
                believed: columns,
                edit: Some(("min-height:min-content!important;", "min-height:0px!important;")),
                status: "reading-differs",
            },
            same("flex-padding-before-load", scripted(crate::findings::flex_relayout::PADDING), "pass"),
            same("input-value", field.clone(), "pass"),
            Seed {
                edit: Some((".value = 'word'", ".value = ''")),
                ..same("lost-input-value", field, "reading-differs")
            },
            same("remove-flex-items", scripted(crate::findings::flex_relayout::REMOVE), "pass"),
            same("absolute-border", absolute.clone(), "pass"),
            Seed {
                edit: Some((r#"borderWidth = "7px""#, r#"borderWidth = "6px""#)),
                ..same("stale-absolute-border", absolute, "reading-differs")
            },
            same("flex-auto-height", auto_height.clone(), "pass"),
            Seed {
                edit: Some(("body.fit>.frame{height:auto!important}", "")),
                ..same("stale-flex-height", auto_height, "reading-differs")
            },
            same("resized-column", resized_column.clone(), "pass"),
            same("unclipped-column", scripted(&crate::findings::flex_relayout::unclipped_column()), "pass"),
            Seed {
                edit: Some(("'70px'", "'24px'")),
                ..same("stale-column-height", resized_column.clone(), "reading-differs")
            },
            Seed {
                edit: Some((r#"Two</li><li style="display:list-item;"#, r#"Two</li><li style="display:block;"#)),
                ..same("lost-list-marker", resized_column.clone(), "reading-differs")
            },
            Seed {
                edit: Some(("padding-left:40px;", "padding-left:0px;")),
                ..same("lost-list-indent", resized_column, "reading-differs")
            },
            same("subgrid-at-load", subgrid, "pass"),
            same("absolute-grid-area", area.clone(), "pass"),
            Seed {
                edit: Some(("grid-column-end:1;", "grid-column-end:auto;")),
                ..same("lost-grid-end", area, "reading-differs")
            },
            same("legacy-text-align", legacy.clone(), "pass"),
            Seed {
                edit: Some(("text-align:-webkit-center;", "text-align:center;")),
                ..same("lost-block-alignment", legacy, "reading-differs")
            },
            same("absolute-grid-alignment", aligned.clone(), "pass"),
            Seed {
                edit: Some(("justify-self:center;", "justify-self:end;")),
                ..same("wrong-grid-alignment", aligned, "reading-differs")
            },
            same("absolute-grid-height", clamped.clone(), "pass"),
            Seed {
                edit: Some(("max-height:52px;", "max-height:none;")),
                ..same("lost-grid-maximum", clamped, "reading-differs")
            },
            same("temporary-grid-item", empty_grid.clone(), "pass"),
            Seed {
                edit: Some(("host.removeChild(item);", "")),
                ..same("retained-grid-item", empty_grid, "reading-differs")
            },
            same("skipped-contents", simple("", crate::findings::containment::HIDDEN), "pass"),
            Seed {
                edit: Some(("content-visibility:hidden;", "contain:size;")),
                ..same(
                    "laid-out-contents",
                    simple("", r#"<style>#t::before{content:'';display:block;width:73px;height:40px}</style>
                        <div id="t" style="content-visibility:hidden;width:max-content;height:max-content;
                            contain-intrinsic-size:15px" data-expected-client-width="15"></div>"#),
                    "reading-differs",
                )
            },
            same("measured-copies", copies.clone(), "pass"),
            Seed {
                believed: copies.replace("size:43px 27px", "size:41px 27px"),
                ..same("changed-template-width", copies, "reading-differs")
            },
            same("select-rows", lists.clone(), "pass"),
            Seed {
                edit: Some(("= across;", "= across + 1;")),
                ..same("changed-select-width", lists.clone(), "reading-differs")
            },
            Seed {
                edit: Some(("test.size || 4", "test.size || 2")),
                ..same("stale-select-rows", lists, "reading-differs")
            },
            same("empty-columns", simple("", crate::findings::containment::COLUMNS), "pass"),
            Seed {
                edit: Some(("column-count:3;", "column-count:2;")),
                ..same(
                    "missing-empty-column",
                    simple("", crate::findings::containment::COLUMNS),
                    "reading-differs",
                )
            },
            same("contained-scroll", simple("", crate::findings::containment::SCROLL), "pass"),
            same("resized-scrollport", resized.clone(), "pass"),
            Seed {
                edit: Some(("height=\"900px\"", "height=\"9px\"")),
                ..same("stale-hidden-content", resized, "reading-differs")
            },
            same("measured-flex-sizes", measured.clone(), "pass"),
            Seed {
                edit: Some(("base + dx", "base - dx")),
                ..same("stale-flex-expectation", measured, "reading-differs")
            },
            same("flex-scrollport", simple("", crate::findings::overflow::FLEX_ITEM), "pass"),
            same("intrinsic-scrollport", simple("", crate::findings::overflow::COLUMNS), "pass"),
            same("grid-scroll-height", shifted_grid.clone(), "pass"),
            Seed {
                edit: Some(("top:100%;", "top:50%;")),
                ..same("stale-grid-overflow", shifted_grid, "reading-differs")
            },
            Seed {
                edit: Some(("width:83px;", "width:38px;")),
                ..same(
                    "stale-contained-overflow",
                    simple("", crate::findings::containment::SCROLL),
                    "reading-differs",
                )
            },
            same("contained-size", simple("", crate::findings::containment::BOX), "pass"),
            Seed {
                edit: Some(("contain-intrinsic-width:37px;", "contain-intrinsic-width:none;")),
                ..same(
                    "missing-inner-width",
                    simple("", crate::findings::containment::BOX),
                    "reading-differs",
                )
            },
            same("quirks-flex", ratio.clone(), "pass"),
            Seed {
                edit: Some(("<p style=\"", "<p style=\"margin-top:16px;")),
                ..same("quirks-author-margin", ratio, "reading-differs")
            },
            same("quirks-limits", limits.clone(), "pass"),
            Seed {
                edit: Some(("<html ", "<!doctype html><html ")),
                ..same("lost-quirks-limits", limits, "reading-differs")
            },
            same("quirks-wrappers", wrappers.clone(), "pass"),
            Seed {
                edit: Some(("<html ", "<!doctype html><html ")),
                ..same("lost-quirks-mode", wrappers, "reading-differs")
            },
            same("first-line-grid", lines.clone(), "pass"),
            same("relative-inline-at-load", relative.clone(), "pass"),
            Seed {
                // Removing one line preserves the top of the first fragment.
                edit: Some(("XXX XXX XXX", "XXX XXX")),
                ..same("missing-inline-line", relative, "reading-differs")
            },
            same("vertical-flex-line", vertical.clone(), "pass"),
            Seed {
                // The width still passes, but the browser must catch the shorter line.
                edit: Some(("Some text", "X")),
                ..same("shortened-vertical-line", vertical, "reading-differs")
            },
            Seed {
                edit: Some(("::first-line{line-height:8px}", "::first-line{line-height:35px}")),
                ..same("taller-first-line", lines.clone(), "reading-differs")
            },
            Seed {
                edit: Some(("::first-letter{line-height:56px}", "::first-letter{line-height:32px}")),
                ..same("shorter-first-letter", lines, "reading-differs")
            },
            Seed {
                edit: Some(("height = '60px'", "height = '90px'")),
                ..same(
                    "stale-replaced-height",
                    page(
                        "",
                        "",
                        r#"<p>Picture</p><div id="t" style="height:90px">
                            <div style="float:left;height:100%" data-expected-width="90">
                                <canvas width="30" height="20" style="display:block;height:100%"></canvas>
                            </div></div>"#,
                        "test(() => { document.body.offsetHeight; document.getElementById('t').style.height = '60px'; checkLayout('#t'); }, 'Resize');",
                    ),
                    "reading-differs",
                )
            },
            Seed {
                edit: Some(("margin-left:auto;", "margin-left:0px;")),
                ..same(
                    "margin-beside-float",
                    simple(
                        "",
                        r#"<div style="display:flow-root;width:90px">
                            <div style="float:left;width:20px;height:30px"></div>
                            <div id="t" style="display:flow-root;width:70px;height:10px;margin-left:auto"
                                data-expected-margin-left="20"></div></div>"#,
                    ),
                    "reading-differs",
                )
            },
            Seed {
                edit: Some(("justify-self:stretch;", "justify-self:normal;")),
                ..same(
                    "positioned-table-fit",
                    simple(
                        r#"<style>.box::before {content:'';display:block;width:10px;height:20px}</style>"#,
                        r#"<div style="width:40px;height:40px;position:relative"><div id="t" class="box" style="display:table;position:absolute;inset:5px;justify-self:stretch" data-expected-width="30" data-expected-height="20"></div></div>"#,
                    ),
                    "reading-differs",
                )
            },
            same("centered-caption-block", simple("", crate::findings::STRETCHED_CAPTION), "pass"),
            Seed {
                edit: Some(("justify-items:center;", "justify-items:start;")),
                ..same(
                    "shifted-caption-block",
                    simple("", crate::findings::STRETCHED_CAPTION),
                    "reading-differs",
                )
            },
            Seed {
                edit: Some(("caption-side:bottom;", "caption-side:top;")),
                ..same(
                    "caption-before-first-baseline",
                    simple("", crate::findings::TABLE_CAPTION),
                    "reading-differs",
                )
            },
            Seed {
                edit: Some(("border-spacing:2px 2px;", "border-spacing:0;")),
                ..same(
                    "missing-outer-cell-spacing",
                    simple(
                        "",
                        r#"<table id="t" data-expected-width="6"><tr><td data-offset-x="2"></td></tr></table>"#,
                    ),
                    "reading-differs",
                )
            },
            Seed {
                edit: Some(("display:table;", "display:block;")),
                ..same(
                    "table-fills-parent",
                    simple(
                        "",
                        r#"<div style="width:120px"><div id="t" style="display:table" data-expected-width="51"><div style="width:51px"></div></div></div>"#,
                    ),
                    "reading-differs",
                )
            },
            same(
                "vertical-line-overflow",
                simple(
                    "",
                    &format!(
                        r#"<div id="t" style="position:relative;display:flex;flex-direction:column;align-items:baseline;width:200px">
                        <div style="writing-mode:vertical-lr;font:10px/10px monospace" data-offset-x="0">{}</div></div>"#,
                        "W".repeat(200)
                    ),
                ),
                "fails",
            ),
            same(
                "preformatted-viewport-overflow",
                simple(
                    "<style>body{overflow:scroll}</style>",
                    &format!(
                        r#"<pre>{}</pre><div id="t" style="position:relative"><div data-offset-y="0"></div></div>"#,
                        "W".repeat(200)
                    ),
                ),
                "fails",
            ),
            same(
                "preceding-block-overflow",
                simple(
                    "",
                    &format!(
                        r#"<p>{}</p><div id="t" data-expected-width="784"></div>"#,
                        "W".repeat(200)
                    ),
                ),
                "fails",
            ),
            Seed {
                name: "single-axis-minimum",
                original: scroll_item("clip hidden"),
                believed: scroll_item("hidden"),
                edit: None,
                status: "reading-differs",
            },
            same(
                "overlay-scrollbars",
                page(
                    r#" style="overflow:auto;scrollbar-gutter:stable both-edges""#,
                    "<style>body{margin:0}</style>",
                    r#"<div id="t" style="overflow:scroll;width:100vw;height:50px"
                       data-expected-client-width="800" data-expected-client-height="50"></div>"#,
                    "checkLayout('#t')",
                ),
                "pass",
            ),
            same(
                "forced-viewport-scrollbars",
                page(
                    r#" style="overflow:scroll;scrollbar-gutter:stable both-edges""#,
                    "<style>body{margin:0}</style>",
                    r#"<div id="t" style="width:100vw;height:100vh"
                        data-expected-width="800" data-expected-height="600"></div>"#,
                    "checkLayout('#t')",
                ),
                "pass",
            ),
            same(
                "thin-overlay-scrollbars",
                simple(
                    "<style>html{scrollbar-width:thin}body{margin:0;overflow:scroll}</style>",
                    r#"<div id="t" style="overflow:scroll;scrollbar-width:thin;width:100vw;height:50px"
                        data-expected-client-width="800" data-expected-client-height="50">
                        <div style="width:900px;height:80px"></div></div>"#,
                ),
                "pass",
            ),
            Seed {
                name: "viewport-query-misses",
                original: viewport_query.clone(),
                believed: viewport_query.replace("100vw", "99vw"),
                edit: None,
                status: "reading-differs",
            },
            same("viewport-query", viewport_query, "pass"),
            Seed {
                name: "window-property-before-element",
                original: gutter.replace("probe", "screen"),
                believed: gutter.clone(),
                edit: None,
                status: "fails",
            },
            Seed {
                name: "both-edge-deduction",
                original: gutter.clone(),
                believed: gutter,
                edit: Some(("2 * gap", "gap")),
                status: "reading-differs",
            },
            Seed {
                name: "viewport-expectation",
                original: page(
                    "",
                    "<style>body{margin:0}</style>",
                    r#"<div id="t" style="width:100vw"></div>"#,
                    "t.setAttribute('data-expected-width', window.innerWidth); checkLayout('#t')",
                ),
                believed: simple(
                    "<style>body{margin:0}</style>",
                    r#"<div id="t" style="width:100vw" data-expected-width="799"></div>"#,
                ),
                edit: None,
                status: "reading-differs",
            },
            same("resize-grid", auto_repeat.clone(), "pass"),
            Seed {
                edit: Some(("#sheet.narrow{width:min-content!important}", "")),
                ..same("frozen-grid-width", auto_repeat, "reading-differs")
            },
            same("one-call", page("", "", pair, "checkLayout('.t')"), "pass"),
            same(
                "inline-image-baselines",
                page("", AHEM, crate::findings::INLINE_IMAGES, READY),
                "pass",
            ),
            same(
                "vertical-scrollport",
                simple("", crate::findings::VERTICAL_SCROLLPORT),
                "pass",
            ),
            same(
                "sticky-scrollport",
                page(
                    "",
                    "",
                    crate::findings::STICKY_GRID,
                    crate::findings::CHANGE_SCROLLPORT,
                ),
                "pass",
            ),
            same(
                "sticky-grid-line",
                page(
                    "",
                    "",
                    crate::findings::STICKY_ROWS,
                    crate::findings::MOVE_STICKY_LINE,
                ),
                "pass",
            ),
            Seed {
                name: "svg-shape-width",
                original: graphic.clone(),
                believed: graphic,
                edit: Some((r#"width="5""#, r#"width="3""#)),
                status: "reading-differs",
            },
            same(
                "stretched-column-text-overflow",
                simple(
                    "",
                    &format!(
                        r#"<div style="display:flex;flex-direction:column;width:200px">
                            <div id="t" style="max-width:60%" data-expected-width="120">{}</div>
                        </div>"#,
                        "W".repeat(200)
                    ),
                ),
                "fails",
            ),
            Seed {
                edit: Some(("max-height:stretch;", "max-height:none;")),
                ..same(
                    "row-text-stretch-limit",
                    simple(
                        "",
                        r#"<div style="display:flex;width:150px;height:80px">
                            <div id="t" style="height:140px;max-height:stretch"
                                data-expected-height="80">A line of text</div>
                        </div>"#,
                    ),
                    "reading-differs",
                )
            },
            Seed {
                edit: Some(("flex-basis:stretch;", "flex-basis:auto;")),
                ..same(
                    "stretch-flex-basis",
                    simple(
                        "",
                        r#"<p>Row</p><div style="display:flex;width:120px">
                            <div id="t" style="width:23px;flex:0 1 stretch;margin:10%;border:3px solid"
                                data-expected-client-width="90"></div>
                        </div>"#,
                    ),
                    "reading-differs",
                )
            },
            same(
                "anonymous-line-overflow",
                simple(
                    "",
                    &format!(
                        r#"{}<div><svg id="t" width="20" height="10" data-expected-client-width="20"></svg></div>"#,
                        "W".repeat(200)
                    ),
                ),
                "fails",
            ),
            Seed {
                name: "flex-without-preceding-break",
                believed: flex_after_break.replace("<br>", " "),
                original: flex_after_break.clone(),
                edit: None,
                status: "reading-differs",
            },
            Seed {
                edit: Some(("padding-left:25%;", "padding-left:0px;")),
                ..same("flex-without-item-padding", flex_after_break, "reading-differs")
            },
            same(
                "two-calls",
                page(
                    "",
                    "",
                    pair,
                    "checkLayout('.t:first-child', false);checkLayout('#u')",
                ),
                "pass",
            ),
            same("inline-static-position", static_position.clone(), "pass"),
            Seed {
                edit: Some(("display:inline;", "display:block;")),
                ..same("static-position", static_position, "reading-differs")
            },
            Seed {
                edit: Some(("Paragraph above the grid", "")),
                ..same(
                    "missing-paragraph",
                    simple(
                        "",
                        r#"<p>Paragraph above the grid</p>
                        <div id="t" style="position:absolute;display:grid;grid-template-columns:40px"
                            data-expected-width="40"></div>"#,
                    ),
                    "reading-differs",
                )
            },
            same(
                "float-below-viewport",
                simple(
                    "",
                    r#"<div>One line before the float</div>
                    <div id="t" style="float:left;width:50px;height:584px" data-expected-width="50"></div>"#,
                ),
                "fails",
            ),
            same(
                "label-above-inline-block",
                simple(
                    "",
                    r#"Label<br><div style="display:inline-block;position:relative;width:40px;height:575px">
                        <div id="t" style="width:50px;justify-self:safe end" data-offset-x="0"></div>
                    </div>"#,
                ),
                "fails",
            ),
            // The canvases fit on one line only if the space is lost. With
            // the space, the second line extends beyond the 600px viewport.
            same(
                "atomic-gap-wrap",
                simple(
                    "",
                    r#"<canvas width="392" height="300"></canvas> <canvas id="t" width="392" height="300" data-expected-width="392"></canvas>"#,
                ),
                "fails",
            ),
            Seed {
                name: "titled-sheets",
                original: simple(
                    r#"<style title="first">#t{width:20px}</style><style title="second">#t{width:40px}</style>"#,
                    r#"<div id="t" data-expected-width="20"></div>"#,
                ),
                believed: simple(
                    "<style>#t{width:40px}</style>",
                    r#"<div id="t" data-expected-width="20"></div>"#,
                ),
                edit: None,
                status: "reading-differs",
            },
            // Only a lone generic `monospace` takes the 13 px default size.
            same(
                "monospace-list",
                simple(
                    "<style>div{width:13px}</style>",
                    concat!(
                        r#"<pre id="t" style="font-family:Ahem, monospace" data-expected-margin-top="16">"#,
                        r#"<div style="font-family:serif, monospace;width:1em" data-expected-width="16"></div>"#,
                        r#"<div style="font-family:monospace, serif;width:1em" data-expected-width="16"></div>"#,
                        r#"<div style="font-family:monospace;width:1em" data-expected-width="13"></div></pre>"#,
                    ),
                ),
                "pass",
            ),
            // Pinning the row agrees with the first check but prevents the
            // item from moving down when the script switches to column flow.
            Seed {
                edit: Some(("grid-row-start:auto;", "grid-row-start:1;")),
                ..same(
                    "grid-flow-change",
                    format!(
                        "<!doctype html>{HARNESS}{}",
                        crate::findings::auto_placement::FLOW
                    ),
                    "reading-differs",
                )
            },
            Seed {
                edit: Some(("grid-column-start:2;", "grid-column-start:auto;")),
                ..same(
                    "bare-grid-span",
                    simple(
                        "",
                        r#"<div id="t" style="display:grid;grid-template-columns:30px 40px">
                        <div style="grid-column:2;grid-column:span / auto" data-expected-width="40"></div></div>"#,
                    ),
                    "reading-differs",
                )
            },
            Seed {
                name: "invalid-auto-repeat",
                original: grid("repeat(auto-fill, minmax(1fr, 20px))"),
                believed: grid("repeat(auto-fill, 20px)"),
                edit: Some((
                    "repeat(auto-fill, 20px)",
                    "repeat(auto-fill, minmax(1fr, 20px))",
                )),
                status: "reading-differs",
            },
            Seed {
                name: "empty-inline-font",
                original: empty_inline("serif"),
                believed: empty_inline("Ahem"),
                edit: None,
                status: "reading-differs",
            },
            Seed {
                name: "percentage-end-margin",
                original: simple(
                    "<style>body{margin:0}</style>",
                    r#"<div id="t" style="height:10px;margin-bottom:200%" data-expected-height="10"></div>"#,
                ),
                believed: control.clone(),
                edit: None,
                status: "fails",
            },
            Seed {
                name: "rtl-leftward-overflow",
                original: page(
                    r#" dir="rtl" style="overflow:auto""#,
                    "",
                    r#"<div id="t" style="position:absolute;left:-20px;width:10px;height:10px" data-expected-width="10"></div>"#,
                    "checkLayout('#t')",
                ),
                believed: control,
                edit: None,
                status: "fails",
            },
        ]
    }

    /// Each reader's example is admitted by a converter that misreads it, and
    /// the replay refuses it: the browser computes other boxes for the
    /// converter's reading, drops a declaration of it, or fails the original.
    #[test]
    #[ignore = "requires the pinned checkout in EXACT_WPT_DIR and EXACT_WPT_BROWSER"]
    fn seeded_reading_replay_refuses_each_misreading() {
        let browser = browser().expect("EXACT_WPT_BROWSER");
        let verified = input::load().unwrap_or_else(|reason| panic!("{reason}"));
        let mut files: Files = verified
            .into_iter()
            .filter(|(path, _)| {
                path.starts_with("resources/")
                    || path.starts_with("fonts/")
                    || matches!(path.as_str(), WIDE | SQUARE)
            })
            .collect();
        let face = files["fonts/Ahem.ttf"].clone();
        let font = Font::read(Some(&face)).unwrap();
        let mut pages = Vec::new();
        let mut expected = "file\tbrowser\tharness-tests\tcalls\n".to_owned();
        for seed in seeds() {
            let path = format!("css/exact-seed/{}.html", seed.name);
            let run = evaluate(&seed.believed, &path, &files, &font, |_| true);
            assert!(run.outcome.state() <= 1, "{}: {:?}", seed.name, run.outcome);
            let mut html = run.html.unwrap();
            if let Some((from, to)) = seed.edit {
                assert_eq!(html.matches(from).count(), 1, "{}: edit anchor", seed.name);
                html = html.replace(from, to);
            }
            let (tests, calls) = match seed.status {
                "fails" => (1, 1),
                _ => (run.reading.harness_tests, run.reading.calls),
            };
            expected.push_str(&format!("{path}\t{}\t{tests}\t{calls}\n", seed.status));
            files.insert(path.clone(), seed.original.into_bytes());
            pages.push((path, html, run.check_ahem_at_load));
        }
        let pages: Vec<_> = pages
            .iter()
            .map(|(path, html, check)| Page {
                path,
                html,
                check_ahem_at_load: *check,
            })
            .collect();
        assert_eq!(replay(&browser, &files, &pages), expected);

        assert!(pages.iter().any(|page| page.check_ahem_at_load));
        let missing = "css/exact-seed/missing-reading-face.html";
        let same_geometry = "css/exact-seed/identical-reading-geometry.html";
        let original = page(
            "",
            AHEM,
            r#"<div id="t" style="font:20px/2 Ahem;width:100px;height:50px" data-expected-height="50">X</div>"#,
            READY,
        );
        let reading = original.replace(AHEM, "");
        for path in [same_geometry, missing] {
            files.insert(path.to_owned(), original.as_bytes().to_vec());
        }
        let unloaded = Page {
            path: pages[0].path,
            html: pages[0].html,
            check_ahem_at_load: true,
        };
        let geometry = Page {
            path: same_geometry,
            html: &reading,
            check_ahem_at_load: false,
        };
        let missing_face = Page {
            path: missing,
            html: &reading,
            check_ahem_at_load: true,
        };
        let record = replay(&browser, &files, &[unloaded, geometry, missing_face]);
        assert_eq!(
            record.lines().skip(1).collect::<Vec<_>>(),
            [
                "css/exact-seed/control.html\tfails\t1\t1",
                "css/exact-seed/identical-reading-geometry.html\tpass\t1\t1",
                "css/exact-seed/missing-reading-face.html\treading-differs\t1\t1",
            ]
        );

        // Only the supplied bytes are served: without the checker the
        // control page cannot complete, though the checkout holds it.
        files.remove("resources/check-layout-th.js");
        let record = replay(&browser, &files, &pages[..1]);
        assert_eq!(
            record.lines().nth(1),
            Some("css/exact-seed/control.html\tfails\t0\t0")
        );
    }
}
