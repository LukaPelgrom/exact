//! End-to-end post-unmount heap reclamation and remount parity for `CoreEngine`.

use exact_core_engine::{CoreEngine, HostInputs};
use exact_engine_api::{
    Acknowledgement, Answered, Engine, Event, Metrics, Question, ScrollMotion, StyledPlatform,
    Verdict, Viewport,
};
use exact_scene::Snapshot;
use std::rc::Rc;

#[path = "../../core/tests/support/live_alloc.rs"]
mod live_alloc;
use live_alloc::live_stats;

struct FixedPlatform;

impl StyledPlatform for FixedPlatform {
    fn measure(&self, r: &exact_scene::text::Measurement<'_>) -> Metrics {
        let chars: usize = r.runs.iter().map(|run| run.text.chars().count()).sum();
        Metrics::new((chars as f32 * 8.0).max(24.0), 16.0, 12.0)
    }
}

fn host_inputs() -> HostInputs {
    HostInputs {
        viewport: Viewport {
            width: 1280.0,
            height: 800.0,
            font: 14.0,
        },
        platform: Box::new(FixedPlatform),
        column: exact_core_plan::StyleColumn::Web,
    }
}

fn settle(engine: &mut CoreEngine, snapshot: &mut Snapshot) {
    while let Some(rev) = engine.take_revision().unwrap() {
        snapshot.apply(&rev).expect("revision applies cleanly");
        let h = rev.header;
        let ack = Acknowledgement::new(h.session, h.revision, h.generation);
        assert_eq!(engine.acknowledge(ack), Verdict::Accepted);
    }
    engine.forget_turns(u64::MAX);
}

fn find(engine: &mut CoreEngine, test_id: &str) -> u32 {
    match engine
        .sync(Question::Find {
            test_id: test_id.into(),
        })
        .unwrap()
    {
        Answered::Node(Some(n)) => n,
        other => panic!("missing testId {test_id}: {other:?}"),
    }
}

fn press(engine: &mut CoreEngine, snapshot: &mut Snapshot, test_id: &str) {
    let node = find(engine, test_id);
    assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    assert_eq!(engine.run(), Verdict::Idle);
    settle(engine, snapshot);
}

const APP_SOURCE: &str = r##"type RowItem = {
  id: number,
  colA: string,
  colB: string,
  body: string,
}

component App:
  state open = false
  state tick = 0
  state gen = 0
  derive rows = open ? range(700).map(i => RowItem(
    id=gen * 10000 + i,
    colA=`${i + 1}`,
    colB=`${i + 2}`,
    body=`row ${gen}:${i} payload text representing an expanded detail line`
  )) : []

  action openPanel:
    gen = tick + 1
    open = true

  action closePanel:
    open = false

  action bumpTick:
    tick = tick + 1

  view:
    row width=1280 height=800 background-color="#09090b":
      column width=220 padding=8 gap=4:
        row gap=4:
          button press=openPanel testId="open" padding=6:
            text "Open" color="#ffffff"
          button press=closePanel testId="close" padding=6:
            text "Close" color="#ffffff"
          button press=bumpTick testId="tick" padding=6:
            text `Tick ${tick}` color="#ffffff"
        for s in range(20) key=s:
          row padding=4 gap=6:
            text `Item ${s}` font-size=12 color="#e4e4e7"
            text `${tick}` font-size=11 color="#71717a"
      column flex-grow=1 padding=10 gap=8:
        text `Status gen=${gen} tick=${tick}` font-size=14 color="#f4f4f5"
        if open:
          scroll height=600 testId="panel_scroll":
            for item in rows key=item.id:
              row padding=4 gap=8 background-color="#18181b":
                text item.colA width=40 font-size=12 color="#71717a"
                text item.colB width=40 font-size=12 color="#71717a"
                text item.body font-size=12 color="#d4d4d8"
"##;

