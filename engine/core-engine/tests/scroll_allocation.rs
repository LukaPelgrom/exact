//! Allocation bounds for routing scroll input and publishing list rows.
use exact_core_engine::{CoreEngine, HostInputs};
use exact_engine_api::*;
use exact_scene::{Item, Node, Producer, Tables, Text};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

struct Counting;
thread_local! {
    static ALLOCATIONS: Cell<Option<usize>> = const { Cell::new(None) };
}
fn counted() {
    let _ = ALLOCATIONS.try_with(|c| c.set(c.get().map(|n| n + 1)));
}
// SAFETY: every call forwards to the system allocator unchanged.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        counted();
        System.alloc(layout)
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        System.dealloc(ptr, layout)
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        counted();
        System.realloc(ptr, layout, size)
    }
}
#[global_allocator]
static COUNTING: Counting = Counting;

struct Fixed;
impl StyledPlatform for Fixed {
    fn measure(&self, _: &exact_scene::text::Measurement<'_>) -> Metrics {
        Metrics::new(20., 10., 8.)
    }
}

fn source(tab: &str) -> String {
    format!(
        "routes nav\n  {tab}home \"/\"\n    item \"/item/:id\"\n  {tab}away \"/away\"\n  notfound\ncomponent App\n  action open\n    nav = push(nav, \"/item/1\")\n  action pick(name: string)\n    nav = select(nav, name)\n  view\n    main navigationKey=`${{top(nav).id}}`\n      button press=open testId=\"open\"\n        text \"open\"\n      button press=pick(\"home\") testId=\"home\"\n        text \"home\"\n      button press=pick(\"away\") testId=\"away\"\n        text \"away\"\n      for t in nav.tabs key=t.name\n        for e in t.stack key=e.id\n          column navigationKey=`${{e.id}}`\n            if e.name == \"home\"\n              list height=40 overflow-y=\"auto\" testId=\"rows\"\n                text \"row\"\n"
    )
}

/// The same list on a page with no router.
const PLAIN: &str = "component App\n  view\n    main\n      list height=40 overflow-y=\"auto\" testId=\"rows\"\n        text \"row\"\n";

fn find(engine: &mut CoreEngine, id: &str) -> u32 {
    let question = Question::Find { test_id: id.into() };
    match engine.sync(question) {
        Ok(Answered::Node(Some(node))) => node,
        other => panic!("{id}: {other:?}"),
    }
}

fn settle(engine: &mut CoreEngine) {
    while let Some(revision) = engine.take_revision().unwrap() {
        let h = revision.header;
        let shown = Acknowledgement::new(h.session, h.revision, h.generation);
        assert_eq!(engine.acknowledge(shown), Verdict::Accepted);
    }
}

fn open(source: &str) -> CoreEngine {
    open_for(source, exact_kernel_style::style::metrics::Column::Web)
}

fn open_for(source: &str, column: exact_kernel_style::style::metrics::Column) -> CoreEngine {
    let plan = contract::compile(source).unwrap();
    let host = HostInputs {
        viewport: Viewport {
            width: 320.,
            height: 640.,
            font: 16.,
        },
        platform: Box::new(Fixed),
        column,
    };
    let mut engine = CoreEngine::new(&plan, 7, host).unwrap();
    engine.open("/").unwrap();
    engine
}

/// The allocations of one scroll turn of the page's list, after `presses` are presented.
fn scroll(source: &str, presses: &[&str], verdict: Verdict) -> usize {
    let mut engine = open(source);
    settle(&mut engine);
    for id in presses {
        let node = find(&mut engine, id);
        engine.post(Event::Press { node });
        assert_eq!(engine.run(), Verdict::Accepted);
    }
    settle(&mut engine);
    let node = find(&mut engine, "rows");
    // The first turns apply what the last revisions left behind and give the turn list room.
    let mut made = 0;
    for _ in 0..8 {
        engine.forget_turns(u64::MAX);
        let event = Event::Scroll {
            node,
            motion: ScrollMotion::Offset(0.),
            position: None,
        };
        ALLOCATIONS.with(|c| c.set(Some(0)));
        engine.post(event);
        let answered = engine.run();
        made = ALLOCATIONS.with(|c| c.replace(None)).unwrap();
        assert_eq!(answered, verdict);
    }
    made
}

