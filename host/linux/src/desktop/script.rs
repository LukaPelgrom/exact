//! Connect the shared application worker to GTK packages and collections.
use super::*;
#[cfg(feature = "documents")]
pub(super) use crate::worker::Store;
pub(super) use crate::worker::Worker;
#[cfg(feature = "account")]
use crate::worker::QUEUE_CAPACITY;
#[cfg(feature = "origin")]
use crate::{worker::Request, Answer};
use exact_plan::Plan;
#[cfg(feature = "account")]
use std::sync::mpsc::SyncSender;
#[cfg(feature = "origin")]
use std::sync::Arc;

pub fn run<const MOTION: bool>() -> Result<(), String> {
    let provider = api::MotionWindow::Script.presenter(MOTION);
    let Some((bundle, dev, entry)) = entry::package_for::<MOTION>(provider)? else {
        return Ok(());
    };
    let (mut app, plan) =
        bundle.decode(|data| api::script::decode_window::<MOTION>(data, provider))?;
    if dev && !app.dev {
        return Err("Use a development build for --dev".into());
    }
    entry.check(&plan)?;
    let Some(api::Payload::Script(module)) = app.payload.take() else {
        return Err("Missing app.ts module".into());
    };
    windows::run::<MOTION, _>(app, plan, entry, dev, move |plan| {
        Worker::<false>::open(plan.clone(), module.clone(), None)
    })
}

#[cfg(feature = "origin")]
pub(super) struct CollectionCalls<C> {
    worker: Worker<false>,
    replies: Arc<crate::answer::Mailbox>,
    pending: HashMap<u64, C>,
    next: u64,
}

#[cfg(feature = "origin")]
impl<C> CollectionCalls<C> {
    pub(super) fn open(
        plan: &Plan,
        module: Vec<u8>,
        input: Sender<Action>,
    ) -> Result<Self, String> {
        Ok(Self::attach(
            Worker::open(plan.clone(), module, None)?,
            input,
        ))
    }

    fn attach(worker: Worker<false>, input: Sender<Action>) -> Self {
        let replies = Arc::new(crate::answer::Mailbox::default());
        let live = Arc::downgrade(&worker._owner);
        replies.wake_with(Box::new(move || {
            if live.upgrade().is_some() {
                let _ = input.send(Action::Wake);
            }
        }));
        Self {
            worker,
            replies,
            pending: HashMap::new(),
            next: 0,
        }
    }

    pub(super) fn dispatch(&mut self, calls: Vec<exact_engine_api::Call<C>>) {
        for call in calls {
            let id = self.next;
            self.next = id.checked_add(1).expect("application call id exhausted");
            self.pending.insert(id, call.capability);
            self.worker.enqueue(Request {
                source: call.source,
                args: call.args,
                answer: Answer::to(id, self.replies.clone()),
            });
        }
    }

    pub(super) fn drain(&mut self, mut deliver: impl FnMut(C, exact_engine_api::Reply)) {
        for message in self.replies.take() {
            let crate::answer::Mail::Called(id, result) = message else {
                unreachable!("only application calls use this mailbox")
            };
            if let Some(capability) = self.pending.remove(&id) {
                deliver(capability, exact_engine_api::Reply::Called(result));
            }
        }
    }
}

#[cfg(feature = "account")]
mod account;
#[cfg(feature = "account")]
pub(super) use account::AccountCalls;

#[cfg(all(test, feature = "origin"))]
#[path = "script_tests.rs"]
mod tests;
