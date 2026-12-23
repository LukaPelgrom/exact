//! The VM stays on the worker while an imported operation awaits the UI.
//! Ordinary operations retain their caller. Shared promises belong to the actor.
use super::{Answers, Batch, Engine, Interim, Request, Runtime, Ticket};
use crate::app_modules::{ModuleResult, Nested};
use exact_js_ibex::LocalCall;
use std::{collections::BTreeMap, sync::mpsc};

#[cfg(feature = "data-actor")]
use super::actor::{Actor, Lease};
#[cfg(feature = "data-actor")]
use exact_js_ibex::actor::ActorOperation;

pub(super) struct Dispatch {
    #[cfg(feature = "data-actor")]
    pub(super) actor: Option<(ActorOperation, Lease)>,
    pub(super) capability: Ticket,
    pub(super) request: exact_js_ibex::LocalRequest,
}

pub(super) struct Completion {
    #[cfg(feature = "data-actor")]
    actor: Option<(ActorOperation, Lease, Ticket)>,
    pub(super) ticket: u64,
    id: u64,
    result: Option<ModuleResult>,
}

impl Dispatch {
    pub(super) fn bind(self, worker: mpsc::Sender<Request>) -> Nested<Ticket> {
        let ticket = Interim::info(&self.capability).ticket;
        let id = self.request.id;
        #[cfg(feature = "data-actor")]
        let actor = self
            .actor
            .map(|(op, lease)| (op, lease, self.capability.clone()));
        Nested {
            capability: self.capability,
            request: self.request,
            complete: crate::app_modules::Completion {
                #[cfg(feature = "data-actor")]
                actor: actor.as_ref().map(|(_, lease, _)| lease.clone()),
                send: Box::new(move |result| {
                    let _ = worker.send(Request::Complete(Completion {
                        ticket,
                        id,
                        result,
                        #[cfg(feature = "data-actor")]
                        actor,
                    }));
                }),
            },
        }
    }
}

pub(super) struct Jobs {
    #[cfg(feature = "data-actor")]
    pub(super) actor: Actor,
    live: BTreeMap<u64, (Ticket, LocalCall)>,
    dispatch: mpsc::Sender<Dispatch>,
}

impl Jobs {
    pub(super) fn new(
        dispatch: mpsc::Sender<Dispatch>,
        #[cfg(feature = "data-actor")] actor: Actor,
    ) -> Self {
        Self {
            #[cfg(feature = "data-actor")]
            actor,
            live: BTreeMap::new(),
            dispatch,
        }
    }

    pub(super) fn start(
        &mut self,
        runtime: &mut Runtime,
        batch: Batch,
        #[cfg(feature = "data-actor")] lease: Lease,
    ) -> Answers {
        let mut answers = Vec::new();
        for call in batch {
            #[cfg(exact_mac_store)]
            if env!("EXACT_MAC_STORE_SOURCES")
                .lines()
                .any(|n| n == call.source)
            {
                let reply = runtime.call(None, &call.source, &call.args);
                answers.push((call.capability, reply));
                continue;
            }
            let Ok(ibex) = &runtime.ibex else {
                answers.push((
                    call.capability,
                    Runtime::unavailable("app worker did not start"),
                ));
                continue;
            };
            #[cfg(feature = "data-actor")]
            if self.actor.name == call.source {
                answers.extend(self.actor.start(ibex, call, &lease, &self.dispatch));
                continue;
            }
            #[cfg(any(exact_app_http, test))]
            super::Calls::enter(&runtime.http, Interim::info(&call.capability).ticket);
            let job = ibex.start_local_answer(&call, call.capability.info().kind());
            self.resume(call.capability, job, &mut answers);
        }
        answers
    }

    pub(super) fn complete(&mut self, done: Completion) -> Answers {
        let mut answers = Vec::new();
        #[cfg(feature = "data-actor")]
        if let Some(actor) = done.actor {
            return self.actor.complete(actor, done.result, &self.dispatch);
        }
        let Some((capability, mut job)) = self.live.remove(&done.ticket) else {
            return answers;
        };
        if done
            .result
            .is_some_and(|result| job.complete_reply(done.id, result).is_ok())
        {
            self.resume(capability, job, &mut answers);
        } else {
            answers.push((capability, Runtime::unavailable("module call retired")));
        }
        answers
    }

    fn resume(&mut self, capability: Ticket, mut job: LocalCall, answers: &mut Answers) {
        if let Some(reply) = job.take_reply() {
            answers.push((capability, reply));
            return;
        }
        let ticket = Interim::info(&capability).ticket;
        for request in job.take_requests() {
            if self
                .dispatch
                .send(Dispatch {
                    #[cfg(feature = "data-actor")]
                    actor: None,
                    capability: capability.clone(),
                    request,
                })
                .is_err()
            {
                return;
            }
        }
        self.live.insert(ticket, (capability, job));
    }
}
