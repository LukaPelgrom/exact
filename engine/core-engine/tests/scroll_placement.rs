#![cfg(exact_native)]
//! A windowed list's placement requests in the scene (`Table::ScrollPlacement`,
//! LLP 1172.002.001): published before a revision, retired by the host's answer.
use exact_core_engine::{CoreEngine, HostInputs};
use exact_engine_api::*;
use exact_scene::{Phase, ScrollPlacement, Snapshot};

struct Fixed;
impl StyledPlatform for Fixed {
    fn measure(&self, _: &exact_scene::text::Measurement<'_>) -> Metrics {
        Metrics::new(40., 16., 12.)
    }
}

/// `count` 40-point rows in a 200-point port: twenty end at 600, two hundred at
/// 7800. Row 180 grows by 20 points once a row is added to two hundred.
fn source(options: &str, count: usize) -> String {
    page_source(options, count, 76, 1)
}

fn page_source(options: &str, count: usize, prepend: usize, append: usize) -> String {
    format!(
        r#"component App
  state count = {count}
  state before = 0
  action jump
    scrollIntoView("feed", 0, block="start")
  action add
    count = count + {append}
  action prepend
    before = before + 2
  action page
    before = {prepend} - before
  view
    column width="100%" height="100%"
      button testId="jump" press=jump
        text "Jump"
      button testId="add" press=add
        text "Add"
      button testId="prepend" press=prepend
        text "Prepend"
      button testId="page" press=page
        text "Toggle page"
      list id="feed" virtualized=true listStyle="none" estimated-item-height=40 testId="list" width="100%" height=200 {options}
        for i in range(before + count) key=i - before
          row testId=`item-${{i}}` width="100%" height=(i == 180 && count > 200 ? 60 : 40)
            text `Row ${{i}}` font-size=16
"#
    )
}

struct Lab {
    engine: CoreEngine,
    snapshot: Snapshot,
    list: u32,
}

impl Lab {
    fn boot(options: &str) -> Self {
        Self::boot_with(options, 20, Some(0.))
    }

    /// Two hundred rows: the end is at 7800.
    fn long(options: &str) -> Self {
        Self::boot_with(options, 200, Some(0.))
    }

    /// `pixel` is the host's points per physical pixel, zero when unknown; a
    /// host that does not place lists passes none.
    fn boot_with(options: &str, count: usize, pixel: Option<f64>) -> Self {
        Self::from_source(&source(options, count), pixel)
    }

    fn from_source(source: &str, pixel: Option<f64>) -> Self {
        Self::with_screen(source, pixel, 400.)
    }

    fn with_screen(source: &str, pixel: Option<f64>, screen: f32) -> Self {
        let plan = contract::compile(source).unwrap();
        assert!(exact_core_link::admit(&plan).unwrap().missing.is_empty());
        let host = HostInputs {
            viewport: Viewport {
                width: 320.,
                height: screen,
                font: 16.,
            },
            platform: Box::new(Fixed),
            column: exact_kernel_style::style::metrics::Column::Ios,
        };
        let mut engine = CoreEngine::new(&plan, 1, host).unwrap();
        engine.set_list_placement(pixel.is_some(), pixel.unwrap_or(0.));
        engine.open("/").unwrap();
        let mut lab = Self {
            engine,
            snapshot: Snapshot::default(),
            list: 0,
        };
        lab.take();
        lab.list = lab.find("list");
        lab
    }

    #[cfg(target_os = "ios")]
    fn commands(&mut self) -> Vec<exact_core_engine::HostCommand> {
        let h = self.snapshot.header;
        let mut commands = self
            .engine
            .take_acknowledged_host_commands(Acknowledgement::new(
                h.session,
                h.revision,
                h.generation,
            ));
        commands.extend(self.engine.take_host_commands());
        commands
    }

    fn find(&mut self, test_id: &str) -> u32 {
        let Ok(Answered::Node(Some(node))) = self.engine.sync(Question::Find {
            test_id: test_id.into(),
        }) else {
            panic!("no node `{test_id}`");
        };
        node
    }

    fn take(&mut self) -> Option<Revision> {
        let revision = self.engine.take_revision().unwrap()?;
        self.present(&revision);
        Some(revision)
    }

    fn present(&mut self, revision: &Revision) {
        self.snapshot.apply(revision).unwrap();
        let h = revision.header;
        assert_eq!(
            self.engine
                .acknowledge(Acknowledgement::new(h.session, h.revision, h.generation)),
            Verdict::Accepted
        );
    }

    fn row(&self) -> Option<ScrollPlacement> {
        self.snapshot
            .row::<ScrollPlacement>(self.list)
            .map(|(row, _)| *row)
    }

    fn target(&self) -> exact_scene::Target {
        let h = self.snapshot.header;
        let item = self.snapshot.item(self.list).expect("list node");
        exact_scene::Target::new(h.revision, self.list, item.node.generation)
    }

    fn press(&mut self, test_id: &str) {
        self.run_press(test_id);
        self.take();
    }

    fn run_press(&mut self, test_id: &str) {
        let node = self.find(test_id);
        assert_eq!(self.engine.post(Event::Press { node }), Verdict::Queued);
        assert_eq!(self.engine.run(), Verdict::Accepted);
    }

    /// A drag or its deceleration, then rest at `offset`.
    fn drag_to(&mut self, offset: f64, maximum: f64) {
        for live in [true, false] {
            self.engine.set_scroll_interactive(live);
            self.scroll(offset, maximum);
        }
    }

    fn scroll(&mut self, offset: f64, maximum: f64) {
        let h = self.snapshot.header;
        let (record, value) = scroll_observation(
            h.session,
            h.generation,
            self.target(),
            offset,
            maximum,
            false,
        );
        assert_eq!(
            self.engine.post(Event::Observed { record, value }),
            Verdict::Queued
        );
        assert_eq!(self.engine.run(), Verdict::Accepted);
        self.take();
    }

    /// The input epoch the host reports when a gesture begins, and again when it rests.
    fn notice(&mut self, epoch: u32, offset: f64) {
        let h = self.snapshot.header;
        let (record, value) = placement_observation(
            h.session,
            h.generation,
            self.target(),
            [0, epoch, 0],
            0.,
            offset,
            false,
        );
        assert_eq!(
            self.engine.post(Event::Observed { record, value }),
            Verdict::Queued
        );
        assert_eq!(self.engine.run(), Verdict::Accepted);
        self.take();
    }

