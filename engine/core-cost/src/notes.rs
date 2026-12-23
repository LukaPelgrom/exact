//! Notes' matrix and reply schedules on either engine, with no counter: every verdict,
//! released and cancelled request and URL as a line, and every applied frame from the
//! first, so that the core's run is compared with the current engine's line for line and
//! frame by frame in the ledgers' classes.
use crate::classes::Class;
use exact_engine_api::*;
use exact_engine_cost::{response, texts, title, ONE, ONE_X};
use exact_scene::{Snapshot, Tables};

/// What one schedule observed on one engine.
#[derive(Default)]
pub struct Run {
    pub lines: Vec<String>,
    pub frames: Vec<(Tables, String)>,
}

/// One engine under a schedule: its applied scene, the requests it released by label and
/// what it observed.
pub struct Driver<E: Engine> {
    pub e: E,
    scene: Snapshot,
    held: Vec<(String, E::Capability)>,
    pub run: Run,
}

/// How a held request is answered.
#[derive(Clone, Copy, Debug)]
pub enum Answer<'a> {
    Ok(&'a [u8]),
    Status(u16),
    Failed(FailureKind),
}

impl<E: Engine> Driver<E> {
    pub fn new(e: E) -> Self {
        Self {
            e,
            scene: Snapshot::default(),
            held: vec![],
            run: Run::default(),
        }
    }
    fn note(&mut self, line: String) {
        self.run.lines.push(line);
    }
    /// Takes every revision until an empty take, applying and acknowledging each and
    /// keeping its frame; then records the released and cancelled work and the URL.
    fn settle(&mut self) {
        for _ in 0..64 {
            let r = match self.e.take_revision() {
                Ok(Some(r)) => r,
                Ok(None) => break,
                Err(why) => {
                    self.note(format!("take refused: {why}"));
                    break;
                }
            };
            if let Err(why) = self.scene.apply(&r) {
                self.note(format!("scene refused: {why:?}"));
                break;
            }
            let h = r.header;
            let v = self
                .e
                .acknowledge(Acknowledgement::new(h.session, h.revision, h.generation));
            if v != Verdict::Accepted {
                self.note(format!("acknowledge: {v:?}"));
            }
            self.run.frames.push((self.scene.tables(), self.e.url()));
        }
        for w in self.e.take_work() {
            let label = format!("{} {}", w.method, w.url);
            self.note(format!("work {label} {}", String::from_utf8_lossy(&w.body)));
            self.held.push((label, w.capability));
        }
        let cancelled = self.e.take_cancelled().len();
        if cancelled > 0 {
            self.note(format!("cancelled {cancelled}"));
        }
        let url = self.e.url();
        self.note(format!("url {url}"));
    }
    pub fn open(&mut self, url: &str) {
        let v = self.e.open(url);
        self.note(format!("open {url}: {v:?}"));
        self.settle();
    }
    fn input(&mut self, id: &str, action: &str, make: impl FnOnce(u32) -> Event) {
        let name = format!("{action} {id}");
        match self.e.sync(Question::Find { test_id: id.into() }) {
            Ok(Answered::Node(Some(node))) => return self.event(&name, make(node)),
            Ok(Answered::Node(None)) => {}
            v => self.note(format!("find {id}: {v:?}")),
        }
        self.note(format!("{name}: no node"));
    }
    fn event(&mut self, what: &str, v: Event) {
        let posted = self.e.post(v);
        let ran = self.e.run();
        let idle = self.e.run();
        self.note(format!("{what}: {posted:?} {ran:?} {idle:?}"));
        self.settle();
    }
    pub fn press(&mut self, id: &str) {
        self.input(id, "press", |node| Event::Press { node });
    }
    pub fn type_into(&mut self, id: &str, text: &str) {
        self.input(id, "type", |node| title(node, text));
    }
    pub fn back(&mut self) {
        self.event("back", Event::Back);
    }
    /// Answers the oldest held request whose label ends with `suffix`; with `again` the
    /// request stays held, so that a later answer delivers it a second time.
    pub fn reply(&mut self, suffix: &str, answer: Answer<'_>, again: bool) {
        let Some(at) = self.held.iter().position(|(l, _)| l.ends_with(suffix)) else {
            self.note(format!("reply {suffix}: nothing held"));
            return;
        };
        let reply = match answer {
            Answer::Ok(body) => response(body),
            Answer::Status(status) => Reply::Response {
                status,
                headers: vec![],
                body: vec![],
            },
            Answer::Failed(kind) => Reply::Failed {
                kind,
                message: "schedule failure".into(),
            },
        };
        let label = self.held[at].0.clone();
        let named = match answer {
            Answer::Ok(body) => format!("{} bytes", body.len()),
            other => format!("{other:?}"),
        };
        let v = self.e.deliver(&self.held[at].1, reply);
        if !again {
            self.held.remove(at);
        }
        self.note(format!("reply {label} {named}: {v:?}"));
        self.settle();
    }
    fn listed(&mut self, n: usize) {
        self.open("/");
        self.reply("/notes", Answer::Ok(&list(n, false)), false);
    }
    fn detail(&mut self, n: usize) {
        self.listed(n);
        self.press("row-1");
        self.reply("/notes/1", Answer::Ok(ONE), false);
    }
    /// The visible texts of the applied scene, sorted.
    pub fn finish(mut self) -> Run {
        let mut texts = texts(&self.scene);
        texts.sort();
        self.note(format!("texts {texts:?}"));
        self.run
    }
}

