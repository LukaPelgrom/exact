//! Retain the original caller for each ticket. A provider operation belongs
//! to the instance even when navigation revokes the first caller.
use super::{
    modules::Dispatch, Answers, Batch, Call, CallFailure, CallFailureKind, Reply, Runtime, Ticket,
};
use crate::app_modules::ModuleResult;
use exact_js_api::{ActorIdentity, EngineConfig, ExecutionMode};
use exact_js_ibex::{
    actor::{ActorInstance, ActorOperation, ActorTicket},
    IbexActorRuntime, IbexAppCarrier,
};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::sync::{
    atomic::{AtomicU64, Ordering},
    mpsc::Sender,
    Arc,
};

/// Retain only the epoch of outgoing actor calls. A reply can already be in
/// the receiver when the host resets navigation or another reply triggers a reset.
pub(super) struct Issued {
    source: &'static str,
    epochs: BTreeMap<u64, u64>,
}

impl Issued {
    pub fn new(source: &'static str) -> Self {
        Self {
            source,
            epochs: BTreeMap::new(),
        }
    }

    pub fn record(&mut self, calls: &Batch, epoch: u64) {
        for call in calls.iter().filter(|c| c.source == self.source) {
            self.epochs.insert(call.capability.info().ticket, epoch);
        }
    }

    pub fn settle(&mut self, ticket: u64, epoch: u64, reply: Reply) -> Reply {
        match self.epochs.remove(&ticket) {
            Some(issued) if issued != epoch => {
                Runtime::unavailable(&format!("{}: [js:retired]", self.source))
            }
            _ => reply,
        }
    }
}

#[derive(Default, Clone)]
pub(super) struct Scope {
    pub epoch: u64,
    generation: Arc<AtomicU64>,
}

impl Scope {
    pub fn advance(&mut self, epoch: u64) {
        self.invalidate();
        *self = Self {
            epoch,
            ..Self::default()
        };
    }

    pub fn invalidate(&self) {
        self.generation.fetch_add(1, Ordering::AcqRel);
    }

    pub fn capture(&self) -> Lease {
        Lease(self.clone(), self.generation.load(Ordering::Acquire))
    }
}

#[derive(Clone)]
pub(crate) struct Lease(Scope, u64);

impl Lease {
    pub fn live(&self, epoch: u64) -> bool {
        self.0.epoch == epoch && self.current()
    }

    pub fn current(&self) -> bool {
        self.0.generation.load(Ordering::Acquire) == self.1
    }
}

/// One declared source in a session. No VM is allocated until the first call.
pub(super) struct Actor {
    pub name: &'static str,
    scope: Scope,
    pub vm: IbexActorRuntime,
    digest: [u8; 32],
    calls: BTreeMap<u64, (ActorTicket, Ticket)>,
}

impl Actor {
    pub fn new(name: &'static str, scope: Scope, bytes: &[u8]) -> Result<Self, String> {
        let vm = IbexActorRuntime::new(
            EngineConfig::default(),
            scope.epoch,
            ExecutionMode::StatefulActor,
            [],
        )
        .map_err(|e| e.to_string())?;
        Ok(Self {
            name,
            scope,
            vm,
            digest: Sha256::digest(bytes).into(),
            calls: BTreeMap::new(),
        })
    }

    pub fn reset(&mut self, scope: Scope) -> Answers {
        self.vm.retire();
        self.scope = scope;
        self.answers()
    }

    pub fn start(
        &mut self,
        app: &IbexAppCarrier,
        call: Call<Ticket>,
        lease: &Lease,
        dispatch: &Sender<Dispatch>,
    ) -> Answers {
        let cap = call.capability;
        if !lease.current() || !Arc::ptr_eq(&lease.0.generation, &self.scope.generation) {
            return vec![(
                cap,
                Runtime::unavailable(&format!("{}: [js:retired]", self.name)),
            )];
        }
        let info = cap.info();
        self.vm.bind(ActorIdentity {
            session: info.session,
            account_partition_epoch: self.scope.epoch,
            bytecode_digest: self.digest,
            runtime_generation: info.generation,
        });
        let token = self.vm.instance();
        let result = self.vm.start_local_call(&token, app, self.name, &call.args);
        match result {
            Ok(ticket) => {
                self.calls.insert(ticket.id, (ticket, cap.clone()));
            }
            Err(error) => {
                let mut answers = self.drain(token, cap.clone(), lease, dispatch);
                answers.push((cap, Reply::Called(Err(error.to_call_failure(self.name)))));
                return answers;
            }
        }
        self.drain(token, cap, lease, dispatch)
    }

    pub fn complete(
        &mut self,
        (op, lease, cap): (ActorOperation, Lease, Ticket),
        result: Option<ModuleResult>,
        dispatch: &Sender<Dispatch>,
    ) -> Answers {
        if !lease.current() {
            return vec![];
        }
        let token = self.vm.instance();
        let reply = result.unwrap_or_else(|| {
            Err(CallFailure::new(
                CallFailureKind::Unavailable,
                "module operation cancelled",
            ))
        });
        self.vm.complete_reply(&op, reply);
        self.drain(token, cap, &lease, dispatch)
    }

    fn drain(
        &mut self,
        token: ActorInstance,
        cap: Ticket,
        lease: &Lease,
        dispatch: &Sender<Dispatch>,
    ) -> Answers {
        for (op, request) in self.vm.take_requests() {
            if dispatch
                .send(Dispatch {
                    capability: cap.clone(),
                    request,
                    actor: Some((op, lease.clone())),
                })
                .is_err()
            {
                self.vm.retire();
                break;
            }
        }
        if self.vm.instance() != token {
            self.scope.invalidate();
        }
        self.answers()
    }

    pub fn answers(&mut self) -> Answers {
        for (instance, error) in self.vm.take_diagnostics() {
            eprintln!("{} {:?}: {error}", self.name, instance.identity());
        }
        let mut answers = Vec::new();
        for (ticket, reply) in self.vm.take_replies() {
            let accepted = self.calls.entry(ticket.id);
            if let std::collections::btree_map::Entry::Occupied(entry) = accepted {
                if entry.get().0 == ticket {
                    answers.push((entry.remove().1, reply));
                    continue;
                }
            }
            self.scope.invalidate();
            self.vm.retire();
            self.vm.take_replies();
            let failure = Runtime::unavailable(&format!("{}: invalid actor ticket", self.name));
            answers.extend(
                std::mem::take(&mut self.calls)
                    .into_values()
                    .map(|(_, cap)| (cap, failure.clone())),
            );
            break;
        }
        answers
    }
}
