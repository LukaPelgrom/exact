//! The record's reader (LLP 1172.025 A3): each turn the journal holds, with what the
//! engine's provenance adds, as `record` prints it; and `why`, answered from those
//! records and the session's restore history. Neither runs a turn nor moves a checkpoint.
use super::{Abandoned, Books, Entry, State};
use crate::api::{Absent, Answer, Effects, Excluded, Noded, Op, Progress};
use crate::api::{Cited, Commit, Handler, How, Input, Issued, Range, Recorded};
use crate::api::{Refused, Requested, Settled, Stated, Why, Written};
use crate::state::MountKey;
use crate::{Provenance, Resolved};
use exact_core_engine::{Declaration, Detail};
use exact_engine_api::{Cause, Event, Mounted, Question, Reply, Turn, Verdict};
use std::collections::{BTreeSet, HashMap, HashSet};

/// What `why` answers today, for a refusal to name.
const ANSWERS: &str = "`why` answers a request ticket (`<n>`, or `<session>/<n>`), a state path, or a node by test id or `node <n>`";

impl<E: crate::Carries + Resolved + Provenance> State<E> {
    pub(super) fn progress(&self) -> Progress {
        let position = match self.journal.last() {
            Some(Entry::Event(Event::Scroll { position, .. }, _)) => *position,
            _ => None,
        };
        Progress {
            next_turn: self.engine.next_turn_index(),
            now_ms: self.engine.read_engine().now_ms(),
            position,
        }
    }

    pub(super) fn effects(&self, from: u64, delivered_reply: Option<u64>) -> Answer {
        let mut tickets = BTreeSet::new();
        let mut cancelled = vec![];
        let mut url = String::new();
        for turn in self.engine.turns(from) {
            let delivered = matches!(turn.cause, Cause::Deliver(t) if Some(t) == delivered_reply)
                && turn.verdict.delivered();
            if turn.verdict != Verdict::Accepted && !delivered {
                let cause = self.engine.detail(turn.index).and_then(|d| d.refusal);
                let commit = commit(turn.verdict, cause);
                return Answer::Effects(Err((turn.index, turn.verdict, commit)));
            }
            tickets.extend(turn.released);
            cancelled.extend(turn.cancelled);
            url = turn.url;
        }
        let released = self
            .books
            .requests(tickets.intersection(&self.books.outstanding));
        Answer::Effects(Ok(Effects {
            progress: self.progress(),
            url,
            released,
            cancelled,
        }))
    }

    /// The record of the turns `range` names, each edit between turns as an entry of its own.
    pub(super) fn record(&self, range: &Range) -> Result<Vec<Recorded>, Refused> {
        let (n, cursor) = match range {
            Range::Last => (self.journal.len(), self.between.len()),
            Range::Since(None) => (0, 0),
            Range::At(id) | Range::Since(Some(id)) => self.located(id).map(|(n, k, _)| (n, k))?,
        };
        // An edit just after the boundary takes its URL from the preceding turn.
        let start = n.saturating_sub(1);
        let turns = self.engine.turns(start as u64);
        let first = self.between.partition_point(|(at, _)| *at < n);
        let edit = |k: usize| {
            let (at, entry) = &self.between[k];
            let prior = at.checked_sub(start + 1).and_then(|i| turns.get(i));
            self.edited(*at, k, entry.call()?, prior)
        };
        if !matches!(range, Range::Since(_)) {
            // Only an edit ending at the named cursor can supersede its turn.
            let from = if *range == Range::Last {
                first
            } else {
                first.max(cursor.saturating_sub(1))
            };
            let last = (from..cursor).rev().find_map(edit).or_else(|| {
                let i = n.checked_sub(1)?;
                Some(self.recorded(i, turns.first()?, first))
            });
            return Ok(last.into_iter().collect());
        }

        // Between-turn calls are already in journal order.
        let mut records = Vec::with_capacity(self.journal.len() - n);
        let mut k = cursor.max(first);
        for i in n..=self.journal.len() {
            while self.between.get(k).is_some_and(|(at, _)| *at == i) {
                records.extend(edit(k));
                k += 1;
            }
            if let Some(turn) = turns.get(i - start) {
                records.push(self.recorded(i, turn, k));
            }
        }
        Ok(records)
    }