#[test]
fn a_clean_scroll_allocates_nothing_for_what_was_visited() {
    let plain = scroll(PLAIN, &[], Verdict::Accepted);
    let mut read = Vec::new();
    for visits in [1, 8, 64] {
        let pushed = vec!["open"; visits];
        // A list of the selected tab under its pushed pages, of the selected tab beside
        // another's, and of a router that declares no tab.
        read.push(scroll(&source("tab "), &pushed, Verdict::Dropped));
        let beside = [&["away"], &*pushed, &["home"]].concat();
        read.push(scroll(&source("tab "), &beside, Verdict::Accepted));
        read.push(scroll(&source(""), &pushed, Verdict::Dropped));
    }
    println!("{plain} without a router; by visits {read:?}");
    let accepted = |at: usize| at % 3 == 1;
    let dropped: Vec<_> = (0..9)
        .filter(|at| !accepted(*at))
        .map(|at| read[at])
        .collect();
    assert!(dropped.iter().all(|n| *n <= plain), "{plain}: {read:?}");
    let taken: Vec<_> = (0..9)
        .filter(|at| accepted(*at))
        .map(|at| read[at])
        .collect();
    assert!(taken.iter().all(|n| *n == plain), "{plain}: {read:?}");
}

fn rows(count: u32) -> Tables {
    row_window(1..=count)
}

fn row_window(range: core::ops::RangeInclusive<u32>) -> Tables {
    let mut tables = Tables {
        roots: vec![1],
        ..Tables::default()
    };
    let mut add = |node, children| {
        tables.items.push(Item {
            node: Node {
                node,
                generation: 1,
                ..Node::default()
            },
            children,
        })
    };
    add(1, range.clone().map(|i| i * 2).collect());
    for i in range {
        let node = i * 2 + 1;
        add(node - 1, vec![node]);
        add(node, vec![]);
        tables.sides.texts.insert(
            node.into(),
            (
                Text {
                    node,
                    ..Text::default()
                },
                format!("✉ {i}"),
            ),
        );
    }
    tables
}

#[test]
fn ordered_rows_need_no_hit_allocations_or_per_row_walk_buffers() {
    use exact_scene::{PaintOrder, Side};

    for ranked in [false, true] {
        let mut tables = rows(1024);
        if ranked {
            <PaintOrder as Side>::of_mut(&mut tables.sides)
                .insert(2048, (PaintOrder::new(2048, 1, 0, 0), String::new()));
        }
        let mut producer = Producer::new(1, 1).unwrap();
        producer.walked(tables).unwrap().unwrap();
        let scene = producer.snapshot();

        ALLOCATIONS.with(|c| c.set(Some(0)));
        let hit = scene.hit(0., 0., &|_| (0., 0.));
        let hits = ALLOCATIONS.with(|c| c.replace(Some(0))).unwrap();
        let painted = scene.paint_order();
        let paint = ALLOCATIONS.with(|c| c.replace(Some(0))).unwrap();
        let read = scene.reading_order();
        let reading = ALLOCATIONS.with(|c| c.replace(None)).unwrap();
        assert_eq!(hit, None);
        assert_eq!(painted, read);
        assert_eq!(read.len(), 2049);
        assert_eq!(hits, 0);
        assert!(
            paint <= 4 && reading <= 4,
            "paint {paint}, reading {reading}"
        );
    }
}

#[test]
fn retiring_a_window_packs_removals_without_per_node_allocations() {
    fn retire(count: u32) -> usize {
        let mut producer = Producer::new(1, 1).unwrap();
        let whole = producer.next(rows(count)).unwrap().unwrap();
        producer
            .acknowledge(&exact_scene::Acknowledgement::new(
                1,
                whole.header.revision,
                1,
            ))
            .unwrap();
        let next = rows(64);
        ALLOCATIONS.with(|c| c.set(Some(0)));
        let delta = producer.next(next).unwrap().unwrap();
        let allocated = ALLOCATIONS.with(|c| c.replace(None)).unwrap();
        assert_eq!(delta.removals.len(), 2 * (count as usize - 64));
        assert_eq!(delta.nodes.len(), 1);
        allocated
    }

    let small = retire(128);
    let large = retire(1024);
    println!("retire 128 rows: {small}, 1024 rows: {large}");
    assert!(large <= small + 8);
}

