#[derive(Clone, Debug)]
struct SumTree {
    sums: Entries<f64>,
    // Epochs relative to epoch_base. Zero means stale and u32::MAX marks unused leaves.
    measured: Entries<u32>,
    epoch_base: u64,
    base: usize,
    head: usize,
    len: usize,
    zeros: usize,
}

impl SumTree {
    #[inline]
    fn pack_epoch(&self, epoch: u64) -> u32 {
        epoch
            .saturating_sub(self.epoch_base)
            .min(u64::from(u32::MAX - 1)) as u32
    }

    fn min_epoch(&self, range: Range<usize>) -> u64 {
        let (mut left, mut right) = (
            range.start + self.head + self.base,
            range.end + self.head + self.base,
        );
        let mut epoch = u32::MAX;
        while left < right {
            if left & 1 != 0 {
                epoch = epoch.min(self.measured[left]);
                left += 1;
            }
            if right & 1 != 0 {
                right -= 1;
                epoch = epoch.min(self.measured[right]);
            }
            left /= 2;
            right /= 2;
        }
        match epoch {
            0 => 0,
            u32::MAX => u64::MAX,
            delta => self.epoch_base + u64::from(delta),
        }
    }
    fn set_epoch(&mut self, index: usize, epoch: u64) {
        self.set_epoch_raw(self.head + index, self.pack_epoch(epoch));
    }
    fn set_epoch_raw(&mut self, raw: usize, mut epoch: u32) {
        let mut node = self.base + raw;
        while self.measured[node] != epoch {
            self.measured[node] = epoch;
            if node == 1 {
                break;
            }
            node /= 2;
            epoch = self.measured[node * 2].min(self.measured[node * 2 + 1]);
        }
    }
    fn rebase(&mut self, base: u64, journal: Option<&mut Journal>) {
        if let Some(journal) = journal {
            journal.undo.push(Undo::Tree(Box::new(self.clone())));
        }
        self.epoch_base = base;
        self.measured.fill(u32::MAX);
        self.measured[self.base + self.head..self.base + self.head + self.len].fill(0);
        for node in (1..self.base).rev() {
            self.measured[node] = self.measured[node * 2].min(self.measured[node * 2 + 1]);
        }
    }
    fn capacity(len: usize) -> Result<usize, IndexError> {
        len.max(1)
            .checked_next_power_of_two()
            .and_then(|base| base.checked_mul(2))
            .filter(|&capacity| capacity <= isize::MAX as usize / core::mem::size_of::<f64>())
            .ok_or(IndexError::CapacityOverflow)
    }

    fn empty(len: usize, epoch_base: u64) -> Result<Self, IndexError> {
        let capacity = Self::capacity(len)?;
        Ok(Self {
            sums: vec![0.0; capacity].into(),
            measured: vec![u32::MAX; capacity].into(),
            epoch_base,
            base: capacity / 2,
            head: 0,
            len: 0,
            zeros: 0,
        })
    }

    fn new(rows: &[Row], epoch_base: u64) -> Result<Self, IndexError> {
        let mut tree = Self::empty(rows.len(), epoch_base)?;
        tree.head = (tree.base - rows.len()) / 2;
        tree.len = rows.len();
        #[cfg(test)]
        work::count(rows.len());
        for (i, Row { size: row, .. }) in rows.iter().enumerate() {
            let slot = tree.base + tree.head + i;
            tree.sums[slot] = row.height;
            tree.measured[slot] = tree.pack_epoch(row.measured_epoch);
            tree.zeros += usize::from(row.height == 0.0);
        }
        tree.rebuild();
        if !tree.total().is_finite() {
            return Err(IndexError::ExtentOverflow);
        }
        Ok(tree)
    }

    fn resize(&mut self, capacity: usize, journal: Option<&mut Journal>) -> Result<(), IndexError> {
        // Keep the old tree for exact rollback. Recentring can change sum rounding.
        let mut next = Self::empty(capacity, self.epoch_base)?;
        next.len = self.len;
        next.zeros = self.zeros;
        next.head = (next.base - self.len) / 2;
        let from = self.base + self.head;
        let to = next.base + next.head;
        next.sums[to..to + self.len].copy_from_slice(&self.sums[from..from + self.len]);
        next.measured[to..to + self.len].copy_from_slice(&self.measured[from..from + self.len]);
        next.rebuild();
        if !next.total().is_finite() {
            return Err(IndexError::ExtentOverflow);
        }
        let old = core::mem::replace(self, next);
        if let Some(journal) = journal {
            journal.undo.push(Undo::Tree(Box::new(old)));
        }
        Ok(())
    }

    fn push(
        &mut self,
        row: RowHeight,
        front: bool,
        journal: Option<&mut Journal>,
    ) -> Result<(), IndexError> {
        if (front && self.head == 0) || (!front && self.head + self.len == self.base) {
            self.resize(self.len + 2, journal)?;
        }
        let raw = if front {
            self.head - 1
        } else {
            self.head + self.len
        };
        self.set_raw(raw, row.height, false)?;
        self.set_epoch_raw(raw, self.pack_epoch(row.measured_epoch));
        self.zeros += usize::from(row.height == 0.0);
        if front {
            self.head = raw;
        }
        self.len += 1;
        Ok(())
    }

