//! What every side table shares, written once over [`Side`]: unpack, bytes, the change
//! between two, and applying a change.
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use crate::*;

pub(crate) fn range<T>(table: &[T], offset: u32, count: u32) -> Refused<&[T]> {
    let start = offset as usize;
    let end = start.checked_add(count as usize);
    let range = end.and_then(|end| table.get(start..end));
    range.ok_or_else(|| "a record points outside its revision's arena; republish whole".into())
}

#[inline]
fn text_slice<'a>(
    utf8: &'a [u8],
    validated: Option<&'a str>,
    offset: u32,
    count: u32,
) -> Refused<&'a str> {
    let bytes = range(utf8, offset, count)?;
    if bytes.is_empty() {
        return Ok("");
    }
    let start = offset as usize;
    // Unreferenced bytes may be invalid. In that case validate only the slice.
    match validated {
        Some(s) => s.get(start..start + bytes.len()),
        None => core::str::from_utf8(bytes).ok(),
    }
    .ok_or_else(|| "a string is not UTF-8".into())
}

/// Maximal inclusive `(first, last)` node ID runs with zero heap allocation for 0 or 1 run.
pub(crate) enum Runs {
    Empty,
    Single([(u32, u32); 1]),
    Many(Vec<(u32, u32)>),
}

impl Runs {
    #[inline]
    pub(crate) fn as_slice(&self) -> &[(u32, u32)] {
        match self {
            Self::Empty => &[],
            Self::Single(one) => one,
            Self::Many(many) => many,
        }
    }

    fn from_sorted(ids: impl IntoIterator<Item = u32>) -> Self {
        let mut ids = ids.into_iter();
        let Some(first) = ids.next() else {
            return Self::Empty;
        };
        let mut runs = Self::Empty;
        let (mut start, mut prev) = (first, first);
        for id in ids {
            if id > prev.saturating_add(1) {
                runs.push((start, prev));
                start = id;
            }
            prev = id;
        }
        runs.push((start, prev));
        runs
    }

    pub(crate) fn from_removals(removals: &[Removal]) -> Self {
        let ids = removals.iter().map(|r| r.key as u32);
        if ids.clone().is_sorted() {
            return Self::from_sorted(ids);
        }
        let mut sorted: Vec<_> = ids.collect();
        sorted.sort_unstable();
        Self::from_sorted(sorted)
    }

    fn push(&mut self, run: (u32, u32)) {
        match self {
            Self::Empty => *self = Self::Single([run]),
            Self::Single([first]) => *self = Self::Many(alloc::vec![*first, run]),
            Self::Many(many) => many.push(run),
        }
    }
}

/// Sorted node IDs removed by a change, with O(1) lookup for single runs and compact ranges.
pub(crate) struct GoneSet {
    sorted: Vec<u32>,
    runs: Runs,
    bits: Vec<u64>,
}

impl GoneSet {
    pub(crate) fn from_sorted(sorted: Vec<u32>) -> Self {
        if sorted.is_empty() {
            return Self { sorted, runs: Runs::Empty, bits: Vec::new() };
        }
        let runs = Runs::from_sorted(sorted.iter().copied());
        let slice = runs.as_slice();
        let bits = if slice.len() > 1 {
            let min = slice[0].0;
            let max = slice[slice.len() - 1].1;
            let span = max - min;
            // Keep the bitset no larger than the id vector for sparse removals.
            if span <= 65_536 && (span as usize) < sorted.len().saturating_mul(32) {
                let mut words = vec![0u64; ((span as usize) >> 6) + 1];
                for &id in &sorted {
                    let off = (id - min) as usize;
                    words[off >> 6] |= 1u64 << (off & 63);
                }
                words
            } else {
                Vec::new()
            }
        } else {
            Vec::new()
        };
        Self { sorted, runs, bits }
    }

    #[inline]
    pub(crate) fn is_empty(&self) -> bool {
        self.sorted.is_empty()
    }

    #[inline]
    pub(crate) fn len(&self) -> usize {
        self.sorted.len()
    }

    #[cfg(any(test, exact_chunked_rows))]
    #[inline]
    pub(crate) fn runs(&self) -> &[(u32, u32)] {
        self.runs.as_slice()
    }

