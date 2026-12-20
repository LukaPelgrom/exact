use super::*;

fn text_key(fields: &[Scalar], key: usize) -> Option<&str> {
    match fields.get(key) {
        Some(Scalar::Utf8(s)) => Some(s.as_str()),
        _ => None,
    }
}

struct OldEntry<'a> {
    key: &'a str,
    index: usize,
    id: SlotId,
    row: &'a KeyedRow,
    // The first entry for each key counts occurrences claimed in display order.
    claimed: usize,
}

impl Turn<'_> {
    /// Reconcile a complete snapshot of string-keyed rows at one mounted parent.
    pub fn replace_keyed(
        &mut self,
        parent: SlotId,
        mut rows: Vec<Vec<Scalar>>,
    ) -> Result<(), CoreFault> {
        let compare = |held: &KeyedRow, wanted: &Vec<Scalar>, key| {
            let held_key = match held.key(key) {
                Some(Scalar::Utf8(s)) => s.as_str(),
                _ => return None,
            };
            (held_key == text_key(wanted, key)?).then(|| held.equals_fields(wanted.as_slice()))
        };
        if self.update_matching(parent, &mut rows, compare, core::mem::take)? {
            return Ok(());
        }
        self.replace_order(parent, rows)
    }

    /// Compare each pair once. A different key (None) needs order reconciliation.
    /// Delay taking fields until every key agrees so the fallback sees all rows.
    pub(super) fn update_matching<T>(
        &mut self,
        parent: SlotId,
        rows: &mut [T],
        compare: impl Fn(&KeyedRow, &T, usize) -> Option<bool>,
        take: impl Fn(&mut T) -> Vec<Scalar>,
    ) -> Result<bool, CoreFault> {
        let current = self.collection(parent).ok_or(CoreFault::InvalidPlan)?;
        if current.order().len() as usize != rows.len() {
            return Ok(false);
        }
        let mut changed = Vec::new();
        for (index, (id, wanted)) in current.iter().zip(rows.iter()).enumerate() {
            let held = current.row(id).ok_or(CoreFault::StaleBase)?;
            // Two keys per pair, then the fields of each matching pair.
            self.table_work().count(|c| c.keys_compared += 2);
            let Some(equal) = compare(held, wanted, current.schema.key_field) else {
                return Ok(false);
            };
            self.table_work().count(|c| c.keys_compared += 1);
            if !equal {
                changed.try_reserve(1)?;
                changed.push((index, id));
            }
        }
        if !changed.is_empty() {
            let mut edits = Vec::new();
            edits.try_reserve_exact(changed.len())?;
            for (index, id) in changed {
                let fields = take(&mut rows[index]);
                edits.push(KeyedEdit::Update { id, fields });
            }
            let base = current.base();
            self.apply_keyed(KeyedReceipt { base, edits })?;
        }
        Ok(true)
    }

    pub(super) fn replace_order(
        &mut self,
        parent: SlotId,
        rows: Vec<Vec<Scalar>>,
    ) -> Result<(), CoreFault> {
        self.replace_sites(parent, rows, None)
    }

    /// Insert every row into an empty collection, keeping the edit buffer
    /// for the next parent in this walk.
    pub(super) fn populate(
        &mut self,
        base: ReceiptBase,
        rows: impl ExactSizeIterator<Item = Vec<Scalar>>,
        edits: &mut Vec<KeyedEdit>,
        inserted: Option<&mut Vec<SlotId>>,
    ) -> Result<(), CoreFault> {
        if rows.len() == 0 {
            return Ok(());
        }
        self.table_work()
            .count(|c| c.keys_compared += 2 * rows.len() as u64);
        edits.try_reserve_exact(rows.len())?;
        for (i, fields) in rows.enumerate() {
            let at = u32::try_from(i).map_err(|_| CoreFault::IntegerOverflow)?;
            edits.push(KeyedEdit::Insert { at, fields });
        }
        self.apply_batch(base, edits, inserted, None)
    }

    /// Each root site has its own key prefix, so matches and moves never
    /// cross sites. A partial render supplies the old slots in order and
    /// the absolute new positions for just the sites being replaced.
    pub(super) fn replace_sites(
        &mut self,
        parent: SlotId,
        rows: Vec<Vec<Scalar>>,
        selected: Option<(&[SlotId], &[u32])>,
    ) -> Result<(), CoreFault> {
        let current = self.collection(parent).ok_or(CoreFault::InvalidPlan)?;
        let key_field = current.schema.key_field;
        if selected.is_none()
            && current.order().is_empty()
            && rows.iter().all(|row| text_key(row, key_field).is_some())
        {
            return self.populate(current.base(), rows.into_iter(), &mut Vec::new(), None);
        }
        let old_count = match selected {
            Some((ids, _)) => ids.len(),
            None => current.order().len() as usize,
        };
        let mut entries: Vec<OldEntry<'_>> = Vec::new();
        entries.try_reserve_exact(old_count)?;
        let mut sorted = true;
        let mut record = |(index, id)| {
            let row = current.row(id).ok_or(CoreFault::StaleBase)?;
            let key = match row.key(key_field) {
                Some(Scalar::Utf8(s)) => s.as_str(),
                _ => return Err(CoreFault::TypeMismatch),
            };
            sorted = sorted && entries.last().is_none_or(|prev| prev.key <= key);
            entries.push(OldEntry {
                key,
                index,
                id,
                row,
                claimed: 0,
            });
            Ok::<_, CoreFault>(())
        };
        match selected {
            Some((ids, _)) => ids.iter().copied().enumerate().try_for_each(&mut record)?,
            None => current.iter().enumerate().try_for_each(record)?,
        }
        // Charge the held keys and both matching and placing the wanted rows.
        self.table_work()
            .count(|c| c.keys_compared += (entries.len() + 2 * rows.len()) as u64);

        if rows.is_empty() {
            if entries.is_empty() {
                return Ok(());
            }
            let mut edits = Vec::new();
            edits.try_reserve_exact(entries.len())?;
            for entry in &entries {
                edits.push(KeyedEdit::Delete(entry.id));
            }
            let base = current.base();
            drop(entries);
            return self.apply_keyed(KeyedReceipt { base, edits });
        }

        if entries.is_empty() {
            let mut edits = Vec::new();
            edits.try_reserve_exact(rows.len())?;
            for (i, row) in rows.into_iter().enumerate() {
                text_key(&row, key_field).ok_or(CoreFault::TypeMismatch)?;
                let at = match selected {
                    Some((_, positions)) => positions[i],
                    None => u32::try_from(i).map_err(|_| CoreFault::IntegerOverflow)?,
                };
                edits.push(KeyedEdit::Insert { at, fields: row });
            }
            let base = current.base();
            return self.apply_keyed(KeyedReceipt { base, edits });
        }

        if !sorted {
            entries.sort_unstable_by(|a, b| a.key.cmp(b.key).then_with(|| a.index.cmp(&b.index)));
        }
        // Each old position has one bit until its row is placed. Most sites fit on the stack.
        let mut inline = [0u64; 4];
        let mut spill = Vec::new();
        let words = old_count.div_ceil(64);
        let remaining = if words <= inline.len() {
            &mut inline[..words]
        } else {
            spill.try_reserve_exact(words)?;
            spill.resize(words, 0);
            &mut spill[..]
        };

        // Match the nth requested occurrence to the nth held occurrence. No valid
        // index can reach u32::MAX because the collection length fits in a u32.
        let mut matched = Vec::new();
        matched.try_reserve_exact(rows.len())?;
        let mut kept = 0;
        for row in &rows {
            let key = text_key(row, key_field).ok_or(CoreFault::TypeMismatch)?;
            let start = entries.partition_point(|e| e.key < key);
            let mut found = u32::MAX;
            if let Some(first) = entries.get(start).filter(|e| e.key == key) {
                let next = start + first.claimed;
                if let Some(entry) = entries.get(next).filter(|e| e.key == key) {
                    let index = entry.index;
                    remaining[index / 64] |= 1 << (index % 64);
                    entries[start].claimed += 1;
                    kept += 1;
                    found = next as u32;
                }
            }
            matched.push(found);
        }
        let mut edits = Vec::new();
        edits.try_reserve_exact(old_count - kept + (rows.len() - kept))?;
        if kept < old_count {
            // Retire in display order without sorting or looking up the old rows again.
            let retire = |(i, id): (usize, SlotId)| {
                if remaining[i / 64] & (1 << (i % 64)) == 0 {
                    edits.push(KeyedEdit::Delete(id));
                }
            };
            match selected {
                Some((ids, _)) => ids.iter().copied().enumerate().for_each(retire),
                None => current.iter().enumerate().for_each(retire),
            }
        }
        let mut word = 0;
        for (i, (row, index)) in rows.into_iter().zip(matched).enumerate() {
            let at = match selected {
                Some((_, positions)) => positions[i],
                None => u32::try_from(i).map_err(|_| CoreFault::IntegerOverflow)?,
            };
            if let Some(entry) = entries.get(index as usize) {
                let id = entry.id;
                while remaining[word] == 0 {
                    word += 1;
                }
                let first = word * 64 + remaining[word].trailing_zeros() as usize;
                if first != entry.index {
                    edits.try_reserve(1)?;
                    edits.push(KeyedEdit::Move {
                        id,
                        dest_after_removal: at,
                    });
                }
                remaining[entry.index / 64] &= !(1 << (entry.index % 64));
                if !entry.row.equals_fields(&row) {
                    edits.try_reserve(1)?;
                    edits.push(KeyedEdit::Update { id, fields: row });
                }
            } else {
                edits.try_reserve(1)?;
                edits.push(KeyedEdit::Insert { at, fields: row });
            }
        }
        if edits.is_empty() {
            return Ok(());
        }
        let base = current.base();
        drop(entries);
        self.apply_keyed(KeyedReceipt { base, edits })
    }
}
