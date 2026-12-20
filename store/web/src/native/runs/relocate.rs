//! Cleaning of value files (LLP 1172.026.004.002.002 §2.6). A relocation copies a value
//! file's live values to the value stream's open file, rewrites each part that points into
//! it with the new pointers, writes the changed table paths and publishes; the publication
//! that drops the file's last listed pointer retires it.
//!
//! A part's value-file set only suggests that it names a file. Each candidate is confirmed
//! by reading its rows within its listed interval, and what it names is kept by its place
//! and listed interval, so a part is read once however many choices consult it. R, the
//! part bytes a relocation rewrites, is the whole plan's: a slice stops once 3 MiB are
//! appended, and a part that names more of the file than a slice holds is rewritten again
//! by the next. A file is eligible when R is at most half its dead bytes and at most 8 MiB,
//! and the eligible file freeing the most dead bytes less R is taken, older on a tie.
//!
//! A file whose R exceeds that bound is marked. While the run files are over the space
//! bound, or the value files over 1.5 times their referenced bytes with no eligible file, a
//! merge is owed over the parts that name the deadest marked file at least half dead: the
//! same rewrite, taken whatever its R, in slices, each candidate confirmed.
//!
//! Value cleaning has its own `stalled` mark: a choice that finds no file, or a slice that
//! moves nothing, stops it until the next ordinary job. It waits for a merge in progress
//! and for the part streams' cleaning, and they for it.
use super::hold::Copy;
use super::read::{PageIo, PartRow, RowsOfPart};
use super::spare::VALUES;
use super::values::{Change, Pointer};
use super::write::{Appends, Cause, Encoder};
use super::{Parts, RunFiles};
use crate::format::UNIT;
use crate::maintenance::Job;
use crate::WebStore;
use exact_store_api::Refusal;
use exact_store_files::{FileInventory, FileLayer};
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Bound;
use std::rc::Rc;

use super::super::parts::table::Table;
use super::super::parts::Part;

/// A summary contains the two pointer fields a choice reads, in key order.
pub(crate) type Named = (u32, u32);
type Interval = (u32, u64, Vec<u8>);
pub(crate) type Summaries = BTreeMap<Interval, Rc<[Named]>>;

fn interval(part: &Part) -> Interval {
    (part.file, part.offset, part.first.clone())
}

/// The value file a relocation empties: whether it is the owed merge of a marked file, and
/// the plan's R and the bound it was taken under.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Relocating {
    pub(crate) file: u32,
    forced: bool,
    plan: u64,
    bound: u64,
    rewritten: u64,
    /// The file's bytes when it was taken.
    used: u64,
    /// Seeded: a part naming the file was passed over, its pointers counted as moved.
    skipped: bool,
}

impl Relocating {
    pub(super) fn retire(active: &mut Option<Self>, file: u32) {
        if active.is_some_and(|victim| victim.file == file) {
            *active = None;
        }
    }
}

#[cfg(test)]
#[test]
fn retiring_the_victim_clears_its_relocation() {
    let mut active = Some(Relocating {
        file: 10,
        forced: false,
        plan: 8192,
        bound: 16384,
        rewritten: 4096,
        used: 65536,
        skipped: false,
    });
    Relocating::retire(&mut active, 11);
    assert_eq!(active.map(|r| r.file), Some(10));
    Relocating::retire(&mut active, 10);
    assert!(active.is_none(), "retired file 10 still selects relocation");
}

/// A relocation's slice between two of the parts it rewrites: the file it empties, its
/// appends, the run and the part it goes on from, the changes to that run's table and its
/// parts, the pointers it moved and dropped, the parts it replaced, how many pointers moved
/// and whether it stopped.
pub(crate) struct Moving {
    victim: Relocating,
    out: Appends,
    at: usize,
    index: usize,
    remove: Vec<Vec<u8>>,
    insert: Vec<Part>,
    parts: Option<Vec<Part>>,
    changes: Vec<Change>,
    gone: Vec<(u32, u64)>,
    moved: u64,
    stopped: bool,
    reader: Option<RowsOfPart>,
    #[cfg(any(test, feature = "observe"))]
    duplicate_read: bool,
}