    #[inline]
    pub(crate) fn iter(&self) -> core::slice::Iter<'_, u32> {
        self.sorted.iter()
    }

    #[inline]
    pub(crate) fn contains(&self, node: u32) -> bool {
        let runs = self.runs.as_slice();
        if runs.is_empty() {
            return false;
        }
        let first = runs[0].0;
        let last = runs[runs.len() - 1].1;
        if node < first || node > last {
            return false;
        }
        if runs.len() == 1 {
            return true;
        }
        if !self.bits.is_empty() {
            let off = (node - first) as usize;
            return (self.bits[off >> 6] & (1u64 << (off & 63))) != 0;
        }
        self.sorted.binary_search(&node).is_ok()
    }
}

#[inline]
pub(crate) fn in_runs_cursor(runs: &[(u32, u32)], idx: &mut usize, key: u64) -> bool {
    while *idx < runs.len() && u64::from(runs[*idx].1) < key {
        *idx += 1;
    }
    *idx < runs.len() && key >= u64::from(runs[*idx].0)
}

fn push_side_row<R: Side>(r: &mut Revision, row: &R, text: &str, table_bit: u64) -> Refusal {
    r.header.tables |= table_bit;
    let mut row = *row;
    if R::HAS_TEXT || !text.is_empty() {
        row.set_text((len32(r.utf8.len())?, len32(text.len())?));
        r.utf8.extend_from_slice(text.as_bytes());
    }
    R::rows_mut(r).push(row);
    Ok(())
}

fn feed_rows<R: Side>(r: &mut Revision, rows: &Rows<R>) -> Refusal {
    R::rows_mut(r).reserve_exact(rows.len());
    if R::HAS_TEXT {
        r.utf8.reserve(rows.values().map(|(_, text)| text.len()).sum());
    }
    let bit = Header::table_bit(R::TABLE as u32);
    rows.values().try_for_each(|(row, text)| push_side_row(r, row, text, bit))
}

/// Append the borrowed side rows to the outgoing revision in key order.
pub(crate) struct Feed<'a>(pub &'a mut Revision, pub &'a Sides, pub Refusal);

impl Visit for Feed<'_> {
    fn side<R: Side>(&mut self) {
        let rows = R::of(self.1);
        if !rows.is_empty() && self.2.is_ok() {
            self.2 = feed_rows(self.0, rows);
        }
    }
}

fn checked_text<'a, R: Side>(
    row: &R,
    utf8: &'a [u8],
    validated: Option<&'a str>,
) -> Refused<&'a str> {
    row.validate()?;
    if !R::HAS_TEXT {
        return Ok("");
    }
    let (offset, count) = row.text();
    let text = text_slice(utf8, validated, offset, count)?;
    row.validate_text(text)?;
    Ok(text)
}

/// A revision's side rows by key, with their strings.
struct Decode<'a> {
    revision: &'a Revision,
    utf8_str: Option<&'a str>,
    sides: Sides,
    result: Refusal,
}

impl Visit for Decode<'_> {
    fn side<R: Side>(&mut self) {
        let rows = R::rows(self.revision);
        if rows.is_empty() {
            return;
        }
        let utf8 = &self.revision.utf8;
        let check = |row: &R| checked_text(row, utf8, self.utf8_str);
        let target = R::of_mut(&mut self.sides);
        #[cfg(any(test, exact_chunked_rows))]
        {
            let mut previous = None;
            if rows.iter().all(|row| {
                let key = row.key();
                previous.replace(key).is_none_or(|p| p < key) && check(row).is_ok()
            }) {
                target.extend_sorted_text(rows.iter().map(|&row| {
                    let mut clean = row;
                    let (offset, count) = row.text();
                    clean.set_text((0, 0));
                    let text = if count == 0 {
                        ""
                    } else {
                        text_slice(utf8, self.utf8_str, offset, count).expect("validated text")
                    };
                    (clean.key(), clean, text)
                }));
                return;
            }
        }
        // Replay invalid or unordered rows in wire order. The last refusal wins.
        for row in rows {
            let mut clean = *row;
            clean.set_text((0, 0));
            match check(row).map(|text| target.insert(clean.key(), (clean, text.to_owned()))) {
                Ok(None) => {}
                Ok(Some(_)) => self.result = Err(duplicate(R::TABLE, clean.key())),
                Err(e) => self.result = Err(e),
            }
        }
    }
}

