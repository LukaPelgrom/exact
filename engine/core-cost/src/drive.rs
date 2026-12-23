//! One measured operation on either engine: the setup outside the brackets, the input,
//! its reply and each publication attempt inside them, as `engine/cost` brackets them.
use exact_engine_api::*;
pub use exact_engine_cost::find;
use exact_engine_cost::{
    accepted, event, open_list, press, refresh, request_detail, response, response_owned, texts,
    title, work, Sample, ONE, ONE_X,
};
use exact_scene::Snapshot;

pub use exact_engine_cost::{phase, Options, APPLICATION, BLOCKED};
/// A bracket's instructions, on a host that counted them.
pub fn instructions(c: &exact_engine_cost::Cost) -> u64 {
    assert!(
        cfg!(target_os = "macos"),
        "instruction measurements need macOS ri_instructions; run on a counter-capable host"
    );
    c.instructions
}

/// Every publication attempt until an empty take, each take, application and
/// acknowledgement in its own bracket and the nodes each attempt changes beside them; the
/// applied scene of each is kept for the comparison.
pub fn present<E: Engine>(e: &mut E, snapshot: &mut Snapshot, s: &mut Sample, o: &Options<E>) {
    exact_engine_cost::publish(e, snapshot, s, Some(o));
}
fn settle<E: Engine>(e: &mut E, snapshot: &mut Snapshot) {
    let quiet = Options::with_frames(false);
    present(e, snapshot, &mut Sample::default(), &quiet);
}
fn boot_list<E: Engine>(e: &mut E, snapshot: &mut Snapshot, n: usize) {
    open_list(e, response_owned(body(n, Op::Boot)));
    settle(e, snapshot);
}
fn open_detail<E: Engine>(e: &mut E, snapshot: &mut Snapshot) {
    request_detail(e);
    settle(e, snapshot);
}

fn save_and_back<E: Engine>(e: &mut E, snapshot: &mut Snapshot) -> E::Capability {
    press(e, "save");
    let c = refresh(e, "/notes/1");
    event(e, Event::Back);
    settle(e, snapshot);
    c
}

fn scroll(node: u32, by: f64) -> Event {
    Event::Scroll {
        node,
        motion: ScrollMotion::By(by),
        position: None,
    }
}

fn edit(k: usize) -> &'static str {
    if k % 2 == 0 {
        "Note 1x"
    } else {
        "Note 1"
    }
}

/// Node identities a revision affects, as `engine/cost` counts them: node records, rows of
/// tables keyed by node, and node removals.
pub use exact_engine_cost::changed;

/// The Rows fixture's operations at one size. Positions are row indices.
#[derive(Clone, Copy, Debug)]
pub enum Op {
    Boot,
    Press(usize),
    Equal,
    One(usize),
    All,
    Insert(usize),
    Remove(usize),
    Move,
    Scroll,
    /// A property of the rows' parent changes, on [`crate::parent_source`]'s plan.
    Parent,
}
impl Op {
    pub fn name(self, n: usize) -> String {
        let at = |i: usize| match i {
            0 => "head".to_string(),
            i if i + 1 >= n => "tail".into(),
            _ => "middle".into(),
        };
        match self {
            Op::Boot => "boot".into(),
            Op::Press(i) => format!("press-{}", at(i)),
            Op::Equal => "reply-equal".into(),
            Op::One(i) => format!("reply-one-{}", at(i)),
            Op::All => "reply-all".into(),
            Op::Insert(i) => format!("insert-{}", at(i)),
            Op::Remove(i) => format!("remove-{}", at(i)),
            Op::Move => "move-head-to-tail".into(),
            Op::Scroll => "scroll-one-row".into(),
            Op::Parent => "parent-property".into(),
        }
    }
    /// The matrix at `n` rows: first, middle and last where a position applies.
    pub fn matrix(n: usize) -> Vec<Op> {
        let at = [0, n / 2, n - 1];
        let mut v = vec![Op::Boot];
        v.extend(at.map(Op::Press));
        v.push(Op::Equal);
        v.extend(at.map(Op::One));
        v.push(Op::All);
        v.extend([0, n / 2, n].map(Op::Insert));
        v.extend(at.map(Op::Remove));
        v.push(Op::Move);
        v
    }
}