/// Cold candidates selected once, with at most one part being read at a time.
pub(crate) struct Confirming {
    candidates: Vec<super::RunFile>,
    pending: Vec<Part>,
    reader: Option<RowsOfPart>,
}

/// What a choice found.
enum Choice {
    /// Candidates remain unconfirmed: this slice read its share of them.
    Confirming,
    None,
    File(Relocating),
}

impl Parts {
    pub(super) fn relocation_bytes(&self) -> u64 {
        if let Some(active) = self.relocating {
            let file = self.files[&active.file];
            return file.referenced + active.plan.saturating_sub(active.rewritten);
        }
        self.candidates()
            .map(|file| file.referenced + self.used(file).saturating_sub(file.referenced) / 2)
            .max()
            .unwrap_or(0)
    }

    /// The value files' bytes past their header unit, and their referenced bytes.
    fn value_totals(&self) -> (u64, u64) {
        let files = self.files.values().filter(|f| f.values);
        files.fold((0, 0), |(used, referenced), f| {
            (used + self.used(f), referenced + f.referenced)
        })
    }

    /// The file's allocation, including its reserved tail and header unit.
    pub(crate) fn allocated(&self, f: &super::RunFile) -> u64 {
        let known = self
            .allocations
            .borrow()
            .get(&f.number)
            .copied()
            .unwrap_or(0);
        known.max((self.used(f) + UNIT).next_multiple_of(UNIT))
    }

    /// The space bound's figures: every run file at its physical length, and the bytes
    /// listed parts, table pages, list pages and pointers name (LLP 1172.026.004.002.002
    /// §3.2).
    pub(crate) fn space(&self) -> (u64, u64) {
        self.files
            .values()
            .fold((0, 0), |(physical, referenced), f| {
                (physical + self.allocated(f), referenced + self.live(f))
            })
    }

    /// Whether the run files are over the bound a commit is admitted under: twice their
    /// referenced bytes plus 16 MiB for a bulk commit, three times plus 32 MiB for a light
    /// one. The slack is in bytes, not seals, so a store of small seals is not bound while
    /// it is empty.
    pub(crate) fn over(&self, light: bool) -> bool {
        let (physical, referenced) = self.space();
        let (times, slack) = if light { (3, 32 << 20) } else { (2, 16 << 20) };
        physical > times * referenced + slack
    }

    /// Whether the space bound binds: a bulk commit is refused.
    pub(crate) fn binds(&self) -> bool {
        self.over(false)
    }

    /// The dead bytes the value files may hold at rest: an eighth of what they reference,
    /// at least 2 MiB and at most 16 MiB.
    fn rest_allowance(&self, referenced: u64) -> u64 {
        #[cfg(any(test, feature = "observe"))]
        if self.seed == super::Seed::FlatRestAllowance {
            return self.seal;
        }
        (referenced / 8).clamp(self.seal / 8, self.seal)
    }

    /// How dead a value file must be to be taken: half while the worker serves requests, a
    /// quarter at rest, any dead byte while the space bound binds.
    fn least_dead(&self) -> (u64, u64) {
        #[cfg(any(test, feature = "observe"))]
        match self.seed {
            super::Seed::FlatValueTrigger => return (1, 4),
            super::Seed::FullestValuesFirst => return (0, 1),
            _ => {}
        }
        match (self.binds(), self.serving) {
            (true, _) => (0, 1),
            (false, true) => (1, 2),
            (false, false) => (1, 4),
        }
    }

    /// Value cleaning stops until the next ordinary job; seeded, so does the part streams'.
    fn stall_values(&mut self) {
        (self.values_stalled, self.relocating) = (true, None);
        #[cfg(any(test, feature = "observe"))]
        if self.seed == super::Seed::SharedStalled {
            self.stalled = true;
        }
    }