#[test]
fn applying_frame_changes_to_a_window_allocates_nothing() {
    let mut producer = Producer::new(1, 1).unwrap();
    let mut consumer = exact_scene::Snapshot::default();
    let whole = producer.next(rows(32)).unwrap().unwrap();
    consumer.apply(&whole).unwrap();
    producer
        .acknowledge(&exact_scene::Acknowledgement::new(1, 1, 1))
        .unwrap();
    let mut moved = rows(32);
    for row in moved.items.iter_mut().skip(1).step_by(2) {
        row.node.y += 10.0;
    }
    let delta = producer.next(moved.clone()).unwrap().unwrap();
    assert_eq!(delta.nodes.len(), 32);
    ALLOCATIONS.with(|c| c.set(Some(0)));
    let applied = consumer.apply(&delta);
    let allocated = ALLOCATIONS.with(|c| c.replace(None)).unwrap();
    applied.unwrap();
    assert_eq!(consumer.tables(), moved);
    assert_eq!(allocated, 0);
}

#[test]
fn packing_a_window_allocates_for_arenas_instead_of_each_child_list_and_string() {
    fn pack(count: u32, clone_children: bool, clone_text: bool) -> usize {
        let tables = rows(count);
        let before = tables.clone();
        let mut producer = Producer::new(1, 1).unwrap();
        ALLOCATIONS.with(|c| c.set(Some(0)));
        if clone_children {
            for item in &tables.items {
                std::hint::black_box(item.children.clone());
            }
        }
        if clone_text {
            for (_, text) in tables.sides.texts.values() {
                std::hint::black_box(text.clone());
            }
        }
        let whole = producer.next(tables).unwrap().unwrap();
        let made = ALLOCATIONS.with(|c| c.replace(None)).unwrap();
        assert_eq!(Tables::of(&whole).unwrap(), before);
        made
    }

    let window = pack(128, false, false);
    let long = pack(1024, false, false);
    println!("128 rows: {window}, 1024 rows: {long}");
    let bounded = |n: usize| n <= window + 8;
    assert!(bounded(long));
    assert!(!bounded(pack(1024, true, false)));
    assert!(!bounded(pack(1024, false, true)));
}

#[cfg(exact_native)]
#[test]
fn packing_a_list_change_adds_only_arena_storage_to_the_cost_of_applying_it() {
    let mut producer = Producer::new(1, 1).unwrap();
    let mut consumer = exact_scene::Snapshot::default();
    let mut base = Box::new(rows(0));
    let whole = producer.walked((*base).clone()).unwrap().unwrap();
    consumer.apply(&whole).unwrap();
    producer
        .acknowledge(&exact_scene::Acknowledgement {
            session: 1,
            generation: 1,
            revision: 1,
        })
        .unwrap();
    let staged = rows(1024);
    let children = staged.items[0].children.as_ptr();
    let expected = staged.clone();
    ALLOCATIONS.with(|c| c.set(Some(0)));
    let delta = producer
        .publish_projected_delta(
            &mut base,
            staged,
            |next| {
                (
                    next.items.iter().collect(),
                    std::mem::take(&mut next.sides),
                    vec![],
                )
            },
            |_, _| {},
            |held, mut next, rows, _| {
                next.sides = rows;
                **held = next;
                Ok(())
            },
        )
        .unwrap()
        .unwrap();
    let published = ALLOCATIONS.with(|c| c.replace(Some(0))).unwrap();
    consumer.apply(&delta).unwrap();
    let applied = ALLOCATIONS.with(|c| c.replace(None)).unwrap();
    println!("publish {published}, apply {applied}");
    assert!(published <= applied + 32);
    assert_eq!(base.items[0].children.as_ptr(), children);
    assert_eq!(*base, expected);
    assert_eq!(consumer.tables(), expected);
}

