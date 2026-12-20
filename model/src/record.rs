use crate::*;
use alloc::{boxed::Box, format, string::String, vec, vec::Vec};
use core::fmt::Write as _;
use core::str::FromStr;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Record {
    pub index: u64,
    pub input: Command,
    pub reads: State,
    pub proposal: Proposal,
    pub verdict: Verdict,
    pub released: Vec<Ticket>,
    pub waited: Vec<Record>,
    /// Logical held UI operations cancelled by this reload.
    pub cancelled: Vec<u64>,
}

impl Record {
    pub(crate) fn new(index: u64, input: Command) -> Self {
        Self {
            index,
            input,
            reads: State::new(),
            proposal: Proposal::default(),
            verdict: Verdict::Idle,
            released: vec![],
            waited: vec![],
            cancelled: vec![],
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Schedule {
    pub scenario: u16,
    pub seed: u64,
    pub commands: Vec<Command>,
}

struct Tokens<'a>(core::str::SplitWhitespace<'a>);
impl<'a> Tokens<'a> {
    fn word(&mut self) -> Result<&'a str, String> {
        self.0
            .next()
            .ok_or_else(|| "Truncated record; supply every field.".into())
    }
    fn number<T: FromStr>(&mut self) -> Result<T, String> {
        self.word()?
            .parse()
            .map_err(|_| "Invalid number; use a bounded decimal integer.".into())
    }
    fn end(&mut self) -> Result<(), String> {
        if self.0.next().is_some() {
            Err("Trailing fields; use record version 2.".into())
        } else {
            Ok(())
        }
    }
}

pub(crate) fn split_exact<'a, const N: usize>(
    mut iter: impl Iterator<Item = &'a str>,
) -> Option<[&'a str; N]> {
    let mut out = [""; N];
    for slot in &mut out {
        *slot = iter.next()?;
    }
    iter.next().is_none().then_some(out)
}

struct EqFmt<'a>(&'a [u8]);
impl core::fmt::Write for EqFmt<'_> {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        self.0 = self.0.strip_prefix(s.as_bytes()).ok_or(core::fmt::Error)?;
        Ok(())
    }
}

fn named<T: Copy + core::fmt::Debug>(word: &str, values: &[T]) -> Result<T, String> {
    values
        .iter()
        .find(|v| {
            let mut m = EqFmt(word.as_bytes());
            write!(m, "{v:?}").is_ok() && m.0.is_empty()
        })
        .copied()
        .ok_or_else(|| format!("Unknown tag {word}; use a version 2 tag."))
}

fn kind_text(kind: Kind) -> &'static str {
    match kind {
        Kind::OneShot => "one",
        Kind::Subscription => "stream",
        Kind::Durable(Recovery::Idempotent) => "recover",
        Kind::Durable(Recovery::Unknown) => "unknown",
    }
}
fn kind(t: &mut Tokens<'_>) -> Result<Kind, String> {
    match t.word()? {
        "one" => Ok(Kind::OneShot),
        "stream" => Ok(Kind::Subscription),
        "recover" => Ok(Kind::Durable(Recovery::Idempotent)),
        "unknown" => Ok(Kind::Durable(Recovery::Unknown)),
        _ => Err("Unknown protocol; use one, stream, recover or unknown.".into()),
    }
}
fn source(t: &mut Tokens<'_>) -> Result<Source, String> {
    let s = Source {
        file: t.number()?,
        start: t.number()?,
        end: t.number()?,
    };
    if s.end < s.start {
        return Err("Invalid source range; end must follow start.".into());
    }
    Ok(s)
}
struct ShowComp(Completion);
impl core::fmt::Display for ShowComp {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self.0.answer {
            Answer::Value(v) => write!(f, "{} value {v}", self.0.sequence),
            Answer::Failed(s) => write!(f, "{} failed {s}", self.0.sequence),
        }
    }
}
fn completion(t: &mut Tokens<'_>) -> Result<Completion, String> {
    let sequence = t.number()?;
    let answer = match t.word()? {
        "value" => Answer::Value(t.number()?),
        "failed" => Answer::Failed(t.number()?),
        _ => return Err("Unknown answer; use value or failed.".into()),
    };
    Ok(Completion { sequence, answer })
}