    fn value_stalled(&self) -> bool {
        #[cfg(any(test, feature = "observe"))]
        if self.seed == super::Seed::SharedStalled {
            return self.stalled || self.values_stalled;
        }
        self.values_stalled
    }

    /// Whether value cleaning is owed: one in progress; or the value files over 1.5 times
    /// their referenced bytes with more than 4 MiB dead, over the space bound, or at rest
    /// past the rest allowance, with a file dead enough to take.
    pub(crate) fn values_owed(&self) -> bool {
        #[cfg(any(test, feature = "observe"))]
        if self.seed == super::Seed::NoCleaning {
            return false;
        }
        if self.merging.is_some() || self.cleaning.is_some() || self.value_stalled() {
            return false;
        }
        if self.relocating.is_some() {
            return true;
        }
        let (used, referenced) = self.value_totals();
        let dead = used.saturating_sub(referenced);
        let over = used * 2 > referenced * 3 && dead > self.seal / 4;
        #[cfg(any(test, feature = "observe"))]
        if self.seed == super::Seed::FlatValueTrigger {
            return (over || dead > self.seal) && self.candidates().next().is_some();
        }
        let rest = !self.serving && dead > self.rest_allowance(referenced);
        (over || self.binds() || rest) && self.candidates().next().is_some()
    }

    /// The sealed or open value files dead enough to take.
    fn candidates(&self) -> impl Iterator<Item = &super::RunFile> + Clone {
        let (n, d) = self.least_dead();
        self.files.values().filter(move |f| {
            let dead = self.used(f).saturating_sub(f.referenced);
            f.values && dead > 0 && dead * d >= self.used(f) * n
        })
    }

    fn summary(&self, key: &Interval) -> Option<Rc<[Named]>> {
        self.pending_summaries
            .borrow()
            .get(key)
            .or_else(|| self.summaries.get(key))
            .cloned()
    }

    pub(crate) fn save_summary(&self, part: &Part, pointers: Vec<Named>) {
        if part.named != 0 {
            self.pending_summaries
                .borrow_mut()
                .insert(interval(part), Rc::from(pointers.into_boxed_slice()));
        }
    }

    pub(crate) fn copy_summary(&self, from: &Part, to: &Part) {
        if let Some(summary) = self.summary(&interval(from)) {
            self.pending_summaries
                .borrow_mut()
                .insert(interval(to), summary);
        }
    }

    /// The published root takes the summaries of its parts and releases those it dropped.
    pub(crate) fn publish_summaries(&mut self) {
        self.confirming = None;
        self.summaries
            .extend(std::mem::take(self.pending_summaries.get_mut()));
        if self.summaries.is_empty() {
            return;
        }
        let mut kept = BTreeSet::new();
        for run in &self.list {
            let held = run.held.borrow();
            let Some(parts) = &*held else { continue };
            kept.extend(parts.iter().filter(|part| part.named != 0).map(interval));
        }
        self.summaries.retain(|key, _| kept.contains(key));
    }

    pub(crate) fn discard_summaries(&mut self) {
        self.confirming = None;
        self.pending_summaries.get_mut().clear();
    }

    /// Rebuilds one missing summary after reopen. Even if it fits, the call ends here
    /// before selecting a relocation or reading any of its chosen blocks.
    fn confirm<F: FileLayer + RunFiles>(
        &self,
        files: &mut F,
        cold: &mut Confirming,
    ) -> Result<(), Refusal> {
        let part = cold.pending.last().expect("a candidate without a summary");
        let reader = cold.reader.get_or_insert_with(|| RowsOfPart::new(part, 0));
        if let Some(rows) = reader.read(self, files, Bound::Unbounded)? {
            let mut pointers = Vec::new();
            for (_, value, _, pointer) in rows {
                if pointer {
                    let named = Pointer::decode(value.as_deref().unwrap_or_default())?;
                    pointers.push((named.file, named.length));
                }
            }
            self.save_summary(part, pointers);
            self.count_values(4, u64::from(part.length));
            cold.reader = None;
            cold.pending.pop();
        }
        self.read_stalled.set(true);
        Ok(())
    }

