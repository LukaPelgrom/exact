//! One continuous log (LLP 1172.026.004.002.003 §4). The engine's logs are segments of one
//! log file: a freeze closes an open group, its copy under a barrier, then writes a segment
//! frame and its copy as the next group's first frame, and makes no file, no root and no
//! directory sync. The first freeze after the live file passes 8 MiB replaces it: a new
//! file made with its header synced and named, the old file's barrier where the root would
//! name an end past its synced end, a slot root naming the frozen segment in the old file
//! and the live one at the new file's unit 1, its first head, then the new segment's frame.
//! Roots stay in the slots file (slice 5 of §12): before a slot root is synced a barrier
//! covers the live file to the live segment's frame, and the frozen segment's frame there,
//! but not the live frame itself. An open that finds it absent at the chain's end reads the
//! segment empty and frames it before its first record, or recovers where that place is
//! also the floor of a copied group (`resume_covered_group`).
use super::log::{Log, Seg, EXTENT, FLOOR_RESERVE, REPLACE, REST_PREFIX, STEP};
use super::volume::{opened, Contents, Descriptor, Entry, Volume};
use super::*;
use exact_store_web::native::Segment;

impl Volume {
    /// The newest segment, the live one, and its log number.
    pub(super) fn live_seg(&self) -> Option<&Seg> {
        self.segs.values().next_back()
    }
    pub(super) fn live_number(&self) -> u32 {
        self.segs.keys().next_back().copied().unwrap_or(0)
    }
    /// The log file holding the live segment.
    pub(super) fn live_file(&self) -> u32 {
        self.live_seg().map_or(self.root.files[1], |s| s.file)
    }
    /// The live segment's logical end, which a floor names.
    pub(super) fn live_logical(&self) -> u64 {
        self.live_seg().map_or(UNIT as u64, |s| s.logical)
    }
    /// The engine's logs, frozen then live, as its manifest names them.
    pub(super) fn engine_logs(&self) -> [u32; 2] {
        let mut logs = [0; 2];
        for (i, &n) in self.segs.keys().rev().take(2).enumerate() {
            logs[1 - i] = n;
        }
        logs
    }
    /// A barrier on log file `n` after its open group's copy.
    pub(super) fn cover_file(&mut self, n: u32) -> io::Result<()> {
        let (log, file, synced) = open_log(&mut self.files, &mut self.names, n)?;
        log.cover(file, &mut self.names)?;
        self.names.barrier(file)?;
        log.settled();
        *synced = true;
        Ok(())
    }
    /// `root` naming the segments of the engine's `logs`: each one's file, its identity,
    /// its frame, first commit and epoch, and a frozen segment's end where it lies in
    /// another file than the live one. Each file is named by a directory sync.
    pub(super) fn naming(&self, mut root: Slot, logs: [u32; 2]) -> io::Result<Slot> {
        root.logs = logs;
        for (i, n) in logs.into_iter().enumerate().filter(|(_, n)| *n != 0) {
            let s = self.segs.get(&n).ok_or(io::ErrorKind::NotFound)?;
            let e = self.files.get(&s.file).ok_or(io::ErrorKind::NotFound)?;
            if !e.named || !matches!(e.contents, Contents::Log(_)) {
                return Err(io::ErrorKind::InvalidData.into());
            }
            (root.files[i], root.ids[i], root.frames[i]) = (s.file, e.id, s.frame);
            (root.firsts[i], root.epochs[i]) = (s.first, s.epoch);
        }
        root.end = 0;
        if logs[0] != 0 && root.files[0] != root.files[1] {
            let Some(Contents::Log(l)) = self.files.get(&root.files[0]).map(|e| &e.contents) else {
                return Err(io::ErrorKind::InvalidData.into());
            };
            root.end = l
                .chain()
                .map_or_else(|| l.stream.covered_end(), |chain| chain.end);
        }
        Ok(root)
    }
    /// Before a slot root naming `root`'s segments is written: a barrier on the live file
    /// where a named frame lies past its synced end, so no slot root names an offset a cut
    /// can take back (LLP 1172.026.004.002.003 §4).
    pub(super) fn cover_named(&mut self, root: &Slot) -> io::Result<()> {
        if self.opening || self.creating {
            return Ok(());
        }
        // A frozen segment's frame and its copy, and the live segment's place: its frame
        // may follow, since an open that finds none there reads the segment as empty.
        let live = root.files[1];
        let frozen = (root.logs[0] != 0 && root.files[0] == live).then_some(root.frames[0]);
        let need = frozen
            .map_or(0, |f| f + 2 * UNIT as u64)
            .max(root.frames[1]);
        let l = self.log(live).ok_or(io::ErrorKind::NotFound)?;
        if l.chain().is_some() || l.synced >= need {
            return Ok(());
        }
        self.cover_file(live)
    }
    /// Reads the log files the root names, from the oldest segment frame it names in each:
    /// the frozen segment's file alone to its named end where it is apart. A fresh file
    /// whose unit 1 holds no frame holds the live segment the root describes, empty. The
    /// live file's chain may hold one segment the root does not name: a freeze since.
    pub(super) fn load_logs(&mut self) -> Result<(), Refusal> {
        let root = self.root;
        let apart = root.logs[0] != 0 && root.files[0] != root.files[1];
        let mut found: Vec<(u32, Segment)> = Vec::new();
        let mut unframed = None;
        for i in 0..2 {
            let n = root.files[i];
            if n == 0 || self.files.contains_key(&n) {
                continue;
            }
            let from = (0..2)
                .filter(|&j| root.files[j] == n && root.logs[j] != 0)
                .map(|j| root.frames[j])
                .min()
                .unwrap_or(UNIT as u64);
            let until = (apart && i == 0).then_some(root.end);
            let path = self.dir.join(root.log_name(i));
            let file = Descriptor::default();
            let log = opened(&file, &path).map_err(missing)?;
            names::tally(&path, names::Op::Length);
            let length = log.metadata().map_err(missing)?.len();
            if length > EXTENT
                || from > length
                || until.is_some_and(|end| end > length || end <= from)
            {
                return Err(damage("invalid native log extent"));
            }
            let read_end = until.unwrap_or(length);
            let mut bytes = vec![0; read_end as usize];
            let read = |names: &mut Names, out: &mut [u8], at| {
                names.read(&path).map_err(host_error)?;
                log.read_exact_at(out, at).map_err(missing)?;
                names::tally(&path, names::Op::Read(out.len()));
                Ok::<_, Refusal>(())
            };
            let first = bytes
                .get_mut(..UNIT)
                .ok_or_else(|| damage("short log header"))?;
            read(&mut self.names, first, 0)?;
            if read_end > from {
                read(&mut self.names, &mut bytes[from as usize..], from)?;
            }
            let mut hdr: [u8; 16] = bytes
                .get(..16)
                .ok_or_else(|| damage("short log header"))?
                .try_into()
                .unwrap();
            if change_header(&mut hdr, VERSION, 1)? != 2 {
                return Err(damage("root names a file of the wrong kind"));
            }
            let ids = Ids {
                store: self.selector.store,
                file: root.ids[i],
                session: self.session,
            };
            let (mut l, r) = Log::load(&bytes, ids, from, until)?;
            l.allocated = length;
            #[cfg(any(target_os = "linux", target_os = "android"))]
            if n == root.files[1] && r.zero {
                l.recover_fill_end(log);
            }
            let mut segments = r.segments;
            // A live segment whose frame no barrier covered, at the chain's end, is the
            // root's, empty (LLP 1172.026.004.002.003 §4).
            let live = root.frames[1];
            let absent = n == root.files[1] && segments.iter().all(|s| s.frame as u64 != live);
            if absent && r.end as u64 == live {
                segments.push(Segment::empty(
                    root.logs[1],
                    live as usize,
                    root.epochs[1],
                    root.firsts[1],
                )?);
                unframed = Some(root.logs[1]);
            }
            found.extend(segments.into_iter().map(|s| (n, s)));
            self.files.insert(
                n,
                Entry {
                    length: Some(length),
                    reserved: 0,
                    synced: true,
                    file,
                    path,
                    id: root.ids[i],
                    named: true,
                    contents: Contents::Log(l),
                },
            );
        }
        // The segments read are the root's, in order, then at most one more in the live file.
        let named: Vec<_> = (0..2)
            .filter(|&i| root.logs[i] != 0)
            .map(|i| {
                (
                    root.files[i],
                    root.frames[i],
                    root.logs[i],
                    root.firsts[i],
                    root.epochs[i],
                )
            })
            .collect();
        let read = |k: usize| {
            found
                .get(k)
                .map(|(f, s)| (*f, s.frame as u64, s.number, s.first(), s.epoch()))
        };
        let agree = named.iter().enumerate().all(|(k, &n)| read(k) == Some(n));
        let more = found.len() - named.len().min(found.len());
        if !agree || more > usize::from(named.len() == 1) {
            return Err(damage(
                "the segments a log holds are not the ones its root names",
            ));
        }
        for (file, s) in found {
            let number = s.number;
            let mut seg = Seg::read(file, s);
            seg.framed = unframed != Some(number);
            self.segs.insert(number, seg);
        }
        Ok(())
    }
    /// The engine's first unit `b` of its new log `n`: the live file's open group closed
    /// under a barrier, then a segment frame and its copy beginning the next group, or at the
    /// first freeze past 8 MiB, a replacement. Creation's first log is a fresh file whose
    /// frame its own sync covers.
    pub(super) fn begin_segment(&mut self, n: u32, b: &[u8]) -> io::Result<()> {
        if self.segs.len() > 1 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "a freeze while a frozen segment is unflushed",
            ));
        }
        let live = self.live_file();
        let full = match self.files.get(&live).map(|e| &e.contents) {
            Some(Contents::Log(l)) => self.replace_for_record || l.physical > self.replace_at(),
            _ => true,
        };
        if self.segs.is_empty() || full {
            return self.replace(n, b);
        }
        let mut seg = Seg::begun(live, 0, b);
        let data = seg.frame_data(n)?;
        // The open group is closed and covered first, as a strict commit's end covers it,
        // so the frame begins a group of its own after a barrier.
        if self.log(live).is_some_and(|l| l.stream.open()) {
            self.cover_file(live)?;
        }
        let (log, file, _) = open_log(&mut self.files, &mut self.names, live)?;
        seg.frame = log.segment(file, &mut self.names, data)?;
        self.segs.insert(n, seg);
        Ok(())
    }
    /// A nonempty file past 8 MiB needs a freeze before the worker becomes idle.
    pub(super) fn owes_ordinary_replacement(&self) -> bool {
        self.live_logical() > UNIT as u64
            && self
                .log(self.live_file())
                .is_some_and(|l| l.physical > self.replace_at())
    }

    pub(crate) fn replaces_empty(&self) -> bool {
        self.replace_for_record && self.segs.len() == 1 && self.live_logical() == UNIT as u64
    }

    pub(crate) fn owes_idle_replacement(&self) -> bool {
        self.segs.len() == 1 && self.root.frames[1] > REST_PREFIX && !self.seeded("IdleKeepsLog")
    }

    /// Where a live file owes its replacement: 8 MiB, or for a seed 16 MiB.
    fn replace_at(&self) -> u64 {
        if self.seeded("ReplaceAtSixteen") {
            2 * REPLACE
        } else {
            REPLACE
        }
    }
    /// A replacement (LLP 1172.026.004.002.003 §4), in order: the new file made, allocated
    /// one step, its header written and synced and its name made durable; a barrier on the
    /// old file where the frozen end lies past its synced end; the slot root naming the
    /// frozen segment by its frame and end and the live one at the new file's unit 1,
    /// synced, then its first head, synced; then the new segment's frame and its copy,
    /// which the next barrier covers.
    fn replace(&mut self, n: u32, b: &[u8]) -> io::Result<()> {
        let old = self.live_file();
        let opening = self.segs.is_empty();
        let mut seg = Seg::begun(n, UNIT as u64, b);
        let data = seg.frame_data(n)?;
        self.stage_log(n, |log| Ok(log.first()))?;
        if self.creating {
            // Creation's own steps sync the file and name it before any root does (§5); its
            // root describes the segment, whose frame its first record's write puts first.
            seg.framed = false;
            self.segs.insert(n, seg);
            return Ok(());
        }
        if !opening {
            let seeded = self.seeded("FrozenEndUncovered");
            let l = self.log(old).ok_or(io::ErrorKind::NotFound)?;
            if (l.stream.open() || l.synced < l.physical) && !seeded {
                self.cover_file(old)?;
            }
        }
        self.segs.insert(n, seg);
        let mut logs = self.engine_logs();
        let empty = self.segs.get(&logs[0]).filter(|s| s.logical == UNIT as u64);
        let retired = empty.map(|_| std::mem::take(&mut logs[0]));
        let root = self.next_root(n.saturating_add(1), logs, self.root.commit)?;
        self.write_root(root, None)?;
        if let Some(retired) = retired {
            self.drop_segment(retired)?;
        }
        let (log, file, _) = open_log(&mut self.files, &mut self.names, n)?;
        let frame = log.segment(file, &mut self.names, data)?;
        debug_assert_eq!(frame, UNIT as u64);
        Ok(())
    }

    /// Stages a fresh file with enough allocation for its content and the next floor.
    /// Creation syncs the staged incarnation itself.
    fn stage_log(
        &mut self,
        number: u32,
        contents: impl FnOnce(&mut Log) -> io::Result<Vec<u8>>,
    ) -> io::Result<()> {
        self.make(number, &format!("l{number}"))?;
        let entry = &self.files[&number];
        let mut log = Log::new(Ids {
            store: self.selector.store,
            file: entry.id,
            session: self.session,
        });
        let bytes = contents(&mut log)?;
        log.allocated = (bytes.len() as u64 + FLOOR_RESERVE).next_multiple_of(STEP);
        if log.allocated > EXTENT {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "replacement log exceeds 12 MiB",
            ));
        }
        let contents = bytes.len() as u64;
        let zeros = self.staged_fill(&log, contents);
        let entry = &self.files[&number];
        let file = opened(&entry.file, &entry.path)?;
        self.names.resize(file, log.allocated)?;
        self.names.put(file, 0, &bytes)?;
        if !self.creating {
            let mut filled = false;
            if zeros != 0 {
                let fill = self
                    .names
                    .optionally(|names| names.try_fill(file, contents, zeros));
                filled = fill.is_ok();
                log.fill_refused = fill.is_err_and(|e| e.kind() == io::ErrorKind::StorageFull);
            }
            self.names.barrier(file)?;
            self.sync_directory(self.dir.clone())?;
            log.settled();
            if filled {
                log.fill_end = contents + zeros;
                #[cfg(any(test, feature = "observe"))]
                {
                    self.fill.bytes += zeros;
                }
            }
        }
        let entry = self.files.get_mut(&number).ok_or(io::ErrorKind::NotFound)?;
        (entry.named, entry.synced) = (!self.creating, !self.creating);
        entry.length = Some(log.allocated);
        entry.contents = Contents::Log(log);
        Ok(())
    }

    /// Moves the one remaining segment, with its logical number and offsets unchanged.
    /// The fresh file holds everything the new slot root needs before the old file retires.
    pub(crate) fn compact_log(&mut self, file: u32, _idle: bool) -> io::Result<()> {
        #[cfg(any(test, feature = "observe"))]
        let before = (self.names.io.write_bytes, self.names.io.fill_log_bytes);
        let number = self.live_number();
        let live = self.live_seg().ok_or(io::ErrorKind::NotFound)?;
        let old = live.file;
        let mut seg = if live.logical == UNIT as u64 {
            let mut seg = Seg::begun(file, UNIT as u64, live.view());
            seg.repair = Some((Vec::new(), Vec::new()));
            seg
        } else {
            self.read_live_segment()?
        };
        seg.file = file;
        self.stage_log(file, |log| {
            log.rewrite(log.ids.file, &mut [(number, &mut seg)], false)
        })?;
        seg.repair = None;
        self.segs.insert(number, seg);
        let root = self.next_root(self.next, self.engine_logs(), self.root.commit)?;
        self.write_root(root, None)?;
        let path = self.files[&old].path.clone();
        self.retire(old, &path)?;
        self.files.remove(&old);
        #[cfg(any(test, feature = "observe"))]
        if _idle {
            // The copy, apart from the staged log's fill, which the fill's bytes count.
            let written = self.names.io.write_bytes - before.0;
            let filled = self.names.io.fill_log_bytes - before.1;
            self.names.io.idle_log_bytes += written - filled;
        }
        Ok(())
    }

    /// Reads the live span for an idle replacement, with the open group's copy
    /// assembled in memory so it can be carried without writing the old file.
    fn read_live_segment(&mut self) -> io::Result<Seg> {
        let seg = self.live_seg().ok_or(io::ErrorKind::NotFound)?;
        let (number, logical, from, old) = (
            self.live_number(),
            seg.logical,
            seg.frame as usize,
            seg.file,
        );
        let entry = &self.files[&old];
        let Contents::Log(log) = &entry.contents else {
            return Err(io::ErrorKind::InvalidData.into());
        };
        let file = opened(&entry.file, &entry.path)?;
        let mut bytes = vec![0; log.stream.covered_end() as usize];
        bytes[..UNIT].copy_from_slice(&log.first());
        self.names.read(&entry.path)?;
        let live = &mut bytes[from..log.physical as usize];
        file.read_exact_at(live, from as u64)?;
        names::tally(&entry.path, names::Op::Read(live.len()));
        if let Some((at, copy)) = log.stream.clone().barrier() {
            let at = at as usize;
            bytes[at..at + copy.len()].copy_from_slice(&copy);
        }
        let mut read =
            exact_store_web::native::replay(&bytes, &log.ids, from, None).map_err(data_error)?;
        let keep = read
            .segments
            .pop()
            .filter(|s| s.number == number && s.logical.len() as u64 == logical)
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    "replacement lost the live segment",
                )
            })?;
        Ok(Seg::read(old, keep))
    }
    /// The engine flushes log `n`: a strict commit's barrier on the live file, which covers
    /// every segment frame and relaxed record before it. A freeze's flush of the log it
    /// freezes makes none, and a frozen segment needs none.
    pub(super) fn flush_segment(&mut self, n: u32) -> io::Result<()> {
        let s = self.segs.get(&n).ok_or(io::ErrorKind::NotFound)?;
        let file = s.file;
        let l = self.log(file).ok_or(io::ErrorKind::NotFound)?;
        // The engine's open certifies its live log; the open decides what that writes.
        if l.chain().is_some() {
            return if self.opening {
                Ok(())
            } else {
                Err(io::ErrorKind::InvalidData.into())
            };
        }
        let freezing = self.slicing && !self.seeded("FreezeSyncs");
        if freezing || n != self.live_number() {
            return Ok(());
        }
        self.cover_file(file)
    }
    /// The engine's record `b` at `at` in log `n`, which is the live segment.
    pub(super) fn append_segment(&mut self, n: u32, at: u64, b: &[u8]) -> io::Result<()> {
        if n != self.live_number() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "a write to a frozen segment",
            ));
        }
        let seg = self.segs.get_mut(&n).ok_or(io::ErrorKind::NotFound)?;
        let data = (!seg.framed).then(|| seg.frame_data(n)).transpose()?;
        let (log, file, synced) = open_log(&mut self.files, &mut self.names, seg.file)?;
        *synced = false;
        if let Some(data) = data {
            if log.segment(file, &mut self.names, data)? != seg.frame {
                let why = "a segment's frame is not where its root names it";
                return Err(io::Error::new(io::ErrorKind::InvalidData, why));
            }
            seg.framed = true;
        }
        log.append(seg, file, &mut self.names, at, b)
    }
    /// The engine retires log `n` once a root no longer names it: its segment's bytes are
    /// dead, and its file is retired once no segment it holds is the engine's.
    pub(super) fn drop_segment(&mut self, n: u32) -> io::Result<()> {
        let Some(s) = self.segs.remove(&n) else {
            return Ok(());
        };
        let held = self.segs.values().any(|o| o.file == s.file);
        if held {
            return Ok(());
        }
        if let Some(e) = self.files.get(&s.file) {
            self.retire(s.file, &e.path.clone())?;
            self.forget(s.file);
            self.files.remove(&s.file);
        }
        Ok(())
    }
}

/// Arm the write if a published root can already name the file.
fn open_log<'a>(
    files: &'a mut BTreeMap<u32, Entry>,
    names: &mut Names,
    n: u32,
) -> io::Result<(&'a mut Log, &'a File, &'a mut bool)> {
    let e = files.get_mut(&n).ok_or(io::ErrorKind::NotFound)?;
    let file = opened(&e.file, &e.path)?;
    let Contents::Log(l) = &mut e.contents else {
        return Err(io::ErrorKind::InvalidData.into());
    };
    if e.named {
        names.arm();
    }
    Ok((l, file, &mut e.synced))
}
