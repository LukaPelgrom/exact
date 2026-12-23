//! Whole-blob durable storage shared by the page and window hosts (LLP 1183.008.013 J1).
//!
//! Both hosts write a whole save and the player's settings in one blob.
//! A page appends a JSON record with the settings, the game's own record and,
//! where the away clock is on, the wall time (`game/web/store.mjs`). The save
//! itself records each player's held actions without naming the controls that
//! hold them (LLP 1183.000 F5).
//!
//! A keep replaces the world and preserves the settings. A settings change
//! preserves the saved world byte for byte. A forget removes the world and
//! keeps the settings. Each operation writes the blob atomically. Operations
//! run in request order, each write finishing before the next capture begins.
#![forbid(unsafe_code)]

use std::fmt;

pub mod refusal;

/// Names are 1 to 64 ASCII bytes: letters, digits, `-`, `_` and `.`; neither `.` nor
/// `..` is a name. Hosts validate before touching storage.
pub const MAX_NAME: usize = 64;

/// A store refusal. Each code has an actionable fix; quota reports the attempted size.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    Name,
    Unavailable,
    Quota {
        size: usize,
    },
    #[doc(hidden)]
    Fault,
}

impl Refusal {
    pub fn code(&self) -> &'static str {
        match self {
            Self::Name => refusal::TABLE[0].0,
            Self::Unavailable => refusal::TABLE[1].0,
            Self::Quota { .. } => refusal::TABLE[2].0,
            Self::Fault => refusal::TABLE[3].0,
        }
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Name => write!(f, "{}: {}", refusal::TABLE[0].0, refusal::TABLE[0].1),
            Self::Unavailable => write!(f, "{}: {}", refusal::TABLE[1].0, refusal::TABLE[1].1),
            Self::Quota { size } => write!(
                f,
                "{}: storage quota refused a {size}-byte blob; fix: free storage or write a smaller blob",
                refusal::TABLE[2].0
            ),
            Self::Fault => write!(f, "{}: {}", refusal::TABLE[3].0, refusal::TABLE[3].1),
        }
    }
}

impl std::error::Error for Refusal {}

/// Whole blobs by short name. A successful `put` means the replacement is durable.
pub trait Store {
    fn put(&mut self, name: &str, bytes: &[u8]) -> Result<(), Refusal>;
    fn get(&self, name: &str) -> Result<Option<Vec<u8>>, Refusal>;
    fn drop(&mut self, name: &str) -> Result<(), Refusal>;
    fn names(&self) -> Result<Vec<String>, Refusal>;
}

pub fn valid_name(name: &str) -> Result<(), Refusal> {
    let allowed = !name.is_empty()
        && name.len() <= MAX_NAME
        && !name.starts_with('.')
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'));
    allowed.then_some(()).ok_or(Refusal::Name)
}

/// A point at which a native write, drop, or page transaction can stop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    ParentDirectoryFlush,
    TemporaryWrite,
    FileFlush,
    Rename,
    DirectoryFlush,
    TransactionComplete,
    Drop,
}

/// Hostless storage whose durable image is retained across `reopen`.
#[derive(Clone, Debug, Default)]
pub struct FaultStore {
    durable: Vec<(String, Vec<u8>)>,
    stop: Option<Step>,
    stop_on_call: Option<usize>,
    calls: usize,
    #[cfg(debug_assertions)]
    seeded: Option<Seeded>,
}

/// Deliberately broken implementations retained for the acceptance check.
#[cfg(debug_assertions)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Seeded {
    WriteInPlace,
    DoneAtWrite,
    /// Replaces the durable blob and then returns `Err(Refusal::Fault)` to model
    /// an uncertain post-commit failure (LLP 1183.019 A2).
    CommitButError,
}

impl FaultStore {
    pub fn stopping(mut self, step: Step) -> Self {
        self.stop = Some(step);
        self.stop_on_call = None;
        self
    }

    /// Stops only on the 0-based `call_index`-th operation (`put` or `drop`)
    /// that reaches `step` (LLP 1183.019 A5).
    pub fn stopping_on_call(mut self, step: Step, call_index: usize) -> Self {
        self.stop = Some(step);
        self.stop_on_call = Some(call_index);
        self.calls = 0;
        self
    }

    pub fn reopen(&self) -> Self {
        Self {
            durable: self.durable.clone(),
            stop: None,
            stop_on_call: None,
            calls: 0,
            #[cfg(debug_assertions)]
            seeded: self.seeded,
        }
    }

    #[cfg(debug_assertions)]
    #[doc(hidden)]
    pub fn seeded(mut self, seeded: Seeded) -> Self {
        self.seeded = Some(seeded);
        self
    }

    fn matches_call(&self, call_index: usize) -> bool {
        self.stop_on_call.is_none_or(|target| target == call_index)
    }

    fn stopped_at(&self, step: Step, call_index: usize) -> Result<(), Refusal> {
        if self.stop == Some(step) && self.matches_call(call_index) {
            return Err(Refusal::Fault);
        }
        Ok(())
    }

    fn replace(&mut self, name: &str, bytes: &[u8]) {
        let at = self.durable.partition_point(|(old, _)| old.as_str() < name);
        if self.durable.get(at).is_some_and(|(old, _)| old == name) {
            self.durable[at].1 = bytes.to_vec();
        } else {
            self.durable.insert(at, (name.to_owned(), bytes.to_vec()));
        }
    }

    pub fn put_page(&mut self, name: &str, bytes: &[u8]) -> Result<(), Refusal> {
        valid_name(name)?;
        let call = self.calls;
        self.calls += 1;
        self.stopped_at(Step::TransactionComplete, call)?;
        self.replace(name, bytes);
        Ok(())
    }
}

impl Store for FaultStore {
    fn put(&mut self, name: &str, bytes: &[u8]) -> Result<(), Refusal> {
        valid_name(name)?;
        let call = self.calls;
        self.calls += 1;
        self.stopped_at(Step::TemporaryWrite, call)?;
        #[cfg(debug_assertions)]
        if self.seeded == Some(Seeded::DoneAtWrite) {
            return Ok(());
        }
        #[cfg(debug_assertions)]
        if self.seeded == Some(Seeded::WriteInPlace) {
            let at = self.durable.partition_point(|(old, _)| old.as_str() < name);
            if let Some((_, old)) = self.durable.get_mut(at).filter(|(old, _)| old == name) {
                let n = old.len().min(bytes.len()) / 2;
                old[..n].copy_from_slice(&bytes[..n]);
            }
        }
        self.stopped_at(Step::FileFlush, call)?;
        self.stopped_at(Step::Rename, call)?;
        #[cfg(debug_assertions)]
        if self.seeded == Some(Seeded::CommitButError) && self.matches_call(call) {
            self.replace(name, bytes);
            return Err(Refusal::Fault);
        }
        self.stopped_at(Step::DirectoryFlush, call)?;
        self.replace(name, bytes);
        Ok(())
    }

    fn get(&self, name: &str) -> Result<Option<Vec<u8>>, Refusal> {
        valid_name(name)?;
        Ok(self
            .durable
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, b)| b.clone()))
    }

    fn drop(&mut self, name: &str) -> Result<(), Refusal> {
        valid_name(name)?;
        let call = self.calls;
        self.calls += 1;
        self.stopped_at(Step::Drop, call)?;
        self.durable.retain(|(n, _)| n != name);
        Ok(())
    }

    fn names(&self) -> Result<Vec<String>, Refusal> {
        Ok(self.durable.iter().map(|(n, _)| n.clone()).collect())
    }
}