impl Command {
    pub(crate) fn write_to(&self, out: &mut String) {
        match self {
            Self::Call {
                call,
                owner,
                action,
            } => match call {
                Call::Posted => _ = write!(out, "call post {owner} {action}"),
                Call::Sync(s) => _ = write!(out, "call {s:?} {owner} {action}"),
            },
            Self::Deliver { ticket, completion } => {
                _ = write!(out, "deliver {ticket} {}", ShowComp(*completion));
            }
            Self::ForeignDelivery {
                session,
                ticket,
                completion,
            } => {
                _ = write!(out, "foreign {session} {ticket} {}", ShowComp(*completion));
            }
            Self::Drop(t) => _ = write!(out, "drop {t}"),
            Self::Retire(o) => _ = write!(out, "retire {o}"),
            Self::Life { owner, life } => _ = write!(out, "life {owner} {life:?}"),
            Self::Create { parent, kind, key } => _ = write!(out, "create {parent} {kind:?} {key}"),
            Self::Drain => out.push_str("drain"),
            Self::Delay => out.push_str("delay"),
            Self::Suspend => out.push_str("suspend"),
            Self::Resume => out.push_str("resume"),
            Self::Reload => out.push_str("reload"),
            Self::RefuseNext => out.push_str("refuse"),
            Self::End => out.push_str("end"),
            Self::Restore => out.push_str("restore"),
            Self::RestoreFrom(image) => _ = write!(out, "restore-from {}", image.to_text()),
        }
    }
    pub fn to_text(&self) -> String {
        let mut out = String::new();
        self.write_to(&mut out);
        out
    }
    pub fn from_text(text: &str) -> Result<Self, String> {
        let mut t = Tokens(text.split_whitespace());
        let command = match t.word()? {
            "call" => {
                let call = match t.word()? {
                    "post" => Call::Posted,
                    word => Call::Sync(named(word, SyncCall::ALL)?),
                };
                Self::Call {
                    call,
                    owner: t.number()?,
                    action: t.number()?,
                }
            }
            "deliver" => Self::Deliver {
                ticket: t.number()?,
                completion: completion(&mut t)?,
            },
            "foreign" => Self::ForeignDelivery {
                session: t.number()?,
                ticket: t.number()?,
                completion: completion(&mut t)?,
            },
            "drop" => Self::Drop(t.number()?),
            "retire" => Self::Retire(t.number()?),
            "life" => Self::Life {
                owner: t.number()?,
                life: named(
                    t.word()?,
                    &[
                        Life::Active,
                        Life::HiddenKept,
                        Life::HiddenPaused,
                        Life::Inactive,
                        Life::Retired,
                    ],
                )?,
            },
            "create" => Self::Create {
                parent: t.number()?,
                kind: named(
                    t.word()?,
                    &[
                        OwnerKind::Session,
                        OwnerKind::Visit,
                        OwnerKind::Component,
                        OwnerKind::Argument,
                    ],
                )?,
                key: t.number()?,
            },
            "drain" => Self::Drain,
            "delay" => Self::Delay,
            "suspend" => Self::Suspend,
            "resume" => Self::Resume,
            "reload" => Self::Reload,
            "refuse" => Self::RefuseNext,
            "end" => Self::End,
            "restore" => Self::Restore,
            "restore-from" => Self::RestoreFrom(Box::new(DurableState::from_text(t.word()?)?)),
            _ => return Err("Unknown command; use schedule version 2.".into()),
        };
        t.end()?;
        Ok(command)
    }
}

pub(crate) fn write_intent(s: &mut String, e: &Intent) {
    let (order, key) = match e.ordering {
        Ordering::Independent => ("independent", 0),
        Ordering::Read(k) => ("read", k),
        Ordering::Send(k) => ("send", k),
    };
    let (k, src) = (kind_text(e.kind), e.source);
    let _ = write!(
        s,
        "{} {k} {} {order} {key} {} {} {}",
        e.owner, e.handler, src.file, src.start, src.end
    );
}