#[cfg(exact_native)]
#[test]
fn moving_keyed_boxes_share_the_scene_diff_storage() {
    let mut engine = open(
        r#"component App:
  state t = 0
  action move:
    t = 1 - t
  view:
    column position="relative":
      button press=move testId="move":
        text "Move"
      for i in range(257) key=i:
        box position="absolute" left=0 top=0 width=4 height=4 background-color="red" translate=`${i + t}px ${-t}px`
"#,
    );
    settle(&mut engine);
    let node = find(&mut engine, "move");
    let mut order = Vec::new();
    for t in [1, 0, 1] {
        assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
        assert_eq!(engine.run(), Verdict::Accepted);
        ALLOCATIONS.with(|c| c.set(Some(0)));
        let rev = engine.take_revision().unwrap().unwrap();
        let made = ALLOCATIONS.with(|c| c.replace(None)).unwrap();
        assert!(rev.nodes.is_empty() && rev.paints.is_empty());
        #[cfg(exact_positions)]
        {
            assert_eq!(rev.positions.len(), 257);
            assert!(rev.transforms.is_empty() && rev.removals.is_empty());
            if order.is_empty() {
                order.extend(rev.positions.iter().map(|p| p.node));
            }
            for (i, p) in rev.positions.iter().enumerate() {
                assert_eq!(p.node, order[i]);
                assert_eq!((p.tx, p.ty), (i as f32 + t as f32, -(t as f32)));
            }
        }
        #[cfg(not(exact_positions))]
        {
            assert_eq!(rev.transforms.len() + rev.removals.len(), 257);
            assert_eq!(rev.removals.len(), usize::from(t == 0));
            if order.is_empty() {
                order.extend(rev.transforms.iter().map(|row| row.node));
            }
            if t == 0 {
                assert_eq!(rev.removals[0].key, u64::from(order[0]));
            }
            for (i, row) in rev.transforms.iter().enumerate() {
                assert_eq!(row.node, order[i + rev.removals.len()]);
                assert_eq!((row.tx, row.ty), ((i + 1) as f32, -(t as f32)));
            }
        }
        let h = rev.header;
        assert_eq!(
            engine.acknowledge(Acknowledgement::new(h.session, h.revision, h.generation)),
            Verdict::Accepted
        );
        assert!(made < 257, "{made} allocations for 257 updates");
    }
}

#[cfg(exact_native)]
#[test]
fn editing_a_label_after_a_list_rebind_does_not_copy_host_numbers() {
    fn measure(count: usize) -> usize {
        let source = r#"component App
  state shift = 0
  state n = 0
  action swap
    shift = shift + 2000
  action bump
    n = n + 1
  view
    column
      button testId="swap" press=swap
        text "swap"
      button testId="bump" press=bump
        for j in range(1) key=j + shift
          text n.toString()
      for i in range(SIZE) key=i + shift
        text i.toString()
"#
        .replace("SIZE", &count.to_string());
        let plan = contract::compile(&source).unwrap();
        let mut engine = CoreEngine::new(
            &plan,
            7,
            HostInputs {
                viewport: Viewport {
                    width: 320.,
                    height: 640.,
                    font: 16.,
                },
                platform: Box::new(Fixed),
                column: exact_kernel_style::style::metrics::Column::Web,
            },
        )
        .unwrap();
        engine.open("/").unwrap();
        settle(&mut engine);
        let mut press = |id: &str| {
            let node = find(&mut engine, id);
            assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
            assert_eq!(engine.run(), Verdict::Accepted);
            ALLOCATIONS.with(|c| c.set(Some(0)));
            let rev = engine.take_revision().unwrap().unwrap();
            let made = ALLOCATIONS.with(|c| c.replace(None)).unwrap();
            let h = rev.header;
            assert_eq!(
                engine.acknowledge(Acknowledgement::new(h.session, h.revision, h.generation)),
                Verdict::Accepted
            );
            (rev, made)
        };
        // Replace enough windows that even the edited label occupies a reused slot.
        press("swap");
        press("swap");
        let (window, _) = press("swap");
        let reused = window
            .nodes
            .iter()
            .filter(|row| row.node > exact_core::slot::SLOT_LIMIT)
            .count();
        assert!(reused >= count, "{reused} reused for {count} rows");
        let (first, _) = press("bump");
        let (rev, made) = press("bump");
        assert_eq!(rev.header.whole, 0);
        assert_eq!(rev.texts.len(), 1);
        assert!(rev.texts[0].node > exact_core::slot::SLOT_LIMIT);
        assert_eq!(rev.texts[0].node, first.texts[0].node);
        assert_eq!(rev.utf8, b"2");
        made
    }
    let short = measure(32);
    let long = measure(1024);
    println!("edit after 32 rows: {short}, 1024 rows: {long}");
    assert!(long <= short + 8);
}

