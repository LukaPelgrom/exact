use crate::record::{proposal, split_exact, write_intent, write_requests};
use crate::*;
use alloc::{string::String, vec, vec::Vec};
use core::fmt::Write as _;

const HEX: &[u8; 16] = b"0123456789abcdef";

pub(crate) fn hex_into(text: &str, out: &mut String) {
    out.reserve(text.len() * 2);
    for b in text.bytes() {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0xf) as usize] as char);
    }
}

pub(crate) fn hex(text: &str) -> String {
    let mut out = String::with_capacity(text.len() * 2);
    hex_into(text, &mut out);
    out
}

pub(crate) fn unhex(text: &str) -> Result<String, String> {
    let b = text.as_bytes();
    if !b.len().is_multiple_of(2) || !text.is_ascii() {
        return Err("Invalid checkpoint encoding; use pairs of hexadecimal digits.".into());
    }
    let nib = |c: u8| -> Result<u8, String> {
        match c {
            b'0'..=b'9' => Ok(c - b'0'),
            b'a'..=b'f' => Ok(c - b'a' + 10),
            b'A'..=b'F' => Ok(c - b'A' + 10),
            _ => Err("Invalid hexadecimal digit.".into()),
        }
    };
    let mut bytes = Vec::with_capacity(b.len() / 2);
    for pair in b.chunks_exact(2) {
        bytes.push((nib(pair[0])? << 4) | nib(pair[1])?);
    }
    String::from_utf8(bytes).map_err(|_| "Checkpoint must encode UTF-8.".into())
}

impl DurableState {
    /// Versioned, deterministic durable checkpoint, also embedded in restore inputs.
    pub fn to_text(&self) -> String {
        let mut raw = String::with_capacity(128 + self.capabilities.len() * 96);
        let _ = writeln!(
            raw,
            "exact-durable 2 {} {} {}",
            self.session, self.next_ticket, self.next_operation
        );
        for (i, (k, v)) in self.state.iter().enumerate() {
            let _ = write!(raw, "{}{k} {v}", if i > 0 { " " } else { "" });
        }
        raw.push('\n');
        let mut tmp = String::with_capacity(self.capabilities.len() * 48);
        for (i, v) in self.capabilities.iter().enumerate() {
            if i > 0 {
                tmp.push('\n');
            }
            let c = &v.work.identity;
            let (status, next) = match v.status {
                Status::Pending { next } => ("pending", next),
                Status::Consumed => ("consumed", 0),
                Status::Cancelled => ("cancelled", 0),
            };
            let tp = u8::from(v.transport_pending);
            let _ = write!(
                tmp,
                "{} {} {} {} {status} {next} {tp} 0 1 ",
                c.ticket, c.session, c.generation, v.work.operation
            );
            write_intent(&mut tmp, &v.work.intent);
        }
        hex_into(&tmp, &mut raw);
        raw.push('\n');
        tmp.clear();
        write_requests(&mut tmp, &self.requests);
        hex_into(&tmp, &mut raw);
        raw.push('\n');
        tmp.clear();
        for (i, v) in self.held.iter().enumerate() {
            let _ = write!(tmp, "{}{} 0 1 ", if i > 0 { "\n" } else { "" }, v.operation);
            write_intent(&mut tmp, &v.intent);
        }
        hex_into(&tmp, &mut raw);
        hex(&raw)
    }