    /// The file to relocate: the eligible file freeing the most dead bytes less R, older on
    /// a tie; else the owed merge of the deadest marked file at least half dead, where the
    /// space bound binds or the value files are over 1.5 times their referenced bytes.
    fn choose<F: FileLayer + RunFiles>(&mut self, files: &mut F) -> Result<Choice, Refusal> {
        let mut cold = self.confirming.take().unwrap_or_else(|| {
            let candidates: Vec<_> = self.candidates().copied().collect();
            let mut missing = BTreeSet::new();
            let mut pending = Vec::new();
            for f in &candidates {
                let bit = 1u64 << (f.number % 64);
                for run in &self.list {
                    let held = run.held.borrow();
                    let parts = held.as_ref().expect("a loaded run");
                    for part in parts.iter().filter(|p| p.named & bit != 0) {
                        let key = interval(part);
                        if self.summary(&key).is_none() && missing.insert(key) {
                            pending.push(part.clone());
                        }
                    }
                }
            }
            pending.reverse();
            Confirming {
                candidates,
                pending,
                reader: None,
            }
        });
        if !cold.pending.is_empty() {
            self.confirm(files, &mut cold)?;
            self.confirming = Some(cold);
            return Ok(Choice::Confirming);
        }
        let candidates = cold.candidates;
        self.marked.clear();
        let mut best: Option<(i128, Relocating)> = None;
        let mut marked: Option<(u64, Relocating)> = None;
        for f in &candidates {
            let dead = self.used(f).saturating_sub(f.referenced);
            let (r, slices) = self.planned(f.number);
            // Each slice's publication pads the destination to a unit, which the relocation
            // leaves dead: a file whose dead bytes are padding is not worth a relocation.
            let pad = slices * UNIT;
            let bound = (dead / 2).min(self.seal / 2);
            let taken = Relocating {
                file: f.number,
                forced: false,
                plan: r,
                bound,
                rewritten: 0,
                used: self.used(f),
                skipped: false,
            };
            // Seeded: the fullest file first, eligible or not.
            #[cfg(any(test, feature = "observe"))]
            let bound = match self.seed {
                super::Seed::FullestValuesFirst => u64::MAX,
                _ => bound,
            };
            if r + pad <= bound {
                let gain = i128::from(dead) - i128::from(r + pad);
                // Seeded: the fullest file first.
                #[cfg(any(test, feature = "observe"))]
                let gain = match self.seed {
                    super::Seed::FullestValuesFirst => -i128::from(dead),
                    _ => gain,
                };
                if best.as_ref().is_none_or(|b| gain > b.0) {
                    best = Some((gain, taken));
                }
                continue;
            }
            self.marked.insert(f.number);
            if marked.as_ref().is_none_or(|m| dead > m.0) {
                marked = Some((dead, taken));
            }
        }
        if let Some((_, taken)) = best {
            return Ok(Choice::File(taken));
        }
        #[cfg(any(test, feature = "observe"))]
        let marked = marked.filter(|_| self.seed != super::Seed::NoOwedMerge);
        Ok(match marked {
            Some((_, taken)) if self.binds() => Choice::File(Relocating {
                forced: true,
                ..taken
            }),
            _ => Choice::None,
        })
    }

    /// R for `file` by the plan, over the parts confirmed to name it, and the plan's
    /// slices; seeded, R over the parts its bit suggests, each counted once.
    fn planned(&self, file: u32) -> (u64, u64) {
        let bit = 1u64 << (file % 64);
        let stop = self.stop();
        let (mut r, mut total, mut slices) = (0, 0, 1);
        for run in &self.list {
            let held = run.held.borrow();
            let parts = held.as_ref().expect("a loaded run");
            for p in parts.iter().filter(|p| p.named & bit != 0) {
                let length = u64::from(p.length);
                #[cfg(any(test, feature = "observe"))]
                if self.seed == super::Seed::SetOnlyR {
                    r += length;
                    continue;
                }
                let Some(named) = self.summary(&interval(p)) else {
                    continue;
                };
                let mut moved = false;
                for &(_, value) in named.iter().filter(|&&(number, _)| number == file) {
                    let value = u64::from(value);
                    if total + value > stop && total > 0 {
                        r += if moved { length } else { 0 };
                        (total, slices) = (0, slices + 1);
                    }
                    (total, moved) = (total + value, true);
                }
                if moved {
                    (r, total) = (r + length, total + length);
                }
            }
        }
        (r, slices)
    }