    /// An edit between turns `n - 1` and `n`, the `k`th between-turn call, as the record
    /// shows it; none for a presentation call.
    fn edited(&self, n: usize, k: usize, op: &Op, prior: Option<&Turn>) -> Option<Recorded> {
        let input = match op {
            Op::Studio { op, .. } => Input::Studio(op.clone()),
            Op::Sync(Question::SetToken { name, .. }) => Input::Edit {
                token: name.clone(),
            },
            Op::SetStyle {
                test_id,
                property,
                value,
            } => Input::Style {
                target: test_id.clone(),
                property: property.clone(),
                value: value.clone(),
            },
            _ => return None,
        };
        Some(Recorded {
            turn: n as u64,
            checkpoint: self.checkpoint_at(n, k + 1),
            input,
            arrival: None,
            handler: Handler::Absent,
            writes: vec![],
            issued: vec![],
            cancelled: vec![],
            completed: None,
            commit: Commit::Accepted,
            url: prior.map(|t| t.url.clone()).unwrap_or_default(),
            revisions: prior
                .and_then(|t| self.revisions.get(t.index as usize))
                .copied()
                .unwrap_or_default(),
            mounted: vec![],
            unmounted: vec![],
        })
    }

    fn written(&self, w: &exact_engine_api::Write, old: Option<String>) -> Written {
        Written {
            path: w.slot.clone(),
            old,
            new: w.value.clone(),
            at: w.source.and_then(|s| self.engine.place(s)),
        }
    }

    fn recorded(&self, i: usize, turn: &Turn, cursor: usize) -> Recorded {
        let detail = self.engine.detail(turn.index).unwrap_or_default();
        let (input, handler) = self.input(i, &turn.cause, &detail);
        let write = |(k, w): (usize, &exact_engine_api::Write)| {
            self.written(w, detail.old.get(k).cloned().flatten())
        };
        let issued = |t: &u64| {
            let (_, seen) = self.books.held.get(t)?;
            Some(Issued {
                ticket: *t,
                method: seen.method.clone(),
                url: seen.url.clone(),
                target: seen.target.clone(),
            })
        };
        let commit = commit(turn.verdict, detail.refusal);
        let completed = match (&turn.cause, &commit) {
            (_, Commit::Door { .. }) => None,
            (Cause::Deliver(t), _) => Some(*t),
            _ => None,
        };
        Recorded {
            turn: turn.index,
            checkpoint: self.checkpoint_at(i + 1, cursor),
            input,
            arrival: turn.arrival,
            handler,
            writes: turn.writes.iter().enumerate().map(write).collect(),
            issued: turn.released.iter().filter_map(issued).collect(),
            cancelled: turn.cancelled.clone(),
            completed,
            commit,
            url: turn.url.clone(),
            revisions: self.revisions.get(i).copied().unwrap_or_default(),
            mounted: self.mounts.get(i).map_or_else(Vec::new, |m| {
                m.0.iter().cloned().map(MountKey::record).collect()
            }),
            unmounted: self.mounts.get(i).map_or_else(Vec::new, |m| {
                m.1.iter().cloned().map(MountKey::record).collect()
            }),
        }
    }

    fn visible_turns(&self) -> Vec<Turn> {
        let mut turns = self.engine.turns(0);
        turns.truncate(self.journal.len() + 1);
        turns
    }

    fn cite(&self, i: usize, turn: &Turn, detail: &Detail) -> (Cited, Handler) {
        let (input, handler) = self.input(i, &turn.cause, detail);
        let cursor = self.between.partition_point(|(at, _)| *at <= i);
        let cited = Cited {
            turn: turn.index,
            checkpoint: self.checkpoint_at(i + 1, cursor),
            input,
        };
        (cited, handler)
    }