/// A list body with `n` rows after an operation; an equal body reverses field order.
pub fn body(n: usize, op: Op) -> Vec<u8> {
    match op {
        Op::One(i) | Op::Remove(i) => assert!(i < n),
        Op::Insert(i) => assert!(i <= n),
        Op::Move => assert!(n > 0),
        _ => {}
    }
    let len = match op {
        Op::Insert(_) => n + 1,
        Op::Remove(_) => n - 1,
        _ => n,
    };
    exact_engine_cost::row_body(len, matches!(op, Op::Equal), |i| {
        let id = match op {
            Op::Insert(at) if i == at => n + 1,
            Op::Insert(at) if i > at => i,
            Op::Remove(at) if i >= at => i + 2,
            Op::Move => (i + 1) % n + 1,
            _ => i + 1,
        };
        (
            id,
            matches!(op, Op::All) || matches!(op, Op::One(at) if at == i),
        )
    })
}

/// `engine/cost/fixtures/rows.contract`: rows addressed by position, with a queue.
pub fn rows_fixture() -> Vec<u8> {
    contract::compile(&exact_engine_cost::wide_source(false))
        .unwrap()
        .encode()
}

/// One reading of `op` at `n` rows on a fresh engine; `observe` runs after setup and after
/// the measured operation, outside every bracket.
pub fn rows_op<E: Engine>(e: E, n: usize, op: Op, observe: impl FnMut(&E)) -> Sample {
    rows_op_with(e, n, op, observe, &Options::default())
}

/// [`rows_op`] with its options. The setup's last frame is kept first, so that the
/// comparison numbers identities from it; the scroll checks the offset it reached.
pub fn rows_op_with<E: Engine>(
    mut e: E,
    n: usize,
    op: Op,
    mut observe: impl FnMut(&E),
    o: &Options<E>,
) -> Sample {
    let mut snapshot = Snapshot::default();
    let mut s = Sample::default();
    if let Op::Boot = op {
        let reply = response_owned(body(n, Op::Boot));
        observe(&e);
        phase(&mut s, "open+list-reply", || open_list(&mut e, reply));
        present(&mut e, &mut snapshot, &mut s, o);
        observe(&e);
        return finish(e, snapshot, s);
    }
    boot_list(&mut e, &mut snapshot, n);
    match op {
        Op::Press(_) | Op::Parent => {
            // The E18 plan names a row by its id, one more than its index.
            let node = match op {
                Op::Press(i) => find(&mut e, &format!("row-{}", i + 1)),
                _ => find(&mut e, "relabel"),
            };
            keep_setup(&e, &snapshot, &mut s, o);
            observe(&e);
            phase(&mut s, "press", || event(&mut e, Event::Press { node }));
        }
        Op::Scroll => {
            let node = find(&mut e, "window");
            let from = e.turns(0).len() as u64;
            keep_setup(&e, &snapshot, &mut s, o);
            observe(&e);
            phase(&mut s, "scroll", || event(&mut e, scroll(node, 32.)));
            assert_eq!(
                scrolled(&e, from),
                Some(32.),
                "the offset the scroll reached"
            );
        }
        _ => {
            press(&mut e, "refresh");
            let c = refresh(&mut e, "/refresh");
            settle(&mut e, &mut snapshot);
            let bytes = body(n, op);
            s.body_bytes = bytes.len();
            let reply = response_owned(bytes);
            keep_setup(&e, &snapshot, &mut s, o);
            observe(&e);
            phase(&mut s, "list-reply", || accepted(e.deliver(&c, reply)));
        }
    }
    present(&mut e, &mut snapshot, &mut s, o);
    observe(&e);
    finish(e, snapshot, s)
}

