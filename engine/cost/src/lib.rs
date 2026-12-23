use exact_engine_api::*;
use exact_scene::Snapshot;
use serde_json::{json, Value};
#[cfg(test)]
use std::time::Instant;

fn font_metrics(chars: usize, bytes: usize, size: f32, width: f32) -> Metrics {
    let natural = chars as f32 * size * 0.5;
    let lines = if width > 0. {
        (natural / width).ceil().max(1.)
    } else {
        bytes.max(1) as f32
    };
    Metrics {
        width: natural.min(width),
        height: size * lines,
        baseline: size * 0.8,
    }
}
/// The cost fixtures' host font, shared by both engine drives.
pub struct Font;
impl Platform for Font {
    fn measure(&self, text: &str, size: f32, width: f32) -> Metrics {
        font_metrics(text.chars().count(), text.len(), size, width)
    }
}
impl exact_scene::text::StyledPlatform for Font {
    fn measure(&self, r: &exact_scene::text::Measurement<'_>) -> Metrics {
        let width = match r.width {
            exact_scene::text::AxisOffer::Definite(w) => w,
            exact_scene::text::AxisOffer::MinContent => 0.,
            exact_scene::text::AxisOffer::MaxContent => f32::INFINITY,
        };
        let (chars, bytes) = r.runs.iter().fold((0usize, 0usize), |(c, b), run| {
            (c + run.text.chars().count(), b + run.text.len())
        });
        font_metrics(chars, bytes, r.runs[0].style.font_size, width)
    }
}

mod counter;
pub use counter::{measured, Cost};
/// What a reading splits and keeps beyond the engine's own brackets.
pub struct Options<E> {
    /// A layout-only entry, run before each take in its own `layout` bracket, so that the
    /// take holds publication alone; `None` where the engine has none.
    pub layout: Option<fn(&mut E)>,
    /// Keep each applied frame for the comparison.
    pub frames: bool,
    /// Take once more before each acknowledgement, in its own [`BLOCKED`] bracket.
    pub blocked: bool,
}
impl<E> Default for Options<E> {
    fn default() -> Self {
        Self::with_frames(true)
    }
}
impl<E> Clone for Options<E> {
    fn clone(&self) -> Self {
        Self {
            layout: self.layout,
            frames: self.frames,
            blocked: self.blocked,
        }
    }
}

impl<E> Options<E> {
    pub fn with_frames(frames: bool) -> Self {
        Self {
            layout: None,
            frames,
            blocked: false,
        }
    }
}

/// The host applies each revision in this bracket. Both engine totals exclude it.
pub const APPLICATION: &str = "apply";

/// Hosts without an instruction counter still record the phases of a turn.
/// The driver refuses to read their zero costs as instruction counts.
pub fn phase<T>(s: &mut Sample, label: &str, f: impl FnOnce() -> T) -> T {
    if COUNTER {
        return s.phase(label, f);
    }
    let v = f();
    s.phases.push((label.into(), Cost::default()));
    v
}
/// Whether this host counts retired instructions.
const COUNTER: bool = cfg!(target_os = "macos");