#[test]
fn numeric_rows_do_not_allocate_a_size_table_per_record() {
    let source = r#"type Row = {
  cells: number[],
}
component App:
  state count = 0
  derive rows = range(count).map(i => Row(cells=range(100).map(j => i * 100 + j)))
  derive last = match rows.at(count - 1) { case some(row) => match row.cells.at(99) { case some(c) => c, case none => 0 }, case none => 0 }
  action load(n: number):
    count = n
  view:
    column:
      button press=load(10) testId="few":
        text "Few"
      button press=load(100) testId="many":
        text "Many"
      text `${rows.length}` testId="count"
      text `${last}` testId="last"
"#;
    let mut engine = open(source);
    let mut scene = exact_scene::Snapshot::default();
    let present = |engine: &mut CoreEngine, scene: &mut exact_scene::Snapshot| {
        let revision = engine.take_revision().unwrap().unwrap();
        scene.apply(&revision).unwrap();
        let h = revision.header;
        let ack = Acknowledgement::new(h.session, h.revision, h.generation);
        assert_eq!(engine.acknowledge(ack), Verdict::Accepted);
        engine.forget_turns(u64::MAX);
    };
    present(&mut engine, &mut scene);
    let count = find(&mut engine, "count");
    let last = find(&mut engine, "last");
    let mut load = |button, rows: usize| {
        let node = find(&mut engine, button);
        assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
        ALLOCATIONS.with(|c| c.set(Some(0)));
        let verdict = engine.run();
        let made = ALLOCATIONS.with(|c| c.replace(None)).unwrap();
        assert_eq!(verdict, Verdict::Accepted);
        present(&mut engine, &mut scene);
        assert_eq!(scene.row::<Text>(count).unwrap().1, rows.to_string());
        assert_eq!(
            scene.row::<Text>(last).unwrap().1,
            (rows * 100 - 1).to_string()
        );
        made
    };
    let few = load("few", 10);
    let many = load("many", 100);
    println!("numeric rows allocations ten={few} hundred={many}");
    assert!(many <= few + 6 * 90, "ten rows {few}, one hundred {many}");
}

#[cfg(not(exact_core_no_std))]
#[test]
fn display_metadata_reads_role_tokens_without_copying_each_one() {
    let source = r#"component App:
  view:
    column:
      column(role="log", testId="direct")
      column(role="region log", testId="second")
      column(role="region catalog", testId="other")
      for i in range(96) key=i:
        button(height=24):
          text(`Select ${i}`)
"#;
    let mut bare = open(source);
    let mut display = open(source);
    ALLOCATIONS.with(|c| c.set(Some(0)));
    let baseline = bare.take_revision().unwrap().unwrap();
    let scene = ALLOCATIONS.with(|c| c.replace(Some(0))).unwrap();
    let (revision, metadata) = display.take_revision_with_display(None).unwrap().unwrap();
    let both = ALLOCATIONS.with(|c| c.replace(None)).unwrap();
    assert_eq!(
        Tables::of(&revision).unwrap(),
        Tables::of(&baseline).unwrap()
    );
    let log = |id| {
        metadata
            .nodes
            .values()
            .find(|m| m.test_id.as_deref() == Some(id))
            .unwrap()
            .role_log
    };
    assert!(log("direct") && log("second") && !log("other"));
    let count = metadata.nodes.len();
    assert!(count >= 192);
    assert!(
        both <= scene + count / 3,
        "{both} with display, {scene} without, {count} nodes"
    );
}

#[test]
fn replacements_without_listitem_roles_skip_pairing_allocations() {
    use exact_scene::{row_pairs::collect_from_revision, Acknowledgement, Authored, Role};
    let held = rows(32);
    let mut next = held.clone();
    next.items[1].node.generation += 1;
    next.sides.roles.insert(
        2,
        (Authored::new(2, Role::Dialog as u32, 0, 0), String::new()),
    );
    let mut producer = Producer::new(1, 1).unwrap();
    producer.next(held.clone()).unwrap().unwrap();
    producer
        .acknowledge(&Acknowledgement::new(1, 1, 1))
        .unwrap();
    let delta = producer.next(next).unwrap().unwrap();
    assert_eq!(
        (delta.nodes.len(), delta.removals.len(), delta.roles.len()),
        (1, 1, 1)
    );
    ALLOCATIONS.with(|c| c.set(Some(0)));
    let pairs = collect_from_revision(&held, &delta, &[1], None);
    let allocated = ALLOCATIONS.with(|c| c.replace(None)).unwrap();
    assert!(pairs.is_empty());
    assert_eq!(allocated, 0);
}