/// One reading of a virtualized Rows one-row window exchange at `n` rows (`n >= 100`):
/// settles the 96 px port at the middle of the list (`(n / 2) * 24` px), then brackets a
/// single 24 px scroll step that mounts one row and retires one row.
pub fn window_exchange_op<E: Engine>(mut e: E, n: usize, o: &Options<E>) -> Sample {
    let mut snapshot = Snapshot::default();
    let mut s = Sample::default();
    boot_list(&mut e, &mut snapshot, n);
    let node = find(&mut e, "window");
    let middle = (n / 2) as f64 * 24.;
    event(&mut e, scroll(node, middle));
    settle(&mut e, &mut snapshot);
    let from = e.turns(0).len() as u64;
    keep_setup(&e, &snapshot, &mut s, o);
    phase(&mut s, "window-exchange", || {
        event(&mut e, scroll(node, 24.))
    });
    assert_eq!(
        scrolled(&e, from),
        Some(middle + 24.),
        "the offset the virtualized exchange reached"
    );
    present(&mut e, &mut snapshot, &mut s, o);
    finish(e, snapshot, s)
}

fn keep_setup<E: Engine>(e: &E, snapshot: &Snapshot, s: &mut Sample, o: &Options<E>) {
    if o.frames {
        s.frames.push((snapshot.tables(), e.url()));
    }
}

/// The offset the turn record gives the last scroll since turn `from`.
pub fn scrolled<E: Engine>(e: &E, from: u64) -> Option<f64> {
    e.turns(from).iter().rev().find_map(|t| match &t.cause {
        Cause::Event(Event::Scroll {
            position: Some(p), ..
        }) => Some(p.offset),
        _ => None,
    })
}

/// Repeats `op` on one booted engine `times` times or until `seconds` pass, so a sampling
/// profiler sees the operation and not the boot: a press presses the head row again, and
/// a reply alternates its body with the base body. Nothing is kept for a comparison.
pub fn repeat<E: Engine>(e: E, n: usize, op: Op, times: usize, seconds: u64) -> usize {
    profile(e, n, Some(op), times, seconds)
}

/// Types into Notes' title field on one booted engine with `n` notes listed and the first
/// open, `times` times or until `seconds` pass, alternating two texts.
pub fn type_repeatedly<E: Engine>(e: E, n: usize, times: usize, seconds: u64) -> usize {
    profile(e, n, None, times, seconds)
}

fn profile<E: Engine>(mut e: E, n: usize, op: Option<Op>, times: usize, seconds: u64) -> usize {
    let mut snapshot = Snapshot::default();
    let mut s = Sample::default();
    // Nothing kept for a comparison runs in the held loop.
    let quiet = Options::with_frames(false);
    boot_list(&mut e, &mut snapshot, n);
    enum Target {
        Rows(Op),
        Title(u32),
    }
    let target = match op {
        Some(op) => Target::Rows(op),
        None => {
            open_detail(&mut e, &mut snapshot);
            Target::Title(find(&mut e, "title"))
        }
    };
    let start = std::time::Instant::now();
    let mut done = 0;
    while done < times && start.elapsed().as_secs() < seconds {
        match target {
            Target::Title(node) => event(&mut e, title(node, edit(done))),
            Target::Rows(Op::Press(i)) => press(&mut e, &format!("row-{}", i + 1)),
            Target::Rows(op) => {
                press(&mut e, "refresh");
                let c = refresh(&mut e, "/refresh");
                present(&mut e, &mut snapshot, &mut s, &quiet);
                let next = if done % 2 == 0 { op } else { Op::Boot };
                accepted(e.deliver(&c, response_owned(body(n, next))));
            }
        }
        present(&mut e, &mut snapshot, &mut s, &quiet);
        s.phases.clear();
        s.frames.clear();
        done += 1;
    }
    done
}

