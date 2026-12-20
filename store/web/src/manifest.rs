use super::format::{checksum, damage, file_error, header_bytes, kind, u32_at, u64_at};
use super::run;
#[cfg(test)]
use crate::checks::Defect;
use exact_store_api::{Epoch, Refusal};
use exact_store_files::{FileLayer, FileNumber, Refusal as FileRefusal};

/// The most runs this build's policy lists, and the most its reader reads.
pub(crate) const MAX_RUNS: usize = 6;
/// The most runs a slot of format 1 states (LLP 1172.026.004.000 §6): a manifest with a
/// run names a log, and eight runs leave room for none. A count above `MAX_RUNS` is
/// reserved for a later build. A list is held in tables of this length, so that a check
/// can seed a list of seven, which this build refuses to open.
pub(crate) const FORMAT_RUNS: usize = 7;
/// A slot: 40 bytes to the list of runs, 16 for each run, the count of logs, 4 for each
/// log, the first commit and the checksum. Four runs and sixteen logs fill it, and so
/// do six runs and eight logs.
pub(crate) const MAX_BYTES: usize = 40 + 4 * 16 + 4 + 16 * 4 + 12;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Manifest {
    pub(crate) generation: u64,
    pub(crate) epoch: Epoch,
    pub(crate) next: FileNumber,
    pub(crate) log: Option<FileNumber>,
    pub(crate) frozen: Option<FileNumber>,
    /// The runs, newest first, with no gap before the last.
    pub(crate) runs: [Option<run::File>; FORMAT_RUNS],
    pub(crate) first: u64,
}

impl Manifest {
    pub(crate) fn destroyed(self) -> bool {
        self.first == 0
    }

    pub(crate) fn runs(self) -> impl Iterator<Item = run::File> {
        self.runs.into_iter().flatten()
    }

    pub(crate) fn names(self, file: FileNumber) -> bool {
        self.log == Some(file)
            || self.frozen == Some(file)
            || self.runs().any(|run| run.number == file)
    }
}

/// Where a slot's checksum is and how many runs and logs it counts, once the counts fit
/// the slot, the checksum holds and zeros follow it. Counts fit when the runs are at most
/// `most`, the logs at most 16 and the checksum they place ends inside the slot.
fn payload_end(bytes: &[u8], most: usize) -> Option<(usize, usize, usize)> {
    let runs = u32_at(bytes, 36)? as usize;
    let logs_at = 40 + runs.min(most) * 16;
    let logs = u32_at(bytes, logs_at)? as usize;
    let end = logs_at + 12 + logs.min(16) * 4;
    if runs > most || logs > 16 {
        return None;
    }
    let (payload, trailer) = bytes.split_at_checked(end)?;
    let (sum, padding) = trailer.split_first_chunk()?;
    (checksum(&[payload]) == u32::from_le_bytes(*sum) && padding.iter().all(|&byte| byte == 0))
        .then_some((end, runs, logs))
}

fn decode(bytes: &[u8], end: usize, count: usize, logs: usize) -> Option<Manifest> {
    let mut runs = [None; FORMAT_RUNS];
    for (at, run) in runs.iter_mut().take(count).enumerate() {
        let at = 40 + at * 16;
        *run = Some(run::File {
            number: u32_at(bytes, at)?,
            length: u64_at(bytes, at + 4)?,
            checksum: u32_at(bytes, at + 12)?,
        });
    }
    let logs_at = 44 + count * 16;
    let state = Manifest {
        generation: u64_at(bytes, 16)?,
        epoch: u64_at(bytes, 24)?,
        next: u32_at(bytes, 32)?,
        log: match logs {
            0 => None,
            _ => Some(u32_at(bytes, logs_at + (logs - 1) * 4)?),
        },
        frozen: if logs == 2 {
            Some(u32_at(bytes, logs_at)?)
        } else {
            None
        },
        runs,
        first: u64_at(bytes, end - 8)?,
    };
    let named = |file: FileNumber| (2..state.next).contains(&file);
    let twice = |at: usize, run: run::File| {
        Some(run.number) == state.log
            || Some(run.number) == state.frozen
            || state
                .runs()
                .take(at)
                .any(|other| other.number == run.number)
    };
    if state.generation == 0
        || state.next < 3
        || state.log.is_some_and(|file| !named(file))
        || state
            .frozen
            .is_some_and(|file| file < 2 || Some(file) >= state.log)
        || state
            .runs()
            .enumerate()
            .any(|(at, run)| !named(run.number) || twice(at, run) || run.length < run::EMPTY)
        || (count == 0 && state.first > 1)
        || (state.log.is_none() && count != 0)
        || (state.destroyed() && (state.epoch != 0 || state.log.is_some()))
    {
        return None;
    }
    Some(state)
}

#[allow(clippy::large_enum_variant, reason = "Avoid slot allocation.")]
enum Slot {
    Valid(Manifest),
    Torn,
    Foreign,
}

