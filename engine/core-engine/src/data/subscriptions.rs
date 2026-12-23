//! Module calls keep the activation of their issuing input. Ordered samples use a live lease.
use super::*;

impl<const EDITS: bool, const ROUTES: bool, const SELECT: u32>
    CoreEngine<true, EDITS, ROUTES, SELECT>
{
    /// UIKit can take the calls of several turns together, including due timers.
    /// AppKit and hosts without captured input supply their own activation.
    pub fn take_module_calls(
        &mut self,
        activated: bool,
    ) -> Vec<(
        Call<Capability>,
        bool,
        Option<exact_engine_api::ContentOwnerId>,
    )> {
        self.map_calls(|engine, call, _| {
            let origin = engine
                .calls
                .activated
                .get(&call.capability.ticket())
                .copied();
            let gesture = if engine.receiver.captured && !cfg!(exact_host_appkit) {
                origin.is_some()
            } else {
                activated
            };
            (call, gesture, origin)
        })
    }

    /// A provider lost its presenting owner while the mutation itself was still live.
    pub fn retire_module_call(&mut self, cap: &Capability) -> Verdict {
        self.record_reply(cap, None, None, None, false)
    }

    /// The first sample is numbered 1. A rejected proposal consumes no sequence.
    /// A new resource generation gets a fresh ticket, even for an identical source.
    pub fn publish_module_value(
        &mut self,
        cap: &Capability,
        sequence: u64,
        value: exact_plan::Value,
    ) -> Verdict {
        if let Err(verdict) = self.check_reply_admitted(cap) {
            return verdict;
        }
        let Some(session) = self.session.as_mut() else {
            return Verdict::OwnerGone;
        };
        let Some(exact_core_plan::WorkTarget::Resource(index)) = session.work_target(cap.record)
        else {
            return Verdict::AppRefused;
        };
        let ticket = cap.record.ticket();
        let previous = self
            .module_samples
            .get(&index)
            .filter(|(t, _)| *t == ticket)
            .map_or(0, |(_, s)| *s);
        if previous.checked_add(1) != Some(sequence) {
            return Verdict::Dropped;
        }
        if session.publish_module_value(cap.record, value).is_err() {
            return Verdict::CommitRefused;
        }
        self.module_samples.insert(index, (ticket, sequence));
        self.view.status.changed(false);
        Verdict::Accepted
    }
}

impl<const EDITS: bool, const ROUTES: bool, const SELECT: u32>
    CoreEngine<false, EDITS, ROUTES, SELECT>
{
    pub fn publish_module_value(
        &mut self,
        _: &Capability,
        _: u64,
        _: exact_plan::Value,
    ) -> Verdict {
        Verdict::AppRefused
    }
}