/// A list of `n` notes, the first renamed when `changed`.
pub use exact_engine_cost::bodies as list;

/// Every schedule's name: the matrix's turns, then the reply schedules.
pub const SCHEDULES: [&str; 16] = [
    "cold-open",
    "list-reply-changed",
    "list-reply-equal",
    "press-to-detail",
    "type",
    "back",
    "save-and-refresh",
    "not-found-and-home",
    "deep-link-ordered",
    "deep-link-reversed",
    "detail-after-back",
    "detail-status",
    "detail-failed",
    "save-failed",
    "list-duplicate",
    "list-mistyped",
];

/// Runs the named schedule at `n` notes on `e`.
pub fn schedule<E: Engine>(e: E, name: &str, n: usize) -> Run {
    let mut d = Driver::new(e);
    match name {
        "cold-open" => d.listed(n),
        "list-reply-changed" | "list-reply-equal" => {
            d.detail(n);
            d.press("save");
            d.reply("/notes/1", Answer::Ok(ONE), false);
            d.back();
            d.reply(
                "/notes",
                Answer::Ok(&list(n, name == "list-reply-changed")),
                false,
            );
        }
        "press-to-detail" => d.detail(n),
        "type" | "back" | "save-and-refresh" | "save-failed" => {
            d.detail(n);
            d.type_into("title", "Note 1x");
            match name {
                "back" => d.back(),
                "save-and-refresh" => {
                    d.press("save");
                    d.reply("/notes/1", Answer::Ok(ONE_X), false);
                    d.reply("/notes", Answer::Ok(&list(n, true)), false);
                }
                "save-failed" => {
                    d.press("save");
                    d.reply("/notes/1", Answer::Status(500), false);
                    d.back();
                }
                _ => {}
            }
        }
        "not-found-and-home" => {
            d.open("/nowhere");
            d.reply("/notes", Answer::Ok(&list(n, false)), false);
            d.press("not-found-home");
        }
        "deep-link-ordered" | "deep-link-reversed" => {
            d.open("/notes/1");
            let list = list(n, false);
            let mut answers = [("/notes", Answer::Ok(&list)), ("/notes/1", Answer::Ok(ONE))];
            if name.ends_with("reversed") {
                answers.reverse();
            }
            for (to, answer) in answers {
                d.reply(to, answer, false);
            }
            d.back();
        }
        "detail-after-back" => {
            d.listed(n);
            d.press("row-1");
            d.back();
            d.reply("/notes/1", Answer::Ok(ONE), false);
            d.press("row-2");
            d.reply(
                "/notes/2",
                Answer::Ok(br#"{"id":2,"title":"Note 2"}"#),
                false,
            );
        }
        "detail-status" => {
            d.listed(n);
            d.press("row-1");
            d.reply("/notes/1", Answer::Status(503), false);
        }
        "detail-failed" => {
            d.listed(n);
            d.press("row-1");
            d.reply("/notes/1", Answer::Failed(FailureKind::Network), false);
            d.type_into("title", "Typed");
        }
        "list-duplicate" => {
            d.open("/");
            d.reply("/notes", Answer::Ok(&list(n, false)), true);
            d.reply("/notes", Answer::Ok(&list(n, true)), false);
        }
        "list-mistyped" => {
            d.open("/");
            d.reply("/notes", Answer::Ok(br#"[{"id":1,"title":7}]"#), false);
        }
        other => panic!("no schedule {other}"),
    }
    d.finish()
}

/// The class of the core's run against the reference's: its lines must be equal and each
/// frame equal or a unit difference, frame by frame from the first.
pub fn compare(reference: &Run, core: &Run) -> Result<Class, String> {
    for (i, (a, b)) in reference.lines.iter().zip(&core.lines).enumerate() {
        if a != b {
            return Err(format!("line {i}: {a} | core {b}"));
        }
    }
    if reference.lines.len() != core.lines.len() {
        let (a, b) = (reference.lines.len(), core.lines.len());
        return Err(format!("{a} and {b} lines"));
    }
    crate::drive::compare_frames(&reference.frames, &core.frames)
}