    /// A turn's input, and what ran it.
    #[allow(unexpected_cfgs)]
    fn input(&self, i: usize, cause: &Cause, detail: &Detail) -> (Input, Handler) {
        let other = |kind: &str| (Input::Other { kind: kind.into() }, Handler::Absent);
        let clock = |ms: Option<f64>| {
            let by_ms = ms.map(|n| n.to_string());
            (Input::Clock { by_ms }, Handler::Absent)
        };
        let label = |node| {
            detail
                .target
                .clone()
                .unwrap_or_else(|| format!("node {node}"))
        };
        let input = match cause {
            Cause::Open(url) => return (Input::Open { url: url.clone() }, Handler::Router),
            Cause::Event(Event::Back | Event::DismissModal { .. }) => {
                return (Input::Back, Handler::Router)
            }
            Cause::Event(Event::Scroll { node, position, .. }) => Input::Scroll {
                target: label(*node),
                offset: position.map(|p| p.offset.to_string()),
            },
            Cause::Event(Event::Clock { by_ms }) => return clock(*by_ms),
            Cause::ClockFired(firing) => return clock(firing.step.map(|step| step.by_ms)),
            Cause::Event(Event::KeyboardHeight { points }) => Input::KeyboardHeight {
                points: points.map(|height| height.to_string()),
            },
            Cause::Event(Event::ContextMenu { node }) => Input::ContextMenu {
                target: label(*node),
            },
            Cause::Event(Event::Touch(t)) => Input::Other {
                kind: format!("touch {:?} {} {:?}", t.phase, label(t.node), t.offset),
            },
            Cause::Event(Event::Reveal { node }) => Input::Reveal {
                target: label(*node),
            },
            Cause::Event(Event::Key { node, key }) => Input::Key {
                target: label(*node),
                key: key.clone(),
            },
            Cause::Event(Event::Enter { node }) => Input::Enter {
                target: label(*node),
            },
            Cause::Event(Event::Pick { node, wire }) => Input::Pick {
                target: label(*node),
                cancel: wire.is_none(),
            },
            Cause::Event(Event::Press { node } | Event::MousePress { node, .. }) => Input::Press {
                target: label(*node),
            },
            Cause::Event(Event::Text { node, text }) => Input::Type {
                target: label(*node),
                text: text.clone(),
            },
            Cause::Event(Event::Paste { node, text }) => Input::Paste {
                target: label(*node),
                text: text.clone(),
            },
            Cause::Event(Event::Field { .. }) => return other("field"),
            Cause::Event(Event::Shown { .. }) => return other("shown"),
            Cause::Event(Event::Observed { .. }) => return other("observed"),
            #[cfg(exact_native)]
            Cause::Event(Event::Native { .. }) => return other("native"),
            #[cfg(exact_native)]
            Cause::Event(Event::Submit { .. }) => return other("submit"),
            Cause::Edit(token) => {
                let token = token.clone();
                return (Input::Edit { token }, Handler::Absent);
            }
            Cause::Deliver(ticket) => {
                let reply = match self.journal.get(i) {
                    Some(Entry::Deliver(_, Some(Reply::Response { status, .. }))) => {
                        format!("response {status}")
                    }
                    Some(Entry::Deliver(_, Some(Reply::Failed { kind, message }))) => {
                        format!("failed {kind:?} {message:?}")
                    }
                    Some(Entry::Deliver(_, Some(Reply::Called(Ok(_))))) => "called".into(),
                    Some(Entry::Deliver(_, Some(Reply::Called(Err(f))))) => {
                        format!("failed {:?} {:?}", f.kind, f.message)
                    }
                    _ => "reply absent".into(),
                };
                let handler = self
                    .books
                    .held
                    .get(ticket)
                    .map_or(Handler::Absent, |(_, seen)| {
                        let at = self.declared_target(&seen.target);
                        Handler::Lands {
                            target: seen.target.clone(),
                            at,
                        }
                    });
                let ticket = *ticket;
                return (Input::Deliver { ticket, reply }, handler);
            }
        };
        let handler = detail.handler.clone().map_or(Handler::Absent, |name| {
            let at = self.engine.declared(Declaration::Action, &name);
            Handler::Action { name, at }
        });
        (input, handler)
    }

    /// The declaration of the resource or mutation `target`.
    fn declared_target(&self, target: &str) -> Option<String> {
        [Declaration::Resource, Declaration::Slot]
            .into_iter()
            .find_map(|k| self.engine.declared(k, target))
    }