    /// One slice of value cleaning, published.
    pub(crate) fn clean_values<F: FileLayer + FileInventory + RunFiles>(
        &mut self,
        s: &mut WebStore<F>,
    ) -> Result<(), Refusal> {
        let files = s.files.get_mut();
        for at in 0..self.list.len() {
            self.load(files, at)?;
        }
        let victim = match self.relocating {
            Some(r) => r,
            None => match self.choose(files)? {
                Choice::Confirming => {
                    self.building =
                        Some(super::hold::Building::Start(super::hold::Work::Relocation));
                    return Ok(());
                }
                Choice::None => {
                    self.stall_values();
                    return Ok(());
                }
                Choice::File(r) => r,
            },
        };
        // In progress from its first slice, so a failure resumes it.
        self.relocating = Some(victim);
        // The file is sealed before its values move.
        if self.streams[VALUES].open == Some(victim.file) {
            self.streams[VALUES].open = None;
        }
        let mut out = self.appends(2, s.ahead);
        out.apart = Some(Box::new(self.appends(VALUES, s.ahead)));
        let moving = Moving {
            victim,
            out,
            at: 0,
            index: 0,
            remove: Vec::new(),
            insert: Vec::new(),
            parts: None,
            changes: Vec::new(),
            gone: Vec::new(),
            moved: 0,
            stopped: false,
            reader: None,
            #[cfg(any(test, feature = "observe"))]
            duplicate_read: false,
        };
        self.move_values(s, Box::new(moving))
    }

