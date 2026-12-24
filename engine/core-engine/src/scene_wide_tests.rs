//! Check the applied tables and the retained projection after each edit.
use super::*;
use crate::failure_tests::{Host, Op};
use crate::kept_tests::{booted, present_one, settle};

/// Press on both hosts, and return what the delta projected, copied and compared.
fn compare(delta: &mut Host, whole: &mut Host, step: &'static str) -> [u64; 3] {
    let press = |host: &mut Host| {
        let before = host.engine.table_work().unwrap();
        assert_eq!(host.apply(&Op::Press(step)), "(Queued, Accepted)", "{step}");
        let bytes = present_one(host);
        let after = host.engine.table_work().unwrap();
        let work = [
            after.sites_projected - before.sites_projected,
            after.bytes_copied - before.bytes_copied,
            after.entries_compared - before.entries_compared,
        ];
        (bytes, work)
    };
    let (bytes, work) = press(delta);
    let (reference, walk) = press(whole);
    let ([projected, copied, _], [full, walked, _]) = (work, walk);
    assert_eq!(bytes, reference, "{step}");
    assert_eq!(delta.scene.tables(), whole.scene.tables(), "{step}");
    if cfg!(debug_assertions) {
        if step == "relabel" {
            assert!(
                copied < walked,
                "label edit copied {copied} vs {walked} bytes"
            );
        }
        assert!(
            projected < full,
            "{step} projected {projected} of {full} nodes"
        );
    }
    #[cfg(debug_assertions)]
    crate::work_tests::in_place_equals_rebuild(&mut delta.engine);
    work
}

// Moving just the wrapper changes every snap target inside it.
// In the keyed pair, a positioned descendant can isolate its wrapper’s next sibling.
const PAGER: &str = r#"component App
  state pages = 5
  state wide = false
  state snapping = true
  state pad = 0
  state shown = 0
  state items = ["a", "b", "c", "d"]
  state label = "day"
  state pair = ["plain", "wrap"]
  action more
    pages = pages + 1
  action fewer
    pages = pages - 1
  action toggle
    snapping = !snapping
  action widen
    wide = !wide
  action shift
    pad = pad + 12
  action next
    shown = shown + 1
  action rotate
    items = items.slice(1).concat(items.slice(0, 1))
  action grow
    items = items.concat([`n${items.length}`])
  action swap
    pair = pair.slice(1).concat(pair.slice(0, 1))
  action add
    pair = pair.concat([`p${pair.length}`])
  action relabel
    label = `${label}!`
  action moved(x: number, y: number)
    shown = shown
  action settled
    shown = shown
  view
    column
      button press=more testId="more"
        text "more"
      button press=fewer testId="fewer"
        text "fewer"
      button press=toggle testId="toggle"
        text "Toggle snap"
      button press=widen testId="widen"
        text "widen"
      button press=shift testId="shift"
        text "shift"
      button press=next testId="next"
        text "next"
      button press=rotate testId="rotate"
        text "rotate"
      button press=grow testId="grow"
        text "grow"
      button press=relabel testId="relabel"
        text "relabel"
      button press=swap testId="swap"
        text "swap"
      button press=add testId="add"
        text "add"
      column
        for part in pair key=part
          column width=10 height=10
            if part == "wrap"
              box position="relative" width=10 height=10
      scroll id="pager" testId="pager" overflow-x="auto" overflow-y="hidden" scroll-snap-type=(snapping ? "x mandatory" : "none") width=(wide ? 300 : 200) height=120 scroll=moved scrollend=settled
        row width=(pages * (wide ? 300 : 200) + pad) height=120
          column margin-left=pad height=120
            row height=120
              for i in range(pages) key=i
                column width=(wide ? 300 : 200) height=120 scroll-snap-align="start" opacity=(i == shown ? 1 : 0.6) testId=`page-${i}`
                  text (i == shown ? `${label} ${i} shown` : `${label} ${i}`)
      list id="todo" testId="todo" virtualized=true estimated-item-height=40 height=200
        for row in items key=row
          column height=40
            box reorderFor="todo" width=24 height=24 position="relative" z-index=(row == "a" ? 2 : 1)
            text `${label} ${row}`
"#;