    /// Retain the provenance of releases removed from the journal by this restore.
    pub(super) fn abandoned_requests(
        &self,
        retained: &Books<E::Capability>,
        n: usize,
        suffix: &[Turn],
        checkpoint: &str,
    ) -> Vec<Abandoned> {
        let mut omitted: HashMap<_, _> = self
            .books
            .held
            .iter()
            .filter(|(ticket, _)| !retained.held.contains_key(ticket))
            .map(|(&ticket, (_, seen))| (ticket, (seen, None)))
            .collect();
        if omitted.is_empty() {
            return vec![];
        }
        for (i, turn) in suffix.iter().enumerate() {
            let i = n + i;
            let mut cached: Option<(Cited, Handler)> = None;
            for ticket in &turn.released {
                if let Some((_, origin @ None)) = omitted.get_mut(ticket) {
                    let cited = cached.get_or_insert_with(|| {
                        let detail = self.engine.detail(turn.index).unwrap_or_default();
                        self.cite(i, turn, &detail)
                    });
                    *origin = Some(cited.clone());
                }
            }
        }
        let restored = Cited {
            turn: n as u64,
            checkpoint: checkpoint.into(),
            input: Input::Other {
                kind: "restore".into(),
            },
        };
        omitted
            .into_iter()
            .map(|(ticket, (seen, origin))| {
                let (issued, handler) = origin.unwrap_or_else(|| {
                    let issued = Cited {
                        turn: self.turns(),
                        checkpoint: self.checkpoint(),
                        input: Input::Other {
                            kind: "release without a recorded turn".into(),
                        },
                    };
                    (issued, Handler::Absent)
                });
                let why = Requested {
                    ticket,
                    issued,
                    handler,
                    from: self.declared_target(&seen.target),
                    settled: Some(Settled {
                        how: How::Cancelled,
                        by: restored.clone(),
                        because: format!("abandoned generation {}", seen.capability.generation),
                    }),
                };
                Abandoned {
                    capability: seen.capability.clone(),
                    why,
                }
            })
            .collect()
    }

    /// `why <subject>`, from the whole record.
    pub(super) fn why(&mut self, subject: &str) -> Result<Why, String> {
        let ticket_ref = |s: &str| match s.split_once('@') {
            Some((t, g)) => Some((t.parse().ok()?, Some(g.parse().ok()?))),
            None => Some((s.parse().ok()?, None)),
        };
        let (session, reference) = subject
            .split_once('/')
            .map_or((None, subject), |(s, r)| (Some(s), r));
        let requested = ticket_ref(reference);
        let qualified = requested.and_then(|(ticket, generation)| Some((ticket, generation?)));
        let foreign = session.filter(|&s| requested.is_some() && s != self.name);
        // A plain ticket for this session takes priority over a matching test id.
        if qualified.is_some() || foreign.is_some() {
            let scene = self.engine.scene();
            if let Some((node, shown)) = shown_node(&scene, subject) {
                let turns = self.visible_turns();
                let mut answer = self.node(&turns, subject, node, shown);
                if let (Some((ticket, generation)), None) = (qualified, foreign) {
                    answer.abandoned_request = self.abandoned_reference(&scene, ticket, generation);
                }
                return Ok(Why::Node(answer));
            }
        }
        if let Some(session) = foreign {
            return Err(format!(
                "request {reference} is session {session}'s, not this session's ({}); ask `why` in that session's app",
                self.name
            ));
        }
        let ticket = requested.and_then(|(t, g)| g.is_none().then_some(t));
        let (mut expired, mut unreadable) = (None, false);
        if let Some((ticket, generation)) = requested {
            match self.abandoned.lookup_why(ticket, generation) {
                crate::abandoned::AbandonedLookup::Found(why) => return Ok(Why::Request(*why)),
                crate::abandoned::AbandonedLookup::SpillUnreadable => unreadable = true,
                crate::abandoned::AbandonedLookup::Expired(e) => expired = Some(e),
                crate::abandoned::AbandonedLookup::NotFound => {}
            }
        }
        let spill_err =
            || format!("abandoned provenance spill for request {reference} is unreadable");
        if let Some((t, Some(gen))) = requested {
            let current = self
                .books
                .held
                .get(&t)
                .is_some_and(|(_, seen)| seen.capability.generation == gen);
            if !current && unreadable {
                return Err(spill_err());
            }
            if let (false, Some(e)) = (current, expired.as_ref()) {
                return Ok(Why::ProvenanceExpired(e.clone()));
            }
        }
        let node = subject
            .strip_prefix("node ")
            .and_then(|n| n.parse::<u32>().ok());
        if let (None, Some(node)) = (ticket, node) {
            let shown = self
                .engine
                .scene()
                .into_iter()
                .find(|m| m.node == Some(node))
                .ok_or_else(|| format!("no node {node} is in the scene now; {ANSWERS}"))?;
            let turns = self.visible_turns();
            return Ok(Why::Node(self.node(&turns, subject, node, &shown)));
        }
        let turns = self.visible_turns();
        if let Some(t) = ticket {
            return match self.request(&turns, t) {
                Ok(found) => Ok(found),
                Err(_) if unreadable && !self.books.held.contains_key(&t) => Err(spill_err()),
                Err(_) if expired.is_some() && !self.books.held.contains_key(&t) => {
                    Ok(Why::ProvenanceExpired(expired.unwrap()))
                }
                Err(err) => Err(err),
            };
        }
        let path = self.engine.declared(Declaration::Slot, subject).is_some()
            || turns
                .iter()
                .any(|t| t.writes.iter().any(|w| w.slot == subject));
        if path {
            return self.state(&turns, subject);
        }
        let scene = qualified.is_none().then(|| self.engine.scene());
        match scene.as_deref().and_then(|s| shown_node(s, subject)) {
            Some((node, shown)) => Ok(Why::Node(self.node(&turns, subject, node, shown))),
            None => match self.engine.excluded(subject) {
                Some(excluded) => self.absent(&turns, subject, excluded),
                None => self.state(&turns, subject),
            },
        }
    }