#[test]
fn unmount_reclaims_engine_and_publisher_heap_with_remount_parity() {
    let plan = Rc::new(contract::compile(APP_SOURCE).expect("compile app"));
    let mut engine = CoreEngine::new(&plan, 1, host_inputs()).expect("new engine");
    engine.open("/").expect("open");
    let mut snapshot = Snapshot::default();
    settle(&mut engine, &mut snapshot);
    let cold_nodes = snapshot.tables().items.len();
    let (cold_bytes, cold_allocs) = live_stats();

    let mut idle_retained = Vec::new();
    for cycle in 0..3 {
        press(&mut engine, &mut snapshot, "open");
        let mounted_nodes = snapshot.tables().items.len();
        assert!(
            mounted_nodes > cold_nodes + 2_500,
            "expected > 2,500 burst nodes mounted, got {mounted_nodes} vs cold {cold_nodes}"
        );
        let (peak_bytes, peak_allocs) = live_stats();
        let peak_byte_growth = peak_bytes - cold_bytes;
        let peak_alloc_growth = peak_allocs - cold_allocs;

        if cycle == 0 {
            let scroll = find(&mut engine, "panel_scroll");
            assert_eq!(
                engine.post(Event::Scroll {
                    node: scroll,
                    motion: ScrollMotion::By(240.0),
                    position: None,
                }),
                Verdict::Queued
            );
            assert_eq!(engine.run(), Verdict::Accepted);
            settle(&mut engine, &mut snapshot);
        }

        press(&mut engine, &mut snapshot, "close");
        assert_eq!(snapshot.tables().items.len(), cold_nodes);
        press(&mut engine, &mut snapshot, "tick");

        let (idle_bytes, idle_allocs) = live_stats();
        let retained_bytes = idle_bytes - cold_bytes;
        let retained_allocs = idle_allocs - cold_allocs;

        assert!(
            retained_bytes * 100 < peak_byte_growth * 15,
            "cycle {cycle}: retained {retained_bytes} B above cold idle (peak growth {peak_byte_growth} B)"
        );
        assert!(
            retained_allocs * 100 < peak_alloc_growth * 8,
            "cycle {cycle}: retained {retained_allocs} allocs above cold idle (peak growth {peak_alloc_growth} allocs)"
        );
        idle_retained.push((retained_bytes, retained_allocs));
    }

    eprintln!("Engine bytes and allocations above cold idle per cycle {idle_retained:?}");
    assert!(
        (idle_retained[2].0 - idle_retained[1].0).abs() <= 65_536,
        "retained bytes crept across cycles: {idle_retained:?}"
    );
    assert!(
        (idle_retained[2].1 - idle_retained[1].1).abs() <= 32,
        "retained allocs crept across cycles: {idle_retained:?}"
    );

    // Only reused slots need a host number index. Keeping those pages after
    // unmount would add two sets of page allocations to the initial cycle.
    for &(_, allocations) in &idle_retained[1..] {
        assert!(
            allocations <= idle_retained[0].1 + 32,
            "reused slots retained their indexes: {idle_retained:?}"
        );
    }

    // The control reaches the same generation without ever mounting the earlier rows.
    press(&mut engine, &mut snapshot, "open");
    let mut fresh = CoreEngine::new(&plan, 1, host_inputs()).expect("fresh engine");
    fresh.open("/").expect("open fresh");
    let mut fresh_snap = Snapshot::default();
    settle(&mut fresh, &mut fresh_snap);
    for _ in 0..3 {
        press(&mut fresh, &mut fresh_snap, "tick");
    }
    press(&mut fresh, &mut fresh_snap, "open");

    let cur_tables = snapshot.tables();
    let fresh_tables = fresh_snap.tables();
    assert_eq!(cur_tables, engine.project_tables().unwrap().unwrap());
    assert_eq!(cur_tables.items.len(), fresh_tables.items.len());
    assert_eq!(cur_tables.sides.texts.len(), fresh_tables.sides.texts.len());
    assert!(cur_tables.sides.texts.len() >= 2_100);
    // Host numbers can differ after reuse. Compare the text at every position in preorder.
    fn text(tables: &exact_scene::Tables, id: u32) -> Option<&str> {
        tables
            .sides
            .texts
            .get(&u64::from(id))
            .map(|(_, s)| s.as_str())
    }
    for (current, first) in cur_tables.items.iter().zip(&fresh_tables.items) {
        assert_eq!(
            text(&cur_tables, current.node.node),
            text(&fresh_tables, first.node.node)
        );
    }
}

const VIRTUALIZED_SCROLL_SOURCE: &str = r##"type Msg = {
  id: number,
  title: string,
  body: string,
}

component App:
  state rows = range(300).map(i => Msg(
    id=i,
    title=`Row ${i}`,
    body=`Virtualized row payload ${i} for incremental window shift parity`
  ))

  view:
    column width=640 height=480:
      list virtualized=true listStyle="none" estimated-item-height=40 testId="vlist" width="100%" height=480:
        for m in rows key=`r-${m.id}`:
          column height=40 padding=4:
            text m.title font-size=12
            text m.body font-size=11
"##;

#[test]
fn virtualized_window_shift_matches_whole_walk_parity() {
    let plan = Rc::new(contract::compile(VIRTUALIZED_SCROLL_SOURCE).expect("compile vlist"));
    let mut engine = CoreEngine::new(&plan, 2, host_inputs()).expect("new vlist engine");
    engine.open("/").expect("open vlist");
    let mut snapshot = Snapshot::default();
    settle(&mut engine, &mut snapshot);
    let list_node = find(&mut engine, "vlist");

    let whole = engine.table_work().unwrap().whole_projections;
    for offset in (1..=16)
        .chain((0..16).rev())
        .map(|step| step as f64 * 160.0)
    {
        assert_eq!(
            engine.post(Event::Scroll {
                node: list_node,
                motion: ScrollMotion::Offset(offset),
                position: None,
            }),
            Verdict::Queued
        );
        assert_eq!(engine.run(), Verdict::Accepted);
        settle(&mut engine, &mut snapshot);
        assert_eq!(
            engine.table_work().unwrap().whole_projections,
            whole,
            "walk at {offset}"
        );
        assert_eq!(
            snapshot.tables(),
            engine.project_tables().unwrap().unwrap(),
            "structural window shift diverged from full walk at offset {offset}"
        );
    }
}
