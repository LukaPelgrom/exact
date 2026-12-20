//! Bounded length-prefixed `[u32_le len][frame]` binary stream encoder and incremental demuxer
//! (`LLP 1219.001` D1, `LLP 1222.001` D3).
//!
//! Enforces pre-allocation length bounds, per-stream cumulative `DecodeBudget` charging
//! `4 + len` bytes, max finite frame count (`256`), per-frame profile magic verification,
//! strict `Frame::Done` + zero-trailer rejection (refusing bytes after `Done`), and
//! zero-allocation 4-byte keepalive counting in persistent push mode.

use crate::codec::{decode_x3rs, decode_x3wd, Frame, Profile, WireError};
use alloc::borrow::Cow;
use alloc::vec::Vec;
use exact_engine_wire::{CumulativeBudget, DecodeBudget};

pub const MAX_STREAM_FRAMES: usize = 256;
pub const MAX_FIRST_PARTY_STREAM_BYTES: usize = 2_097_152;
pub const MAX_SANDBOXED_STREAM_BYTES: usize = 262_144;
pub const MAX_FIRST_PARTY_FRAME_BYTES: usize = 1_048_576;
pub const MAX_SANDBOXED_FRAME_BYTES: usize = 131_072;

/// Wrap one encoded frame in a `[u32_le len][frame]` length-prefixed record.
pub fn encode_stream_frame(frame_bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(4 + frame_bytes.len());
    out.extend_from_slice(&(frame_bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(frame_bytes);
    out
}

/// Concatenate multiple encoded frames into a single length-prefixed binary stream.
pub fn encode_stream<'a>(frames: impl IntoIterator<Item = &'a [u8]>) -> Vec<u8> {
    let mut out = Vec::new();
    for frame in frames {
        out.extend_from_slice(&(frame.len() as u32).to_le_bytes());
        out.extend_from_slice(frame);
    }
    out
}

// Borrow a complete frame until validation succeeds. Only a split frame
// needs storage across calls.
fn payload<'a>(chunk: &mut &'a [u8], buf: &mut Vec<u8>, expected: usize) -> Option<Cow<'a, [u8]>> {
    if buf.is_empty() && chunk.len() >= expected {
        let (frame, rest) = chunk.split_at(expected);
        *chunk = rest;
        return Some(Cow::Borrowed(frame));
    }
    let need = expected - buf.len();
    buf.reserve(need);
    let (part, rest) = chunk.split_at(need.min(chunk.len()));
    buf.extend_from_slice(part);
    *chunk = rest;
    (buf.len() == expected).then(|| Cow::Owned(core::mem::take(buf)))
}

/// Incremental, bounded `[u32_le len][frame]` binary stream demuxer for finite responses.
pub struct StreamDecoder {
    profile: Profile,
    max_frame_bytes: usize,
    max_stream_bytes: usize,
    max_frames: usize,
    stream_bytes_charged: usize,
    frames_decoded: usize,
    header_buf: [u8; 4],
    header_len: usize,
    expected_len: Option<usize>,
    payload_buf: Vec<u8>,
    saw_done: bool,
    latched_error: Option<WireError>,
    budget: CumulativeBudget,
}

impl StreamDecoder {
    pub fn new(profile: Profile) -> Self {
        let (max_frame_bytes, max_stream_bytes, base_budget) = match profile {
            Profile::FirstParty => (
                MAX_FIRST_PARTY_FRAME_BYTES,
                MAX_FIRST_PARTY_STREAM_BYTES,
                DecodeBudget {
                    max_bytes: MAX_FIRST_PARTY_STREAM_BYTES,
                    ..DecodeBudget::first_party_remote()
                },
            ),
            Profile::Sandboxed => (
                MAX_SANDBOXED_FRAME_BYTES,
                MAX_SANDBOXED_STREAM_BYTES,
                DecodeBudget {
                    max_bytes: MAX_SANDBOXED_STREAM_BYTES,
                    ..DecodeBudget::sandboxed_widget()
                },
            ),
        };
        Self {
            profile,
            max_frame_bytes,
            max_stream_bytes,
            max_frames: MAX_STREAM_FRAMES,
            stream_bytes_charged: 0,
            frames_decoded: 0,
            header_buf: [0; 4],
            header_len: 0,
            expected_len: None,
            payload_buf: Vec::new(),
            saw_done: false,
            latched_error: None,
            budget: base_budget.track(),
        }
    }

