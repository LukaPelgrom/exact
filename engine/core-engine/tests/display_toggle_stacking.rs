//! Differential tests verifying `display: flex <-> none` preserves the `update_in_place`
//! fast path when no direct child reads `item` via `z-index`, while still restacking
//! whenever a direct child uses `z-index` (including dynamically toggled while hidden)
//! or when the parent's own stacking inputs change.

use exact_core_engine::{CoreEngine, HostInputs};
use exact_core_plan::StyleColumn;
use exact_engine_api::{Engine, Event, StyledPlatform, Verdict, Viewport};
use exact_scene::{Acknowledgement, Kind, Metrics, Revision, Snapshot, Tables};

struct WrappingMeasure;
impl StyledPlatform for WrappingMeasure {
    fn measure(&self, r: &exact_scene::text::Measurement<'_>) -> Metrics {
        let text: String = r.runs.iter().map(|run| run.text.as_ref()).collect();
        let char_w = r.paragraph.strut.font_size * 0.5;
        let line_h = (r.paragraph.strut.font_size * 1.25).ceil();
        let raw_w = (text.chars().count() as f32 * char_w).max(char_w);
        match r.width {
            exact_scene::text::AxisOffer::Definite(w) if w > 0.0 && raw_w > w => {
                let per = (w / char_w).floor().max(1.0);
                let lines = (text.chars().count() as f32 / per).ceil().max(1.0);
                Metrics::new(w, lines * line_h, (line_h * 0.8).min(lines * line_h))
            }
            _ => Metrics::new(raw_w, line_h, (line_h * 0.8).min(line_h)),
        }
    }
}

fn boot(src: &str) -> (CoreEngine, Snapshot) {
    boot_with(src, exact_core_link::dynamic(StyleColumn::Ios))
}

fn boot_with(src: &str, links: exact_core_plan::Links) -> (CoreEngine, Snapshot) {
    let plan = contract::compile(src).unwrap_or_else(|e| panic!("compile failed: {e}\n{src}"));
    let host = HostInputs {
        viewport: Viewport {
            width: 1280.0,
            height: 832.0,
            font: 14.0,
        },
        platform: Box::new(WrappingMeasure),
        column: StyleColumn::Ios,
    };
    let mut engine = CoreEngine::selected(plan, 1, host, links).expect("core engine");
    let mut snap = Snapshot::default();
    assert_eq!(engine.open("/").expect("open"), "/");
    let rev = engine.take_revision().expect("take").expect("initial");
    snap.apply(&rev).expect("apply");
    assert_eq!(
        engine.acknowledge(Acknowledgement {
            session: rev.header.session,
            generation: rev.header.generation,
            revision: rev.header.revision,
        }),
        Verdict::Accepted
    );
    (engine, snap)
}