/// Notes' phases on one engine with `n` notes, the host applying every revision and
/// keeping nothing else: the cold open, the list's reply, the press to the first note with
/// its reply, a typed character and Back. `mark` runs after each phase's publication.
pub fn notes_phases<E: Engine>(mut e: E, n: usize, mut mark: impl FnMut(&str, &E)) {
    let mut snapshot = Snapshot::default();
    // Unmeasured: a heap reading needs no instruction counter, which only macOS has.
    let mut settle = |e: &mut E| {
        while let Some(r) = e.take_revision().unwrap() {
            snapshot.apply(&r).unwrap();
            let h = r.header;
            accepted(e.acknowledge(Acknowledgement::new(h.session, h.revision, h.generation)));
        }
    };
    e.open("/").unwrap();
    let c = work(&mut e, "GET", "/notes");
    settle(&mut e);
    mark("open", &e);
    accepted(e.deliver(&c, response_owned(body(n, Op::Boot))));
    settle(&mut e);
    mark("list-reply", &e);
    request_detail(&mut e);
    settle(&mut e);
    mark("press", &e);
    let node = find(&mut e, "title");
    event(&mut e, title(node, "Note 1x"));
    settle(&mut e);
    mark("type", &e);
    event(&mut e, Event::Back);
    settle(&mut e);
    mark("back", &e);
}

fn finish<E: Engine>(e: E, snapshot: Snapshot, mut s: Sample) -> Sample {
    s.texts = texts(&snapshot);
    s.url = e.url();
    s
}

pub(crate) fn compare_frames(
    a: &[(exact_scene::Tables, String)],
    b: &[(exact_scene::Tables, String)],
) -> Result<crate::classes::Class, String> {
    if a.len() != b.len() {
        return Err(format!("{} and {} frames", a.len(), b.len()));
    }
    let mut frames = crate::classes::Frames::default();
    let mut worst = crate::classes::Class::Equal;
    for (i, (x, y)) in a.iter().zip(b).enumerate() {
        if x.1 != y.1 {
            return Err(format!("frame {i}: URL {} and {}", x.1, y.1));
        }
        match frames.compare(&x.0, &y.0) {
            (crate::classes::Class::Differs, why) => return Err(format!("frame {i}: {why}")),
            (class, _) => worst = worst.max(class),
        }
    }
    Ok(worst)
}

/// Two subjects' readings in the comparison's classes, the current engine's as the
/// reference: the worst class over every kept frame, and differing for any difference in
/// the frame count, the texts or the URL.
pub fn agree(reference: &Sample, core: &Sample) -> Result<crate::classes::Class, String> {
    let worst = compare_frames(&reference.frames, &core.frames)?;
    let sorted = |s: &Sample| {
        let mut t = s.texts.clone();
        t.sort();
        t
    };
    if sorted(reference) != sorted(core) || reference.url != core.url {
        return Err("texts or URL differ".into());
    }
    Ok(worst)
}

fn sample_total(s: &Sample) -> u64 {
    s.phases
        .iter()
        .filter(|(n, _)| n != APPLICATION && n != BLOCKED)
        .map(|(_, c)| instructions(c))
        .sum()
}

/// The phases of the reading whose total is lowest: one complete turn, as it ran.
pub fn cheapest(v: &[Sample]) -> Vec<(String, u64)> {
    v.iter()
        .min_by_key(|s| sample_total(s))
        .expect("at least one reading")
        .phases
        .iter()
        .map(|(n, c)| (n.clone(), instructions(c)))
        .collect()
}
/// The engine's work: every phase but the host's application and the blocked takes.
pub fn total(v: &[(String, u64)]) -> u64 {
    (v.iter())
        .filter(|p| p.0 != APPLICATION && p.0 != BLOCKED)
        .map(|p| p.1)
        .sum()
}
/// The phases summed by kind: the input (each bracket that is not a publication
/// attempt), layout, take, blocked take, the host's application and acknowledgement, each
/// by name.
pub fn by_kind(v: &[(String, u64)]) -> serde_json::Value {
    let mut kinds = std::collections::BTreeMap::<&str, u64>::new();
    for (name, n) in v {
        let kind = match name.as_str() {
            "layout" => "layout",
            "take" | "layout+scene" => "take",
            "acknowledge" => "acknowledge",
            BLOCKED => "blocked",
            APPLICATION => "application",
            _ => "input",
        };
        *kinds.entry(kind).or_default() += n;
    }
    serde_json::json!(kinds)
}

