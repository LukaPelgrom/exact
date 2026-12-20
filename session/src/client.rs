//! A client of a session. It implements [`Engine`]: each method is one request over the
//! transport, so whatever drives an engine drives a session the same way.
use crate::api::{self, Answer, Code, Op, Refused, Request};
use exact_engine_api::{
    Acknowledgement, Answered, CapabilityInfo, Engine, Event, Question, Refusal, Reply, Revision,
    Ticket, Turn, Verdict, Viewport, Work,
};
use std::cell::RefCell;
use std::io::{self, BufReader};
use std::os::unix::net::UnixStream;
use std::path::Path;
pub struct Client {
    line: RefCell<Line>,
    pub(crate) verb: Option<&'static str>,
}
struct Line {
    from: BufReader<UnixStream>,
    to: UnixStream,
    seq: u64,
    checkpoint: String,
    refused: Vec<Refused>,
}
impl Client {
    /// Attach to the session whose directory is `dir`.
    pub fn connect(dir: &Path) -> io::Result<Client> {
        Self::over(UnixStream::connect(crate::socket(dir))?)
    }

    pub fn over(stream: UnixStream) -> io::Result<Client> {
        let to = stream.try_clone()?;
        Ok(Client {
            verb: None,
            line: RefCell::new(Line {
                from: BufReader::new(stream),
                to,
                seq: 0,
                checkpoint: String::new(),
                refused: vec![],
            }),
        })
    }

    /// One request and its reply. A reply to another request, or none, is refused here.
    pub fn call(&self, op: Op) -> Result<Answer, Refused> {
        let line = &mut *self.line.borrow_mut();
        line.seq += 1;
        let closed = |e: io::Error| {
            Refused::new(Code::Closed, format!("the session's transport failed: {e}"))
        };
        let seq = line.seq;
        api::send(&mut line.to, &Request { seq, op }).map_err(closed)?;
        let reply: api::Reply = match api::receive(&mut line.from) {
            Ok(Some(reply)) => reply,
            Ok(None) => return Err(closed(io::ErrorKind::UnexpectedEof.into())),
            Err(e) if e.kind() == io::ErrorKind::InvalidData => {
                return Err(Refused::new(Code::Malformed, e.to_string()))
            }
            Err(e) => return Err(closed(e)),
        };
        if reply.seq != seq && reply.result.is_ok() {
            let message = format!("the reply to request {} came for {seq}", reply.seq);
            return Err(Refused::new(Code::OutOfOrder, message));
        }
        if !reply.checkpoint.is_empty() {
            line.checkpoint = reply.checkpoint;
        }
        reply.result
    }

    /// The checkpoint the last reply named.
    pub fn checkpoint(&self) -> String {
        self.line.borrow().checkpoint.clone()
    }

    /// The requests an [`Engine`] method could not report through its own type, each
    /// answered there by the value that does least: `Ended` (`Idle` for a run), nothing, or
    /// the empty URL.
    pub fn refusals(&self) -> Vec<Refused> {
        self.line.borrow().refused.clone()
    }

    fn ask<T>(&self, op: Op, pick: impl FnOnce(Answer) -> Result<T, Answer>) -> Option<T> {
        let refused = match self.call(op) {
            Ok(answer) => match pick(answer) {
                Ok(picked) => return Some(picked),
                Err(other) => Refused::new(Code::Malformed, format!("another answer: {other:?}")),
            },
            Err(refused) => refused,
        };
        self.line.borrow_mut().refused.push(refused);
        None
    }

    /// A refused `run` ran nothing, so it answers `Idle`; any other refusal `Ended`.
    fn verdict(&self, op: Op) -> Verdict {
        let refused = [Verdict::Ended, Verdict::Idle][(op == Op::Run) as usize];
        self.ask(op, pick!(Answer::Verdict, v => v))
            .unwrap_or(refused)
    }

    fn work(&self, op: Op) -> Vec<Work<CapabilityInfo>> {
        self.ask(op, pick!(Answer::Work, w => w))
            .unwrap_or_default()
    }

    /// Released work not yet answered or cancelled.
    pub fn outstanding(&self) -> Vec<Work<CapabilityInfo>> {
        self.work(Op::Outstanding)
    }
}

impl Engine for Client {
    /// The session holds the authority; a client names it by what a carrier may record.
    type Capability = CapabilityInfo;

    fn info(capability: &CapabilityInfo) -> CapabilityInfo {
        capability.clone()
    }

    fn post(&mut self, event: Event) -> Verdict {
        self.verdict(Op::Post(event))
    }

    fn run(&mut self) -> Verdict {
        self.verdict(Op::Run)
    }

    fn sync(&mut self, question: Question) -> Result<Answered, Verdict> {
        // Keep a mismatched protocol answer intact for its diagnostic.
        #[allow(clippy::result_large_err)]
        let answered = |a| match a {
            Answer::Answered(a) => Ok(Ok(a)),
            Answer::Verdict(v) => Ok(Err(v)),
            other => Err(other),
        };
        self.ask(Op::Sync(question), answered)
            .unwrap_or(Err(Verdict::Ended))
    }

    fn deliver(&mut self, capability: &CapabilityInfo, reply: Reply) -> Verdict {
        let capability = capability.clone();
        self.verdict(Op::Answer { capability, reply })
    }

    fn take_work(&mut self) -> Vec<Work<CapabilityInfo>> {
        self.work(Op::TakeWork)
    }

    fn take_cancelled(&mut self) -> Vec<Ticket> {
        let tickets = pick!(Answer::Tickets, t => t);
        self.ask(Op::TakeCancelled, tickets).unwrap_or_default()
    }

    fn resize(&mut self, viewport: Viewport) -> Verdict {
        self.verdict(Op::Resize(viewport))
    }
    fn refuse(&mut self, shown: Acknowledgement) -> Verdict {
        self.verdict(Op::Refuse(shown))
    }
    fn acknowledge(&mut self, shown: Acknowledgement) -> Verdict {
        self.verdict(Op::Acknowledge(shown))
    }
    fn take_revision(&mut self) -> Result<Option<Revision>, String> {
        let revision = pick!(Answer::Revision, r => r.map(|r| r.map(|r| *r)));
        let asked = self.ask(Op::TakeRevision, revision);
        asked.unwrap_or_else(|| Err("the session refused the request".into()))
    }

    fn open(&mut self, url: &str) -> Result<String, Refusal> {
        let opened = pick!(Answer::Opened, o => o.map_err(api::Unrouted::refusal));
        let refused = Refusal {
            reason: exact_location::Reason::Table,
            detail: "the session refused the request".into(),
            fix: "Start the session again with `exact open`.",
        };
        self.ask(Op::Open(url.into()), opened)
            .unwrap_or(Err(refused))
    }

    fn url(&self) -> String {
        self.ask(Op::Url, pick!(Answer::Url, u => u))
            .unwrap_or_default()
    }

    fn turns(&self, from: u64) -> Vec<Turn> {
        self.ask(Op::Turns(from), pick!(Answer::Turns, t => t))
            .unwrap_or_default()
    }
}
