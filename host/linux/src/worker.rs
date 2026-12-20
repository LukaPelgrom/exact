//! One application interpreter per window, off the engine and UI threads.
use crate::{Answer, Calls};
use exact_js_ibex::IbexAppCarrier;
use exact_plan::{Plan, Value};
use std::{
    sync::{
        mpsc::{self, SyncSender},
        Arc,
    },
    thread,
    time::Duration,
};

pub(crate) const QUEUE_CAPACITY: usize = 128;

pub(crate) struct Request {
    pub(crate) source: String,
    pub(crate) args: Vec<u8>,
    pub(crate) answer: Answer,
}

impl Request {
    pub(crate) fn invoke(self, app: &mut IbexAppCarrier) {
        let reply = app
            .invoke_bytes(&self.source, &self.args)
            .map(|(bytes, _)| bytes)
            .map_err(|e| e.to_call_failure(&self.source));
        self.answer.complete(reply);
    }
}

pub(crate) type Store = Box<dyn FnMut(&str, &[u8]) -> exact_engine_api::Reply + Send>;

/// A window's bounded call queue. Only durable providers drain it on close.
pub struct Worker<const DURABLE: bool> {
    pub(crate) send: Option<SyncSender<Request>>,
    pub(crate) thread: Option<thread::JoinHandle<()>>,
    pub(crate) _owner: Arc<()>,
}

// Only a durable worker keeps a JoinHandle. The detached variant owns
// just a sender and a lifetime token, never the interpreter or its result.
impl std::panic::UnwindSafe for Worker<false> {}

impl Worker<false> {
    /// Check the packaged exports before the first call. The embedding must
    /// route any names in `native` to its own bindings.
    pub fn verified(plan: &Plan, module: Vec<u8>, native: &[String]) -> Result<Self, String> {
        IbexAppCarrier::verify_partition(plan, &module, native)?;
        Self::open(plan.clone(), module, None)
    }

    /// Run the declared native functions on the same serial worker as app.ts.
    pub fn with_native(
        plan: &Plan,
        module: Vec<u8>,
        native: Vec<String>,
        mut call: impl FnMut(&str, &[Value]) -> Result<Value, String> + Send + 'static,
    ) -> Result<Self, String> {
        use exact_engine_api::{CallFailure, CallFailureKind, Reply};
        IbexAppCarrier::verify_partition(plan, &module, &native)?;
        let invoke = move |name: &str, args: &[u8]| {
            let result = match Value::from_bytes(args) {
                Ok(Value::List(items)) => call(name, items.as_ref()),
                _ => Err("Expected a native argument list".into()),
            };
            Reply::Called(
                result
                    .map(|value| value.to_bytes())
                    .map_err(|message| CallFailure::new(CallFailureKind::Unavailable, message)),
            )
        };
        Self::open(plan.clone(), module, Some((native, Box::new(invoke))))
    }
}

impl<const DURABLE: bool> Worker<DURABLE> {
    pub(crate) fn open(
        plan: Plan,
        module: Vec<u8>,
        mut native: Option<(Vec<String>, Store)>,
    ) -> Result<Self, String> {
        let (send, recv) = mpsc::sync_channel::<Request>(QUEUE_CAPACITY);
        let (ready, started) = mpsc::sync_channel(1);
        let owner = Arc::new(());
        let window = Arc::downgrade(&owner);
        let thread = std::thread::Builder::new()
            .name("exact-app".into())
            .spawn(move || {
                let opened = IbexAppCarrier::from_plan(plan, module, Default::default());
                let _ = ready.send(opened.as_ref().map(|_| ()).map_err(Clone::clone));
                let Ok(mut app) = opened else { return };
                while let Some(request) =
                    crate::idle::after_turn(&recv, Duration::from_secs(1), || {
                        app.release_idle_vm();
                    })
                {
                    if !DURABLE && window.upgrade().is_none() {
                        break;
                    }
                    if let Some((_, store)) = native
                        .as_mut()
                        .filter(|(sources, _)| sources.contains(&request.source))
                    {
                        match store(&request.source, &request.args) {
                            exact_engine_api::Reply::Called(result) => {
                                request.answer.complete(result)
                            }
                            _ => request
                                .answer
                                .give(Err("Unexpected native document reply".into())),
                        }
                    } else {
                        request.invoke(&mut app);
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        started
            .recv()
            .map_err(|_| "The app.ts worker stopped before startup")??;
        Ok(Self {
            send: Some(send),
            thread: DURABLE.then_some(thread),
            _owner: owner,
        })
    }
}

impl<const DURABLE: bool> Drop for Worker<DURABLE> {
    fn drop(&mut self) {
        self.send.take();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl<const DURABLE: bool> Calls for Worker<DURABLE> {
    fn durable() -> bool {
        DURABLE
    }

    fn call(&mut self, source: &str, arguments: &[Value], answer: Answer) {
        let mut writer = exact_plan::bytes::Writer::default();
        Value::List(arguments.to_vec().into()).encode(&mut writer);
        self.enqueue(Request {
            source: source.into(),
            args: writer.into_vec(),
            answer,
        });
    }
}

impl<const DURABLE: bool> Worker<DURABLE> {
    pub(crate) fn enqueue(&self, request: Request) {
        let queue = self.send.as_ref().unwrap();
        let failed = match queue.try_send(request) {
            Ok(()) => return,
            // Backpressure belongs on the engine thread. A burst of typing
            // must not evict the most recent checkpoint.
            Err(mpsc::TrySendError::Full(request)) if DURABLE => match queue.send(request) {
                Ok(()) => return,
                Err(error) => error.0,
            },
            Err(mpsc::TrySendError::Full(request) | mpsc::TrySendError::Disconnected(request)) => {
                request
            }
        };
        failed
            .answer
            .give(Err("The application worker is busy or unavailable".into()));
    }
}