#[test]
fn a_delta_publishes_the_snap_reorder_and_paint_order_rows_of_a_whole_projection() {
    let plan = contract::compile(PAGER).unwrap();
    let mut delta = booted(&plan);
    let mut whole = booted(&plan);
    whole.engine.tests.seed = Seed::FullProjection;
    assert!(delta.engine.view.sites.snap && delta.engine.view.sites.reorder);
    assert_eq!(delta.scene.tables(), whole.scene.tables());
    let steps = [
        "relabel", "swap", "next", "toggle", "shift", "toggle", "widen", "more", "rotate", "add",
        "next", "fewer", "swap", "grow", "shift", "widen", "relabel", "rotate", "fewer", "more",
    ];
    let mut snapping = true;
    for step in steps {
        compare(&mut delta, &mut whole, step);
        if step == "toggle" {
            snapping = !snapping;
        }
        let sides = &delta.scene.tables().sides;
        assert_eq!(!sides.snapports.is_empty(), snapping, "{step}");
        assert_eq!(!sides.snapareas.is_empty(), snapping, "{step}");
        assert!(!sides.reorders.is_empty(), "{step}");
        assert!(!sides.stacking.is_empty(), "{step}");
    }
}

const BARS: &str = r#"routes nav
  home "/"
    detail "/detail"
  notfound
component App
  state reply = "a"
  state heading = "Inbox"
  state feed = true
  state off = false
  action open
    nav = push(nav, "/detail")
  action close
    nav = back(nav)
  action type
    reply = `${reply}b`
  action rename
    heading = `${heading}!`
  action unname
    feed = !feed
  action disable
    off = !off
  view
    main navigationBack="back"
      for e in stack(nav) key=e.id
        column navigationKey=`${e.id}` navigationBar="auto" navigationScroll="feed"
          header
            button id="back" press=close
              text "Back"
            text heading role="heading" aria-level=1
            button press=type disabled=off
              text "Send"
          list id=(feed ? "feed" : "other") height=300
            for n in range(ROWS) key=n
              text `Note ${n}`
            text reply
          button "Open" press=open testId=`open-${e.name}`
          button "Type" press=type testId=`type-${e.name}`
          button "Rename" press=rename testId=`rename-${e.name}`
          button "Unname" press=unname testId=`unname-${e.name}`
          button "Disable" press=disable testId=`disable-${e.name}`
"#;

/// An edit in place reads the bars' own rows: it publishes its row alone, whatever the length
/// of the page, unless a bar shows it.
#[test]
fn an_edit_beside_native_bars_costs_the_same_in_a_page_of_any_length() {
    let work = [40, 400].map(|rows| {
        let plan = contract::compile(&BARS.replace("ROWS", &rows.to_string())).unwrap();
        let (mut delta, mut whole) = (booted(&plan), booted(&plan));
        whole.engine.tests.seed = Seed::FullProjection;
        compare(&mut delta, &mut whole, "open-home");
        let mut bars = delta.scene.tables().sides.chrome.clone();
        for step in ["rename-detail", "unname-detail", "unname-detail"] {
            compare(&mut delta, &mut whole, step);
            let now = delta.scene.tables().sides.chrome.clone();
            assert_ne!(now, bars, "{step}");
            bars = now;
        }
        let items = delta.scene.tables().sides.chrome_items.clone();
        compare(&mut delta, &mut whole, "disable-detail");
        assert_ne!(delta.scene.tables().sides.chrome_items, items);
        let work = compare(&mut delta, &mut whole, "type-detail");
        assert_eq!(delta.scene.tables().sides.chrome, bars);
        work
    });
    assert_eq!(work[0], work[1], "projected, copied and compared");
    // A release build counts nothing.
    assert!(work[0][0] > 0 || !cfg!(debug_assertions));
}

/// A caption's alignment also republishes the button around it. Without a router that button can
/// be the visit, and its bar has to stay.
#[test]
fn a_caption_edited_in_a_keyed_button_keeps_its_bar() {
    let plan = contract::compile(
        r#"component App
  state wide = false
  action widen
    wide = !wide
  view
    button press=widen navigationKey="1" testId="widen"
      text "Widen" text-align=(wide ? "right" : "left")
"#,
    )
    .unwrap();
    let viewport = Viewport {
        width: 320.,
        height: 640.,
        font: 16.,
    };
    let inputs = crate::failure_tests::test_host(viewport);
    let links = exact_core_link::dynamic(inputs.column);
    let mut engine = CoreEngine::<true, false, false>::product(&plan, 7, inputs, links).unwrap();
    engine.open("/").unwrap();
    let mut scene = exact_scene::Snapshot::default();
    let mut take = |engine: &mut CoreEngine<true, false, false>| {
        let revision = engine.take_revision().unwrap().unwrap();
        scene.apply(&revision).unwrap();
        let h = revision.header;
        let ack = Acknowledgement::new(h.session, h.revision, h.generation);
        assert_eq!(engine.acknowledge(ack), Verdict::Accepted);
        scene.tables().sides
    };
    let before = take(&mut engine);
    assert_eq!(before.chrome.len(), 1);
    let test_id = "widen".into();
    let Ok(Answered::Node(Some(node))) = engine.sync(Question::Find { test_id }) else {
        panic!("the button")
    };
    assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    let after = take(&mut engine);
    assert_ne!(after.button_faces, before.button_faces);
    assert_eq!(after.chrome, before.chrome);
}