fn write_proposal(s: &mut String, p: &Proposal) {
    let _ = write!(s, "{}", p.writes.len());
    for w in &p.writes {
        let src = w.source;
        let _ = write!(
            s,
            " {} {} {} {} {}",
            w.key, w.value, src.file, src.start, src.end
        );
    }
    let _ = write!(s, " {}", p.effects.len());
    for e in &p.effects {
        s.push(' ');
        write_intent(s, e);
    }
}
pub(crate) fn proposal(text: &str) -> Result<Proposal, String> {
    let mut t = Tokens(text.split_whitespace());
    // A truncated trace can claim arbitrarily many writes or effects.
    let mut p = Proposal::default();
    for _ in 0..t.number::<usize>()? {
        p.writes.push(Write {
            key: t.number()?,
            value: t.number()?,
            source: source(&mut t)?,
        });
    }
    for _ in 0..t.number::<usize>()? {
        let owner = t.number()?;
        let kind = kind(&mut t)?;
        let handler = t.number()?;
        let tag = t.word()?;
        let key = t.number()?;
        let ordering = match tag {
            "independent" if key == 0 => Ordering::Independent,
            "read" => Ordering::Read(key),
            "send" => Ordering::Send(key),
            _ => return Err("Invalid ordering; use independent 0, read key or send key.".into()),
        };
        p.effects.push(Intent {
            owner,
            kind,
            handler,
            ordering,
            source: source(&mut t)?,
        });
    }
    t.end()?;
    Ok(p)
}
fn counted_u64s(text: &str, missing: &str, mismatch: &str) -> Result<Vec<u64>, String> {
    let mut parts = text.split_whitespace();
    let count: u64 = parts
        .next()
        .ok_or(missing)?
        .parse()
        .map_err(|_| "Invalid integer list.")?;
    let mut items = Vec::with_capacity(usize::try_from(count).unwrap_or(0).min(text.len() / 2));
    for part in parts {
        items.push(part.parse().map_err(|_| "Invalid integer list.")?);
    }
    (count == items.len() as u64)
        .then_some(items)
        .ok_or_else(|| mismatch.into())
}

pub fn trace_text(records: &[Record]) -> String {
    let mut text = String::with_capacity(14 + records.len() * 96);
    text.push_str("exact-trace 2\n");
    for r in records {
        let _ = write!(text, "{}\t", r.index);
        r.input.write_to(&mut text);
        text.push('\t');
        for (i, (k, v)) in r.reads.iter().enumerate() {
            let _ = write!(text, "{}{k} {v}", if i > 0 { " " } else { "" });
        }
        text.push('\t');
        write_proposal(&mut text, &r.proposal);
        let _ = write!(text, "\t{:?}\t{}", r.verdict, r.released.len());
        for ticket in &r.released {
            let _ = write!(text, " {ticket}");
        }
        text.push('\t');
        if r.waited.is_empty() {
            text.push('-');
        } else {
            crate::checkpoint::hex_into(&trace_text(&r.waited), &mut text);
        }
        let _ = write!(text, "\t{}", r.cancelled.len());
        for op in &r.cancelled {
            let _ = write!(text, " {op}");
        }
        text.push('\n');
    }
    text
}

pub fn parse_trace(text: &str) -> Result<Vec<Record>, String> {
    let mut lines = text.lines();
    if lines.next() != Some("exact-trace 2") {
        return Err("Unsupported trace; use exact-trace 2.".into());
    }
    let mut records = vec![];
    for line in lines {
        let f: [&str; 8] =
            split_exact(line.split('\t')).ok_or("A trace row needs eight tab-separated fields.")?;
        let mut reads = Tokens(f[2].split_whitespace());
        let mut state = State::new();
        while let Some(k) = reads.0.next() {
            let key = k.parse().map_err(|_| "Invalid read key.")?;
            if state.insert(key, reads.number()?).is_some() {
                return Err("Duplicate read key.".into());
            }
        }
        let index = f[0].parse().map_err(|_| "Invalid record index.")?;
        if index != records.len() as u64 {
            return Err("Record indexes must be contiguous from zero.".into());
        }
        let released = counted_u64s(
            f[5],
            "Missing release count; encode an empty list as zero.",
            "Release count differs from its ticket list.",
        )?;
        let cancelled = counted_u64s(
            f[7],
            "Missing cancellation count; encode an empty list as zero.",
            "Cancellation count differs from its operation list.",
        )?;
        records.push(Record {
            index,
            input: Command::from_text(f[1])?,
            reads: state,
            proposal: proposal(f[3])?,
            verdict: named(f[4], Verdict::ALL)?,
            released,
            cancelled,
            waited: if f[6] == "-" {
                vec![]
            } else {
                parse_trace(&crate::checkpoint::unhex(f[6])?)?
            },
        });
    }
    Ok(records)
}

