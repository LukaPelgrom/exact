//! Three explicit stream contracts over the session clock (LLP 1172.008 E4):
//! - `latest-value`: display-frame coalescing on graphical hosts and one-shot `window_ms`
//!   session-clock pending deadlines in headless sessions (zero idle ticks).
//! - `lossless`: bounded ordered batches with `OverflowError`, E11 door-refusal retention
//!   and retry, and E12 commit-refusal original cause preservation.
//! - `loss-tolerant`: bounded ordered batches with `(producer_seq, delivery_seq)` and
//!   in-order `Gap` records retained across E11 suspension.

use crate::DoorError;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum HostClockMode {
    GraphicalFrame,
    HeadlessSessionClock,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum StreamRefusal {
    /// LLP 1172.005 E11 door refusal before admission (e.g. session suspended): consumes nothing.
    DoorSuspended,
    /// LLP 1172.005 E12 commit refusal after admission: spends delivery and terminates with original cause.
    CommitRefused(String),
}

/// Coalescing `latest-value` stream (LLP 1172.008 E4).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LatestValueStream<T> {
    mode: HostClockMode,
    window_ms: u64,
    pending: Option<T>,
    next_deadline_ms: Option<u64>,
    ended: bool,
}

impl<T: Clone> LatestValueStream<T> {
    pub fn new(mode: HostClockMode, window_ms: u32) -> Self {
        Self {
            mode,
            window_ms: window_ms.max(1) as u64,
            pending: None,
            next_deadline_ms: None,
            ended: false,
        }
    }

    /// Records a newly produced value. In headless mode, arms a one-shot deadline ONLY
    /// when none is armed yet, ensuring zero recurring idle ticks.
    pub fn push(&mut self, now_ms: u64, value: T) {
        if self.ended {
            return;
        }
        self.pending = Some(value);
        if self.mode == HostClockMode::HeadlessSessionClock && self.next_deadline_ms.is_none() {
            self.next_deadline_ms = Some(now_ms.saturating_add(self.window_ms));
        }
    }

    /// Returns the currently armed one-shot session-clock deadline, or `None` when idle.
    pub fn armed_deadline_ms(&self) -> Option<u64> {
        self.next_deadline_ms
    }

    /// Graphical host display-frame drain (at most one engine turn per frame).
    pub fn on_display_frame(&mut self) -> Option<T> {
        if self.ended {
            return None;
        }
        self.next_deadline_ms = None;
        self.pending.take()
    }

    /// Headless session-clock tick: delivers only when `now_ms >= armed_deadline_ms` and disarms.
    pub fn on_clock(&mut self, now_ms: u64) -> Option<T> {
        if self.ended {
            return None;
        }
        let due = self.next_deadline_ms.is_some_and(|d| now_ms >= d);
        if !due {
            return None;
        }
        self.next_deadline_ms = None;
        self.pending.take()
    }

    pub fn end(&mut self) {
        self.ended = true;
        self.pending = None;
        self.next_deadline_ms = None;
    }

    pub fn is_ended(&self) -> bool {
        self.ended
    }
}

/// Bounded `lossless` stream separating buffer overflow, E11 door suspension, and E12 commit refusal (E4).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LosslessStream<T> {
    capacity: usize,
    queue: VecDeque<T>,
    terminated: Option<Result<(), DoorError>>,
}

impl<T: Clone> LosslessStream<T> {
    pub fn new(capacity: u32) -> Self {
        Self {
            capacity: capacity.max(1) as usize,
            queue: VecDeque::new(),
            terminated: None,
        }
    }

    pub fn push(&mut self, item: T) -> Result<(), DoorError> {
        if let Some(Err(e)) = &self.terminated {
            return Err(e.clone());
        }
        if self.terminated.is_some() {
            return Ok(());
        }
        if self.queue.len() >= self.capacity {
            let err = DoorError::OverflowError {
                capacity: self.capacity,
            };
            self.terminated = Some(Err(err.clone()));
            return Err(err);
        }
        self.queue.push_back(item);
        Ok(())
    }

    /// Drains up to `max_batch` items to a delivery sink honoring E11 and E12 refusal laws.
    pub fn drain_batch<F>(&mut self, max_batch: usize, mut deliver: F) -> Result<usize, DoorError>
    where
        F: FnMut(&[T]) -> Result<(), StreamRefusal>,
    {
        if let Some(Err(e)) = &self.terminated {
            return Err(e.clone());
        }
        if self.queue.is_empty() {
            return Ok(0);
        }
        let n = self.queue.len().min(max_batch.max(1));
        // Rotating a full ring on every small drain would move the entire backlog.
        let (front, _) = self.queue.as_slices();
        let batch = if front.len() >= n {
            &front[..n]
        } else {
            &self.queue.make_contiguous()[..n]
        };
        match deliver(batch) {
            Ok(()) => {
                self.queue.drain(..n);
                Ok(n)
            }
            Err(StreamRefusal::DoorSuspended) => {
                // LLP 1172.005 E11: door refusal before admission consumes nothing; retain in order.
                Ok(0)
            }
            Err(StreamRefusal::CommitRefused(cause)) => {
                // LLP 1172.005 E12: commit refusal spends the delivery and terminates with original cause.
                self.queue.drain(..n);
                let err = DoorError::CommitRefused { cause };
                self.terminated = Some(Err(err.clone()));
                Err(err)
            }
        }
    }