/// Validate every side table in `Revision` in place without building temporary maps,
/// tracking the bitmask of tables that actually carry rows.
struct ValidateSides<'a> {
    revision: &'a Revision,
    utf8_str: Option<&'a str>,
    present_mask: u64,
    result: Refusal,
}

fn accepts_side(table: Table) -> bool {
    !cfg!(exact_text_root) || matches!(table, Table::Text | Table::Font)
}

impl Visit for ValidateSides<'_> {
    fn side<R: Side>(&mut self) {
        let rows = R::rows(self.revision);
        if rows.is_empty() {
            return;
        }
        if !accepts_side(R::TABLE) {
            self.result = Err("unexpected side table for a fixed text root".into());
            return;
        }
        self.present_mask |= Header::table_bit(R::TABLE as u32);
        let utf8 = &self.revision.utf8;
        let utf8_str = self.utf8_str;

        let mut prev_key: Option<u64> = None;
        let mut sorted = true;
        let saved_err = self.result.clone();
        for row in rows {
            if let Err(e) = checked_text(row, utf8, utf8_str) {
                self.result = Err(e);
                continue;
            }
            let key = row.key();
            if let Some(prev) = prev_key {
                if key == prev {
                    self.result = Err(duplicate(R::TABLE, key));
                    continue;
                }
                if key < prev {
                    sorted = false;
                    break;
                }
            }
            prev_key = Some(key);
        }
        if !sorted {
            // Unsorted rows only occur in synthetic inputs; replay with an ordered set so
            // duplicate detection and last-error precedence match `Decode` exactly.
            self.result = saved_err;
            let mut seen = alloc::collections::BTreeSet::new();
            for row in rows {
                if let Err(e) = checked_text(row, utf8, utf8_str) {
                    self.result = Err(e);
                    continue;
                }
                if !seen.insert(row.key()) {
                    self.result = Err(duplicate(R::TABLE, row.key()));
                }
            }
        }
    }
}

#[cold]
fn duplicate(table: Table, key: u64) -> String {
    format!("{} {key} has two rows", table.name())
}

/// Roots, nodes with their child lists, and side rows.
pub(crate) type Decoded = (Vec<u32>, Vec<Item>, Sides);

pub(crate) fn decode_nodes(r: &Revision) -> Refused<(Vec<u32>, Vec<Item>)> {
    let roots = range(&r.children, 0, r.header.roots)?.to_vec();
    let mut items = Vec::with_capacity(r.nodes.len());
    for n in &r.nodes {
        let slice = range(&r.children, n.children_offset, n.children_count)?;
        let children = if slice.is_empty() { Vec::new() } else { slice.to_vec() };
        let node = Node { children_offset: 0, children_count: 0, ..*n };
        items.push(Item { node, children });
    }
    Ok((roots, items))
}

pub(crate) fn decode(r: &Revision) -> Refused<Decoded> {
    let (roots, items) = decode_nodes(r)?;
    let utf8_str = core::str::from_utf8(&r.utf8).ok();
    let mut decode = Decode { revision: r, utf8_str, sides: Sides::default(), result: Ok(()) };
    each_side(&mut decode);
    decode.result.map(|()| (roots, items, decode.sides))
}

pub(crate) fn validate_sides(r: &Revision) -> Refused<(u64, Rows<Entry>, Option<&str>)> {
    let utf8_str = core::str::from_utf8(&r.utf8).ok();
    let mut check = ValidateSides { revision: r, utf8_str, present_mask: 0, result: Ok(()) };
    each_side(&mut check);
    check.result?;
    if cfg!(exact_text_root) {
        return Ok((check.present_mask, Rows::new(), utf8_str));
    }
    let mut entries = Rows::new();
    #[cfg(any(test, exact_chunked_rows))]
    if !r.entries.is_empty() && r.entries.windows(2).all(|w| w[0].key() < w[1].key()) {
        entries.extend_sorted_text(r.entries.iter().map(|row| {
            let mut clean = *row;
            clean.set_text((0, 0));
            (clean.key(), clean, "")
        }));
        return Ok((check.present_mask, entries, utf8_str));
    }
    for row in &r.entries {
        let mut clean = *row;
        clean.set_text((0, 0));
        entries.insert(clean.key(), (clean, String::new()));
    }
    Ok((check.present_mask, entries, utf8_str))
}