fn press_label(engine: &mut CoreEngine, snap: &mut Snapshot, label: &str) -> Option<Revision> {
    let tables = snap.tables();
    let has_text = |id: u32| {
        tables
            .sides
            .texts
            .get(&u64::from(id))
            .is_some_and(|(_, s)| s == label)
            || tables
                .sides
                .labels
                .get(&u64::from(id))
                .is_some_and(|(_, s)| s == label)
    };
    let btn = tables
        .items
        .iter()
        .find(|it| {
            it.node.kind == Kind::Button as u32
                && (has_text(it.node.node) || it.children.iter().any(|&c| has_text(c)))
        })
        .map(|it| it.node.node)
        .unwrap_or_else(|| panic!("missing button `{label}`"));
    assert_eq!(engine.post(Event::Press { node: btn }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    let rev = engine.take_revision().expect("take")?;
    snap.apply(&rev).expect("apply");
    assert_eq!(
        engine.acknowledge(Acknowledgement {
            session: rev.header.session,
            generation: rev.header.generation,
            revision: rev.header.revision,
        }),
        Verdict::Accepted
    );
    Some(rev)
}

fn assert_tables_eq(actual: Tables, expected: Tables, ctx: &str) {
    assert_eq!(actual.roots, expected.roots, "{ctx}: roots");
    assert_eq!(actual.items, expected.items, "{ctx}: items");
    assert_eq!(
        actual.sides.stacking, expected.sides.stacking,
        "{ctx}: paint order"
    );
    assert_eq!(actual.sides.roles, expected.sides.roles, "{ctx}: roles");
}

#[test]
fn display_flex_none_without_child_z_index_uses_in_place_and_matches_fresh() {
    let contract_for = |init_open: bool| {
        format!(
            r#"component App:
  state open = {init_open}
  action toggle:
    open = !open
  view:
    row width=1280 height=832:
      column width=256 height=832 flex-shrink=0 display=(open ? "flex" : "none"):
        text "Sidebar header" font-size=14
        text "Sidebar item" font-size=13
      column flex-grow=1 flex-basis=0 min-width=0 height=832 z-index=1:
        button "Toggle" press=toggle
        text "Main wrapping body paragraph that changes line count across 1024px and 1280px container widths." font-size=14
        text "Nowrap preview" font-size=12 white-space="nowrap" line-clamp=1
"#
        )
    };

    let (mut engine, mut snap) = boot(&contract_for(true));
    let (_, fresh_closed) = boot(&contract_for(false));
    let (_, fresh_open) = boot(&contract_for(true));

    // The other pane selects paint order. A whole projection can still
    // produce a delta on the wire, so also check the work behind it.
    let tables = snap.tables();
    assert!(!tables.sides.stacking.is_empty());
    let before = engine.table_work().unwrap();
    let rev_close = press_label(&mut engine, &mut snap, "Toggle").expect("close rev");
    assert_eq!(rev_close.header.whole, 0, "expected incremental revision");
    assert_tables_eq(snap.tables(), fresh_closed.tables(), "after close");

    let rev_open = press_label(&mut engine, &mut snap, "Toggle").expect("open rev");
    assert_eq!(rev_open.header.whole, 0, "expected incremental revision");
    assert_tables_eq(snap.tables(), fresh_open.tables(), "after reopen");
    let after = engine.table_work().unwrap();
    assert_eq!(after.whole_projections, before.whole_projections);
    // A direct update copies at most the child IDs once per toggle.
    let edges: usize = tables.items.iter().map(|item| item.children.len()).sum();
    assert!(after.bytes_copied - before.bytes_copied <= 2 * 4 * edges as u64);
}

#[test]
fn display_flex_none_with_direct_child_z_index_restacks_accurately() {
    let contract_for = |init_open: bool, init_raised: bool| {
        format!(
            r#"component App:
  state open = {init_open}
  state raised = {init_raised}
  action toggle:
    open = !open
  action raise:
    raised = !raised
  view:
    row width=1280 height=832:
      column width=256 height=832 flex-shrink=0 display=(open ? "flex" : "none"):
        view height=40 z-index=(raised ? 5 : 0):
          text "Child A" font-size=13
        view height=40:
          text "Child B" font-size=13
      column flex-grow=1 flex-basis=0 min-width=0 height=832:
        button "Toggle" press=toggle
        button "Raise" press=raise
"#
        )
    };

    // Case 1: direct child already has z-index=5 when display flips flex <-> none.
    let (mut engine, mut snap) = boot(&contract_for(true, true));
    let (_, fresh_closed) = boot(&contract_for(false, true));
    let (_, fresh_open) = boot(&contract_for(true, true));
    let open = fresh_open.tables();
    let column = &open.items[1];
    let order = |node: u32| {
        open.sides
            .stacking
            .get(&u64::from(node))
            .map(|(row, _)| (row.rank, row.isolated))
    };
    assert_eq!(order(column.node.node), Some((1, 1)));
    assert_eq!(order(column.children[0]), Some((10, 0)));
    assert_eq!(order(column.children[1]), None);
    assert!(
        fresh_closed.tables().sides.stacking.is_empty(),
        "z-index on non-flex (display:none) child must not produce a paint-order row"
    );
    press_label(&mut engine, &mut snap, "Toggle").expect("close rev");
    assert_tables_eq(snap.tables(), fresh_closed.tables(), "z-index child closed");
    press_label(&mut engine, &mut snap, "Toggle").expect("open rev");
    assert_tables_eq(snap.tables(), fresh_open.tables(), "z-index child reopened");

    // Zero still establishes a stacking context. Change it while the child is hidden.
    let (mut dyn_eng, mut dyn_snap) = boot(&contract_for(true, false));
    press_label(&mut dyn_eng, &mut dyn_snap, "Toggle").expect("collapse rev");
    let _ = press_label(&mut dyn_eng, &mut dyn_snap, "Raise");
    assert_tables_eq(
        dyn_snap.tables(),
        fresh_closed.tables(),
        "raised while hidden",
    );
    press_label(&mut dyn_eng, &mut dyn_snap, "Toggle").expect("reopen rev");
    assert_tables_eq(
        dyn_snap.tables(),
        fresh_open.tables(),
        "reopened after raising while hidden",
    );
}

#[test]
fn flex_item_regains_its_rank_after_z_index_changes_in_block_flow() {
    use exact_core::style_ir::{Display, StyleValue};
    use exact_core_plan::{Declaration, StyleUnit};
    // Admission only allows block to alternate with none. Supply block at the
    // style boundary so the flex item keeps its frame throughout the test.
    const LINKS: exact_core_plan::Links = exact_core_link::dynamic(StyleColumn::Ios);
    const STYLES: StyleUnit = StyleUnit {
        parse: |plan, binding, value| match (LINKS.styles.unwrap().parse)(plan, binding, value)? {
            Declaration::Set(StyleValue::Display(Display::None)) => {
                Some(Declaration::Set(StyleValue::Display(Display::Block)))
            }
            declaration => Some(declaration),
        },
        ..*LINKS.styles.unwrap()
    };
    let links = exact_core_plan::Links {
        styles: Some(&STYLES),
        ..LINKS
    };
    let source = |raised: bool| {
        format!(
            r#"component App:
  state flex = true
  state raised = {raised}
  action toggle:
    flex = !flex
  action raise:
    raised = true
  view:
    column:
      view width=160 height=40 display=(flex ? "flex" : "none") background-color=(flex ? "red" : "blue"):
        view width=160 height=40 z-index=(raised ? 5 : "auto") background-color=(raised ? "red" : "blue")
      button "Toggle" press=toggle
      button "Raise" press=raise
"#
        )
    };
    let (mut engine, mut snap) = boot_with(&source(false), links);
    let initial = snap.tables();
    // Paint edits publish and acknowledge each step without moving the child.
    for label in ["Toggle", "Raise"] {
        let revision = press_label(&mut engine, &mut snap, label).expect("paint update");
        assert_eq!(revision.header.whole, 0);
        assert_eq!(snap.tables().items, initial.items);
    }
    assert_eq!(snap.tables().sides.stacking, initial.sides.stacking);
    press_label(&mut engine, &mut snap, "Toggle").expect("restack");
    let (_, fresh) = boot(&source(true));
    let child = initial.items[1].children[0];
    let rank = |tables: &Tables| {
        tables
            .sides
            .stacking
            .get(&u64::from(child))
            .map(|(row, _)| row.rank)
    };
    assert_eq!(rank(&initial), None);
    assert_eq!(rank(&snap.tables()), Some(10));
    assert_tables_eq(
        snap.tables(),
        fresh.tables(),
        "flex after raising in block flow",
    );
}