    pub fn with_max_stream_bytes(mut self, max_stream_bytes: usize) -> Self {
        self.max_stream_bytes = max_stream_bytes;
        let base = match self.profile {
            Profile::FirstParty => DecodeBudget::first_party_remote(),
            Profile::Sandboxed => DecodeBudget::sandboxed_widget(),
        };
        self.budget = DecodeBudget {
            max_bytes: max_stream_bytes,
            ..base
        }
        .track();
        self
    }

    pub fn frames_decoded(&self) -> usize {
        self.frames_decoded
    }

    pub fn saw_done(&self) -> bool {
        self.saw_done
    }

    fn latch(&mut self, err: WireError) -> WireError {
        self.latched_error = Some(err);
        err
    }

    /// Feed arbitrary chunked stream bytes and return any complete validated `(Frame, raw_bytes)`.
    /// Refuses any bytes arriving after `Frame::Done` with `WireError::TrailingBytes`.
    pub fn push(&mut self, mut chunk: &[u8]) -> Result<Vec<(Frame, Vec<u8>)>, WireError> {
        if let Some(err) = self.latched_error {
            return Err(err);
        }
        let mut out = Vec::new();
        while !chunk.is_empty() {
            if self.saw_done {
                return Err(self.latch(WireError::TrailingBytes));
            }
            let expected = if let Some(len) = self.expected_len {
                len
            } else {
                let need = 4 - self.header_len;
                let take = need.min(chunk.len());
                self.header_buf[self.header_len..self.header_len + take]
                    .copy_from_slice(&chunk[..take]);
                self.header_len += take;
                chunk = &chunk[take..];
                if self.header_len < 4 {
                    break;
                }
                let raw_len = u32::from_le_bytes(self.header_buf) as usize;
                self.header_len = 0;
                if raw_len == 0 {
                    return Err(self.latch(WireError::InvalidTag));
                }
                if raw_len > self.max_frame_bytes {
                    return Err(self.latch(WireError::BudgetExceeded));
                }
                let total_frame = 4usize.saturating_add(raw_len);
                let next_total = self.stream_bytes_charged.saturating_add(total_frame);
                if next_total > self.max_stream_bytes || self.frames_decoded >= self.max_frames {
                    return Err(self.latch(WireError::BudgetExceeded));
                }
                self.stream_bytes_charged = next_total;
                raw_len
            };
            let Some(raw) = payload(&mut chunk, &mut self.payload_buf, expected) else {
                self.expected_len = Some(expected);
                break;
            };
            self.expected_len = None;
            let frame = match self.profile {
                Profile::FirstParty => decode_x3rs(&raw, &mut self.budget),
                Profile::Sandboxed => decode_x3wd(&raw, &mut self.budget),
            }
            .map_err(|e| self.latch(e))?;
            if matches!(frame, Frame::Done { .. }) {
                self.saw_done = true;
            }
            self.frames_decoded += 1;
            out.push((frame, raw.into_owned()));
        }
        Ok(out)
    }

    /// Finalize a finite stream, failing closed on trailing incomplete bytes or missing `Done`.
    pub fn finish(&mut self) -> Result<(), WireError> {
        if let Some(err) = self.latched_error {
            return Err(err);
        }
        if self.header_len != 0 || self.expected_len.is_some() || !self.saw_done {
            return Err(self.latch(WireError::Truncated));
        }
        Ok(())
    }
}

/// 4-byte zero-length keepalive ping emitted on persistent binary `X3RS` push streams (`LLP 1220.000` D2).
pub const KEEPALIVE_PING: [u8; 4] = [0, 0, 0, 0];

/// Output of one [`PushStreamDecoder::push`] chunk without allocating per keepalive ping (`LLP 1222.001` D3).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PushChunkOutput {
    pub frames: Vec<(Frame, Vec<u8>)>,
    pub keepalives: usize,
}

/// Persistent `FirstParty` (`X3RS`) binary push demuxer (`LLP 1220.000` D2, `LLP 1222.001` D3).
///
/// Reuses the exact `[u32_le len][frame]` framing and `1 MiB` per-frame ceiling as
/// [`StreamDecoder`], while counting `len == 0` pings with zero heap allocation and
/// validating each pushed frame with a fresh per-frame `DecodeBudget`.
pub struct PushStreamDecoder {
    max_frame_bytes: usize,
    header_buf: [u8; 4],
    header_len: usize,
    expected_len: Option<usize>,
    payload_buf: Vec<u8>,
    frames_decoded: u64,
    keepalives_received: u64,
    latched_error: Option<WireError>,
}