#[test]
fn opacity_swap_does_not_copy_more_than_a_walk() {
    pager_settles(2, "i", " opacity=(i == current ? 1 : 0.6)");
}

#[test]
fn replacing_every_page_does_not_copy_more_than_a_walk() {
    for pages in [2, 91] {
        pager_settles(
            pages,
            "`k${i}-${current}`",
            "\n            text `Page ${i} day ${current}`",
        );
    }
}

fn pager_settles(pages: usize, key: &str, content: &str) {
    let width = pages * 360;
    let source = format!(
        r#"component App
  state current = 0
  state target = 0
  action position(x: number, y: number)
    target = round(x / 360)
  action commit
    current = target
  view
    scroll testId="p" width=360 height=440 overflow-x="auto" overflow-y="hidden" scroll-snap-type="x mandatory" scroll=position scrollend=commit
      row width={width} height=440 flex-shrink=0
        for i in range({pages}) key={key}
          column width=360 height=440 flex-shrink=0 scroll-snap-align="start"{content}
"#
    );
    let plan = contract::compile(&source).unwrap();
    let mut delta = boot_pager(&plan, pages, Seed::None);
    let mut whole = boot_pager(&plan, pages, Seed::FullProjection);
    let declarations = delta.engine.view.sites.repeated_reads.get();
    for offset in ["360", "0"] {
        let turn = |host: &mut Host| {
            let before = host.engine.table_work().unwrap();
            scroll_pager(host, offset);
            let bytes = present_one(host);
            let after = host.engine.table_work().unwrap();
            (
                bytes,
                after.bytes_copied - before.bytes_copied,
                after.entries_compared - before.entries_compared,
            )
        };
        let (revision, copied, compared) = turn(&mut delta);
        let (full, bytes, entries) = turn(&mut whole);
        assert_eq!(revision, full);
        assert_eq!(delta.scene.tables(), whole.scene.tables());
        assert_eq!(
            delta.engine.view.last.as_ref().unwrap().rows.image(),
            whole.engine.view.last.as_ref().unwrap().rows.image()
        );
        assert!(
            copied <= bytes && compared <= entries,
            "{pages} pages copied {copied} vs {bytes} bytes and compared {compared} vs {entries} entries"
        );
    }
    assert_eq!(delta.engine.view.sites.repeated_reads.get(), declarations);
}

fn boot_pager(plan: &Plan, pages: usize, seed: Seed) -> Host {
    let mut inputs = crate::failure_tests::test_host(Viewport {
        width: 480.,
        height: 420.,
        font: 16.,
    });
    inputs.column = exact_core_plan::StyleColumn::Ios;
    let mut engine = CoreEngine::new(plan, 7, inputs).unwrap();
    #[cfg(not(target_os = "android"))]
    engine.set_row_pairs(Some(RowPairConfig::DEFAULT));
    engine.tests.seed = seed;
    engine.open("/").unwrap();
    let mut host = Host {
        engine,
        scene: Default::default(),
        last: None,
    };
    settle(&mut host).unwrap();
    assert_eq!(host.scene.tables().sides.snapareas.len(), pages);
    host
}

fn scroll_pager(host: &mut Host, offset: &str) {
    use exact_scene::{Observed, Phase};
    let node = host.node("p");
    let h = host.scene.header;
    let generation = host.scene.item(node).unwrap().node.generation;
    let engine = &mut host.engine;
    for phase in [Phase::Changed, Phase::Completed] {
        let mut record = Observation::new(
            h.session,
            h.revision,
            h.generation,
            node,
            generation,
            1,
            Observed::Scroll as u32,
            phase as u32,
        );
        let value = offset.as_bytes().to_vec();
        record.value_count = value.len() as u32;
        assert_eq!(
            engine.post(Event::Observed { record, value }),
            Verdict::Queued
        );
        assert_eq!(engine.run(), Verdict::Accepted);
    }
}