/// A take before an acknowledgement belongs to the turn. Both drivers exclude
/// its bracket from the engine total.
pub const BLOCKED: &str = "blocked-publication";
#[derive(Clone, Default)]
pub struct Sample {
    /// Take once more before each acknowledgement, in its own [`BLOCKED`] bracket.
    pub blocked: bool,
    pub publications: Vec<usize>,
    pub frames: Vec<(exact_scene::Tables, String)>,
    pub phases: Vec<(String, Cost)>,
    pub bytes: usize,
    pub body_bytes: usize,
    pub changed: usize,
    pub revisions: usize,
    pub reads: usize,
    pub writes: usize,
    pub read_names: Vec<String>,
    pub write_names: Vec<String>,
    pub texts: Vec<String>,
    pub url: String,
}
impl Sample {
    pub fn cost(&self) -> Cost {
        Cost {
            instructions: self.phases.iter().map(|p| p.1.instructions).sum(),
            ns: self.phases.iter().map(|p| p.1.ns).sum(),
        }
    }
    fn phase<T>(&mut self, label: &str, f: impl FnOnce() -> T) -> T {
        let (v, c) = measured(f);
        self.phases.push((label.into(), c));
        v
    }
}
pub fn accepted(v: Verdict) {
    assert_eq!(v, Verdict::Accepted);
}
pub fn find<E: Engine>(e: &mut E, id: &str) -> u32 {
    match e.sync(Question::Find { test_id: id.into() }).unwrap() {
        Answered::Node(Some(n)) => n,
        v => panic!("missing {id}: {v:?}"),
    }
}
pub fn event<E: Engine>(e: &mut E, v: Event) {
    assert_eq!(e.post(v), Verdict::Queued);
    accepted(e.run());
    assert_eq!(e.run(), Verdict::Idle);
}
pub fn work<E: Engine>(e: &mut E, method: &str, suffix: &str) -> E::Capability {
    let mut w = e.take_work();
    assert_eq!(w.len(), 1, "expected one {method} {suffix}: {w:?}");
    let w = w.pop().unwrap();
    assert_eq!(w.method, method);
    assert!(w.url.ends_with(suffix), "{}", w.url);
    w.capability
}
pub fn response_owned(body: Vec<u8>) -> Reply {
    Reply::Response {
        status: 200,
        headers: vec![],
        body,
    }
}
pub fn response(body: &[u8]) -> Reply {
    response_owned(body.to_vec())
}
fn present<E: Engine>(e: &mut E, snapshot: &mut Snapshot, sample: &mut Sample) {
    publish(e, snapshot, sample, None);
}
/// Node identities a revision affects: node records, side rows keyed by node, and node removals.
pub fn changed(r: &exact_scene::Revision) -> usize {
    let mut ids = Vec::with_capacity(r.nodes.len() + r.removals.len());
    ids.extend(r.nodes.iter().map(|n| n.node));
    struct Changed<'a>(&'a exact_scene::Revision, &'a mut Vec<u32>);
    impl exact_scene::Visit for Changed<'_> {
        fn side<R: exact_scene::Side>(&mut self) {
            if R::BY_NODE {
                self.1
                    .extend(R::rows(self.0).iter().map(|r| r.key() as u32));
            }
        }
    }
    exact_scene::each_side(&mut Changed(r, &mut ids));
    let node = exact_scene::Table::Node as u32;
    ids.extend(
        r.removals
            .iter()
            .filter(|r| r.table == node)
            .map(|r| r.key as u32),
    );
    ids.sort_unstable();
    ids.dedup();
    ids.len()
}
/// Without options, measure layout and scene production together and omit host
/// application. The core driver supplies options to measure application separately.
pub fn publish<E: Engine>(
    e: &mut E,
    snapshot: &mut Snapshot,
    s: &mut Sample,
    options: Option<&Options<E>>,
) {
    let blocked = options.map_or(s.blocked, |o| o.blocked);
    let frames = options.is_none_or(|o| o.frames);
    for _ in 0..64 {
        let r = if let Some(o) = options {
            if let Some(layout) = o.layout {
                phase(s, "layout", || layout(e));
            }
            phase(s, "take", || e.take_revision().unwrap())
        } else {
            s.phase("layout+scene", || e.take_revision().unwrap())
        };
        let count = r.as_ref().map_or(0, changed);
        s.publications.push(count);
        let Some(r) = r else { return };
        s.bytes += r.size();
        s.changed += count;
        s.revisions += 1;
        if options.is_some() {
            phase(s, APPLICATION, || snapshot.apply(&r).unwrap());
        } else {
            snapshot.apply(&r).unwrap();
        }
        if blocked {
            let again = phase(s, BLOCKED, || e.take_revision().unwrap());
            assert!(again.is_none(), "a take before its acknowledgement");
            s.publications.push(0);
        }
        let h = r.header;
        phase(s, "acknowledge", || {
            accepted(e.acknowledge(Acknowledgement::new(h.session, h.revision, h.generation)))
        });
        if frames {
            s.frames.push((snapshot.tables(), e.url()));
        }
    }
    panic!("publication never settles; bound the fill");
}
fn settle<E: Engine>(e: &mut E, s: &mut Snapshot) {
    present(e, s, &mut Sample::default());
}
pub fn press<E: Engine>(e: &mut E, id: &str) {
    let node = find(e, id);
    event(e, Event::Press { node });
}
pub fn open_list<E: Engine>(e: &mut E, reply: Reply) {
    e.open("/").unwrap();
    let c = work(e, "GET", "/notes");
    accepted(e.deliver(&c, reply));
}
fn listed<E: Engine>(e: &mut E, s: &mut Snapshot, body: &[u8]) {
    open_list(e, response(body));
    settle(e, s);
}
fn detail<E: Engine>(e: &mut E, s: &mut Snapshot) {
    request_detail(e);
    settle(e, s);
}
pub fn request_detail<E: Engine>(e: &mut E) {
    press(e, "row-1");
    let c = work(e, "GET", "/notes/1");
    accepted(e.deliver(&c, response(ONE)));
}
/// Encode the measured reply in row order. Equal replies reverse the two fields.
pub fn row_body(n: usize, reverse: bool, row: impl Fn(usize) -> (usize, bool)) -> Vec<u8> {
    use std::io::Write;
    let mut out = Vec::with_capacity(2 + n * 32);
    out.push(b'[');
    for i in 0..n {
        if i > 0 {
            out.push(b',');
        }
        let (id, changed) = row(i);
        let x = if changed { "x" } else { "" };
        if reverse {
            write!(out, r#"{{"title":"Note {id}{x}","id":{id}}}"#).unwrap();
        } else {
            write!(out, r#"{{"id":{id},"title":"Note {id}{x}"}}"#).unwrap();
        }
    }
    out.push(b']');
    out
}
pub fn bodies(n: usize, changed: bool) -> Vec<u8> {
    row_body(n, false, |i| (i + 1, changed && i == 0))
}
pub fn texts(snapshot: &Snapshot) -> Vec<String> {
    snapshot
        .tables()
        .sides
        .texts
        .values()
        .map(|(_, t)| t.clone())
        .collect()
}

pub fn title(node: u32, text: &str) -> Event {
    Event::Text {
        node,
        text: text.into(),
    }
}

pub const ONE: &[u8] = br#"{"id":1,"title":"Note 1"}"#;
pub const ONE_X: &[u8] = br#"{"id":1,"title":"Note 1x"}"#;

/// The first note's reply and the refresh it releases.
pub fn refresh<E: Engine>(e: &mut E, path: &str) -> E::Capability {
    let c = work(e, "PATCH", path);
    accepted(e.deliver(&c, response(ONE)));
    work(e, "GET", "/notes")
}

pub fn run<E: Engine>(e: E, n: usize, turn: usize) -> Sample {
    run_with(e, n, turn, false)
}
/// [`run`], with a blocked take before each of the turn's acknowledgements.
pub fn run_with<E: Engine>(mut e: E, n: usize, turn: usize, blocked: bool) -> Sample {
    let body = bodies(n, false);
    let changed = bodies(n, true);
    let mut s = Snapshot::default();
    if turn != 1 {
        listed(&mut e, &mut s, &body);
    }
    if turn >= 5 || turn == 2 || turn == 3 {
        detail(&mut e, &mut s);
    }
    let mut pending = None;
    if turn == 2 || turn == 3 {
        press(&mut e, "save");
        pending = Some(refresh(&mut e, "/notes/1"));
        event(&mut e, Event::Back);
        settle(&mut e, &mut s);
    }
    if turn == 6 || turn == 7 {
        let node = find(&mut e, "title");
        event(&mut e, title(node, "Note 1x"));
        settle(&mut e, &mut s);
    }
    let node = match turn {
        4 => find(&mut e, "row-1"),
        5 => find(&mut e, "title"),
        7 => find(&mut e, "save"),
        _ => 0,
    };
    let from = e.next_turn_index();
    let mut sample = Sample {
        blocked,
        ..Sample::default()
    };
    match turn {
        1 => {
            let reply = response(&body);
            sample.phase("open+list-reply", || open_list(&mut e, reply));
        }
        2 | 3 => {
            let reply = response(if turn == 2 { &changed } else { &body });
            sample.phase("list-reply", || {
                accepted(e.deliver(pending.as_ref().unwrap(), reply))
            });
        }
        4 => {
            let c = sample.phase("press", || {
                event(&mut e, Event::Press { node });
                work(&mut e, "GET", "/notes/1")
            });
            present(&mut e, &mut s, &mut sample);
            let reply = response(ONE);
            sample.phase("detail-reply", || accepted(e.deliver(&c, reply)));
        }
        5 => sample.phase("type", || event(&mut e, title(node, "Note 1x"))),
        6 => sample.phase("back", || event(&mut e, Event::Back)),
        7 => {
            let c = sample.phase("send", || {
                event(&mut e, Event::Press { node });
                work(&mut e, "PATCH", "/notes/1")
            });
            present(&mut e, &mut s, &mut sample);
            let reply = response(ONE_X);
            let c = sample.phase("mutation-reply", || {
                accepted(e.deliver(&c, reply));
                work(&mut e, "GET", "/notes")
            });
            present(&mut e, &mut s, &mut sample);
            let reply = response(&changed);
            sample.phase("refresh-reply", || accepted(e.deliver(&c, reply)));
        }
        _ => unreachable!(),
    }
    present(&mut e, &mut s, &mut sample);
    for t in e.turns(from) {
        sample.reads += t.reads.len();
        sample.writes += t.writes.len();
        sample
            .read_names
            .extend(t.reads.iter().map(|r| format!("{:?}:{}", r.kind, r.name)));
        sample
            .write_names
            .extend(t.writes.iter().map(|w| w.slot.clone()));
    }
    sample.texts = texts(&s);
    sample.url = e.url();
    sample
}
#[cfg(test)]
pub(crate) fn core_engine(plan: &[u8]) -> exact_core_engine::CoreEngine {
    let plan = exact_plan::Plan::decode(plan).unwrap();
    exact_core_engine::CoreEngine::new(
        &plan,
        7,
        exact_core_engine::HostInputs {
            viewport: DEFAULT_VIEWPORT,
            platform: Box::new(Font),
            column: exact_core_plan::StyleColumn::Web,
        },
    )
    .unwrap()
}
pub fn same(a: &Sample, b: &Sample) -> Result<(), String> {
    if a.frames != b.frames || a.texts != b.texts || a.url != b.url {
        return Err("published texts or URL differ".into());
    }
    Ok(())
}
pub fn median(mut v: Vec<u64>) -> u64 {
    v.sort_unstable();
    v[v.len() / 2]
}
pub fn summary(v: &[Sample]) -> Value {
    let first = &v[0];
    let phases: Vec<_> = first
        .phases
        .iter()
        .enumerate()
        .map(|(i, (name, _))| {
            json!({
        "name":name, "instructions":median(v.iter().map(|s| s.phases[i].1.instructions).collect()),
        "wall_ns_min":v.iter().map(|s| s.phases[i].1.ns).min(),
        "wall_ns_median":median(v.iter().map(|s| s.phases[i].1.ns).collect())})
        })
        .collect();
    json!({"repetitions":v.len(), "instructions":median(v.iter().map(|s| s.cost().instructions).collect()),
        "wall_ns_min":v.iter().map(|s| s.cost().ns).min(),
        "wall_ns_median":median(v.iter().map(|s| s.cost().ns).collect()),
        "revision_bytes":first.bytes,"changed_nodes":first.changed,"revisions":first.revisions,
        "reads":first.reads,"writes":first.writes,"read_names":first.read_names,
        "write_names":first.write_names,"phases":phases,"publication_changed_nodes":first.publications})
}

#[cfg(test)]
mod resident;
mod rows;
pub use rows::{rows_plan, rows_run};

/// The row fixture used by both plan admission and window measurements.
pub fn wide_source(virtualized: bool) -> String {
    let rows = include_str!("../fixtures/rows.contract");
    if !virtualized {
        return rows.to_owned();
    }
    let column = "      column:\n        for";
    assert_eq!(rows.matches(column).count(), 1);
    let list = "      list testId=\"window\" virtualized=true height=96 estimated-item-height=32 scrollTop=offset:\n        for";
    rows.replace(column, list)
}

pub fn ceiling(count: u64, limit: u64) -> Result<(), String> {
    if count > limit {
        Err(format!("{count} exceeds {limit}; reduce instructions"))
    } else {
        Ok(())
    }
}
pub const RATIO_NOISE: f64 = 0.05;
pub fn law(ratio: f64, bound: f64, awaited: Option<f64>) -> Result<(), String> {
    obligation(ratio, bound, awaited)?;
    if awaited.is_some_and(|old| ratio > old * (1. + RATIO_NOISE)) {
        Err(format!(
            "ratio {ratio} exceeds recorded {} plus {}% replay noise; reduce work",
            awaited.unwrap(),
            RATIO_NOISE * 100.
        ))
    } else {
        Ok(())
    }
}
fn obligation(ratio: f64, bound: f64, awaited: Option<f64>) -> Result<(), String> {
    if !ratio.is_finite() || ratio <= 0. {
        return Err("invalid ratio; qualify the instrument".into());
    }
    if awaited.is_some_and(|old| !old.is_finite() || old <= bound) {
        return Err("invalid awaited bound; record a finite failing ratio".into());
    }
    match awaited {
        // Within replay noise of its bound an awaited law would hold in one run and fail in the next.
        Some(_) if ratio <= bound * (1. - RATIO_NOISE) => {
            Err("law now holds; remove its awaited entry".into())
        }
        None if ratio > bound => Err(format!("ratio {ratio} exceeds law {bound}; fix the engine")),
        _ => Ok(()),
    }
}

pub fn calibration(empty: u64, a: u64, b: u64) -> Result<(), String> {
    let low = a.min(b);
    if low == 0
        || a.abs_diff(b) as f64 / low as f64 > 0.02
        || empty > 25_000
        || empty.saturating_mul(20) > low
    {
        Err("qualify the counter: repeats must agree within 2%; empty must be at most 25000 and below 5%".into())
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests;