impl Schedule {
    pub fn to_text(&self) -> String {
        let mut text = String::with_capacity(32 + self.commands.len() * 24);
        let _ = writeln!(text, "exact-schedule 2 {} {}", self.scenario, self.seed);
        for c in &self.commands {
            c.write_to(&mut text);
            text.push('\n');
        }
        text
    }
    pub fn from_text(text: &str) -> Result<Self, String> {
        let mut lines = text.lines();
        let mut header = Tokens(
            lines
                .next()
                .ok_or("Missing schedule header.")?
                .split_whitespace(),
        );
        if header.word()? != "exact-schedule" || header.word()? != "2" {
            return Err("Unsupported schedule; use exact-schedule 2.".into());
        }
        let (scenario, seed) = (header.number()?, header.number()?);
        header.end()?;
        Ok(Self {
            scenario,
            seed,
            commands: lines.map(Command::from_text).collect::<Result<_, _>>()?,
        })
    }
}

pub(crate) fn write_requests(text: &mut String, requests: &[RequestRecord]) {
    text.push_str("exact-requests 2\n");
    for r in requests {
        let (op, turn, s, n) = (r.operation, r.issued_turn, r.source, r.tickets.len());
        let _ = write!(text, "{op} {turn} {} {} {} {n}", s.file, s.start, s.end);
        if r.tickets.is_empty() {
            text.push(' ');
        } else {
            for ticket in &r.tickets {
                let _ = write!(text, " {ticket}");
            }
        }
        let _ = write!(text, " {}", r.accepted.len());
        for c in &r.accepted {
            let _ = write!(text, " {}", ShowComp(*c));
        }
        match r.outcome {
            Outcome::Pending => text.push_str(" pending\n"),
            Outcome::Unknown => text.push_str(" unknown\n"),
            Outcome::Refused(cause) => _ = writeln!(text, " refused {cause:?}"),
            Outcome::Landed(answer) => {
                let c = ShowComp(Completion {
                    sequence: 0,
                    answer,
                });
                _ = writeln!(text, " landed {c}");
            }
        }
    }
}

pub fn request_text(requests: &[RequestRecord]) -> String {
    let mut text = String::with_capacity(17 + requests.len() * 48);
    write_requests(&mut text, requests);
    text
}

pub fn parse_requests(text: &str) -> Result<Vec<RequestRecord>, String> {
    let mut lines = text.lines();
    if lines.next() != Some("exact-requests 2") {
        return Err("Unsupported request record; use version 2.".into());
    }
    lines
        .map(|line| {
            let mut t = Tokens(line.split_whitespace());
            let operation = t.number()?;
            let issued_turn = t.number()?;
            let source = source(&mut t)?;
            let tickets = (0..t.number::<usize>()?)
                .map(|_| t.number())
                .collect::<Result<_, _>>()?;
            let accepted = (0..t.number::<usize>()?)
                .map(|_| completion(&mut t))
                .collect::<Result<_, _>>()?;
            let outcome = match t.word()? {
                "pending" => Outcome::Pending,
                "unknown" => Outcome::Unknown,
                "landed" => Outcome::Landed(completion(&mut t)?.answer),
                "refused" => Outcome::Refused(named(t.word()?, Verdict::ALL)?),
                _ => return Err("Unknown outcome; use pending, unknown, landed or refused.".into()),
            };
            t.end()?;
            Ok(RequestRecord {
                operation,
                issued_turn,
                tickets,
                accepted,
                outcome,
                source,
            })
        })
        .collect()
}
