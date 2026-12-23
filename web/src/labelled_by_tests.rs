//! Native plans bind control names. HTML keeps the author's ID references.
use crate::{prepare, regressions_tests::fixture};
use exact_core_engine::{CoreEngine, HostInputs};
use exact_core_plan::StyleColumn;
use exact_engine_api::{Engine, Event, Verdict, DEFAULT_VIEWPORT};
use exact_scene::{Acknowledgement, Snapshot};
use std::path::Path;

struct Measure;
impl exact_engine_api::StyledPlatform for Measure {
    fn measure(&self, r: &exact_engine_api::Measurement<'_>) -> exact_engine_api::Metrics {
        let len: usize = r.runs.iter().map(|run| run.text.len()).sum();
        exact_engine_api::Metrics::new(len as f32 * 8., 16., 12.)
    }
}

type Names<'a> = &'a [(&'a str, &'a str)];

fn apple(entry: &Path, before: Names, press: &str, after: Names) {
    for (host, column) in [("ios", StyleColumn::Ios), ("macos", StyleColumn::Mac)] {
        let contract::PortCompiled::Ordinary(plan, _) =
            contract::compile_path_ported_for_target(entry, host).unwrap()
        else {
            unreachable!()
        };
        let mut engine = CoreEngine::selected(
            plan,
            1,
            HostInputs {
                viewport: DEFAULT_VIEWPORT,
                platform: Box::new(Measure),
                column,
            },
            exact_core_link::dynamic(column),
        )
        .unwrap();
        engine.open("/").unwrap();
        let mut scene = Snapshot::default();
        let first = engine.take_revision().unwrap().unwrap();
        scene.apply(&first).unwrap();
        let tree = engine.style_snapshot().unwrap();
        let node = |id: &str| tree.find_by_test_id(id).unwrap();
        let check = |scene: &Snapshot, expected: Names| {
            for &(id, name) in expected {
                assert_eq!(scene.name(node(id)).as_deref(), Some(name), "{host} {id}");
            }
        };
        check(&scene, before);
        if !press.is_empty() {
            let h = first.header;
            assert_eq!(
                engine.acknowledge(Acknowledgement::new(h.session, h.revision, h.generation)),
                Verdict::Accepted
            );
            assert_eq!(
                engine.post(Event::Press { node: node(press) }),
                Verdict::Queued
            );
            assert_eq!(engine.run(), Verdict::Accepted);
            if let Some(update) = engine.take_revision().unwrap() {
                scene.apply(&update).unwrap();
            }
            check(&scene, after);
        }
    }
}