    fn mounted(&mut self, test_id: &str) -> bool {
        matches!(
            self.engine.sync(Question::Find {
                test_id: test_id.into()
            }),
            Ok(Answered::Node(Some(_)))
        )
    }

    /// The host's answer to the published row, as the UIKit consumer sends it.
    fn answer(&mut self, row: ScrollPlacement, applied: f64, offset: f64) {
        self.respond(row, applied, offset, false);
    }

    fn respond(&mut self, row: ScrollPlacement, applied: f64, offset: f64, cancelled: bool) {
        let h = self.snapshot.header;
        let (record, value) = placement_observation(
            h.session,
            h.generation,
            self.target(),
            [row.sequence, row.input_epoch, row.run],
            applied,
            offset,
            cancelled,
        );
        assert_eq!(record.phase, Phase::Completed as u32);
        assert_eq!(
            self.engine.post(Event::Observed { record, value }),
            Verdict::Queued
        );
        assert_eq!(self.engine.run(), Verdict::Accepted);
        self.take();
    }
}

#[test]
fn a_reader_at_the_end_of_a_following_list_receives_its_end_until_answered() {
    let mut lab = Lab::boot("scrollFollowEnd=true");
    assert_eq!(lab.row(), None, "an overflowing first page placed itself");
    lab.drag_to(600., 600.);
    assert_eq!(lab.row(), None, "a reader at the end received a placement");
    lab.press("add");
    let row = lab.row().expect("an append at the end publishes the end");
    assert_eq!((row.kind, row.sequence), (0, 1));
    lab.answer(row, 0., 640.);
    assert_eq!(lab.row(), None, "an answered end stays published");
    assert!(lab.take().is_none(), "a quiet frame published a revision");
    // A drag away breaks the pin: the next append keeps the reader's rows.
    lab.drag_to(300., 640.);
    lab.press("add");
    assert_eq!(
        lab.row(),
        None,
        "an append after a drag away placed the end"
    );
}

#[test]
fn prepends_publish_their_cumulative_displacement_until_answered() {
    let mut lab = Lab::boot("");
    lab.drag_to(400., 600.);
    lab.press("prepend");
    let first = lab
        .row()
        .expect("a prepend above the reader publishes its displacement");
    assert_eq!((first.kind, first.run, first.total), (1, 1, 80.));
    lab.press("prepend");
    let second = lab
        .row()
        .expect("a second prepend publishes the run's total");
    assert_eq!(
        (second.kind, second.run, second.total),
        (1, 1, 160.),
        "the run carries the cumulative displacement"
    );
    assert!(second.sequence > first.sequence);
    // A late answer to the first total retires nothing newer.
    lab.answer(first, 80., 480.);
    assert_eq!(lab.row(), Some(second));
    lab.answer(second, 160., 560.);
    assert_eq!(lab.row(), None);
    lab.scroll(560., 680.);
    assert_eq!(lab.row(), None, "the placement's echo started a placement");
}

#[test]
fn an_answer_from_the_displayed_list_waits_for_the_frame_in_flight() {
    let mut lab = Lab::boot("");
    lab.drag_to(400., 600.);
    lab.press("prepend");
    let shift = lab.row().unwrap();

    lab.run_press("add");
    let next = lab.engine.take_revision().unwrap().unwrap();
    lab.answer(shift, 80., 480.);
    lab.present(&next);
    assert_eq!(lab.row(), Some(shift));

    lab.take().expect("withdraw the answered shift");
    assert_eq!(lab.row(), None);
    assert!(lab.take().is_none());
}

#[test]
fn the_first_and_resized_ports_fill_before_any_scroll_report() {
    let list = source("initial-item-count=1", 200).replace("height=200", "height=\"50%\"");
    let mut lab = Lab::from_source(&list, Some(0.));
    assert!(lab.mounted("item-4"));
    assert!(!lab.mounted("item-14"));

    assert_eq!(
        lab.engine.resize(Viewport {
            width: 320.,
            height: 1200.,
            font: 16.,
        }),
        Verdict::Accepted
    );
    lab.take().unwrap();
    assert!(lab.mounted("item-14"));
    assert!(!lab.mounted("item-199"));
    assert_eq!(lab.row(), None);
    assert!(lab.take().is_none());
}

#[test]
fn a_host_that_does_not_place_lists_receives_no_request() {
    let mut lab = Lab::boot_with("scrollFollowEnd=true", 20, None);
    lab.drag_to(600., 600.);
    lab.press("add");
    assert_eq!(lab.row(), None);
    lab.drag_to(400., 640.);
    lab.press("prepend");
    assert_eq!(lab.row(), None);
}