/// Diff `new` against `old` via a single sorted merge-join and encode changed rows and
/// removals directly into `revision`, avoiding any intermediate `Sides` or string clones.
pub(crate) struct DiffEncode<'a> {
    pub old: &'a Sides,
    pub new: &'a Sides,
    pub wiped_runs: &'a [(u32, u32)],
    pub revision: &'a mut Revision,
    pub result: Refusal,
}

impl Visit for DiffEncode<'_> {
    fn side<R: Side>(&mut self) {
        if self.result.is_err() {
            return;
        }
        let (old, new) = (R::of(self.old), R::of(self.new));
        if old.is_empty() && new.is_empty() {
            return;
        }
        let table = R::TABLE as u32;
        let table_bit = Header::table_bit(table);
        let wiped = if R::BY_NODE { self.wiped_runs } else { &[] };
        if old.is_empty() {
            self.result = feed_rows(self.revision, new);
            return;
        }
        if new.is_empty() {
            let mut wi = 0usize;
            for &key in old.keys() {
                if !in_runs_cursor(wiped, &mut wi, key) {
                    self.revision.removals.push(Removal { key, table });
                    self.revision.header.tables |= table_bit;
                }
            }
            return;
        }
        #[cfg(any(test, exact_chunked_rows))]
        {
            let rev = &mut *self.revision;
            if let Err(e) =
                Rows::diff_chunks(old, new, wiped, R::HAS_TEXT, &mut |change| match change {
                    crate::rows::RowDiff::Reserve(rows, bytes) => {
                        R::rows_mut(rev).reserve(rows);
                        if bytes > 0 {
                            rev.utf8.reserve(bytes);
                        }
                        Ok(())
                    }
                    crate::rows::RowDiff::Removed(ok) => {
                        rev.removals.push(Removal { key: ok, table });
                        rev.header.tables |= table_bit;
                        Ok(())
                    }
                    crate::rows::RowDiff::Upsert(nv) => {
                        push_side_row::<R>(rev, &nv.0, &nv.1, table_bit)
                    }
                })
            {
                self.result = Err(e);
            }
        }
        #[cfg(not(any(test, exact_chunked_rows)))]
        {
            let mut wi = 0usize;
            let mut oi = old.iter();
            let mut ni = new.iter();
            let mut cur_o = oi.next();
            let mut cur_n = ni.next();
            while let (Some((&ok, ov)), Some((&nk, nv))) = (cur_o, cur_n) {
                if ok < nk {
                    if !in_runs_cursor(wiped, &mut wi, ok) {
                        self.revision.removals.push(Removal { key: ok, table });
                        self.revision.header.tables |= table_bit;
                    }
                    cur_o = oi.next();
                } else if nk < ok {
                    if let Err(e) = push_side_row::<R>(self.revision, &nv.0, &nv.1, table_bit) {
                        self.result = Err(e);
                        return;
                    }
                    cur_n = ni.next();
                } else {
                    if in_runs_cursor(wiped, &mut wi, nk) || ov != nv {
                        if let Err(e) = push_side_row::<R>(self.revision, &nv.0, &nv.1, table_bit) {
                            self.result = Err(e);
                            return;
                        }
                    }
                    cur_o = oi.next();
                    cur_n = ni.next();
                }
            }
            while let Some((&ok, _)) = cur_o {
                if !in_runs_cursor(wiped, &mut wi, ok) {
                    self.revision.removals.push(Removal { key: ok, table });
                    self.revision.header.tables |= table_bit;
                }
                cur_o = oi.next();
            }
            while let Some((_, nv)) = cur_n {
                if let Err(e) = push_side_row::<R>(self.revision, &nv.0, &nv.1, table_bit) {
                    self.result = Err(e);
                    return;
                }
                cur_n = ni.next();
            }
        }
    }
}

/// A change's side rows and removals against what is held, one table at a time: checked
/// without mutating (`commit` false), then, once every check of the revision has passed, moved
/// in place without cloning retained tables (`commit` true). Both phases share one visit per
/// table.
pub(crate) struct Pass<'a> {
    pub held: &'a mut Sides,
    pub revision: &'a Revision,
    pub utf8_str: Option<&'a str>,
    pub removals: &'a [Removal],
    pub removal_mask: u64,
    pub active_mask: u64,
    /// Nodes this change removes; their rows go with them.
    pub gone: &'a GoneSet,
    /// Whether a node exists once the change is applied.
    pub after: &'a dyn Fn(u32) -> bool,
    pub commit: bool,
    pub result: Refusal,
    #[cfg(any(test, exact_canvas_measure))]
    pub touched: &'a mut usize,
    /// Seed: `Label` is checked during the commit, after earlier tables changed.
    #[cfg(test)]
    pub defer_label: bool,
}

