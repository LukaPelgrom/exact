//! Authority for one-shot work issued by a running engine (LLP 1172.005 E11).
use crate::Construction;
use alloc::string::String;
use core::num::NonZeroU64;
use core::sync::atomic::{AtomicU64, Ordering};
use exact_model::{CapabilityInfo, Class, Kind, Recovery, Ticket, Verdict};
#[cfg(not(exact_core_no_std))]
use std::hash::{BuildHasher, Hasher, RandomState};

/// The construction's process-local identity. The issuer never recycles an identity,
/// even after the engine and all its carriers have been dropped.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ReplyStamp(NonZeroU64);

#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Comparison {
    Session,
    Generation,
    Stamp,
    Owner,
}

#[derive(Clone, Debug, Default)]
pub struct ReplyEpoch {
    stamp: Option<ReplyStamp>,
    generation: u64,
}

impl ReplyEpoch {
    /// Rotate the construction stamp and generation so every capability minted
    /// before this fence is rejected with [`Verdict::StaleGeneration`] (`LLP 1212.000` D4).
    pub fn rotate(&mut self) {
        self.stamp = None;
        self.generation = 0;
    }

    /// Mint a reply for an owner supplied by an allocator that never reuses its leases.
    pub fn issue_for_owner(
        &mut self,
        session: u64,
        ticket: Ticket,
        owner: u64,
    ) -> (CapabilityInfo, ReplyStamp) {
        self.issue_kind(session, ticket, owner, Kind::OneShot)
    }

    /// Mint a durable capability for an owner supplied by an allocator that never reuses
    /// its leases (LLP 1177 §5, LLP 1172.008 E9).
    pub fn issue_durable(
        &mut self,
        session: u64,
        ticket: Ticket,
        owner: u64,
        recovery: Recovery,
    ) -> (CapabilityInfo, ReplyStamp) {
        self.issue_kind(session, ticket, owner, Kind::Durable(recovery))
    }

    fn issue_kind(
        &mut self,
        session: u64,
        ticket: Ticket,
        owner: u64,
        kind: Kind,
    ) -> (CapabilityInfo, ReplyStamp) {
        let construction = self.construction(session);
        (
            CapabilityInfo {
                ticket,
                session,
                generation: construction.generation,
                owner,
                kind,
            },
            construction.stamp,
        )
    }

    pub fn construction(&mut self, session: u64) -> Construction {
        let stamp = match self.stamp {
            Some(stamp) => stamp,
            None => {
                static NEXT_CONSTRUCTION: AtomicU64 = AtomicU64::new(0);
                let previous = NEXT_CONSTRUCTION
                    .try_update(Ordering::Relaxed, Ordering::Relaxed, |serial| {
                        serial.checked_add(1)
                    })
                    .expect("reply construction identity space exhausted");
                let stamp = ReplyStamp(NonZeroU64::new(previous + 1).unwrap());
                // The public generation also distinguishes processes. Its high bit
                // reserves the old build's range while staying exact in JSON.
                #[cfg(not(exact_core_no_std))]
                let mixed = {
                    let mut hasher = RandomState::new().build_hasher();
                    hasher.write_u64(previous);
                    hasher.finish()
                };
                #[cfg(exact_core_no_std)]
                let mixed = {
                    let mut z = previous.wrapping_add(0x9e37_79b9_7f4a_7c15)
                        ^ (&raw const NEXT_CONSTRUCTION as usize as u64);
                    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
                    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
                    z ^ (z >> 31)
                };
                self.generation = (mixed & ((1 << 52) - 1)) | (1 << 52);
                self.stamp = Some(stamp);
                stamp
            }
        };
        Construction {
            session,
            generation: self.generation,
            stamp,
        }
    }

    pub fn admit(
        &self,
        session: u64,
        info: &CapabilityInfo,
        stamp: &ReplyStamp,
        issued: impl FnOnce(Ticket) -> Option<(u64, Verdict)>,
    ) -> Verdict {
        let construction = Construction {
            session: info.session,
            generation: info.generation,
            stamp: *stamp,
        };
        if let Err(verdict) = self.check_construction(session, &construction, |_| true) {
            return verdict;
        }
        match issued(info.ticket) {
            Some((owner, _)) if info.owner != owner => Verdict::OwnerGone,
            Some((_, status)) => status,
            None => Verdict::UnknownCapability,
        }
    }

    /// Admit a durable completion. Refuses non-durable capabilities before touching the
    /// ticket table, then enforces `(session, generation, stamp, owner)` authority.
    pub fn admit_durable(
        &self,
        session: u64,
        info: &CapabilityInfo,
        stamp: &ReplyStamp,
        issued: impl FnOnce(Ticket) -> Option<(u64, Verdict)>,
    ) -> Verdict {
        if info.class() != Class::Durable {
            return Verdict::CommitRefused;
        }
        self.admit(session, info, stamp, issued)
    }

    #[doc(hidden)]
    pub fn check_construction(
        &self,
        session: u64,
        construction: &Construction,
        compares: impl Fn(Comparison) -> bool,
    ) -> Result<(), Verdict> {
        if compares(Comparison::Session) && construction.session != session {
            return Err(Verdict::WrongSession);
        }
        let Some(current) = self.stamp else {
            return Err(Verdict::StaleGeneration);
        };
        if compares(Comparison::Generation) && construction.generation != self.generation {
            return Err(Verdict::StaleGeneration);
        }
        if compares(Comparison::Stamp) && current != construction.stamp {
            return Err(Verdict::StaleGeneration);
        }
        Ok(())
    }
}

impl ReplyStamp {
    /// A construction identity in the scene wire's generation range. One is
    /// reserved for scene producers that have no construction-scoped effects.
    #[doc(hidden)]
    pub fn scene_generation(self) -> Result<u32, String> {
        u32::try_from(self.0.get())
            .ok()
            .and_then(|serial| serial.checked_add(1))
            .ok_or_else(|| "scene construction generations exhausted; restart the process".into())
    }
}

#[cfg(test)]
#[path = "reply_authority_tests.rs"]
mod tests;