    /// Goes on with a relocation's slice from the part it reached, one part at a time
    /// while the call's share lasts; once the slice ends, prepares its publication.
    pub(crate) fn move_values<F: FileLayer + FileInventory + RunFiles>(
        &mut self,
        s: &mut WebStore<F>,
        mut m: Box<Moving>,
    ) -> Result<(), Refusal> {
        let files = s.files.get_mut();
        let bit = 1u64 << (m.victim.file % 64);
        while m.at < self.list.len() && !m.stopped {
            let held = self.list[m.at].held.borrow().clone().expect("a loaded run");
            while m.index < held.len() {
                let (index, part) = (m.index, &held[m.index]);
                if part.named & bit == 0 {
                    m.index += 1;
                    continue;
                }
                if self.paused() {
                    self.building = Some(super::hold::Building::Relocation(m));
                    return Ok(());
                }
                let names = self
                    .summary(&interval(part))
                    .expect("a relocation has confirmed its candidates");
                let names_it = names.iter().any(|&(file, _)| file == m.victim.file);
                // Seeded: every candidate is rewritten, confirmed or not.
                #[cfg(any(test, feature = "observe"))]
                let names_it = names_it || self.seed == super::Seed::Unconfirmed;
                if !names_it {
                    m.index += 1;
                    continue;
                }
                // Seeded: the first part naming the file is passed over, its pointers counted
                // as moved.
                #[cfg(any(test, feature = "observe"))]
                if self.seed == super::Seed::SkipsOnePart && !m.victim.skipped {
                    m.victim.skipped = true;
                    for &(file, length) in names.iter().filter(|&&(file, _)| file == m.victim.file)
                    {
                        m.changes.push(Change {
                            key: part.first.clone(),
                            file,
                            bytes: -i64::from(length),
                        });
                    }
                    m.index += 1;
                    continue;
                }
                let reader = m.reader.get_or_insert_with(|| RowsOfPart::new(part, 0));
                let Some(rows) = reader.read(self, files, Bound::Unbounded)? else {
                    self.building = Some(super::hold::Building::Relocation(m));
                    return Ok(());
                };
                m.reader = None;
                self.count_relocation_part(1);
                #[cfg(any(test, feature = "observe"))]
                if self.seed == super::Seed::RelocationReadsTwice && !m.duplicate_read {
                    m.duplicate_read = true;
                    continue;
                }
                #[cfg(any(test, feature = "observe"))]
                {
                    m.duplicate_read = false;
                }
                self.count_relocation_part(0);
                m.index += 1;
                let before = m.out.total();
                let Moving {
                    victim,
                    out,
                    changes,
                    ..
                } = &mut *m;
                let (rewritten, done, count) =
                    self.relocate(files, out, rows, victim.file, changes)?;
                m.moved += count;
                if let Some(new) = rewritten {
                    m.victim.rewritten += u64::from(new.length);
                    self.count_values(1, u64::from(new.length));
                    self.count_values(0, m.out.total() - before - u64::from(new.length));
                    self.count_values(5, u64::from(count == 0));
                    m.remove.push(part.first.clone());
                    m.gone.push((part.file, part.offset));
                    m.parts.get_or_insert_with(|| held.to_vec())[index] = new.clone();
                    m.insert.push(new);
                }
                if !done {
                    m.stopped = true;
                    break;
                }
            }
            if !m.insert.is_empty() {
                let at = m.at;
                let io = PageIo {
                    parts: self,
                    files,
                    out: Some(&mut m.out),
                };
                let root =
                    Table::new(io).rewrite(Some(self.list[at].root), &m.remove, &m.insert)?;
                let root = root.expect("a relocated table lists its parts");
                let adjacent = self.list[at].adjacent.get();
                let parts = m.parts.take().expect("a run's rewritten parts");
                let run = self.run_of(files, root, parts)?;
                run.adjacent.set(adjacent);
                self.list[at] = run;
            }
            (m.at, m.index, m.parts) = (m.at + 1, 0, None);
            (m.remove, m.insert) = (Vec::new(), Vec::new());
        }
        let Moving {
            victim,
            mut out,
            changes,
            gone,
            moved,
            ..
        } = *m;
        self.forget(&gone);
        self.account(&changes, None)?;
        let none = Job {
            frozen: false,
            from: 0,
            to: 0,
        };
        let (stalled, values_stalled) = (self.stalled, self.values_stalled);
        let written = out.total();
        self.finish_job(s, &mut out, none, 2)?;
        (self.stalled, self.values_stalled) = (stalled, values_stalled);
        self.count_relocation(written, victim.forced);
        if !self.files.contains_key(&victim.file) {
            self.marked.remove(&victim.file);
            self.count_retired(&victim);
        } else if moved == 0 {
            self.stall_values();
        } else {
            self.relocating = Some(victim);
        }
        Ok(())
    }