/// A Notes turn [`notes_turn`] counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotesStep {
    /// A press on the first row, which pushes the detail.
    Press,
    /// One typed character in the open note's title field.
    Type,
    /// Back from the open note to the list.
    Back,
}

/// One Notes turn with `n` notes listed, on a fresh engine: the press to the first note's
/// detail, or, with the first note open, a typed character or Back. `observe` runs before
/// the turn and after its publication, outside every bracket.
pub fn notes_turn<E: Engine>(
    mut e: E,
    n: usize,
    step: NotesStep,
    mut observe: impl FnMut(&E),
) -> Sample {
    let mut snapshot = Snapshot::default();
    let mut s = Sample::default();
    boot_list(&mut e, &mut snapshot, n);
    if step == NotesStep::Press {
        let node = find(&mut e, "row-1");
        observe(&e);
        phase(&mut s, "press", || event(&mut e, Event::Press { node }));
    } else {
        open_detail(&mut e, &mut snapshot);
        let node = find(&mut e, "title");
        observe(&e);
        if step == NotesStep::Type {
            phase(&mut s, "type", || event(&mut e, title(node, "Note 1x")));
        } else {
            phase(&mut s, "back", || event(&mut e, Event::Back));
        }
    }
    present(&mut e, &mut snapshot, &mut s, &Options::default());
    observe(&e);
    finish(e, snapshot, s)
}

/// A reply changing one row of Notes' list, after a save with the first note open and a
/// return to the list, on a fresh engine with `n` notes; `observe` runs before the reply
/// and after its publication, outside every bracket.
pub fn notes_reply<E: Engine>(mut e: E, n: usize, mut observe: impl FnMut(&E)) -> Sample {
    let mut snapshot = Snapshot::default();
    let mut s = Sample::default();
    boot_list(&mut e, &mut snapshot, n);
    open_detail(&mut e, &mut snapshot);
    let c = save_and_back(&mut e, &mut snapshot);
    let reply = response_owned(body(n, Op::One(0)));
    observe(&e);
    phase(&mut s, "list-reply", || accepted(e.deliver(&c, reply)));
    present(&mut e, &mut snapshot, &mut s, &Options::default());
    observe(&e);
    finish(e, snapshot, s)
}

/// A turn taken many times in a row on one engine, each as a shown input, so that its
/// acceptance reads the shown snapshot and pays for what earlier publications deferred.
#[derive(Clone, Copy, Debug)]
pub enum Consecutive {
    /// A shown press on the row at this index.
    Press(usize),
    /// A shown character typed into Notes' title field, the first note open.
    Type,
    /// A reply changing the row at this index, alternating with the base body, each with
    /// the shown press on `refresh` that follows it.
    Reply(usize),
}
impl Consecutive {
    pub fn name(self, n: usize) -> String {
        match self {
            Consecutive::Press(i) => Op::Press(i).name(n),
            Consecutive::Type => "notes-type".into(),
            Consecutive::Reply(i) => Op::One(i).name(n),
        }
    }
}

/// A shown input on `node` as the host's snapshot holds it.
fn shown(snapshot: &Snapshot, node: u32, input: Event) -> Event {
    let generation = snapshot.item(node).map_or(0, |i| i.node.generation);
    Event::Shown {
        revision: snapshot.header.revision,
        generation,
        input: Box::new(input),
    }
}