fn read(files: &mut impl FileLayer, slot: FileNumber, most: usize) -> Result<Slot, Refusal> {
    let extent = match files.len(slot) {
        Err(FileRefusal::NotFound) => return Ok(Slot::Torn),
        length => length.map_err(file_error)?,
    };
    let mut bytes = [0; MAX_BYTES];
    let bytes = &mut bytes[..extent.min(MAX_BYTES as u64) as usize];
    if bytes.is_empty() {
        return Ok(Slot::Torn);
    }
    crate::write_span!(Read, bytes.len(), files.read(slot, 0, bytes)).map_err(file_error)?;
    if extent <= MAX_BYTES as u64 && bytes.iter().all(|&byte| byte == 0) {
        return Ok(Slot::Torn);
    }
    match kind(bytes) {
        Ok(1) => {}
        Err(Refusal::NotAByteStore) => return Ok(Slot::Foreign),
        Ok(_) | Err(Refusal::CannotRecover(_)) => return Ok(Slot::Torn),
        Err(error) => return Err(error),
    }
    let Some((end, runs, logs)) = payload_end(bytes, most).filter(|_| extent == MAX_BYTES as u64)
    else {
        return Ok(Slot::Torn);
    };
    // Counts this build does not read are reserved, and what else the slot states is
    // not read: the open is refused, whatever the other slot holds.
    if runs > MAX_RUNS || logs > 2 {
        return Err(Refusal::UnsupportedFormat { version: 1 });
    }
    Ok(decode(bytes, end, runs, logs).map_or(Slot::Torn, Slot::Valid))
}

pub(crate) fn latest(
    files: &mut impl FileLayer,
    #[cfg(test)] defect: Defect,
) -> Result<Option<(FileNumber, Manifest)>, Refusal> {
    let most = FORMAT_RUNS;
    // The seed: a slot that states more runs than this build reads is torn.
    #[cfg(test)]
    let most = [most, MAX_RUNS][usize::from(defect == Defect::ReservedRunsTorn)];
    let mut read = |slot| match read(files, slot, most) {
        // The seed: a header of a later build of format 1 is a damaged header.
        #[cfg(test)]
        Err(Refusal::UnsupportedFormat { version: 1 }) if defect == Defect::LaterHeaderTorn => {
            Ok(Slot::Torn)
        }
        slot => slot,
    };
    let (a, b) = (read(0)?, read(1)?);
    use Slot::*;
    match (a, b) {
        (Valid(a), Valid(b)) if a.generation > b.generation => Ok(Some((0, a))),
        (Valid(a), Valid(b)) if a.generation < b.generation => Ok(Some((1, b))),
        (Valid(_), Valid(_)) => Err(damage("manifest generations are tied")),
        (Valid(manifest), _) => Ok(Some((0, manifest))),
        (_, Valid(manifest)) => Ok(Some((1, manifest))),
        (Foreign, _) | (_, Foreign) => Err(Refusal::NotAByteStore),
        (Torn, Torn) => Ok(None),
    }
}

pub(crate) fn write(
    files: &mut impl FileLayer,
    slot: FileNumber,
    manifest: Manifest,
) -> Result<(), Refusal> {
    let mut bytes = [0; MAX_BYTES];
    bytes[..16].copy_from_slice(&header_bytes(1));
    bytes[16..24].copy_from_slice(&manifest.generation.to_le_bytes());
    bytes[24..32].copy_from_slice(&manifest.epoch.to_le_bytes());
    bytes[32..36].copy_from_slice(&manifest.next.to_le_bytes());
    let mut at = 40;
    let mut runs = 0u32;
    for run in manifest.runs() {
        bytes[at..at + 4].copy_from_slice(&run.number.to_le_bytes());
        bytes[at + 4..at + 12].copy_from_slice(&run.length.to_le_bytes());
        bytes[at + 12..at + 16].copy_from_slice(&run.checksum.to_le_bytes());
        at += 16;
        runs += 1;
    }
    bytes[36..40].copy_from_slice(&runs.to_le_bytes());
    let count = u32::from(manifest.log.is_some()) + u32::from(manifest.frozen.is_some());
    bytes[at..at + 4].copy_from_slice(&count.to_le_bytes());
    at += 4;
    for log in [manifest.frozen, manifest.log].into_iter().flatten() {
        bytes[at..at + 4].copy_from_slice(&log.to_le_bytes());
        at += 4;
    }
    bytes[at..at + 8].copy_from_slice(&manifest.first.to_le_bytes());
    at += 8;
    let sum = checksum(&[&bytes[..at]]);
    bytes[at..at + 4].copy_from_slice(&sum.to_le_bytes());
    crate::write_span!(Write, bytes.len(), files.write(slot, 0, &bytes)).map_err(file_error)
}