#[test]
fn clock_and_scrollend_edits_keep_unrelated_page_rows() {
    clock_pager("", "");
}

#[test]
fn clock_and_scrollend_edits_keep_unrelated_navigation_rows() {
    clock_pager(
        "routes nav:\n  home \"/\"\n",
        " navigationKey=`${top(nav).id}` navigationBar=\"auto\"",
    );
}

fn clock_pager(routes: &str, bar: &str) {
    let mut compared = None;
    for pages in [3, 91] {
        let width = pages * 360;
        let source = format!(
            r#"{routes}component App:
  state ticks = 0
  state page = 0
  state title = 0
  state aligned = true
  action tick:
    ticks = ticks + 1
  action settle:
    page = page + 1
  action rename:
    title = title + 1
  action toggle:
    aligned = !aligned
  task clock when true key=ticks:
    after(1000, tick)
  view:
    main:
      column{bar}:
        header:
          text `Diary ${{title}}` role="heading" aria-level=1
        button "Rename" press=rename testId="rename"
        button "Toggle" press=toggle testId="toggle"
        text `Updated ${{ticks}}s ago, page ${{page}}`
        scroll testId="p" width=360 height=220 overflow-x="auto" overflow-y="hidden" scroll-snap-type="x mandatory" scrollend=settle:
          row width={width} height=220 flex-shrink=0:
            for i in range({pages}) key=i:
              text `Day ${{i}}` width=360 height=220 flex-shrink=0 scroll-snap-align=(i != 0 || aligned ? "start" : "none")
"#
        );
        let plan = contract::compile(&source).unwrap();
        let mut delta = boot_pager(&plan, pages, Seed::None);
        let mut whole = boot_pager(&plan, pages, Seed::FullProjection);
        let mut areas = pages;
        for step in ["tick", "toggle", "scrollend", "rename", "tick", "toggle"] {
            let turn = |host: &mut Host| {
                match step {
                    "tick" => {
                        assert_eq!(host.engine.clock_due(Some(1000.)), Some(Verdict::Accepted))
                    }
                    "scrollend" => scroll_pager(host, "360"),
                    button => assert_eq!(host.apply(&Op::Press(button)), "(Queued, Accepted)"),
                }
                present_one(host)
            };
            let before = delta.engine.table_work().unwrap();
            assert_eq!(turn(&mut delta), turn(&mut whole), "{step}");
            let after = delta.engine.table_work().unwrap();
            let tables = delta.scene.tables();
            assert_eq!(tables, whole.scene.tables());
            assert_eq!(
                delta.engine.view.last.as_ref().unwrap().tables,
                whole.engine.view.last.as_ref().unwrap().tables
            );
            if step == "toggle" {
                areas = if areas == pages { pages - 1 } else { pages };
            }
            assert_eq!(tables.sides.snapareas.len(), areas);
            if step == "rename" && !bar.is_empty() {
                assert!(tables
                    .sides
                    .chrome
                    .values()
                    .any(|(_, title)| title == "Diary 1"));
            }
            if matches!(step, "tick" | "scrollend") && cfg!(debug_assertions) {
                let entries = after.entries_compared - before.entries_compared;
                assert_eq!(*compared.get_or_insert(entries), entries, "{pages} pages");
                assert_eq!(after.sites_projected - before.sites_projected, 1);
                assert_eq!(after.bytes_copied, before.bytes_copied);
                assert_eq!(after.acknowledgement_visits, before.acknowledgement_visits);
            }
        }
    }
}

#[test]
fn a_label_edit_can_accompany_a_change_to_snap_padding() {
    let plan = contract::compile(
        r#"component App:
  state wide = false
  action toggle:
    wide = !wide
  view:
    column:
      button "Toggle" testId="toggle" press=toggle
      text (wide ? "Wide" : "Narrow") width=100
      scroll width=200 height=100 overflow-x="auto" overflow-y="hidden" scroll-snap-type="x mandatory" scroll-padding-left=(wide ? 16 : 8):
        text "Day" width=400 scroll-snap-align="start"
"#).unwrap();
    let mut host = boot_pager(&plan, 1, Seed::None);
    let padding = |host: &Host| {
        host.scene
            .tables()
            .sides
            .snapports
            .values()
            .next()
            .unwrap()
            .0
            .padding_left
    };
    assert_eq!(padding(&host), 8.);
    assert_eq!(host.apply(&Op::Press("toggle")), "(Queued, Accepted)");
    present_one(&mut host);
    assert_eq!(padding(&host), 16.);
}