enum Web<'a> {
    Labels(&'a [&'a str], &'a [&'a str]),
    Mounted(&'a str),
    LiveIds,
    BoundIds,
    Refused(&'a str),
}
use Web::*;

fn check(source: &str, before: Names, press: &str, after: Names, web: Web) {
    let (_temp, mut build) = fixture(source);
    let entry = build.app.join("app.contract");
    apple(&entry, before, press, after);
    if matches!(web, Mounted(_)) {
        std::fs::write(
            build.app.join("app.json"),
            r#"{"app":{"id":"dev.exact.test","name":"Test"},"web_mounted_references":true}"#,
        )
        .unwrap();
    }
    for development in [false, true] {
        build.development = development;
        match web {
            Refused(reason) => {
                crate::regressions_tests::refused(&build, reason);
            }
            Mounted(ids) => {
                let site = prepare(&build).unwrap();
                let html = std::str::from_utf8(&site.files["index.html"]).unwrap();
                assert!(html.contains(&format!(r#"data-exact-ref-aria-labelledby="{ids}""#)));
                assert!(!html.contains(" aria-label="));
            }
            BoundIds => {
                crate::regressions_tests::refused(
                    &build,
                    if development {
                        "not constant"
                    } else {
                        "active binding"
                    },
                );
            }
            LiveIds if !development => {
                crate::regressions_tests::refused(&build, "active binding");
            }
            Labels(..) | LiveIds => {
                let (labels, refs) = match web {
                    Labels(labels, refs) => (labels, refs),
                    _ => (&[][..], &["a"][..]),
                };
                let site = prepare(&build).unwrap();
                let html = std::str::from_utf8(&site.files["index.html"]).unwrap();
                for (attr, expected) in [("aria-label", labels), ("aria-labelledby", refs)] {
                    let token = format!(" {attr}=\"");
                    let values: Vec<_> = html
                        .split(&token)
                        .skip(1)
                        .map(|rest| rest.split_once('"').unwrap().0)
                        .collect();
                    assert_eq!(values, expected, "{attr} in {source}");
                }
            }
        }
    }
}

fn form(body: &str) -> String {
    format!("component App:\n  state on = false\n  action flip:\n    on = !on\n  view:\n    column:\n      {body}\n")
}

#[test]
fn grouped_settings_publish_live_and_static_labels() {
    let source = include_str!("../../semantics/corpus/views/labelled-controls.contract");
    check(
        source,
        &[
            ("switch", "Reminders"),
            ("menu", "Units"),
            ("edit", "Notifications"),
            ("field", "Name Profile"),
            ("slider", "Volume"),
        ],
        "edit",
        &[("switch", "Daily reminders"), ("field", "Name")],
        Labels(
            &["Fallback"],
            &["alerts", "units", "action", "name profile", "level"],
        ),
    );
}

#[test]
fn empty_titles_and_whitespace() {
    for (body, name, labels) in [
        (
            r#"text "" id="a"
      button "Save" aria-labelledby="a" testId="target""#,
            "Save",
            &[][..],
        ),
        (
            r#"text "Label" aria-label="" id="a"
      button "Label" aria-labelledby="a" testId="target""#,
            "Label",
            &[""],
        ),
        (
            r#"text "Label" id="a" aria-label="  "
      button "Label" aria-labelledby="a" testId="target""#,
            "Label",
            &["  "],
        ),
        (
            r#"text "Title" aria-label="Other" id="a"
      button "Title" aria-labelledby="a" testId="target""#,
            "Other",
            &["Other"],
        ),
    ] {
        check(
            &form(body),
            &[("target", name)],
            "",
            &[],
            Labels(labels, &["a"]),
        );
    }
    check(
        &form(
            r#"text "" id="a"
      button "Save" aria-labelledby="a" aria-label="Fallback" testId="target"
      input aria-labelledby="a" aria-label="Direct" testId="field""#,
        ),
        &[("target", "Fallback"), ("field", "Direct")],
        "",
        &[],
        Labels(&["Fallback", "Direct"], &["a", "a"]),
    );
    check(
        &form(
            r#"text "" id="a"
      text "Prefix" id="b"
      button "Save" aria-labelledby="a b" testId="target""#,
        ),
        &[("target", "Prefix")],
        "",
        &[],
        Labels(&[], &["a b"]),
    );
    check(
        &form(
            r#"text "Street   address" id="a"
      input aria-label="Street address" aria-labelledby="a" testId="target"
      text "  East " id="b"
      text " West" id="c"
      button "East West" aria-labelledby="b c" testId="two""#,
        ),
        &[("target", "Street address"), ("two", "East West")],
        "",
        &[],
        Labels(&["Street address"], &["a", "b c"]),
    );
}

#[test]
fn live_titles_restore_labels_and_captions() {
    check(
        &form(
            r#"text (on ? "" : "Title") id="a"
      button "Edit" aria-labelledby="a" aria-label="Fallback" testId="target"
      button "Save" aria-labelledby="a" testId="caption"
      button aria-labelledby="a" testId="nested":
        text "Save"
        text "now"
      input aria-labelledby="a" aria-label="Direct" testId="field"
      button "Toggle" press=flip testId="flip""#,
        ),
        &[
            ("target", "Title"),
            ("caption", "Title"),
            ("nested", "Title"),
            ("field", "Title"),
        ],
        "flip",
        &[
            ("target", "Fallback"),
            ("caption", "Save"),
            ("nested", "Save now"),
            ("field", "Direct"),
        ],
        Labels(&["Fallback", "Direct"], &["a", "a", "a", "a"]),
    );
}

#[test]
fn chained_references_stop_at_the_first_text() {
    for (label, labels) in [("", &[][..]), (r#" aria-label="Original""#, &["Original"])] {
        let body = format!(
            r#"text "Title" id="a"
      text "Original"{label} id="b" aria-labelledby="a"
      button "Original" aria-labelledby="b" testId="target""#
        );
        check(
            &form(&body),
            &[("target", "Original")],
            "",
            &[],
            Labels(labels, &["a", "b"]),
        );
    }
}

#[test]
fn literal_lists_respect_order_visibility_and_control_boundaries() {
    check(
        &form(
            r#"text "Alpha" id="a"
      text "Beta" id="b"
      input aria-labelledby="a" testId="one"
      button "Caption" aria-labelledby="b a" testId="two"
      button "Caption" aria-labelledby="a" aria-label="Mine" testId="own"
      text "Hidden" id="h" display="none"
      input aria-labelledby="h" testId="hidden"
      text "Secret" id="s" aria-hidden=true
      input aria-labelledby="s" testId="secret"
      button "Caption" id="self" aria-labelledby="self" testId="self"
      button "Delete" id="del" aria-labelledby="del a" aria-label="Remove" testId="del"
      button "Caption" aria-labelledby="a a" testId="dup""#,
        ),
        &[
            ("one", "Alpha"),
            ("two", "Beta Alpha"),
            ("own", "Alpha"),
            ("hidden", "Hidden"),
            ("secret", "Secret"),
            ("self", "Caption"),
            ("del", "Remove"),
            ("dup", "Alpha Alpha"),
        ],
        "",
        &[],
        Labels(
            &["Mine", "Remove"],
            &["a", "b a", "a", "h", "s", "self", "del a", "a a"],
        ),
    );
    check(
        &form(r#"button "Edit" id="me" aria-label="Self" aria-labelledby="me" testId="target""#),
        &[("target", "Self")],
        "",
        &[],
        Labels(&["Self"], &["me"]),
    );
    check(
        &form(
            r#"text "Alpha" id="a"
      button "Caption" id="b" aria-label="Remove" aria-labelledby="b a" testId="target""#,
        ),
        &[("target", "Remove")],
        "",
        &[],
        Labels(&["Remove"], &["b a"]),
    );
}

#[test]
fn controls_follow_live_titles() {
    check(
        &form(
            r#"text (on ? "After" : "Before") id="a"
      button "Edit" aria-labelledby="a" press=flip testId="target""#,
        ),
        &[("target", "Before")],
        "target",
        &[("target", "After")],
        Labels(&[], &["a"]),
    );
    check(
        &form(
            r#"text (on ? "Changed" : "Before") id="a"
      input type="checkbox" switch aria-labelledby="a" testId="switch"
      select value="a" aria-labelledby="a" testId="menu":
        option "One" value="a"
      button "Caption" aria-labelledby="a" testId="button"
      input aria-labelledby="a" testId="field"
      input type="range" aria-labelledby="a" testId="slider"
      button "Toggle" press=flip testId="flip""#,
        ),
        &[
            ("switch", "Before"),
            ("menu", "Before"),
            ("button", "Before"),
            ("field", "Before"),
            ("slider", "Before"),
        ],
        "flip",
        &[
            ("switch", "Changed"),
            ("menu", "Changed"),
            ("button", "Changed"),
            ("field", "Changed"),
            ("slider", "Changed"),
        ],
        Labels(&[], &["a"; 5]),
    );
    check(
        &form(
            r#"text (on ? "" : "Title") id="a"
      button "Caption" aria-labelledby="a" aria-label="Fallback" testId="target"
      if on:
        text "On"
      button "Toggle" press=flip testId="flip""#,
        ),
        &[("target", "Title")],
        "flip",
        &[("target", "Fallback")],
        Labels(&["Fallback"], &["a"]),
    );
    check(
        &form(
            r#"text (on ? "East" : "West") id="a"
      text (on ? "One" : "Two") id="b"
      button "Caption" aria-labelledby="a b" testId="target"
      button "Toggle" press=flip testId="flip""#,
        ),
        &[("target", "West Two")],
        "flip",
        &[("target", "East One")],
        Labels(&[], &["a b"]),
    );
}

#[test]
fn component_titles_and_repeated_rows() {
    check(
        &form(
            r#"Heading(word="Outside")
      button "Caption" aria-labelledby="a" testId="target"

component Heading(word: string):
  view:
    text word id="a""#,
        ),
        &[("target", "Outside")],
        "",
        &[],
        Labels(&[], &["a"]),
    );
    check(
        &form(
            r#"text "Outside" id="a"
      Child()

component Child:
  view:
    button "Caption" aria-labelledby="a" testId="target""#,
        ),
        &[("target", "Outside")],
        "",
        &[],
        Labels(&[], &["a"]),
    );
    check(
        &form(
            r#"Field(word="Local")

component Field(word: string):
  view:
    row:
      text word id="a"
      button "Caption" aria-labelledby="a" testId="target""#,
        ),
        &[("target", "Local")],
        "",
        &[],
        Labels(&[], &["a"]),
    );
    check(
        &form(
            r#"Heading(word="Outside")
      button "Caption" aria-labelledby="a" testId="target"

component Heading(word: string):
  state active = false
  action go:
    active = !active
  view:
    column:
      text (active ? "Changed" : word) id="a"
      button "Change" press=go testId="change""#,
        ),
        &[("target", "Outside")],
        "change",
        &[("target", "Changed")],
        Labels(&[], &["a"]),
    );
    check(
        &form(
            r#"for word in ["East", "West"] key=word:
        row:
          text word id="title"
          input aria-labelledby="title" testId=word"#,
        ),
        &[("East", "East"), ("West", "West")],
        "",
        &[],
        Labels(&[], &["title@3", "title@6"]),
    );
    check(
        r#"component App:
  view:
    column:
      text "Outer" id="title"
      for word in ["East", "West"] key=word:
        row:
          text word id="title"
          input aria-labelledby="title" testId=word
      input aria-labelledby="missing" aria-label="Fallback" testId="missing"
      input aria-labelledby="title title" testId="once"
      input aria-labelledby="  " aria-label="Plain" testId="blank"
      input aria-labelledby="title" testId="parent"
"#,
        &[
            ("East", "East"),
            ("West", "West"),
            ("missing", "Fallback"),
            ("once", "Outer Outer"),
            ("blank", "Plain"),
            ("parent", "Outer"),
        ],
        "",
        &[],
        Refused("missing"),
    );
}

#[test]
fn names_outside_the_current_scope_keep_the_caption() {
    let caption = &[("target", "Caption")];
    check(
        &form(
            r#"text "Outside" id="a"
      for part in ["x", "y"] key=part:
        button "Caption" aria-labelledby="a" testId=part"#,
        ),
        &[("x", "Caption"), ("y", "Caption")],
        "",
        &[],
        Labels(&[], &["a", "a"]),
    );
    check(
        &form(
            r#"text "Outer" id="a"
      if !on:
        button "Caption" aria-labelledby="a" testId="target""#,
        ),
        caption,
        "",
        &[],
        Labels(&[], &["a"]),
    );
    check(
        &form(
            r#"text id="a":
        text "First "
        strong "Last"
      button "Caption" aria-labelledby="a" testId="target""#,
        ),
        caption,
        "",
        &[],
        Labels(&[], &["a"]),
    );
    let conditional = form(
        r#"if on:
        text "Here" id="a"
      button "Caption" aria-labelledby="a" testId="target"
      button "Toggle" press=flip testId="flip""#,
    );
    check(
        &conditional,
        caption,
        "flip",
        caption,
        Refused("conditional"),
    );
    check(&conditional, caption, "flip", caption, Mounted("a"));
    check(
        &form(
            r#"if on:
        text "Yes" id="a"
      text "Root" id="r"
      button "Caption" aria-labelledby="r a" testId="target"
      button "Toggle" press=flip testId="flip""#,
        ),
        caption,
        "flip",
        caption,
        Refused("conditional"),
    );
    for (body, ids) in [
        (
            r#"button "Caption" aria-labelledby="missing" testId="target""#,
            "missing",
        ),
        (
            r#"text "Alpha" id="a"
      button "Caption" aria-labelledby="a missing" testId="target""#,
            "a missing",
        ),
    ] {
        check(&form(body), caption, "", &[], Refused("missing"));
        check(&form(body), caption, "", &[], Mounted(ids));
    }
    check(
        &form(
            r#"text (on ? "Now" : "Before") id="a"
      button "Caption" aria-labelledby="a missing" testId="target"
      button "Toggle" press=flip testId="flip""#,
        ),
        caption,
        "flip",
        caption,
        Refused("missing"),
    );
}

#[test]
fn computed_ids_keep_the_caption() {
    let caption = &[("target", "Caption")];
    let ids = form(
        r#"text "Alpha" id="a"
      text "Beta" id="b"
      button "Caption" aria-labelledby=(on ? "b a" : "a") testId="target"
      button "Toggle" press=flip testId="flip""#,
    );
    check(&ids, caption, "flip", caption, LiveIds);
    check(&ids, caption, "flip", caption, Mounted("a"));
    let visible = ids.replace(
        "      button \"Toggle\"",
        "      if on:\n        text \"Switched\"\n      button \"Toggle\"",
    );
    check(&visible, caption, "flip", caption, Labels(&[], &["a"]));
    check(
        r#"component App:
  state on = false
  state ids = "b a"
  action flip:
    on = !on
  view:
    column:
      text "Alpha" id="a"
      text "Beta" id="b"
      button "Caption" aria-labelledby=ids testId="target"
"#,
        caption,
        "",
        &[],
        BoundIds,
    );
}

#[test]
fn ordinary_settings_keep_direct_and_indirect_names() {
    check(
        r#"component App:
  state reminders = true
  state units = "metric"
  state profile = ""
  state volume = 5
  action rename:
    reminders = !reminders
  view:
    list listStyle="inset-grouped" width="100%" height="100%":
      section:
        header:
          text "Settings"
        row:
          text "Reminders" id="reminder-label"
          input type="checkbox" switch bind=reminders aria-labelledby="reminder-label" testId="reminders"
        row:
          text "Units" id="units-label"
          select bind=units aria-labelledby="units-label" testId="units":
            option "Metric" value="metric"
            option "Imperial" value="imperial"
        row:
          text "Notifications" id="button-label"
          button press=rename aria-labelledby="button-label" testId="edit":
            text "Edit"
        row:
          text "Profile name" id="name-label"
          input bind=profile aria-labelledby="name-label" testId="profile" width=160
        row:
          text "Volume" id="slider-label"
          input type="range" min=0 max=10 bind=volume aria-labelledby="slider-label" testId="volume" width=150
      section:
        header:
          text "Direct labels"
        row:
          text "Reminders"
          input type="checkbox" switch bind=reminders aria-label="Reminders" testId="direct-switch"
        row:
          text "Units"
          select bind=units aria-label="Units" testId="direct-menu":
            option "Metric" value="metric"
            option "Imperial" value="imperial"
"#,
        &[
            ("reminders", "Reminders"),
            ("units", "Units"),
            ("edit", "Notifications"),
            ("profile", "Profile name"),
            ("volume", "Volume"),
            ("direct-switch", "Reminders"),
            ("direct-menu", "Units"),
        ],
        "",
        &[],
        Labels(
            &["Reminders", "Units"],
            &[
                "_exact_group_2",
                "reminder-label",
                "units-label",
                "button-label",
                "name-label",
                "slider-label",
                "_exact_group_25",
            ],
        ),
    );
}

const ALERTS: &str = r#"      for n in [1, 2] key=n:
        dialog role="alertdialog":
          text "Delete note?"
          text "This cannot be undone."
          button "Cancel"
"#;

const ENTRIES: &str = r#"      Entry(title="Front", labelID="a-label")
      Entry(title="Back", labelID="b-label")
"#;

fn entries(before: &str, body: &str) -> String {
    format!(
        r#"component App:
  view:
    column:
{before}{ENTRIES}{ALERTS}
component Entry(title: string, labelID: string):
  view:
    column:
      {body}
"#
    )
}

fn alert_targets(html: &str) -> std::collections::BTreeSet<&str> {
    let mut ids = std::collections::BTreeSet::new();
    for dialog in html.split("<dialog ").skip(1) {
        let (attrs, body) = dialog.split_once('>').unwrap();
        let mut parts = body.split(" id=\"").skip(1);
        for attr in ["aria-labelledby", "aria-describedby"] {
            let id = parts.next().unwrap().split_once('"').unwrap().0;
            assert!(ids.insert(id), "duplicate alert id {id}");
            assert_eq!(html.matches(&format!(r#" id="{id}""#)).count(), 1);
            assert!(attrs.contains(&format!(r#"{attr}="{id}""#)), "{attrs}");
        }
    }
    assert_eq!(ids.len(), 4);
    ids
}

fn refused(source: &str, reason: &str) {
    let (_temp, mut request) = fixture(source);
    for development in [false, true] {
        request.development = development;
        let result = crate::build_unmeasured(&request);
        assert_eq!(result.exit_code, 1, "{source}");
        assert!(
            result
                .findings
                .iter()
                .any(|d| d.id == "web.static-required" && d.message.contains(reason)),
            "{source}\n{:?}",
            result.findings
        );
        assert!(!request.out.exists());
    }
}

#[test]
fn repeated_alerts_reference_their_own_title_and_message() {
    let duplicate = r#"component App:
  view:
    column:
      text "One" id="_exact_alert_x"
      text "Two" id="_exact_alert_x"
"#;
    refused(duplicate, "matches 2 elements");
    let source = format!("component App:\n  view:\n    column:\n{ALERTS}");
    let (_temp, mut build) = fixture(&source);
    for development in [false, true] {
        build.development = development;
        let site = prepare(&build).unwrap();
        let html = std::str::from_utf8(&site.files["index.html"]).unwrap();
        let ids = alert_targets(html);
        assert!(ids.contains("_exact_alert_2") && ids.contains("_exact_alert_3"));
        for id in ids {
            let collision = format!("{source}      text \"Other\" id=\"{id}\"\n");
            let (_temp, mut request) = fixture(&collision);
            request.development = development;
            crate::regressions_tests::refused(&request, "matches 2 elements");
        }
    }
}

#[test]
fn shared_calls_and_alerts_use_one_document_id_space() {
    let labels = "      text \"Front\" id=\"a-label\"\n      text \"Back\" id=\"b-label\"\n";
    let external = entries(labels, "input aria-labelledby=labelID");
    let (_temp, mut request) = fixture(&external);
    request.development = false;
    let site = prepare(&request).unwrap();
    let html = std::str::from_utf8(&site.files["index.html"]).unwrap();
    assert!(!html.contains("<script"));
    for id in ["a-label", "b-label"] {
        for attr in ["id", "aria-labelledby"] {
            assert_eq!(html.matches(&format!(r#" {attr}="{id}""#)).count(), 1);
        }
    }
    alert_targets(html);
    request.development = true;
    crate::regressions_tests::refused(&request, "id reference is not constant");

    let labels = entries("", "text title id=labelID");
    refused(&labels.replace("b-label", "a-label"), "matches 2 elements");
}

const FIELD: &str = "text title id=labelID\n      input aria-labelledby=labelID";

#[test]
fn shared_labels_resolve_each_call_and_keep_the_alert_targets() {
    let combined = entries("", FIELD);
    let source = combined.replace(ALERTS, "");
    let heading = source.replace(
        "text title id=labelID",
        "Label(title=title, target=labelID)",
    )
        + "\ncomponent Label(title: string, target: string):\n  view:\n    h2 title id=target\n";
    let forwarded = form(
        r#"button "Flip" press=flip
      Entry(title=(on ? "Updated" : "Front"), prefix="a")
      Entry(title="Back", prefix="b")

component Entry(title: string, prefix: string):
  view:
    column:
      Field(title=title, prefix=prefix)

component Field(title: string, prefix: string):
  view:
    column:
      text title id=`${prefix}-label`
      input aria-labelledby=`${prefix}-label`"#,
    );
    for valid in [&combined, &source, &heading, &forwarded] {
        let (_temp, mut request) = fixture(valid);
        for development in [false, true] {
            request.development = development;
            let site = prepare(&request).unwrap_or_else(|err| panic!("{valid}\n{err:?}"));
            let body = std::str::from_utf8(&site.files["index.html"]).unwrap();
            if !development && valid != &forwarded {
                assert!(!body.contains("<script"));
            }
            if valid == &combined {
                alert_targets(body);
            }
            let mut fields = body.split("<input ").skip(1);
            for (id, name) in [("a-label", "Front"), ("b-label", "Back")] {
                let target = format!(r#" id="{id}""#);
                assert_eq!(body.matches(&target).count(), 1);
                let (_, tag) = body.split_once(&target).unwrap();
                let (_, label) = tag.split_once('>').unwrap();
                assert!(label.starts_with(&format!("{name}</")), "{label}");
                let input = fields.next().unwrap().split_once('>').unwrap().0;
                assert!(
                    input.contains(&format!(r#"aria-labelledby="{id}""#)),
                    "{input}"
                );
            }
            assert!(fields.next().is_none());
        }
    }
}

#[test]
fn shared_labels_cannot_overlap_a_light_dom_mount_prefix() {
    let row = |keys: &str, id: &str| {
        let other = format!("      for k in {keys} key=k:\n        text \"Other\" id={id}\n");
        entries(&other, FIELD)
    };
    for (keys, id) in [
        (r#"["ex1"]"#, "`${k}-a-label`"),
        (r#"["x1-a-"]"#, "`e${k}label`"),
        (r#"["ex"]"#, "`${k}12-a-label`"),
        (r#"["ex1-"]"#, "`${k}a-label`"),
        (r#"["ex1-a-label"]"#, "k"),
        (r#"["other", "ex1-a-label"]"#, "k"),
        ("[1]", "`ex${k}-a-label`"),
    ] {
        refused(&row(keys, id), "non-constant id could take the same value");
    }
    for valid in [
        row(r#"["ex1"]"#, "`${k}-other-a-label`"),
        row(r#"["x", "y"]"#, "`${k}-label`"),
        row("[1, 2]", "`${k}-label`"),
    ] {
        let (_temp, mut request) = fixture(&valid);
        for development in [false, true] {
            request.development = development;
            let site = prepare(&request).unwrap();
            if !development {
                assert!(!std::str::from_utf8(&site.files["index.html"])
                    .unwrap()
                    .contains("<script"));
            }
        }
    }
}

#[test]
fn a_changing_key_cannot_take_a_component_label() {
    let source = form(
        r#"for k in ["other"] key=(on ? "a-label" : k):
        text "Other" id=(on ? "a-label" : k)
      button "Flip" press=flip
      Entry(labelID="a-label")
      Entry(labelID="b-label")

component Entry(labelID: string):
  view:
    column:
      text "Name" id=labelID
      input aria-labelledby=labelID"#,
    );
    refused(&source, "non-constant id could take the same value");
}

#[test]
fn shared_labels_require_unconditional_calls_and_distinct_targets() {
    let source = entries("", FIELD);
    refused(&source.replace("b-label", "a-label"), "target repeats");
    let other = entries("      text \"Other\" id=\"a-label\"\n", FIELD);
    refused(&other, "declared more than once");
    let open = entries("      text \"Other\" id=name\n", FIELD).replacen(
        "  view:",
        "  state name = \"other\"\n  view:",
        1,
    );
    refused(&open, "non-constant id could take the same value");
    refused(
        &open.replace("id=name", "id=`ex1-${name}`"),
        "matches target sites []",
    );

    let competing = entries(
        "      Extra(target=\"a-label\")\n      Extra(target=\"other\")\n",
        FIELD,
    )
        + "\ncomponent Extra(target: string):\n  view:\n    text \"Other\" id=target\n";
    refused(&competing, "declared more than once");
    for id in ["_exact_alert_2", "exact-root", "row@2", "ex1-b-label"] {
        refused(
            &source.replacen("a-label", id, 1),
            "matches target sites []",
        );
    }
    for invalid in [
        entries("      text \"Other\" id=\"ex1-a-label\"\n", FIELD),
        source.replace("id=labelID", "id=title"),
        source.replacen(
            "      Entry",
            "      for n in [1, 2] key=n:\n        Entry",
            1,
        ),
        source.replacen("      Entry", "      if true:\n        Entry", 1),
        source.replace("text title", "if true:\n        text title"),
        source.replace("\"a-label\"", "name").replacen(
            "  view:",
            "  state name = \"a-label\"\n  view:",
            1,
        ),
    ] {
        refused(&invalid, "matches target sites []");
    }
}

#[test]
fn site_and_viewport_references() {
    check(
        include_str!("../../contract/reference/docs/patterns/site/app.contract"),
        &[("kind", "Kind")],
        "",
        &[],
        Refused("loadDetails"),
    );
    let (_temp, mut build) = fixture(include_str!(
        "../tests/fixtures/viewport/references.contract"
    ));
    // The static SVG in this fixture is outside the scene reader's subset.
    // Check the plan for the field and alert labels alone.
    for host in ["ios", "macos"] {
        let contract::PortCompiled::Ordinary(plan, _) =
            contract::compile_path_ported_for_target(&build.app.join("app.contract"), host)
                .unwrap()
        else {
            unreachable!()
        };
        let labels = crate::plan::Plan::new(&plan)
            .view_bindings()
            .filter(|b| {
                b.kind == exact_plan::BindingKind::Prop
                    && b.id == exact_kernel_style::PropId::AccessibilityLabel as u16
            })
            .map(|b| crate::plan::literal_string(&plan, b.expr))
            .collect::<Vec<_>>();
        assert_eq!(labels, [Some("Field"), Some("Alert title")], "{host}");
    }
    for development in [false, true] {
        build.development = development;
        let site = prepare(&build).unwrap();
        let html = std::str::from_utf8(&site.files["index.html"]).unwrap();
        assert!(html.contains(r#"'aria-labelledby':"title""#));
        assert!(!html.contains(r#"'aria-label':"Title""#));
    }
}

#[test]
fn edits_collapse_words_and_restore_the_control_label() {
    check(
        r#"component App:
  state title = "  Street   address "
  action clear:
    title = "   "
  view:
    column:
      text title id="label"
      button "Save" aria-labelledby="label" press=clear testId="target"
"#,
        &[("target", "Street address")],
        "target",
        &[("target", "Save")],
        Labels(&[], &["label"]),
    );
}