    fn abandoned_reference(
        &self,
        scene: &[Mounted],
        ticket: u64,
        generation: u64,
    ) -> Option<String> {
        if self
            .books
            .held
            .get(&ticket)
            .is_some_and(|(_, seen)| seen.capability.generation == generation)
        {
            return None;
        }
        if !self.abandoned.has_reference(ticket, generation) {
            return None;
        }
        let mut reference = format!("{}/{ticket}@{generation}", self.name);
        if shown_node(scene, &reference).is_some() {
            let mounted: HashSet<_> = scene
                .iter()
                .filter_map(|m| m.node.and(m.test_id.as_deref()))
                .collect();
            // Leading zeroes name the same ticket and leave exact test ids addressable.
            while mounted.contains(reference.as_str()) {
                reference.insert(self.name.len() + 1, '0');
            }
        }
        Some(reference)
    }

    /// A node of the scene: its identity, declaration, and the last turn that mounted it.
    fn node(&mut self, turns: &[Turn], subject: &str, node: u32, shown: &Mounted) -> Noded {
        let key = MountKey::new(
            shown.site,
            shown.use_id,
            shown.keys.clone().unwrap_or_default(),
        );
        let at = self.mounts.iter().rposition(|(on, ..)| on.contains(&key));
        let (mounted, handler) = at
            .and_then(|target| {
                let (i, turn) = turns.iter().enumerate().find(|(_, t)| {
                    t.index == target as u64 && !matches!(t.cause, Cause::Edit(_))
                })?;
                let detail = self.engine.detail(turn.index).unwrap_or_default();
                Some(self.cite(i, turn, &detail))
            })
            .unzip();
        Noded {
            subject: subject.into(),
            node: node.into(),
            declared: self.engine.located(0, shown.site),
            mount: key.record(),
            mounted,
            handler,
            abandoned_request: None,
        }
    }

    /// A test id the plan declares and the scene lacks: the region that keeps each of its
    /// declarations out, and why each state path that region reads is as it is.
    fn absent(
        &mut self,
        turns: &[Turn],
        subject: &str,
        excluded: Vec<exact_core_engine::Exclusion>,
    ) -> Result<Why, String> {
        let declarations = excluded
            .into_iter()
            .map(|e| Excluded {
                declared: self.engine.located(0, e.site),
                use_id: e.use_id,
                caller: e
                    .caller
                    .map(|(file, range)| exact_session_host::selection::Place {
                        file,
                        start: range.start,
                        end: range.end,
                    }),
                kind: Some(e.kind.into()),
                at: self.engine.located(2, e.region),
                now: Some(e.now.into()),
                reads: e
                    .reads
                    .iter()
                    .filter_map(|p| match self.state(turns, p) {
                        Ok(Why::State(s)) => Some(s),
                        _ => None,
                    })
                    .collect(),
            })
            .collect();
        Ok(Why::Absent(Absent {
            subject: subject.into(),
            declarations,
        }))
    }