#[test]
fn pairing_two_rows_allocates_only_the_result() {
    use exact_scene::{row_pairs::collect_from_revision, Authored, Replace, Role};
    let mut held = row_window(1..=32);
    let mut next = row_window(3..=34);
    for (scene, start) in [(&mut held, 2u32), (&mut next, 66)] {
        for id in [start, start + 2] {
            scene.sides.roles.insert(
                id.into(),
                (
                    Authored::new(id, Role::Listitem as u32, 0, 0),
                    String::new(),
                ),
            );
        }
    }
    let mut producer = Producer::new(1, 1).unwrap();
    producer.next(held.clone()).unwrap().unwrap();
    producer
        .acknowledge(&Acknowledgement::new(1, 1, 1))
        .unwrap();
    let delta = producer.next(next).unwrap().unwrap();
    let positions = [(1, 0), (2, 1), (3, 2), (4, 3), (5, 4)];
    ALLOCATIONS.with(|c| c.set(Some(0)));
    let pairs = collect_from_revision(&held, &delta, &[1], Some(&positions));
    let allocated = ALLOCATIONS.with(|c| c.replace(None)).unwrap();
    assert_eq!(pairs, [Replace::new(66, 2), Replace::new(68, 4)]);
    assert_eq!(allocated, 1);
}

#[cfg(feature = "typed-drag")]
#[test]
fn a_stationary_drag_reuses_the_preview_path() {
    let mut engine = open(
        r#"component App:
  state active = false
  state members: string[] = ["b"]
  action enter:
    active = true
  view:
    column:
      link href="/item" draggable=true dataTransfer=DataTransfer(text="Card", type="x-exact/card", data="a É") testId="card":
        text "Card"
      view dropAccept="x-exact/card" drop=enter dropReject=members dragenter=enter testId="tile":
        text "Target"
"#,
    );
    settle(&mut engine);
    let card = find(&mut engine, "card");
    let tile = find(&mut engine, "tile");
    let source = engine.drag_source(card).unwrap();
    let receiver = engine.drop_receiver(tile).unwrap();
    assert!(receiver.accepts(&source));
    let mut drag = engine.begin_drag(&source).unwrap().unwrap();
    let path = [(receiver, [11., 24., 4., 5.])];
    for _ in 0..2 {
        engine.preview_drag(&mut drag, &path).unwrap();
    }
    ALLOCATIONS.with(|c| c.set(Some(0)));
    engine.preview_drag(&mut drag, &path).unwrap();
    assert_eq!(ALLOCATIONS.with(|c| c.replace(None)), Some(0));
    engine.end_drag(drag).unwrap();
}

#[test]
fn windows_reuse_validation_only_for_the_decoded_table_mask() {
    use exact_core_engine::ExactApp;
    use exact_plan::{input::PlanInput, table_id};

    let bytes = contract::compile(PLAIN).unwrap().encode();
    let decoded = PlanInput::decode::<{ table_id::ALL_MASK }>(&bytes).unwrap();
    let app = ExactApp::new(decoded);
    for _ in 0..2 {
        let window = app.plan_input();
        assert!(std::sync::Arc::ptr_eq(app.plan(), window.plan()));
        // A fresh validation allocates the site depth table even on a small plan.
        ALLOCATIONS.set(Some(0));
        window.view().validated::<{ table_id::ALL_MASK }>().unwrap();
        assert_eq!(ALLOCATIONS.take(), Some(0));
        assert!(window.view().validated::<0>().is_err());
    }
}