impl Visit for Pass<'_> {
    fn side<R: Side>(&mut self) {
        #[cfg(test)]
        if self.defer_label && R::TABLE == Table::Label {
            if !self.commit || self.result.is_err() {
                return;
            }
            self.table::<R>(false);
        }
        #[cfg(test)]
        if self.commit && self.result.is_err() {
            return;
        }
        if accepts_side(R::TABLE) && self.active_mask & Header::table_bit(R::TABLE as u32) != 0 {
            self.table::<R>(self.commit);
        }
    }
}

/// A side row's refusal, out of line so each table's visit carries only the call.
#[inline(never)]
fn refusal(table: Table, key: u64, removal: bool) -> String {
    let name = table.name();
    if removal {
        format!("removes {name} {key}, not held; republish whole")
    } else {
        format!("{name} row of {key} has no node; publish it")
    }
}

/// Moving views replace these tables on every frame. The others omit the whole-block paths,
/// which would add code to every app.
const fn every_frame<R: Side>() -> bool {
    #[cfg(exact_native)]
    if matches!(R::TABLE, Table::Transform) {
        return true;
    }
    matches!(R::TABLE, Table::Paint)
}

impl Sides {
    /// A node removal retires all its side rows. A side removal touches just its table.
    pub fn remove(&mut self, removal: Removal) {
        struct Remove<'a>(&'a mut Sides, Removal);
        impl Visit for Remove<'_> {
            fn side<R: Side>(&mut self) {
                if self.1.table == R::TABLE as u32
                    || (self.1.table == Table::Node as u32 && R::BY_NODE)
                {
                    R::of_mut(self.0).remove(&self.1.key);
                }
            }
        }
        each_side(&mut Remove(self, removal));
    }

    /// Take over staged storage that fills an empty table or replaces every key of one that
    /// changes on every frame.
    pub fn merge(&mut self, src: Sides) {
        struct Merge<'a>(&'a mut Sides, Sides);
        impl Visit for Merge<'_> {
            fn side<R: Side>(&mut self) {
                let rows = R::of_mut(&mut self.1);
                if rows.is_empty() {
                    return;
                }
                let held = R::of_mut(self.0);
                if held.is_empty()
                    || (every_frame::<R>()
                        && held.len() == rows.len()
                        && held.keys().eq(rows.keys()))
                {
                    *held = core::mem::take(rows);
                } else {
                    held.extend(core::mem::take(rows));
                }
            }
        }
        each_side(&mut Merge(self, src));
    }

    /// Diff a single rebuilt node's side rows (`now`) against the held tables, recording upserts in `rows`
    /// and removals in `removals`. Drain the scratch rows used by an in-place edit. Structural
    /// changes keep their rebuilt rows to install after validation. Count the tables compared.
    pub fn diff_node(
        &self,
        key: u64,
        keep_order: bool,
        now: &mut Sides,
        drain: bool,
        rows: &mut Sides,
        removals: &mut Vec<Removal>,
    ) -> u64 {
        self.diff_nodes(&[key], keep_order, now, drain, rows, removals)
    }

    /// Visit the side tables once for a group of distinct rebuilt nodes.
    pub fn diff_nodes(
        &self,
        keys: &[u64],
        keep_order: bool,
        now: &mut Sides,
        drain: bool,
        rows: &mut Sides,
        removals: &mut Vec<Removal>,
    ) -> u64 {
        struct Changed<'a> {
            keys: &'a [u64],
            keep_order: bool,
            held: &'a Sides,
            now: &'a mut Sides,
            drain: bool,
            rows: &'a mut Sides,
            removals: &'a mut Vec<Removal>,
            compared: u64,
        }
        impl Visit for Changed<'_> {
            fn side<R: Side>(&mut self) {
                if !R::BY_NODE {
                    return;
                }
                let (held_map, now_map) = (R::of(self.held), R::of_mut(self.now));
                if held_map.is_empty() && now_map.is_empty() {
                    return;
                }
                if self.keep_order && R::TABLE == Table::PaintOrder {
                    if self.drain {
                        for key in self.keys {
                            now_map.remove(key);
                        }
                    }
                    return;
                }
                self.compared += self.keys.len() as u64;
                #[cfg(any(test, exact_chunked_rows))]
                if every_frame::<R>() && self.drain && self.keys.len() > 1 {
                    if let Some(block) = now_map.take_block(self.keys) {
                        for (key, row) in block {
                            if held_map.get(&key) != Some(&row) {
                                R::of_mut(self.rows).insert(key, row);
                            }
                        }
                        return;
                    }
                }
                for &key in self.keys {
                    let held = held_map.get(&key);
                    let now = if self.drain {
                        now_map.remove(&key).map(alloc::borrow::Cow::Owned)
                    } else {
                        now_map.get(&key).map(alloc::borrow::Cow::Borrowed)
                    };
                    match (held, now) {
                        (_, Some(row)) if held != Some(row.as_ref()) => {
                            R::of_mut(self.rows).insert(key, row.into_owned());
                        }
                        (Some(_), None) => self.removals.push(Removal::new(key, R::TABLE as u32)),
                        _ => {}
                    }
                }
            }
        }
        let mut diff =
            Changed { keys, keep_order, held: self, now, drain, rows, removals, compared: 0 };
        each_side(&mut diff);
        diff.compared
    }

    /// Remove the rows of departing nodes before installing their replacements.
    /// Returns the number of candidate keys examined across node tables.
    pub fn remove_nodes(&mut self, gone: &Ids) -> usize {
        if gone.is_empty() {
            return 0;
        }
        let sorted: Vec<u32> = gone.iter().copied().collect();
        self.remove_gone(&GoneSet::from_sorted(sorted))
    }

    pub(crate) fn remove_gone(&mut self, gone: &GoneSet) -> usize {
        if gone.is_empty() {
            return 0;
        }
        struct Retire<'a> {
            sides: &'a mut Sides,
            gone: &'a GoneSet,
            reads: usize,
        }
        impl Visit for Retire<'_> {
            fn side<R: Side>(&mut self) {
                if !R::BY_NODE {
                    return;
                }
                let held = R::of_mut(self.sides);
                if held.is_empty() {
                    return;
                }
                let held_len = held.len();
                let gone_len = self.gone.len();
                self.reads += held_len.min(gone_len);
                #[cfg(any(test, exact_chunked_rows))]
                held.remove_runs(self.gone);
                #[cfg(not(any(test, exact_chunked_rows)))]
                if held_len < gone_len {
                    held.retain(|&key, _| !self.gone.contains(key as u32));
                } else {
                    for &node in self.gone.iter() {
                        held.remove(&u64::from(node));
                    }
                }
            }
        }
        let mut retire = Retire { sides: self, gone, reads: 0 };
        each_side(&mut retire);
        retire.reads
    }
}