    fn state(&self, turns: &[Turn], path: &str) -> Result<Why, String> {
        let declared = self.engine.declared(Declaration::Slot, path);
        let (mut written, mut launched, mut earlier) = (None, None, Vec::new());
        'turns: for (i, turn) in turns.iter().enumerate().rev() {
            let mut detail = None;
            for (k, w) in turn
                .writes
                .iter()
                .enumerate()
                .filter(|(_, w)| w.slot == path)
            {
                let detail = detail
                    .get_or_insert_with(|| self.engine.detail(turn.index).unwrap_or_default());
                let Some(old) = detail.old.get(k).and_then(Option::as_ref) else {
                    if written.is_none() {
                        launched = Some(format!("{} at turn {}", w.value, turn.index));
                        break 'turns;
                    }
                    continue;
                };
                let by = self.cite(i, turn, detail).0;
                if written.is_none() {
                    written = Some((by, self.written(w, Some(old.clone()))));
                } else {
                    earlier.push(by);
                }
            }
        }
        if written.is_none() && launched.is_none() && declared.is_none() {
            return Err(format!(
                "`{path}` is no request, state path or test id of this session; {ANSWERS}"
            ));
        }
        Ok(Why::State(Stated {
            path: path.into(),
            written,
            launched,
            earlier,
            declared,
        }))
    }

    /// How request `t` stands, read from the turns after the one that issued it.
    fn request(&self, turns: &[Turn], t: u64) -> Result<Why, String> {
        let missing = || format!("no request {t} was issued in this session's record; {ANSWERS}");
        let (_, seen) = self.books.held.get(&t).ok_or_else(missing)?;
        let at = turns
            .iter()
            .position(|turn| turn.released.contains(&t))
            .ok_or_else(missing)?;
        let target = seen.target.as_str();
        let mut settled = None;
        for (k, turn) in turns.iter().enumerate().skip(at + 1) {
            let cancelled = turn.cancelled.contains(&t);
            let delivered = matches!(turn.cause, Cause::Deliver(ticket) if ticket == t);
            if !cancelled && !delivered {
                continue;
            }
            let detail = self.engine.detail(turn.index).unwrap_or_default();
            let by = self.cite(k, turn, &detail).0;
            let commit = commit(turn.verdict, detail.refusal);
            let (how, because) = if cancelled {
                let next = turn.released.iter().find(|&&rt| {
                    self.books
                        .held
                        .get(&rt)
                        .is_some_and(|(_, s)| s.target == target)
                });
                let why = match (commit, next) {
                    (Commit::Refused { .. }, _) => "a refused turn".into(),
                    (_, Some(next)) => format!("superseded by request {next}"),
                    _ if turns[k - 1].url != turn.url => {
                        format!("left the route {} for {}", turns[k - 1].url, turn.url)
                    }
                    _ => "its owner went".into(),
                };
                (How::Cancelled, why)
            } else {
                match commit {
                    Commit::Door { verdict } => (How::RefusedAtDoor, verdict),
                    commit => (How::Completed, commit.to_string()),
                }
            };
            settled = Some(Settled { how, by, because });
            if cancelled || how == How::Completed {
                break;
            }
        }
        let detail = self.engine.detail(turns[at].index).unwrap_or_default();
        let (issued, handler) = self.cite(at, &turns[at], &detail);
        Ok(Why::Request(Requested {
            ticket: t,
            issued,
            handler,
            from: self.declared_target(target),
            settled,
        }))
    }
}

/// The first matching node the scene can explain, in tree order.
pub(super) fn shown_node<'a>(scene: &'a [Mounted], test_id: &str) -> Option<(u32, &'a Mounted)> {
    scene
        .iter()
        .filter(|m| m.test_id.as_deref() == Some(test_id))
        .find_map(|m| Some((m.node?, m)))
}

fn commit(verdict: Verdict, refusal: Option<String>) -> Commit {
    let cause = || refusal.unwrap_or_else(|| verdict.fix().into());
    match verdict {
        Verdict::Accepted => Commit::Accepted,
        Verdict::ReplyRefused => Commit::ReplyRefused { cause: cause() },
        Verdict::CommitRefused | Verdict::AppRefused => Commit::Refused { cause: cause() },
        v => Commit::Door {
            verdict: format!("{v:?}"),
        },
    }
}