    pub fn end_clean(&mut self) {
        if self.terminated.is_none() {
            self.terminated = Some(Ok(()));
        }
    }

    pub fn pending_len(&self) -> usize {
        self.queue.len()
    }

    pub fn terminal_error(&self) -> Option<&DoorError> {
        self.terminated.as_ref().and_then(|r| r.as_ref().err())
    }
}

/// Item emitted by a `loss-tolerant` stream carrying monotonic `producer_seq` and `delivery_seq` (E4).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum LossTolerantRecord<T> {
    Item {
        producer_seq: u64,
        delivery_seq: u64,
        value: T,
    },
    Gap {
        dropped_count: u64,
        first_lost_seq: u64,
        last_lost_seq: u64,
        delivery_seq: u64,
    },
}

/// Bounded `loss-tolerant` stream retaining coalesced in-order `Gap` records across E11 suspension (E4).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LossTolerantStream<T> {
    capacity: usize,
    next_producer_seq: u64,
    next_delivery_seq: u64,
    buffer: VecDeque<(u64, T)>,
    pending_gap: Option<(u64, u64)>, // (first_lost_seq, last_lost_seq)
    ended: bool,
}

impl<T: Clone> LossTolerantStream<T> {
    pub fn new(capacity: u32) -> Self {
        Self {
            capacity: capacity.max(1) as usize,
            next_producer_seq: 1,
            next_delivery_seq: 1,
            buffer: VecDeque::new(),
            pending_gap: None,
            ended: false,
        }
    }

    /// Pushes a hardware sample; when full, sheds oldest buffered sample and coalesces the Gap.
    pub fn push(&mut self, value: T) -> u64 {
        let seq = self.next_producer_seq;
        self.next_producer_seq += 1;
        if self.ended {
            return seq;
        }
        if self.buffer.len() >= self.capacity {
            if let Some((lost_seq, _)) = self.buffer.pop_front() {
                self.pending_gap = Some(match self.pending_gap {
                    Some((first, _)) => (first, lost_seq),
                    None => (lost_seq, lost_seq),
                });
            }
        }
        self.buffer.push_back((seq, value));
        seq
    }

    /// Drains an ordered batch including any in-order `Gap` prefix.
    /// If the door refuses delivery (`DoorSuspended`), retains the coalesced `Gap` and items unconsumed!
    pub fn drain_batch<F>(&mut self, max_batch: usize, mut deliver: F) -> Result<usize, DoorError>
    where
        F: FnMut(&[LossTolerantRecord<T>]) -> Result<(), StreamRefusal>,
    {
        if self.pending_gap.is_none() && self.buffer.is_empty() {
            return Ok(0);
        }
        let mut seq_cursor = self.next_delivery_seq;
        let had_gap = self.pending_gap;
        let gap_len = usize::from(had_gap.is_some());
        let item_slots = max_batch.max(1).saturating_sub(gap_len);
        let take_items = self.buffer.len().min(item_slots);
        let mut out = Vec::with_capacity(gap_len + take_items);
        if let Some((first, last)) = had_gap {
            out.push(LossTolerantRecord::Gap {
                dropped_count: last - first + 1,
                first_lost_seq: first,
                last_lost_seq: last,
                delivery_seq: seq_cursor,
            });
            seq_cursor += 1;
        }
        for (pseq, val) in self.buffer.iter().take(take_items) {
            out.push(LossTolerantRecord::Item {
                producer_seq: *pseq,
                delivery_seq: seq_cursor,
                value: val.clone(),
            });
            seq_cursor += 1;
        }
        match deliver(&out) {
            Ok(()) => {
                if had_gap.is_some() {
                    self.pending_gap = None;
                }
                for _ in 0..take_items {
                    self.buffer.pop_front();
                }
                self.next_delivery_seq = seq_cursor;
                Ok(out.len())
            }
            Err(StreamRefusal::DoorSuspended) => {
                // Retain coalesced Gap and items intact for ordered delivery on resume (E4).
                Ok(0)
            }
            Err(StreamRefusal::CommitRefused(cause)) => {
                if had_gap.is_some() {
                    self.pending_gap = None;
                }
                for _ in 0..take_items {
                    self.buffer.pop_front();
                }
                self.next_delivery_seq = seq_cursor;
                self.ended = true;
                Err(DoorError::CommitRefused { cause })
            }
        }
    }

    pub fn end(&mut self) {
        self.ended = true;
    }

    pub fn has_pending_gap(&self) -> bool {
        self.pending_gap.is_some()
    }
}