    /// Rewrites `part` with each pointer into `file` moved to the value stream, up to the
    /// slice's stop: the rewritten part, whether the part's pointers into it are all moved,
    /// and how many moved. A part none of whose pointers moved is not rewritten.
    fn relocate<F: FileLayer + RunFiles>(
        &self,
        files: &mut F,
        out: &mut Appends,
        rows: Vec<PartRow>,
        file: u32,
        changes: &mut Vec<Change>,
    ) -> Result<(Option<Part>, bool, u64), Refusal> {
        let stop = self.stop();
        let (mut encoder, mut moved, mut done) = (Encoder::new(self.wide.clone()), 0, true);
        #[cfg(any(test, feature = "observe"))]
        let mut last: Option<Pointer> = None;
        for (key, value, hash, pointer) in rows {
            let mut relocated = None;
            if let (Some(bytes), true) = (&value, pointer) {
                let p = Pointer::decode(bytes)?;
                if p.file == file && done {
                    let total = out.total();
                    if total + u64::from(p.length) > stop && total > 0 {
                        done = false;
                    } else {
                        // Its bytes are read by the call that appends them.
                        let apart = out.apart.as_mut().expect("a relocation appends values");
                        let copy = Copy::Value(p);
                        let length = u64::from(p.length);
                        let (to, offset) = apart.copy(files, length, copy, Cause::Value)?;
                        #[allow(unused_mut)]
                        let mut new = Pointer {
                            file: to,
                            offset,
                            ..p
                        };
                        #[cfg(any(test, feature = "observe"))]
                        if let Some(seeded) = self.seeded_pointer(new, &mut last) {
                            match seeded {
                                Some(seeded) => new = seeded,
                                None => {
                                    moved += 1;
                                    continue;
                                }
                            }
                        }
                        changes.push(Change {
                            key: key.clone(),
                            file,
                            bytes: -i64::from(p.length),
                        });
                        changes.push(Change {
                            key: key.clone(),
                            file: to,
                            bytes: i64::from(p.length),
                        });
                        relocated = Some(new.encode_bytes());
                        moved += 1;
                    }
                }
            }
            let bytes = relocated.as_ref().map(|b| &b[..]).or(value.as_deref());
            encoder.push(&key, bytes, hash, pointer)?;
        }
        #[cfg(any(test, feature = "observe"))]
        let rewrite = moved > 0 || self.seed == super::Seed::Unconfirmed;
        #[cfg(not(any(test, feature = "observe")))]
        let rewrite = moved > 0;
        if !rewrite {
            return Ok((None, done, 0));
        }
        let (bytes, mut new, summary) = encoder.finish(0)?;
        self.count_built(new.rows);
        (new.file, new.offset) = out.append(files, &bytes, Cause::Part)?;
        self.save_summary(&new, summary);
        Ok((Some(new), done, moved))
    }

    /// Seeded: the relocated pointer `new` moved one byte on, its row dropped (`None`, its
    /// part's first relocated row alone), or the part's previous relocated pointer in its
    /// place; `None` where no seed applies.
    #[cfg(any(test, feature = "observe"))]
    #[allow(clippy::option_option)]
    fn seeded_pointer(&self, new: Pointer, last: &mut Option<Pointer>) -> Option<Option<Pointer>> {
        let previous = last.replace(new);
        match self.seed {
            super::Seed::RelocatedMoved => Some(Some(Pointer {
                offset: new.offset + 1,
                ..new
            })),
            super::Seed::RelocatedDropped if previous.is_none() => Some(None),
            super::Seed::RelocatedDuplicated => previous.map(Some),
            _ => None,
        }
    }

    #[inline]
    fn count_relocation_part(&self, _kind: usize) {
        #[cfg(any(test, feature = "observe"))]
        {
            let mut counts = self.counts.get();
            counts.relocation_parts[_kind] += 1;
            self.counts.set(counts);
        }
    }

    #[inline]
    fn count_values(&self, _at: usize, _bytes: u64) {
        #[cfg(any(test, feature = "observe"))]
        {
            let mut counts = self.counts.get();
            counts.values[_at] += _bytes;
            self.counts.set(counts);
        }
    }

    #[inline]
    fn count_relocation(&self, _written: u64, _forced: bool) {
        #[cfg(any(test, feature = "observe"))]
        {
            let mut counts = self.counts.get();
            counts.slices += 1;
            counts.values[6] += 1;
            counts.values[3] += u64::from(_forced);
            counts.forced[0] += if _forced { _written } else { 0 };
            counts.largest = counts.largest.max(_written);
            self.counts.set(counts);
        }
    }

    #[inline]
    fn count_retired(&self, _r: &Relocating) {
        #[cfg(any(test, feature = "observe"))]
        {
            let mut counts = self.counts.get();
            counts.values[2] += 1;
            counts.forced[1] += if _r.forced { _r.used } else { 0 };
            let over = i64::try_from(_r.rewritten).unwrap_or(i64::MAX) - _r.plan as i64;
            counts.plan = counts.plan.max(over);
            if !_r.forced {
                counts.admitted = counts.admitted.max(_r.plan as i64 - _r.bound as i64);
            }
            self.counts.set(counts);
        }
    }
}