#[cfg(all(exact_native, exact_positions))]
#[test]
fn position_block_keeps_the_published_base_through_retry_and_resize() {
    let mut engine = open(
        r#"component App:
  state t = 0
  state n = 5
  action move:
    t = 1 - t
  action resize:
    n = 7
  view:
    column position="relative":
      button press=move testId="move":
        text "Move"
      button press=resize testId="resize":
        text "Resize"
      for i in range(n) key=i:
        box position="absolute" left=1 top=2 width=9 height=8 background-color="red" translate=`${i + t}px ${-t}px`
"#,
    );
    let mut scene = exact_scene::Snapshot::default();
    let take = |engine: &mut CoreEngine| engine.take_revision().unwrap().unwrap();
    let receipt = |r: &exact_scene::Revision| {
        let h = r.header;
        Acknowledgement::new(h.session, h.revision, h.generation)
    };
    let press = |engine: &mut CoreEngine, node| {
        assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
        assert_eq!(engine.run(), Verdict::Accepted);
    };
    let initial = take(&mut engine);
    scene.apply(&initial).unwrap();
    assert_eq!(engine.acknowledge(receipt(&initial)), Verdict::Accepted);
    let ranks = scene.rows::<exact_scene::PaintOrder>().clone();
    assert!(!ranks.is_empty());
    let step = find(&mut engine, "move");
    let resize = find(&mut engine, "resize");
    press(&mut engine, step);
    let moved = take(&mut engine);
    assert_eq!(moved.positions.len(), 5);
    assert!(moved.transforms.is_empty() && moved.removals.is_empty());
    press(&mut engine, step);
    assert!(engine.take_revision().unwrap().is_none());
    scene.apply(&moved).unwrap();
    for (i, row) in moved.positions.iter().enumerate() {
        let t = scene.row::<exact_scene::Transform>(row.node).unwrap().0;
        assert_eq!((t.tx, t.ty), (i as f32 + 1., -1.));
    }
    assert_eq!(engine.acknowledge(receipt(&moved)), Verdict::Accepted);
    let reset = take(&mut engine);
    assert_eq!(reset.positions[0].tx, 0.);
    assert_eq!(engine.refuse(receipt(&reset)), Verdict::Accepted);
    let retry = take(&mut engine);
    assert_ne!(retry.header.whole, 0);
    scene.apply(&retry).unwrap();
    assert_eq!(scene.rows::<exact_scene::PaintOrder>(), &ranks);
    assert!(scene
        .row::<exact_scene::Transform>(reset.positions[0].node)
        .is_none());
    assert_eq!(engine.acknowledge(receipt(&retry)), Verdict::Accepted);
    press(&mut engine, step);
    let refused = take(&mut engine);
    assert_eq!(engine.refuse(receipt(&refused)), Verdict::Accepted);
    let retry = take(&mut engine);
    assert_ne!(retry.header.whole, 0);
    scene.apply(&retry).unwrap();
    assert_eq!(scene.rows::<exact_scene::PaintOrder>(), &ranks);
    let node = moved.positions[0].node;
    assert_eq!(scene.row::<exact_scene::Transform>(node).unwrap().0.tx, 1.);
    let tables = scene.tables();
    let n = &scene.item(node).unwrap().node;
    let placement = tables.sides.placement(None, n, [1., 2.]).unwrap();
    assert_eq!(placement.frame(9., 8.), [2., 1., 9., 8.]);
    assert_eq!(engine.acknowledge(receipt(&retry)), Verdict::Accepted);
    press(&mut engine, resize);
    let mixed = take(&mut engine);
    assert!(mixed.positions.is_empty());
    scene.apply(&mixed).unwrap();
    assert_eq!(scene.rows::<exact_scene::Transform>().len(), 7);
    assert_eq!(engine.acknowledge(receipt(&mixed)), Verdict::Accepted);
    press(&mut engine, step);
    press(&mut engine, step);
    assert!(engine.take_revision().unwrap().is_none());
}

#[cfg(all(exact_native, exact_positions))]
#[test]
fn position_block_skips_unchanged_slots_and_yields_to_other_styles() {
    for extra in [
        "",
        "rotate=30",
        "width=`${5 + t}px`",
        "transition=\"translate 200ms\"",
        "gesture=\"detents(translate, 0, 200)\"",
        "data-a=\"exact-gesture\" gesture=\"detents(translate, 0, 200)\"",
    ] {
        let mut engine = open_for(
            &r#"component App:
  state t = 0
  action move:
    t = t + 1
  view:
    column:
      button press=move testId="move":
        text "Move"
      for i in range(4) key=i:
        box height=5 background-color="blue" EXTRA translate=`${i * t}px`
"#
            .replace("EXTRA", extra),
            exact_kernel_style::style::metrics::Column::Ios,
        );
        settle(&mut engine);
        let node = find(&mut engine, "move");
        assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
        assert_eq!(engine.run(), Verdict::Accepted);
        let delta = engine.take_revision().unwrap().unwrap();
        if extra.is_empty() {
            let changed: Vec<_> = delta.positions.iter().map(|p| p.tx).collect();
            assert_eq!(changed, [1., 2., 3.]);
        } else {
            assert!(delta.positions.is_empty(), "{extra}");
            let moved = |tx: f32| tx == 3.;
            let transform = delta.transforms.iter().any(|t| moved(t.tx));
            assert!(
                transform || delta.gestures.iter().any(|g| moved(g.tx)),
                "{extra}"
            );
        }
    }
}