    pub fn from_text(text: &str) -> Result<Self, String> {
        fn num<T: core::str::FromStr>(s: &str) -> Result<T, String> {
            s.parse().map_err(|_| "Invalid checkpoint integer.".into())
        }
        fn intent(s: &str) -> Result<Intent, String> {
            let p = proposal(s)?;
            if !p.writes.is_empty() || p.effects.len() != 1 {
                return Err("Checkpoint work needs one intent.".into());
            }
            Ok(p.effects[0].clone())
        }
        let text = unhex(text)?;
        let rows: [&str; 5] = split_exact(text.split('\n')).ok_or("Checkpoint needs five rows.")?;
        let h: [&str; 5] = split_exact(rows[0].split_whitespace()).ok_or("Use exact-durable 2.")?;
        if h[..2] != ["exact-durable", "2"] {
            return Err("Use exact-durable 2.".into());
        }
        let mut words = rows[1].split_whitespace();
        let mut state = State::new();
        while let Some(k) = words.next() {
            let v = words.next().ok_or("State needs key/value pairs.")?;
            if state.insert(num(k)?, num(v)?).is_some() {
                return Err("Duplicate state key.".into());
            }
        }
        let mut capabilities = vec![];
        for row in unhex(rows[2])?.lines() {
            let f: [&str; 8] =
                split_exact(row.splitn(8, ' ')).ok_or("Incomplete checkpoint capability.")?;
            let intent = intent(f[7])?;
            let next = num(f[5])?;
            let status = match f[4] {
                "pending" => Status::Pending { next },
                "consumed" if next == 0 => Status::Consumed,
                "cancelled" if next == 0 => Status::Cancelled,
                _ => return Err("Invalid capability status.".into()),
            };
            let transport_pending = match f[6] {
                "0" => false,
                "1" => true,
                _ => return Err("Invalid transport status.".into()),
            };
            capabilities.push(CapabilityView {
                work: Work {
                    identity: CapabilityInfo {
                        ticket: num(f[0])?,
                        session: num(f[1])?,
                        generation: num(f[2])?,
                        owner: intent.owner,
                        kind: intent.kind,
                    },
                    intent,
                    operation: num(f[3])?,
                },
                status,
                transport_pending,
            });
        }
        let mut held = vec![];
        for row in unhex(rows[4])?.lines() {
            let (op, p) = row.split_once(' ').ok_or("Incomplete held intent.")?;
            held.push(HeldWork {
                operation: num(op)?,
                intent: intent(p)?,
            });
        }
        let checkpoint = Self {
            session: num(h[2])?,
            next_ticket: num(h[3])?,
            next_operation: num(h[4])?,
            state,
            capabilities,
            requests: parse_requests(&unhex(rows[3])?)?,
            held,
        };
        checkpoint.validate()?;
        Ok(checkpoint)
    }

    fn validate(&self) -> Result<(), String> {
        use alloc::collections::BTreeSet;
        let mut tickets = BTreeSet::new();
        let mut operations = BTreeSet::new();
        for r in &self.requests {
            if r.operation == 0
                || r.operation >= self.next_operation
                || !operations.insert(r.operation)
            {
                return Err(
                    "Invalid request identity; supply a checkpoint produced by the model.".into(),
                );
            }
            if !self
                .capabilities
                .iter()
                .filter(|v| v.work.operation == r.operation)
                .map(|v| v.work.identity.ticket)
                .eq(r.tickets.iter().copied())
            {
                return Err("Request tickets disagree with checkpoint work.".into());
            }
            if r.accepted.len() > 1 {
                return Err("A durable operation can land only once.".into());
            }
        }
        for v in &self.capabilities {
            let c = &v.work.identity;
            if c.ticket == 0
                || c.ticket >= self.next_ticket
                || !tickets.insert(c.ticket)
                || c.class() != Class::Durable
                || c.owner != 0
                || c.session > self.session
                || !operations.contains(&v.work.operation)
            {
                return Err(
                    "Invalid durable capability; supply a checkpoint produced by the model.".into(),
                );
            }
        }
        let mut held = BTreeSet::new();
        for h in &self.held {
            if h.intent.owner != 0
                || !matches!(h.intent.kind, Kind::Durable(_))
                || !operations.contains(&h.operation)
                || !held.insert(h.operation)
            {
                return Err(
                    "Invalid held durable intent; supply a checkpoint produced by the model."
                        .into(),
                );
            }
        }
        if self.session == u64::MAX || self.next_ticket == 0 || self.next_operation == 0 {
            return Err(
                "Checkpoint identity range is exhausted; start a new session namespace.".into(),
            );
        }
        Ok(())
    }
}