    fn pop(&mut self, front: bool) {
        self.len -= 1;
        let raw = if front {
            self.head += 1;
            self.head - 1
        } else {
            self.head + self.len
        };
        let was_zero = self.sums[self.base + raw] == 0.0;
        if !was_zero {
            self.set_raw(raw, 0.0, false).expect("zero fits");
        }
        self.set_epoch_raw(raw, u32::MAX);
        self.zeros -= usize::from(was_zero);
    }

    fn rebuild(&mut self) {
        for node in (1..self.base).rev() {
            self.sums[node] = self.sums[node * 2] + self.sums[node * 2 + 1];
            self.measured[node] = self.measured[node * 2].min(self.measured[node * 2 + 1]);
        }
    }

    fn total(&self) -> f64 {
        self.sums[1]
    }

    /// Prune whole zero-height subtrees, including gaps inside the endpoint band.
    /// Work depends on selected rows and tree depth, not on the gap's row count.
    fn positive_ranges(&self, band: &Range<usize>, extra: usize) -> Vec<Range<usize>> {
        let base = if band.is_empty() {
            0
        } else {
            1 + 2 * usize::from(self.zeros != 0)
        };
        let mut ranges = Vec::with_capacity(base + extra);
        if !band.is_empty() {
            if self.zeros == 0 {
                // Keep the usual all-positive window lookup O(log N).
                ranges.push(band.clone());
            } else {
                let raw = (band.start + self.head)..(band.end + self.head);
                self.collect_positive(1, 0..self.base, &raw, &mut ranges);
                for r in &mut ranges {
                    (r.start, r.end) = (r.start - self.head, r.end - self.head);
                }
            }
        }
        ranges
    }

    fn collect_positive(
        &self,
        node: usize,
        span: Range<usize>,
        band: &Range<usize>,
        ranges: &mut Vec<Range<usize>>,
    ) {
        if self.sums[node] == 0.0 || span.end <= band.start || span.start >= band.end {
            return;
        }
        if node >= self.base {
            if let Some(last) = ranges.last_mut() {
                if last.end == span.start {
                    last.end = span.end;
                    return;
                }
            }
            ranges.push(span);
            return;
        }
        let middle = span.start + (span.end - span.start) / 2;
        self.collect_positive(node * 2, span.start..middle, band, ranges);
        self.collect_positive(node * 2 + 1, middle..span.end, band, ranges);
    }

    fn set(&mut self, index: usize, height: f64) -> Result<(), IndexError> {
        self.set_raw(self.head + index, height, true)
    }

    fn set_raw(&mut self, raw: usize, height: f64, track_zeros: bool) -> Result<(), IndexError> {
        let mut node = self.base + raw;
        if !(self.sums[1] + height < f64::MAX * 0.5) {
            // Check the new root before publishing any writes; overflow is atomic.
            let mut probe = node;
            let mut sum = height;
            while probe > 1 {
                sum += self.sums[probe ^ 1];
                probe /= 2;
            }
            if !sum.is_finite() {
                return Err(IndexError::ExtentOverflow);
            }
        }
        if track_zeros {
            self.zeros =
                self.zeros - usize::from(self.sums[node] == 0.0) + usize::from(height == 0.0);
        }
        self.sums[node] = height;
        while node > 1 {
            node /= 2;
            self.sums[node] = self.sums[node * 2] + self.sums[node * 2 + 1];
        }
        Ok(())
    }

    fn prefix(&self, end: usize) -> f64 {
        if end == 0 {
            return 0.0;
        }
        if end == self.len {
            return self.total();
        }
        let (mut node, mut span, mut remaining, mut before, mut after) =
            (1, self.base, self.head + end, 0.0, self.total());
        while node < self.base {
            span /= 2;
            let middle = self.split(node, before, after);
            node *= 2;
            if remaining >= span {
                before = middle;
                node += 1;
                remaining -= span;
            } else {
                after = middle;
            }
        }
        before
    }

    // Different associations of floating-point sums can disagree by an ulp.
    // Share the same parent-bounded splits between prefix and lookup so prefix
    // positions never decrease, and never assign rounding residue to zero rows.
    fn split(&self, node: usize, before: f64, after: f64) -> f64 {
        let left = self.sums[node * 2];
        if left == 0.0 {
            before
        } else if self.sums[node * 2 + 1] == 0.0 {
            after
        } else {
            (before + left).min(after)
        }
    }

    /// inclusive=true finds the first bottom >= offset (end of a half-open band),
    /// false finds the first bottom > offset (start of that band).
    fn find(&self, offset: f64, inclusive: bool) -> Option<usize> {
        self.find_with_prefix(offset, inclusive).map(|(i, _)| i)
    }

    /// Like [`Self::find`], returning the matched row index alongside its exact prefix sum.
    fn find_with_prefix(&self, offset: f64, inclusive: bool) -> Option<(usize, f64)> {
        if self.len == 0 || self.total() == 0.0 {
            return None;
        }
        let contains = |b: f64| if inclusive { b >= offset } else { b > offset };
        if !contains(self.total()) {
            return None;
        }
        let (mut node, mut before, mut after) = (1, 0.0, self.total());
        while node < self.base {
            let bottom = self.split(node, before, after);
            node *= 2;
            if contains(bottom) {
                after = bottom;
            } else {
                before = bottom;
                node += 1;
            }
        }
        let index = (node - self.base).checked_sub(self.head)?;
        (index < self.len).then_some((index, before))
    }
}