#[cfg(all(exact_native, exact_positions))]
#[test]
fn mixed_turn_and_relative_translation_materialize_the_latest_offsets() {
    let mut engine = open(
        r#"component App:
  state t = 0
  state label = "First"
  action step:
    t = t + 1
  action both:
    t = t + 1
    label = "Second"
  view:
    column:
      button press=step testId="step":
        text "Step"
      button press=both testId="both":
        text label
      for i in range(3) key=i:
        box width=20 height=5 background-color="red" translate=(t == 3 ? "25%" : `${t + i}px`)
"#,
    );
    let mut scene = exact_scene::Snapshot::default();
    let mut first = 0;
    for (step, id) in ["", "step", "both", "step", "step"].iter().enumerate() {
        if step > 0 {
            let node = find(&mut engine, id);
            assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
            assert_eq!(engine.run(), Verdict::Accepted);
        }
        let r = engine.take_revision().unwrap().unwrap();
        scene.apply(&r).unwrap();
        if step == 1 {
            first = r.positions[0].node;
        }
        if step == 2 || step == 3 {
            assert!(r.positions.is_empty());
        }
        if step > 0 {
            let row = scene.row::<exact_scene::Transform>(first).unwrap().0;
            let expected = if step == 3 {
                (0., 25.)
            } else {
                (step as f32, 0.)
            };
            assert_eq!((row.tx, row.tx_pct), expected);
        }
        let h = r.header;
        let ack = Acknowledgement::new(h.session, h.revision, h.generation);
        assert_eq!(engine.acknowledge(ack), Verdict::Accepted);
    }
}

#[cfg(all(exact_native, exact_positions))]
#[test]
fn position_blocks_wait_for_composition_and_its_release() {
    use exact_scene::{Observed, Phase};

    let mut engine = open(
        r#"component App:
  state t = 0
  action move:
    t = t + 1
  view:
    column:
      input value="held" aria-label="Name" submit=move testId="field"
      button "Move" press=move testId="move"
      for i in range(2) key=i:
        box width=8 height=8 background-color="red" translate=`${t}px`
"#,
    );
    let mut scene = exact_scene::Snapshot::default();
    let identity = engine.shown_identity();
    for (step, phase) in [None, Some(Phase::Began), Some(Phase::Cancelled), None]
        .into_iter()
        .enumerate()
    {
        if let Some(phase) = phase {
            let h = scene.header;
            let field = find(&mut engine, "field");
            let generation = scene.item(field).unwrap().node.generation;
            let observation = Observation::new(
                h.session,
                h.revision,
                h.generation,
                field,
                generation,
                1,
                Observed::Composition as u32,
                phase as u32,
            );
            let input = ShownInput::observation(observation, vec![], false);
            assert_eq!(
                engine.post_shown(identity, h.revision, generation, input),
                Verdict::Queued
            );
            assert_eq!(engine.run(), Verdict::Accepted);
        }
        if step > 0 {
            let node = find(&mut engine, "move");
            assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
            assert_eq!(engine.run(), Verdict::Accepted);
        }
        let r = engine.take_revision().unwrap().unwrap();
        scene.apply(&r).unwrap();
        if step > 0 {
            assert_eq!(
                r.positions.len(),
                if phase.is_some() { 0 } else { 2 },
                "step {step}"
            );
            assert_eq!(scene.rows::<exact_scene::Transform>().len(), 2);
            assert!(scene
                .rows::<exact_scene::Transform>()
                .iter()
                .all(|(_, (t, _))| t.tx == step as f32));
            let field = find(&mut engine, "field");
            assert_eq!(scene.row::<Text>(field).unwrap().1, "held");
        }
        let h = r.header;
        let ack = Acknowledgement::new(h.session, h.revision, h.generation);
        assert_eq!(engine.acknowledge(ack), Verdict::Accepted);
    }
}