impl Default for PushStreamDecoder {
    fn default() -> Self {
        Self::new()
    }
}

impl PushStreamDecoder {
    pub fn new() -> Self {
        Self {
            max_frame_bytes: MAX_FIRST_PARTY_FRAME_BYTES,
            header_buf: [0; 4],
            header_len: 0,
            expected_len: None,
            payload_buf: Vec::new(),
            frames_decoded: 0,
            keepalives_received: 0,
            latched_error: None,
        }
    }

    pub fn with_max_frame_bytes(mut self, max_frame_bytes: usize) -> Self {
        self.max_frame_bytes = max_frame_bytes.min(MAX_FIRST_PARTY_FRAME_BYTES);
        self
    }

    pub fn frames_decoded(&self) -> u64 {
        self.frames_decoded
    }

    pub fn keepalives_received(&self) -> u64 {
        self.keepalives_received
    }

    pub fn reset(&mut self) {
        self.header_len = 0;
        self.expected_len = None;
        self.payload_buf.clear();
        self.latched_error = None;
    }

    fn latch(&mut self, err: WireError) -> WireError {
        self.latched_error = Some(err);
        err
    }

    /// Feed arbitrary chunked bytes from a persistent HTTP `X3RS` push stream.
    /// Zero heap entries are allocated for `0x0000_0000` keepalive pings.
    pub fn push(&mut self, mut chunk: &[u8]) -> Result<PushChunkOutput, WireError> {
        if let Some(err) = self.latched_error {
            return Err(err);
        }
        let mut out = PushChunkOutput::default();
        while !chunk.is_empty() {
            let expected = if let Some(len) = self.expected_len {
                len
            } else {
                let need = 4 - self.header_len;
                let take = need.min(chunk.len());
                self.header_buf[self.header_len..self.header_len + take]
                    .copy_from_slice(&chunk[..take]);
                self.header_len += take;
                chunk = &chunk[take..];
                if self.header_len < 4 {
                    break;
                }
                let raw_len = u32::from_le_bytes(self.header_buf) as usize;
                self.header_len = 0;
                if raw_len == 0 {
                    self.keepalives_received = self.keepalives_received.saturating_add(1);
                    out.keepalives = out.keepalives.saturating_add(1);
                    continue;
                }
                if raw_len > self.max_frame_bytes {
                    return Err(self.latch(WireError::BudgetExceeded));
                }
                raw_len
            };
            let Some(raw) = payload(&mut chunk, &mut self.payload_buf, expected) else {
                self.expected_len = Some(expected);
                break;
            };
            self.expected_len = None;
            let mut budget = DecodeBudget {
                max_bytes: self.max_frame_bytes,
                ..DecodeBudget::first_party_remote()
            }
            .track();
            let frame = decode_x3rs(&raw, &mut budget).map_err(|e| self.latch(e))?;
            self.frames_decoded = self.frames_decoded.saturating_add(1);
            out.frames.push((frame, raw.into_owned()));
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{encode_frame, Profile};

    #[test]
    fn complete_and_split_frames_match_in_both_decoders() {
        let f1 = Frame::SlotDelta {
            skeleton_id: 7,
            seq: 1,
            patches: alloc::vec![(0, crate::ScalarValue::Str("alpha".into()))],
        };
        let f2 = Frame::Done { skeleton_id: 7 };
        let mut wire = Vec::new();
        for f in [&f1, &f2] {
            let raw = encode_frame(Profile::FirstParty, f);
            wire.extend_from_slice(&(raw.len() as u32).to_le_bytes());
            wire.extend_from_slice(&raw);
        }

        let mut fast = StreamDecoder::new(Profile::FirstParty);
        let fast_frames = fast.push(&wire).unwrap();
        let mut slow = StreamDecoder::new(Profile::FirstParty);
        let mut slow_frames = Vec::new();
        for b in wire.chunks(3) {
            slow_frames.extend(slow.push(b).unwrap());
        }
        assert_eq!(fast_frames, slow_frames);
        assert_eq!(fast_frames.len(), 2);

        let mut pfast = PushStreamDecoder::new();
        let pfast_out = pfast.push(&wire).unwrap();
        let mut pslow = PushStreamDecoder::new();
        let mut pslow_frames = Vec::new();
        for b in wire.chunks(5) {
            pslow_frames.extend(pslow.push(b).unwrap().frames);
        }
        assert_eq!(pfast_out.frames, pslow_frames);
        assert_eq!(pfast.frames_decoded(), 2);
        assert_eq!(pslow.frames_decoded(), 2);
    }
}