/// The engine's work in each of `times` consecutive turns after one setup on a fresh
/// engine: the shown input, every publication attempt until an empty take and each
/// acknowledgement, the host's application left out.
pub fn consecutive<E: Engine>(mut e: E, n: usize, kind: Consecutive, times: usize) -> Vec<u64> {
    let mut snapshot = Snapshot::default();
    let quiet = Options::with_frames(false);
    boot_list(&mut e, &mut snapshot, n);
    let mut out = Vec::with_capacity(times);
    match kind {
        Consecutive::Press(_) | Consecutive::Type => {
            let (label, node) = match kind {
                Consecutive::Press(i) => ("press", find(&mut e, &format!("row-{}", i + 1))),
                _ => {
                    open_detail(&mut e, &mut snapshot);
                    ("type", find(&mut e, "title"))
                }
            };
            for k in 0..times {
                let mut s = Sample::default();
                let input = match kind {
                    Consecutive::Press(_) => Event::Press { node },
                    _ => title(node, edit(k)),
                };
                let input = shown(&snapshot, node, input);
                phase(&mut s, label, || event(&mut e, input));
                present(&mut e, &mut snapshot, &mut s, &quiet);
                out.push(sample_total(&s));
            }
        }
        Consecutive::Reply(i) => {
            let node = find(&mut e, "refresh");
            let mut pending: Option<Sample> = None;
            for k in 0..=times {
                // The shown press that follows a reply reads what its publication deferred.
                let mut s = Sample::default();
                let input = shown(&snapshot, node, Event::Press { node });
                phase(&mut s, "shown", || event(&mut e, input));
                if let Some(mut reply) = pending.take() {
                    reply.phases.extend(s.phases.drain(..));
                    out.push(sample_total(&reply));
                }
                if k == times {
                    break;
                }
                let c = refresh(&mut e, "/refresh");
                settle(&mut e, &mut snapshot);
                let op = if k % 2 == 0 { Op::One(i) } else { Op::Boot };
                let reply = response_owned(body(n, op));
                let mut r = Sample::default();
                phase(&mut r, "list-reply", || accepted(e.deliver(&c, reply)));
                present(&mut e, &mut snapshot, &mut r, &quiet);
                pending = Some(r);
            }
        }
    }
    out
}

/// One of Notes' turns, taken many times in a row on one engine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotesTurn {
    /// Opening the list on a fresh engine and its reply; each turn constructs its engine
    /// outside every bracket.
    Open,
    /// The refreshed list's reply after a save, changing the first note and then not.
    ListReply,
    /// The refreshed list's reply after a save, equal to the list shown.
    EqualReply,
    /// A shown press on the first row and the detail's reply.
    Detail,
    /// A shown character typed into the open note's title.
    Type,
    /// Back from the open note to the list.
    Back,
    /// A shown press on save, the mutation's reply and the refreshed list's.
    Save,
}
impl NotesTurn {
    pub const ALL: [NotesTurn; 7] = [
        NotesTurn::Open,
        NotesTurn::ListReply,
        NotesTurn::EqualReply,
        NotesTurn::Detail,
        NotesTurn::Type,
        NotesTurn::Back,
        NotesTurn::Save,
    ];
    pub fn name(self) -> &'static str {
        match self {
            NotesTurn::Open => "open",
            NotesTurn::ListReply => "list-reply",
            NotesTurn::EqualReply => "equal-reply",
            NotesTurn::Detail => "press-to-detail",
            NotesTurn::Type => "type",
            NotesTurn::Back => "back",
            NotesTurn::Save => "save-and-refresh",
        }
    }
}

/// A shown text input on the button `id`, measured into `s`: both engines accept it
/// against the shown snapshot, so it reads what earlier publications deferred, and refuse
/// it at commit, so it changes nothing.
fn read_shown<E: Engine>(e: &mut E, snapshot: &Snapshot, id: &str, s: &mut Sample) {
    let node = find(e, id);
    let input = shown(snapshot, node, title(node, "x"));
    let (posted, ran) = phase(s, "shown-read", || (e.post(input), e.run()));
    assert_eq!((posted, ran), (Verdict::Queued, Verdict::CommitRefused));
}

