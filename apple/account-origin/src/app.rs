//! One serial bytecode worker per login. Retiring a login drops its reply queue
//! immediately, even if the worker is still finishing its last call.
use crate::carrier::{Completion, Inbox};
use exact_auth_door::{AccountEngine, DoorCapability};
use exact_engine_api::{Call, CallFailure, CallFailureKind, Reply};
use exact_js_ibex::IbexAppCarrier;
use exact_plan::Plan;
use std::sync::{mpsc, Arc, Weak};

type Scope = (u64, u64);

pub(crate) struct App {
    plan: Arc<Plan>,
    script: Arc<Vec<u8>>,
    live: Option<Worker>,
}

struct Worker {
    scope: Scope,
    inbox: Arc<Inbox>,
    sender: mpsc::Sender<Job>,
}

struct Job {
    reply: Weak<Inbox>,
    call: Option<Call<DoorCapability>>,
}

impl Drop for Job {
    fn drop(&mut self) {
        if let (Some(queue), Some(call)) = (self.reply.upgrade(), self.call.take()) {
            queue.push(Completion::Called(
                call.capability,
                failure("app worker stopped"),
            ));
        }
    }
}

fn failure(why: &str) -> Reply {
    Reply::Called(Err(CallFailure::new(
        CallFailureKind::Unavailable,
        why.to_owned(),
    )))
}

impl App {
    pub fn new(envelope: &[u8], script: Vec<u8>) -> Result<Self, String> {
        Ok(Self {
            plan: Arc::new(AccountEngine::running_plan(envelope)?),
            script: Arc::new(script),
            live: None,
        })
    }

    pub fn follow(&mut self, scope: Scope) {
        if self
            .live
            .as_ref()
            .is_some_and(|worker| worker.scope != scope)
        {
            self.live = None;
        }
    }

    pub fn inbox(&self) -> Option<&Inbox> {
        self.live.as_ref().map(|worker| &*worker.inbox)
    }

    pub fn ask(&mut self, scope: Scope, call: Call<DoorCapability>, host: &Arc<Inbox>) {
        if scope != (call.capability.generation(), call.capability.login()) {
            return;
        }
        let worker = self.live.get_or_insert_with(|| {
            let host = Arc::clone(host);
            let inbox = Inbox::new(Arc::new(move || host.wake()));
            let (sender, receiver) = mpsc::channel::<Job>();
            let (plan, script) = (self.plan.clone(), self.script.clone());
            let _ = std::thread::Builder::new().spawn(move || {
                let mut carrier = IbexAppCarrier::from_plan(
                    (*plan).clone(),
                    (*script).clone(),
                    Default::default(),
                );
                for mut job in receiver {
                    if job.reply.strong_count() == 0 {
                        break;
                    }
                    let call = job.call.as_ref().unwrap();
                    let reply = match &mut carrier {
                        Ok(runtime) => runtime.call_reply(&call.source, &call.args),
                        Err(why) => failure(why),
                    };
                    if let Some(queue) = job.reply.upgrade() {
                        queue.push(Completion::Called(
                            job.call.take().unwrap().capability,
                            reply,
                        ));
                    }
                }
            });
            Worker {
                scope,
                inbox,
                sender,
            }
        });
        worker.inbox.owe();
        let _ = worker.sender.send(Job {
            reply: Arc::downgrade(&worker.inbox),
            call: Some(call),
        });
    }
}