impl Pass<'_> {
    #[inline(always)]
    fn table<R: Side>(&mut self, commit: bool) {
        let (held, incoming, table) = (R::of_mut(self.held), R::rows(self.revision), R::TABLE);
        if !cfg!(exact_text_root) && self.removal_mask & Header::table_bit(table as u32) != 0 {
            for r in self.removals.iter().filter(|r| r.table == table as u32) {
                #[cfg(any(test, exact_canvas_measure))]
                {
                    *self.touched += 1;
                }
                if commit {
                    held.remove(&r.key);
                } else if !held.contains_key(&r.key)
                    || (R::BY_NODE && self.gone.contains(r.key as u32))
                {
                    return self.result = Err(refusal(table, r.key, true));
                }
            }
        }
        if commit {
            if incoming.is_empty() {
                return;
            }
            #[cfg(any(test, exact_canvas_measure))]
            {
                *self.touched += incoming.len();
            }
            if !R::HAS_TEXT {
                #[cfg(any(test, exact_chunked_rows))]
                if (incoming.len() > 1 || held.is_empty())
                    && incoming.windows(2).all(|pair| pair[0].key() < pair[1].key())
                {
                    held.extend_sorted_text(incoming.iter().map(|row| {
                        let clean = *row;
                        (clean.key(), clean, "")
                    }));
                    return;
                }
                for row in incoming {
                    let clean = *row;
                    held.insert(clean.key(), (clean, String::new()));
                }
                return;
            }
            let utf8 = &self.revision.utf8;
            let utf8_str = self.utf8_str;
            let slice_of = |offset: u32, count: u32| -> &str {
                if count == 0 {
                    ""
                } else {
                    let start = offset as usize;
                    let end = start + count as usize;
                    match utf8_str {
                        Some(s) => &s[start..end],
                        None => core::str::from_utf8(&utf8[start..end]).unwrap(),
                    }
                }
            };
            #[cfg(any(test, exact_chunked_rows))]
            if (incoming.len() > 1 || held.is_empty())
                && incoming.windows(2).all(|pair| pair[0].key() < pair[1].key())
            {
                held.extend_sorted_text(incoming.iter().map(|row| {
                    let mut clean = *row;
                    let (offset, count) = clean.text();
                    clean.set_text((0, 0));
                    (clean.key(), clean, slice_of(offset, count))
                }));
                return;
            }
            for row in incoming {
                let mut clean = *row;
                let (offset, count) = clean.text();
                clean.set_text((0, 0));
                let slice = slice_of(offset, count);
                #[cfg(any(test, exact_chunked_rows))]
                held.upsert_text(clean.key(), clean, slice);
                #[cfg(not(any(test, exact_chunked_rows)))]
                held.insert(
                    clean.key(),
                    (clean, if slice.is_empty() { String::new() } else { slice.to_owned() }),
                );
            }
        } else if R::BY_NODE && !incoming.is_empty() {
            let mut missing = None::<u64>;
            for row in incoming {
                #[cfg(any(test, exact_canvas_measure))]
                {
                    *self.touched += 1;
                }
                let k = row.key();
                if !(self.after)(k as u32) {
                    missing = Some(missing.map_or(k, |best| best.min(k)));
                }
            }
            if let Some(k) = missing {
                return self.result = Err(refusal(table, k, false));
            }
        }
    }
}