/// The engine's work in each of `times` consecutive Notes turns after one setup on a
/// fresh engine from `make` with `n` notes: the turn, every publication attempt until an
/// empty take, each acknowledgement and the shown read that follows, the host's
/// application left out, with the bytes of the bodies the turn decodes. What returns to
/// the turn's starting page between turns is not measured. A turn `keep` names also keeps
/// its frames, taken outside every bracket.
pub fn notes_consecutive<E: Engine>(
    mut make: impl FnMut() -> E,
    n: usize,
    turn: NotesTurn,
    times: usize,
    keep: impl Fn(usize) -> bool,
) -> Vec<Sample> {
    let mut snapshot = Snapshot::default();
    let list = |changed: bool| crate::notes::list(n, changed);
    let mut out = Vec::with_capacity(times);
    if turn == NotesTurn::Open {
        for k in 0..times {
            let quiet = Options::with_frames(keep(k));
            let mut e = make();
            let mut snapshot = Snapshot::default();
            let mut s = Sample::default();
            let bytes = list(false);
            s.body_bytes = bytes.len();
            let reply = response_owned(bytes);
            phase(&mut s, "open+list-reply", || open_list(&mut e, reply));
            present(&mut e, &mut snapshot, &mut s, &quiet);
            read_shown(&mut e, &snapshot, "row-1", &mut s);
            out.push(s);
        }
        return out;
    }
    let mut e = make();
    boot_list(&mut e, &mut snapshot, n);
    if matches!(turn, NotesTurn::Type | NotesTurn::Save) {
        open_detail(&mut e, &mut snapshot);
    }
    for k in 0..times {
        let quiet = Options::with_frames(keep(k));
        let mut s = Sample::default();
        let next = match turn {
            NotesTurn::Open => unreachable!(),
            NotesTurn::Detail | NotesTurn::Save => {
                let save = turn == NotesTurn::Save;
                let (id, label, method) = if save {
                    let node = find(&mut e, "title");
                    event(&mut e, title(node, edit(k)));
                    settle(&mut e, &mut snapshot);
                    ("save", "send", "PATCH")
                } else {
                    ("row-1", "press", "GET")
                };
                let node = find(&mut e, id);
                let input = shown(&snapshot, node, Event::Press { node });
                let c = phase(&mut s, label, || {
                    event(&mut e, input);
                    work(&mut e, method, "/notes/1")
                });
                present(&mut e, &mut snapshot, &mut s, &quiet);
                let changed = save && k % 2 == 0;
                let bytes = if changed { ONE_X } else { ONE };
                s.body_bytes = bytes.len();
                let reply = response(bytes);
                if save {
                    let c = phase(&mut s, "mutation-reply", || {
                        accepted(e.deliver(&c, reply));
                        work(&mut e, "GET", "/notes")
                    });
                    present(&mut e, &mut snapshot, &mut s, &quiet);
                    let body = list(changed);
                    s.body_bytes += body.len();
                    let reply = response_owned(body);
                    phase(&mut s, "refresh-reply", || accepted(e.deliver(&c, reply)));
                } else {
                    phase(&mut s, "detail-reply", || accepted(e.deliver(&c, reply)));
                }
                "save"
            }
            NotesTurn::Back => {
                open_detail(&mut e, &mut snapshot);
                phase(&mut s, "back", || event(&mut e, Event::Back));
                "row-1"
            }
            NotesTurn::Type => {
                let node = find(&mut e, "title");
                let input = shown(&snapshot, node, title(node, edit(k)));
                phase(&mut s, "type", || event(&mut e, input));
                "save"
            }
            NotesTurn::ListReply | NotesTurn::EqualReply => {
                open_detail(&mut e, &mut snapshot);
                let c = save_and_back(&mut e, &mut snapshot);
                let body = list(turn == NotesTurn::ListReply && k % 2 == 0);
                s.body_bytes = body.len();
                let reply = response_owned(body);
                phase(&mut s, "list-reply", || accepted(e.deliver(&c, reply)));
                "row-1"
            }
        };
        present(&mut e, &mut snapshot, &mut s, &quiet);
        read_shown(&mut e, &snapshot, next, &mut s);
        out.push(s);
        if turn == NotesTurn::Detail {
            event(&mut e, Event::Back);
            settle(&mut e, &mut snapshot);
        }
    }
    out
}