#[test]
fn opening_at_the_end_requires_a_placement_consumer() {
    use exact_core_plan::AdmissionHost::*;
    let plan = contract::compile(&source(r#"scroll-start="end""#, 20)).unwrap();
    assert!(exact_core_link::admit_ios(&plan, false)
        .unwrap()
        .missing
        .is_empty());
    exact_core_link::emit_appkit(&plan, false, false, true, false).unwrap();
    for host in [Portable, AndroidCanvas, AppKit, AndroidHybrid] {
        let admission = exact_core_link::DYNAMIC
            .admit_on(host, &plan, |_, _| {})
            .unwrap();
        assert_eq!(
            admission.missing.contains_key("list.window-policy"),
            matches!(host, Portable | AndroidCanvas)
        );
    }
}

/// A short drag whose live reports the host suppressed breaks the pin: its
/// epoch notice marks the settled report as the reader's.
#[test]
fn a_short_drag_without_live_reports_breaks_the_pin() {
    let mut lab = Lab::long("scrollFollowEnd=true");
    lab.drag_to(7800., 7800.);
    lab.notice(1, 7800.);
    lab.scroll(7780., 7800.);
    lab.notice(1, 7780.);
    lab.press("add");
    assert_eq!(
        lab.row(),
        None,
        "an append after a short drag placed the end"
    );
}

/// A reveal supersedes the end that a pinned list would settle on.
#[test]
fn a_reveal_from_the_end_of_a_pinned_list_keeps_its_destination() {
    for (offset, pinned) in [(7400., false), (7800., true)] {
        let mut lab = Lab::long("scrollFollowEnd=true");
        lab.drag_to(offset, 7800.);
        lab.press("jump");
        assert!(
            lab.mounted("item-0"),
            "pinned={pinned}: the revealed row is not mounted"
        );
    }
}

#[cfg(exact_host_appkit)]
#[test]
fn the_initial_top_wins_over_the_end_until_the_reader_returns() {
    let mut lab = Lab::long(r#"scroll-start="end" scrollFollowEnd=true scrollTop=0"#);
    assert!(lab.row().is_none(), "the initial top competed with the end");
    lab.drag_to(7800., 7800.);
    lab.press("add");
    assert_eq!(lab.row().map(|row| row.kind), Some(0));
}

#[cfg(exact_host_appkit)]
#[test]
fn an_authored_jump_supersedes_follow_only_when_the_top_changes() {
    let app = source("scrollFollowEnd=true scrollTop=requested", 200)
        .replace("state before", "state requested = 7800\n  state before")
        .replace(
            "count = count + 1",
            "count = count + 1\n    requested = 400",
        );
    let mut lab = Lab::from_source(&app, Some(0.5));
    assert!(lab.mounted("item-199"), "the first window missed scrollTop");
    lab.drag_to(7800., 7800.);
    lab.press("add");
    assert!(
        lab.row().is_none(),
        "an end competed with the authored jump"
    );
    lab.scroll(400., 7860.);
    lab.press("add");
    assert!(lab.row().is_none(), "the jump left the reader pinned");
    lab.drag_to(7900., 7900.);
    lab.press("add");
    assert_eq!(lab.row().map(|row| row.kind), Some(0));
}

#[cfg(exact_host_appkit)]
#[test]
fn a_reveal_to_the_last_row_resumes_following_at_the_reported_end() {
    let app = source("scrollFollowEnd=true", 200).replace(
        r#"scrollIntoView("feed", 0, block="start")"#,
        r#"scrollIntoView("feed", 199, block="end")"#,
    );
    let mut lab = Lab::from_source(&app, Some(0.5));
    lab.press("jump");
    assert_ne!(lab.find("item-199"), 0);
    lab.scroll(7800., 7800.);
    lab.press("add");
    assert_eq!(lab.row().map(|row| row.kind), Some(0));
}

#[cfg(exact_host_appkit)]
#[test]
fn an_element_reveal_supersedes_a_deferred_end_even_when_already_visible() {
    use exact_core_engine::{HostCommand, RevealPosition};

    for (block, offset) in [("end", 480.), ("nearest", 600.)] {
        let app = source("scrollFollowEnd=true", 20)
            .replace("row testId=", "row id=`target${i}` testId=")
            .replace(
                r#"scrollIntoView("feed", 0, block="start")"#,
                &format!(r#"scrollIntoView("target16", block="{block}", behavior="instant")"#),
            );
        let mut lab = Lab::from_source(&app, Some(0.5));
        lab.drag_to(600., 600.);
        lab.notice(1, 600.);
        lab.press("add");
        assert_eq!(lab.row(), None);
        // Layout reports the larger range while the finger stays still.
        lab.scroll(600., 640.);
        let end = lab.row().unwrap();
        assert_eq!((end.kind, end.input_epoch), (0, 1));
        lab.press("jump");
        let target = lab.find("item-16");
        assert!(lab.engine.take_host_commands().iter().any(|command| {
            matches!(command, HostCommand::Reveal(id, RevealPosition::Align { .. }) if *id == target)
        }));
        // AppKit consumes the superseded row at the clip's actual position.
        assert_eq!(lab.row(), Some(end));
        lab.respond(end, 0., offset, true);
        lab.notice(1, offset);
        if offset != 600. {
            lab.scroll(offset, 640.);
        }
        lab.press("add");
        assert_ne!(lab.row().map(|row| row.kind), Some(0), "{block}");
        lab.press("prepend");
        assert_eq!(lab.row().map(|row| (row.kind, row.total)), Some((1, 80.)));
    }
}

#[cfg(exact_host_appkit)]
#[test]
fn an_append_cannot_follow_the_end_over_a_reveal_before_the_range_report() {
    use exact_core_engine::{HostCommand, RevealPosition};
    let app = source("scrollFollowEnd=true", 20)
        .replace("row testId=", "row id=`target${i}` testId=")
        .replace(
            r#"scrollIntoView("feed", 0, block="start")"#,
            "count = count + 1\n    scrollIntoView(\"target16\", block=\"nearest\", behavior=\"instant\")",
        );
    for (separate, report_range) in [(true, false), (true, true), (false, false), (false, true)] {
        let app = if separate {
            app.replace("count = count + 1\n    scrollIntoView", "scrollIntoView")
        } else {
            app.clone()
        };
        let mut lab = Lab::from_source(&app, Some(0.5));
        lab.drag_to(600., 600.);
        lab.notice(1, 600.);
        if separate {
            lab.press("add");
            assert_eq!(lab.row(), None);
        }
        lab.press("jump");
        let h = lab.snapshot.header;
        let mut commands = lab
            .engine
            .take_acknowledged_host_commands(Acknowledgement::new(
                h.session,
                h.revision,
                h.generation,
            ));
        commands.extend(lab.engine.take_host_commands());
        let target = lab.find("item-16");
        assert!(commands.iter().any(|command| {
            matches!(command, HostCommand::Reveal(id, RevealPosition::Align { .. }) if *id == target)
        }));
        // The target is visible. AppKit cancels any deferred End without moving the clip.
        let end = lab.row().expect("the reveal must carry the measured end");
        assert_eq!((end.kind, end.input_epoch), (0, 1));
        lab.respond(end, 0., 600., true);
        if report_range {
            lab.scroll(600., 640.);
        }
        lab.notice(1, 600.);
        assert_eq!(lab.row(), None, "rest followed the append over the reveal");
        lab.press("add");
        assert_eq!(lab.row(), None);
        lab.press("prepend");
        assert_eq!(lab.row().map(|row| (row.kind, row.total)), Some((1, 80.)));
    }
}

/// A list that opens at its start corrects a prepend before its end is measured.
#[test]
fn a_long_list_that_opens_at_its_start_corrects_a_prepend() {
    let mut lab = Lab::long("scrollFollowEnd=true");
    lab.drag_to(400., 7800.);
    lab.press("prepend");
    assert_eq!(lab.row().map(|r| (r.kind, r.total)), Some((1, 80.)));
}

/// A mounted row above the reader that measures taller moves the reader's row:
/// its growth is published as a displacement.
#[test]
fn a_measured_row_above_the_reader_publishes_its_growth() {
    let mut lab = Lab::long("scrollFollowEnd=true");
    lab.drag_to(7800., 7800.);
    lab.drag_to(7300., 7800.);
    assert!(lab.mounted("item-180"));
    lab.press("add");
    lab.scroll(7300., 7840.);
    assert_eq!(lab.row().map(|r| (r.kind, r.total)), Some((1, 20.)));
}

#[test]
fn a_large_prepend_keeps_the_live_and_deferred_windows_without_filling_the_gap() {
    let mut lab = Lab::long("");
    lab.engine.set_scroll_interactive(true);
    lab.scroll(400., 7800.);
    lab.press("page");
    let row = lab.row().unwrap();
    assert_eq!(row.total, 3040.);
    assert!(lab.mounted("item-10"), "the edit left a blank viewport");
    assert!(lab.mounted("item-16"), "no buffer for the next drag step");
    lab.scroll(480., 10840.);
    assert!(lab.mounted("item-12"), "a short drag exposed a spacer");
    assert!(lab.mounted("item-88"), "the pending destination vanished");
    assert!(!lab.mounted("item-50"), "mounted the intervening page");
    lab.engine.set_scroll_interactive(false);
    lab.scroll(480., 10840.);
    assert_eq!(lab.row(), Some(row));
    lab.answer(row, 3040., 3520.);
    lab.scroll(3520., 10840.);
    assert_eq!(lab.row(), None);
    assert!(lab.mounted("item-88"));
    assert!(!lab.mounted("item-12"));

    lab.engine.set_scroll_interactive(true);
    lab.scroll(3520., 10840.);
    lab.press("page");
    let removal = lab.row().unwrap();
    assert_eq!(removal.total, -3040.);
    assert!(lab.mounted("item-88"));
    assert!(lab.mounted("item-86"), "no buffer for a reverse step");
    lab.scroll(3440., 7800.);
    assert!(lab.mounted("item-86"));
    assert!(lab.mounted("item-10"));
    assert!(!lab.mounted("item-50"));
    lab.engine.set_scroll_interactive(false);
    lab.scroll(3440., 7800.);
    lab.answer(removal, -3040., 400.);
    lab.scroll(400., 7800.);
    assert_eq!(lab.row(), None);
    assert!(lab.mounted("item-10"));
    assert!(!lab.mounted("item-86"));
}

#[test]
fn a_reversal_counts_from_the_edit_even_when_publication_is_late() {
    let mut lab = Lab::long("");
    lab.engine.set_scroll_interactive(true);
    lab.scroll(1800., 7800.);
    lab.run_press("page");
    lab.scroll(1950., 7800.);
    let row = lab.row().unwrap();
    assert_eq!(row.total, 3040.);
    lab.scroll(1700., 10840.);
    lab.engine.set_scroll_interactive(false);
    lab.scroll(1700., 10840.);
    assert_eq!(lab.row(), Some(row));
    lab.answer(row, 3040., 4740.);
    assert_eq!(lab.row(), None);
    assert!(lab.mounted("item-118"));
}

#[test]
fn an_adjusted_report_leaves_the_edit_window_only_beyond_a_viewport() {
    let narrow = source("", 200).replace("height=200 ", "height=100 ");
    for step in [90., 100., 110., -90., -100., -110.] {
        let mut lab = Lab::from_source(&narrow, Some(0.));
        lab.notice(1, 300.);
        lab.engine.set_scroll_interactive(true);
        lab.scroll(300., 7900.);
        lab.press("prepend");
        let row = lab.row().unwrap();
        lab.scroll(300. + step, 7980.);
        lab.engine.set_scroll_interactive(false);
        lab.notice(1, 300. + step);
        assert_eq!(
            lab.row(),
            (step.abs() <= 100.).then_some(row),
            "step {step}"
        );
    }
}

#[test]
fn a_deferred_displacement_lapses_when_the_reader_leaves_its_window() {
    let mut lab = Lab::long("scrollFollowEnd=true");
    lab.drag_to(7800., 7800.);
    lab.engine.set_scroll_interactive(true);
    lab.scroll(7300., 7800.);
    lab.press("prepend");
    assert_eq!(lab.row().map(|r| r.total), Some(80.));
    lab.scroll(450., 7880.);
    assert_eq!(lab.row(), None, "a live report kept a departed anchor");
    lab.press("prepend");
    assert_eq!(lab.row().map(|r| (r.run, r.total)), Some((2, 80.)));
    let second = lab.row().unwrap();
    lab.scroll(600., 7960.);
    assert_eq!(lab.row(), Some(second));
    lab.engine.set_scroll_interactive(false);
    lab.scroll(600., 7960.);
    assert_eq!(lab.row(), Some(second));
    lab.answer(second, 80., 680.);
    assert_eq!(lab.row(), None);
    lab.scroll(680., 7960.);
    assert_eq!(lab.row(), None);
}

/// One physical pixel of the end restores the pin at the host's scale: half a
/// point on a 2x display, the default when the host does not say.
#[test]
fn one_physical_pixel_of_the_end_restores_the_pin_at_the_hosts_scale() {
    for (pixel, pins) in [(0., true), (0.5, true), (1. / 3., false)] {
        let mut lab = Lab::boot_with("scrollFollowEnd=true", 200, Some(pixel));
        lab.drag_to(7799.5, 7800.);
        lab.press("add");
        assert_eq!(lab.row().map(|r| r.kind) == Some(0), pins, "pixel {pixel}");
    }
}

/// The rest notice can reach core before the gesture's settled report, which
/// is still the reader's.
#[test]
fn a_rest_notice_before_the_settled_report_still_breaks_the_pin() {
    let mut lab = Lab::long("scrollFollowEnd=true");
    lab.drag_to(7800., 7800.);
    lab.notice(1, 7800.);
    lab.notice(1, 7800.);
    lab.scroll(7780., 7800.);
    lab.press("add");
    assert_eq!(lab.row(), None, "an append after the drag placed the end");
}

/// A reader who drags from an end the host applied without an echo leaves it.
#[test]
fn a_drag_from_an_unechoed_end_breaks_the_pin() {
    let mut lab = Lab::long("scrollFollowEnd=true");
    lab.drag_to(7800., 7800.);
    lab.press("add");
    let end = lab.row().expect("an append at the end publishes the end");
    lab.answer(end, 0., 7840.);
    lab.drag_to(7820., 7840.);
    lab.press("add");
    assert_eq!(lab.row(), None, "an append after the drag placed the end");
}

/// Half-point steps on a 2x display leave the end once past a pixel.
#[test]
fn half_point_steps_at_2x_break_the_pin() {
    let mut lab = Lab::boot_with("scrollFollowEnd=true", 200, Some(0.5));
    lab.drag_to(7800., 7800.);
    lab.engine.set_scroll_interactive(true);
    for offset in [7799.5, 7799., 7798.5, 7798.] {
        lab.scroll(offset, 7800.);
    }
    lab.engine.set_scroll_interactive(false);
    lab.scroll(7798., 7800.);
    lab.press("add");
    assert_eq!(lab.row(), None, "an append after the steps placed the end");
}

/// A third of a point from the end is one physical pixel at 3x.
#[test]
fn a_third_of_a_point_at_3x_restores_the_pin() {
    let mut lab = Lab::boot_with("scrollFollowEnd=true", 20, Some(1. / 3.));
    lab.drag_to(400., 600.);
    lab.drag_to(600. - 1. / 3., 600.);
    lab.press("add");
    assert_eq!(lab.row().map(|r| r.kind), Some(0));
}

/// A stale answer leaves the echo of the newer one recognised.
#[test]
fn a_stale_answer_does_not_replace_the_echo_of_a_newer_one() {
    let mut lab = Lab::boot("scrollFollowEnd=true");
    lab.drag_to(600., 600.);
    lab.press("add");
    let first = lab.row().expect("an append at the end publishes the end");
    lab.press("add");
    let second = lab.row().expect("a second append publishes the end again");
    assert!(second.sequence > first.sequence);
    lab.answer(second, 0., 680.);
    lab.answer(first, 0., 640.);
    assert_eq!(lab.row(), None);
    lab.scroll(680., 680.);
    assert_eq!(
        lab.row(),
        None,
        "the echo of the newer answer placed the end"
    );
}

/// An unechoed answer at 7840 is the reader's baseline: a drag back to 7800
/// leaves the end, and a finger held at 7840 while rows grow keeps it.
#[test]
fn an_unechoed_answer_moves_the_readers_baseline() {
    let mut lab = Lab::long("scrollFollowEnd=true");
    lab.drag_to(7800., 7800.);
    lab.press("add");
    let end = lab.row().expect("an append at the end publishes the end");
    lab.answer(end, 0., 7840.);
    lab.drag_to(7800., 7840.);
    lab.press("add");
    assert_eq!(
        lab.row(),
        None,
        "an append after the drag back placed the end"
    );

    let mut lab = Lab::long("scrollFollowEnd=true");
    lab.drag_to(7800., 7800.);
    lab.press("add");
    let end = lab.row().expect("an append at the end publishes the end");
    lab.answer(end, 0., 7840.);
    lab.engine.set_scroll_interactive(true);
    lab.press("add");
    lab.scroll(7840., 7880.);
    lab.engine.set_scroll_interactive(false);
    lab.scroll(7840., 7880.);
    assert_eq!(
        lab.row().map(|r| r.kind),
        Some(0),
        "a finger held at the end did not follow at rest"
    );
}

// A nearest reveal of a visible element leaves UIKit's offset unchanged.
#[cfg(target_os = "ios")]
#[test]
fn an_element_reveal_during_a_drag_supersedes_only_its_lists_end() {
    use exact_core_engine::{HostCommand, RevealPosition};

    for (separate, outside, report_range) in [
        (true, true, false),
        (false, false, false),
        (true, false, false),
        (false, false, true),
        (true, false, true),
    ] {
        let target = if outside { "outside" } else { "target16" };
        let append = if separate {
            ""
        } else {
            "count = count + 1\n    "
        };
        let app = source("scrollFollowEnd=true", 20)
            .replace("row testId=", "row id=`target${i}` testId=")
            .replace(
                "button testId=\"add\"",
                "button id=\"outside\" testId=\"add\"",
            )
            .replace(
                r#"scrollIntoView("feed", 0, block="start")"#,
                &format!(
                    r#"{append}scrollIntoView("{target}", block="nearest", behavior="instant")"#
                ),
            );
        let mut lab = Lab::from_source(&app, Some(0.5));
        lab.drag_to(600., 600.);
        lab.notice(1, 600.);
        if separate {
            lab.press("add");
        }
        lab.press("jump");
        let commands = lab.commands();
        let target = lab.find(if outside { "add" } else { "item-16" });
        assert!(
            matches!(commands.as_slice(), [HostCommand::Reveal(id, RevealPosition::Align { block: 3, .. })] if *id == target)
        );
        if report_range {
            lab.scroll(600., 640.);
        }
        lab.notice(1, 600.);
        assert_eq!(
            lab.row().map(|r| r.kind),
            outside.then_some(0),
            "separate={separate}, outside={outside}, report_range={report_range}"
        );
        if !outside {
            lab.press("add");
            assert_eq!(lab.row(), None);
            lab.press("prepend");
            assert_eq!(lab.row().map(|r| (r.kind, r.total)), Some((1, 80.)));
        }
    }
}

// UIKit reads the current snapshot again at rest, before taking another frame.
#[cfg(target_os = "ios")]
#[test]
fn an_element_reveal_retires_a_deferred_prepend_before_rest() {
    for separate in [false, true] {
        let prepend = if separate {
            ""
        } else {
            "before = before + 2\n    "
        };
        let app = source("", 20)
            .replace("row testId=", "row id=`target${i}` testId=")
            .replace(
                r#"scrollIntoView("feed", 0, block="start")"#,
                &format!(
                    r#"{prepend}scrollIntoView("target12", block="nearest", behavior="instant")"#
                ),
            );
        let mut lab = Lab::from_source(&app, Some(0.5));
        lab.drag_to(400., 600.);
        lab.notice(1, 400.);
        if separate {
            lab.press("prepend");
            assert_eq!(lab.row().map(|r| (r.kind, r.total)), Some((1, 80.)));
        }
        lab.press("jump");
        assert_eq!(
            lab.row(),
            None,
            "published an obsolete shift, separate={separate}"
        );
        // A new drag can interrupt deceleration before the first rest notice.
        lab.notice(2, 400.);
        lab.notice(1, 480.);
        lab.notice(2, 400.);
        assert_eq!(lab.row(), None);
        lab.press("prepend");
        assert_eq!(lab.row().map(|r| (r.kind, r.total)), Some((1, 80.)));
    }
}

// A later prepend has already advanced core's reading row. UIKit still
// reports its old offset when the finger lifts, before applying the shift.
#[cfg(target_os = "ios")]
#[test]
fn rest_after_a_reveal_keeps_a_new_unapplied_prepend_in_the_window() {
    let app = source("", 200)
        .replace("row testId=", "row id=`target${i}` testId=")
        .replace("before = before + 2", "before = before + 60")
        .replace(
            r#"scrollIntoView("feed", 0, block="start")"#,
            r#"scrollIntoView("target102", block="nearest", behavior="instant")"#,
        );
    let mut lab = Lab::from_source(&app, Some(0.5));
    lab.drag_to(4000., 7800.);
    lab.notice(1, 4000.);
    lab.press("jump");
    assert_eq!(lab.commands().len(), 1);
    lab.press("prepend");
    let shift = lab.row().expect("the later prepend keeps its correction");
    assert_eq!((shift.kind, shift.total), (1, 2400.));
    lab.notice(1, 4000.);
    assert_eq!(lab.row(), Some(shift));
    assert!(lab.mounted("item-162"), "lost the shifted reading row");
    assert!(!lab.mounted("item-102"), "prepared the old offset");
    lab.answer(shift, 2400., 6400.);
    assert_eq!(lab.row(), None);
}

/// An empty chat that follows its end reports no position. Its first page that
/// overflows the port still opens at the end.
#[test]
fn an_empty_following_list_opens_its_first_overflow_at_the_end() {
    let mut lab = Lab::boot_with("scrollFollowEnd=true", 0, Some(0.));
    lab.press("add");
    let row = lab.row().expect("the first page publishes the end");
    assert_eq!(row.kind, 0);
    lab.answer(row, 0., 0.);
    for _ in 0..5 {
        lab.press("add");
    }
    let row = lab.row().expect("the first overflow publishes the end");
    assert_eq!(row.kind, 0);
    lab.answer(row, 0., 40.);
    assert_eq!(lab.row(), None);
    // A list that does not follow keeps its first page where it opened.
    let mut ordinary = Lab::boot_with("", 0, Some(0.));
    for _ in 0..6 {
        ordinary.press("add");
    }
    assert_eq!(ordinary.row(), None);
}

#[test]
fn a_large_pending_page_remains_covered_until_the_host_answers() {
    let mut lab = Lab::long("");
    lab.engine.set_scroll_interactive(true);
    lab.scroll(400., 7800.);
    lab.press("page");
    let row = lab.row().unwrap();
    lab.engine.set_scroll_interactive(false);
    lab.scroll(480., 10840.);
    assert_eq!(lab.row(), Some(row));
    assert!(
        lab.mounted("item-12"),
        "rest can precede placement on the host"
    );
    assert!(lab.mounted("item-88"));
    lab.notice(2, 480.);
    assert!(
        lab.mounted("item-12"),
        "the next drag can interrupt settlement"
    );
}

#[test]
fn a_pending_correction_cannot_hide_departure_in_a_quiet_interval() {
    let mut lab = Lab::from_source(&page_source("", 200, 8, 1), Some(0.));
    lab.engine.set_scroll_interactive(true);
    lab.scroll(1000., 7800.);
    lab.press("page");
    lab.scroll(1001., 8120.);
    assert_eq!(lab.row().map(|r| r.total), Some(320.));
    let quiet = lab.engine.scroll_quiet_interval(lab.list);
    assert!(
        quiet.is_none_or(|(lo, hi)| lo >= 800. && hi <= 1200.),
        "{quiet:?}"
    );
}

#[test]
fn retiring_a_large_prepend_keeps_the_normal_swipe_reserve() {
    let mut lab = Lab::long("");
    lab.engine.set_scroll_interactive(true);
    lab.scroll(4000., 7800.);
    lab.press("page");
    lab.scroll(3799., 10840.);
    assert_eq!(lab.row(), None);
    assert!(
        lab.mounted("item-90"),
        "dropping a correction is not a multi-screen jump"
    );
}

#[test]
fn a_live_reader_at_the_end_stays_covered_while_waiting_for_a_new_page() {
    let mut lab = Lab::from_source(&page_source("scrollFollowEnd=true", 200, 76, 76), Some(0.));
    lab.engine.set_scroll_interactive(true);
    lab.scroll(7800., 7800.);
    lab.press("add");
    assert!(
        lab.mounted("item-195"),
        "append removed the end under the finger"
    );
    assert!(lab.mounted("item-275"), "the end is not measured");
    assert!(!lab.mounted("item-240"), "mounted the intervening page");
    assert!(lab.row().is_none());
    lab.engine.set_scroll_interactive(false);
    lab.scroll(7800., 10840.);
    let row = lab.row().unwrap();
    assert_eq!(row.kind, 0);
    assert!(
        lab.mounted("item-195"),
        "rest came before the end was applied"
    );
    assert!(lab.mounted("item-275"));
    lab.answer(row, 0., 10840.);
    lab.scroll(10840., 10840.);
    assert!(!lab.mounted("item-195"));
}

#[test]
fn departure_after_a_quiet_return_keeps_the_reader_in_place() {
    let mut lab = Lab::long("");
    lab.engine.set_scroll_interactive(true);
    lab.scroll(1800., 7800.);
    lab.press("page");
    lab.scroll(2000., 10840.);
    assert_eq!(lab.row().map(|r| r.total), Some(3040.));
    lab.scroll(2001., 10840.);
    assert!(lab.row().is_none());
    lab.scroll(1800., 10840.);
    lab.engine.set_scroll_interactive(false);
    lab.scroll(1800., 10840.);
    assert!(lab.row().is_none());
    assert!(lab.mounted("item-45"));
    assert!(!lab.mounted("item-121"));
}

#[test]
fn a_one_port_prepend_preserves_the_next_live_step() {
    let mut lab = Lab::from_source(&page_source("", 200, 5, 1), Some(0.));
    lab.engine.set_scroll_interactive(true);
    lab.scroll(1000., 7800.);
    lab.press("page");
    assert_eq!(lab.row().map(|r| r.total), Some(200.));
    assert!(lab.mounted("item-24"), "one row back would expose a spacer");
}

#[test]
fn a_collapsed_port_waits_to_publish_a_prepend_until_it_can_measure() {
    let source = source("", 200).replace(
        r#"testId="list" width="100%" height=200"#,
        r#"testId="list" width=(before > 0 && count == 200 ? 0 : 320) height=200"#,
    );
    let mut lab = Lab::from_source(&source, Some(0.));
    lab.drag_to(400., 7800.);
    lab.press("page");
    assert_eq!(lab.row(), None, "collapsed clip cannot apply a correction");
    assert!(lab.take().is_none());
    lab.press("add");
    let row = lab.row().unwrap();
    assert_eq!((row.sequence, row.total), (1, 3040.));
    assert!(lab.mounted("item-10"));
    assert!(lab.mounted("item-86"));
    lab.answer(row, 3040., 3440.);
    assert_eq!(lab.row(), None);
}

#[test]
fn a_measured_host_band_does_not_skip_measurement_of_a_short_landing() {
    let mut lab = Lab::from_source(
        r#"component App
  state changed = false
  derive rows = changed ? range(41).map(i => i - 15).concat(range(50).map(i => i + 400)).concat(range(174).map(i => i + 26)) : range(200)
  action page
    changed = true
  view
    column width="100%" height="100%"
      button testId="page" press=page
        text "Load history"
      list id="feed" virtualized=true listStyle="none" estimated-item-height=40 testId="list" width="100%" height=200
        for i in rows key=i
          row testId=`item-${i}` width="100%" height=(i >= 400 ? 4 : 40)
"#,
        Some(0.),
    );
    lab.drag_to(400., 7800.);
    lab.engine.set_scroll_interactive(true);
    lab.scroll(1000., 7800.);
    lab.press("page");
    let row = lab.row().unwrap();
    assert_eq!(row.total, 600.);
    assert!(lab.mounted("item-10"), "physical clip");
    assert!(lab.mounted("item-25"), "preserved reading row");
    assert!(lab.mounted("item-439"), "bottom of the landing");
}

#[test]
fn a_pending_page_of_short_rows_reaches_the_bottom_of_the_live_port() {
    let mut lab = Lab::with_screen(
        r#"component App
  state before = 0
  action page
    before = 50
  view
    column width="100%" height="100%"
      button testId="page" press=page
        text "Load history"
      list id="feed" virtualized=true listStyle="none" estimated-item-height=160 testId="list" width="100%" height=600
        for i in range(before + 200) key=i - before
          row testId=`item-${i}` width="100%" height=(i < before ? 30 : 160)
            text `Row ${i}` font-size=16
"#,
        Some(0.),
        900.,
    );
    lab.engine.set_scroll_interactive(true);
    lab.scroll(600., 31400.);
    lab.press("page");
    let row = lab.row().unwrap();
    assert_eq!(row.total, 1500.);
    assert!(lab.mounted("item-20"), "top of the host port is empty");
    assert!(lab.mounted("item-39"), "bottom of the host port is empty");
    lab.scroll(720., 32900.);
    assert!(lab.mounted("item-43"), "next report did not cover the port");
}

#[test]
fn a_listener_observes_the_native_clip_while_the_landing_uses_the_new_extent() {
    let source = source("scroll=moved", 200)
        .replace(
            "  action jump",
            "  state seen = 0\n  action moved(x: number, y: number)\n    seen = y\n  action jump",
        )
        .replace("text \"Jump\"", "text \"Jump\" testId=`seen-${seen}`");
    let mut lab = Lab::from_source(&source, Some(0.));
    lab.engine.set_scroll_interactive(true);
    lab.scroll(7400., 7800.);
    lab.run_press("page");
    lab.scroll(7480., 7800.);
    let row = lab.row().unwrap();
    assert_eq!(row.total, 3040.);
    assert!(lab.mounted("item-187"), "live clip");
    assert!(lab.mounted("item-263"), "corrected clip");
    assert!(lab.mounted("seen-7480"), "native scroll listener");
    lab.engine.set_scroll_interactive(false);
    lab.scroll(7480., 10840.);
    lab.answer(row, 3040., 10520.);
    lab.scroll(10520., 10840.);
    assert!(lab.mounted("item-263"));
    assert!(!lab.mounted("item-187"));
}

#[test]
fn a_short_step_before_publication_preserves_the_anchor() {
    let mut lab = Lab::long("");
    lab.engine.set_scroll_interactive(true);
    lab.scroll(400., 7800.);
    lab.run_press("page");
    lab.scroll(480., 7800.);
    let row = lab.row().unwrap();
    assert_eq!(row.total, 3040.);
    assert!(lab.mounted("item-12"));
    assert!(lab.mounted("item-88"));
    assert!(!lab.mounted("item-50"));
    lab.engine.set_scroll_interactive(false);
    lab.scroll(480., 10840.);
    assert_eq!(lab.row(), Some(row));
    lab.answer(row, 3040., 3520.);
    lab.scroll(3520., 10840.);
    assert_eq!(lab.row(), None);
    assert!(lab.mounted("item-88"));
}

#[test]
fn a_departure_before_publication_retires_the_anchor() {
    let mut lab = Lab::long("");
    lab.engine.set_scroll_interactive(true);
    lab.scroll(400., 7800.);
    lab.run_press("page");
    lab.scroll(601., 7800.);
    assert_eq!(
        lab.row(),
        None,
        "the reader left before the host received the edit"
    );
    assert!(lab.mounted("item-15"));
    assert!(!lab.mounted("item-91"));
    lab.engine.set_scroll_interactive(false);
    lab.scroll(601., 10840.);
    assert_eq!(lab.row(), None);
    lab.press("prepend");
    assert_eq!(lab.row().unwrap().total, 80.);
}

#[test]
fn a_page_prepared_while_idle_keeps_the_host_covered_before_a_drag() {
    let mut lab = Lab::long("");
    lab.drag_to(400., 7800.);
    lab.press("page");
    let row = lab.row().unwrap();
    assert_eq!(row.total, 3040.);
    assert!(
        lab.mounted("item-10"),
        "the idle edit unmounted the live port"
    );
    assert!(lab.mounted("item-86"));
    assert!(!lab.mounted("item-50"));
    lab.notice(1, 400.);
    lab.engine.set_scroll_interactive(true);
    lab.scroll(480., 10840.);
    assert_eq!(lab.row(), Some(row));
    assert!(lab.mounted("item-12"));
    assert!(lab.mounted("item-88"));
}

#[test]
fn an_idle_append_covers_both_ends_until_the_host_applies_it() {
    let mut lab = Lab::from_source(&page_source("scrollFollowEnd=true", 200, 76, 76), Some(0.));
    lab.drag_to(7800., 7800.);
    lab.press("add");
    let row = lab.row().unwrap();
    assert_eq!(row.kind, 0);
    assert!(lab.mounted("item-195"), "the old end must remain covered");
    assert!(lab.mounted("item-275"));
    assert!(!lab.mounted("item-240"));
    lab.answer(row, 0., 10840.);
    lab.scroll(10840., 10840.);
    assert!(!lab.mounted("item-195"));
    assert!(lab.mounted("item-275"));
    assert_eq!(lab.row(), None);
}

#[test]
fn a_refused_host_band_does_not_publish_an_unmeasured_displacement() {
    let mut lab = Lab::with_screen(
        r#"component App
  state before = 0
  state divisor = 0
  action page
    before = 50
  action repair
    divisor = 1
  view
    column width="100%" height="100%"
      button testId="page" press=page
        text "Load history"
      button testId="repair" press=repair
        text "Repair"
      list id="feed" virtualized=true listStyle="none" estimated-item-height=160 testId="list" width="100%" height=600
        for i in range(before + 200) key=i - before
          row testId=`item-${i}` width="100%" height=(i == 35 && i < before ? 30 / divisor : i < before ? 30 : 160)
            text `Row ${i}` font-size=16
"#,
        Some(0.),
        900.,
    );
    lab.engine.set_scroll_interactive(true);
    lab.scroll(600., 31400.);
    lab.run_press("page");
    for _ in 0..2 {
        match lab.engine.take_revision() {
            Err(message) => assert!(
                message.contains("list viewport measurement refused"),
                "{message}"
            ),
            Ok(_) => panic!("published the list without measuring its host window"),
        }
        assert_eq!(lab.row(), None);
    }
    lab.press("repair");
    let row = lab.row().unwrap();
    assert_eq!(row.total, 1500.);
    assert_eq!(row.sequence, 1);
    assert!(lab.mounted("item-39"));
    lab.answer(row, 1500., 2100.);
    lab.scroll(2100., 32900.);
    assert_eq!(lab.row(), None);
}

#[cfg(exact_host_appkit)]
#[test]
fn mac_keeps_only_the_contiguous_reserve_after_a_deferred_prepend() {
    let mut lab = Lab::from_source(
        r#"component App
  state before = 0
  state offset = 0
  action page
    before = 240
  action moved(x: number, y: number)
    offset = y
  view
    column width="100%" height="100%"
      button testId="page" press=page
        text "Load history"
      list id="feed" virtualized=true listStyle="none" estimated-item-height=5 height=96 width=120 testId="list" scroll=moved
        for i in range(before + 600) key=i - before
          view height=5 testId=`item-${i}`
"#,
        Some(0.),
    );
    lab.engine.set_scroll_interactive(true);
    lab.scroll(400., 2904.);
    lab.scroll(402., 2904.);
    lab.press("page");
    assert_eq!(lab.row().map(|r| r.total), Some(1200.));
    for at in [402., 404., 406., 410., 455.] {
        lab.scroll(at, 4104.);
        let first = (at / 5.) as i32;
        for offset in [0, 240] {
            let row = first + offset;
            assert!(lab.mounted(&format!("item-{row}")));
            assert!(lab.mounted(&format!("item-{}", row + 19)));
        }
        // The gap starts one viewport behind the destination. Its
        // presence must not make an extra two viewports look loaded.
        assert!(!lab.mounted(&format!("item-{}", first + 200)));
    }
}

#[cfg(not(any(exact_host_appkit, exact_android_canvas)))]
#[test]
fn uikit_keeps_velocity_lookahead_and_the_usual_resting_window() {
    let source = r#"component App
  view
    list virtualized=true listStyle="none" height=800 width=320 estimated-item-height=65 testId="list"
      for i in range(82) key=i
        view height=65 testId=`item-${i}`
"#;
    let mut lab = Lab::with_screen(source, Some(0.), 800.);
    lab.scroll(0., 4530.);
    lab.engine.set_scroll_interactive(true);
    lab.scroll(1600., 4530.);
    assert!(lab.mounted("item-70"));
    assert!(!lab.mounted("item-71"));
    // UIKit projects 4.5 steps ahead on a fast drag. Both samples
    // still have coverage, even though a slow coast can refill earlier.
    let hi = lab.engine.scroll_quiet_interval(lab.list).unwrap().1;
    let coast = lab.engine.scroll_coast_interval(lab.list).unwrap().1;
    assert!((2500.0..2520.0).contains(&coast));
    assert!(hi >= 2100. + 4.5 * 250., "fast limit {hi}");
    lab.engine.set_scroll_interactive(false);
    lab.scroll(1800., 4530.);
    // The visible rows end at 2,600. One more viewport ends within row 52.
    assert!(lab.mounted("item-52"));
    assert!(!lab.mounted("item-53"));
}

#[cfg(not(any(exact_host_appkit, exact_android_canvas)))]
#[test]
fn uikit_keeps_the_cached_interval_until_rows_can_change() {
    let source = r#"component App
  view
    list virtualized=true listStyle="none" height=800 width=320 estimated-item-height=200 testId="list"
      for i in range(82) key=i
        view height=200
"#;
    let mut lab = Lab::with_screen(source, Some(0.), 800.);
    lab.scroll(0., 15600.);
    lab.engine.set_scroll_interactive(true);
    lab.scroll(500., 15600.);
    let rev = lab.snapshot.header.revision;
    let hi = lab.engine.scroll_quiet_interval(lab.list).unwrap().1;
    assert_eq!(lab.engine.scroll_coast_interval(lab.list), None);
    lab.scroll(890., 15600.);
    assert_eq!(lab.snapshot.header.revision, rev);
    assert!(hi >= 990., "cached limit {hi}");
}