/// Test-only reference side applier: operates on a cloned `Sides`, matching the previous path.
#[cfg(test)]
pub(crate) struct ApplyClone<'a, const COUNT: bool> {
    pub held: &'a mut Sides,
    pub rows: &'a Sides,
    pub removals: &'a [Removal],
    pub gone: &'a Ids,
    pub after: &'a dyn Fn(u32) -> bool,
    pub result: Refusal,
}

#[cfg(test)]
impl<const COUNT: bool> Visit for ApplyClone<'_, COUNT> {
    fn side<R: Side>(&mut self) {
        let removals = self.removals.iter().filter(|r| r.table == R::TABLE as u32);
        let (held, table) = (R::of_mut(self.held), R::TABLE.name());
        let wiped = |k: u64| R::BY_NODE && self.gone.contains(&(k as u32));
        let incoming = R::of(self.rows);
        let stale = removals.clone().map(|r| r.key).find(|&k| {
            if COUNT {
                incoming.count(|work| work.side_rows += 1);
            }
            !held.contains_key(&k) || wiped(k)
        });
        let orphan = incoming.keys().find(|k| {
            if COUNT {
                incoming.count(|work| work.side_rows += 1);
            }
            R::BY_NODE && !(self.after)(**k as u32)
        });
        if let Some(k) = stale {
            return self.result = Err(format!("removes {table} {k}, not held; republish whole"));
        } else if let Some(k) = orphan {
            return self.result = Err(format!("{table} row of {k} has no node; publish it"));
        }
        if R::BY_NODE {
            if COUNT {
                incoming.count(|work| work.side_rows += self.gone.len());
            }
            self.gone.iter().for_each(|&g| _ = held.remove(&u64::from(g)));
        }
        removals.for_each(|r| {
            if COUNT {
                incoming.count(|work| work.side_rows += 1);
            }
            held.remove(&r.key);
        });
        if COUNT {
            incoming.count(|work| work.side_rows += incoming.len());
        }
        held.extend(incoming.iter().map(|(k, v)| {
            #[cfg(test)]
            incoming.count(|work| work.record_copies += 1);
            (*k, v.clone())
        }));
    }
}

#[cfg(test)]
pub(crate) fn count_rows(held: &Sides) -> usize {
    struct Count<'a>(&'a Sides, usize);
    impl Visit for Count<'_> {
        fn side<R: Side>(&mut self) {
            self.1 += R::of(self.0).len();
        }
    }
    let mut count = Count(held, 0);
    each_side(&mut count);
    count.1
}
