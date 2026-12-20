//! UI-owned HTTP submissions and crash notices (LLP 1231.000 D16).
use crate::{reads, Http, HttpAnswer};
use exact_core_engine::{Capability, HttpOwner};
use exact_engine_api::{Reply, Ticket, Work};
use exact_linux_api::{http_origin, read_url, Raster};
use exact_plan::Plan;
use exact_store_api::{Batch, Durability, Operation, Store, StoreDirectory};
use exact_store_sqlite::{Sqlite, SqliteDirectory};
use futures_channel::mpsc::UnboundedSender;
use serde_json::{json, Value};
use std::{
    collections::{HashMap, VecDeque},
    path::Path,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc, Mutex,
    },
    thread,
};

const KEY: &[u8] = b"form-notice";

pub(crate) struct Notice {
    pub detail: String,
    pub acknowledge: mpsc::Sender<()>,
}

type Wake = Arc<dyn Fn() + Send + Sync>;

struct Request {
    work: Work<Capability>,
    answer: HttpAnswer,
    generation: Option<u64>,
    waiting: bool,
}

pub(crate) struct Sends {
    service: Service,
    id: u64,
    closing: Arc<AtomicBool>,
    #[cfg(feature = "commands")]
    epoch: u64,
    queue: VecDeque<Request>,
    active: Option<(Ticket, thread::JoinHandle<()>)>,
    notices: UnboundedSender<Notice>,
}

#[derive(Clone)]
pub(crate) struct Service {
    reads: reads::Reads,
    sources: Arc<HashMap<String, (String, String)>>,
    writer: Arc<Mutex<Writer>>,
}

struct Writer {
    db: Sqlite,
    sequence: u64,
    generation: u64,
    state: State,
    windows: HashMap<u64, Wake>,
}

enum State {
    Idle,
    Busy,
    Warned {
        detail: String,
        owner: Option<(u64, mpsc::Receiver<()>)>,
    },
    Blocked,
}

// Only the network job owns this permit. Tickets are private to each engine.
struct Attempt {
    writer: Arc<Mutex<Writer>>,
    marker: Value,
    uncertain: bool,
}

impl Drop for Attempt {
    fn drop(&mut self) {
        let Ok(mut writer) = self.writer.lock() else {
            return;
        };
        if self.uncertain {
            writer.generation = writer.sequence;
            writer.state = writer.warning(&self.marker).unwrap_or(State::Blocked);
        } else {
            writer.clear();
        }
        let windows = writer.windows.values().cloned().collect::<Vec<_>>();
        drop(writer);
        for wake in windows {
            wake();
        }
    }
}

fn valid(work: &Work<Capability>) -> bool {
    let mut accept = false;
    let mut content = false;
    for (key, value) in &work.headers {
        let flag = if key.eq_ignore_ascii_case("accept") {
            &mut accept
        } else if key.eq_ignore_ascii_case("content-type") {
            &mut content
        } else {
            return false;
        };
        if *flag || value != "application/json" {
            return false;
        }
        *flag = true;
    }
    accept
        && content == !work.body.is_empty()
        && work.body.len() <= 1024 * 1024
        && work.url.len() <= 8192
        && read_url(&work.url)
}

impl Service {
    pub(crate) fn open(path: &Path, plan: &Plan) -> Result<Self, String> {
        let mut sources = HashMap::new();
        for fetch in &plan.fetches {
            let name = plan.str(plan.sources[fetch.source.0 as usize].name);
            let origin = http_origin(plan.str(fetch.url)).ok_or("missing submission origin")?;
            sources.insert(
                name.to_owned(),
                (plan.str(fetch.method).to_owned(), origin.to_owned()),
            );
        }
        let db = SqliteDirectory.open(path, 1).map_err(|e| e.to_string())?;
        let mut writer = Writer {
            db,
            sequence: 0,
            generation: 0,
            state: State::Idle,
            windows: HashMap::new(),
        };
        if let Some(last) = writer.record()? {
            writer.sequence = last["sequence"]
                .as_u64()
                .ok_or("invalid submission number")?;
            if last["format"] != 1 {
                return Err("incompatible submission notice".into());
            }
            if last["pending"]
                .as_bool()
                .ok_or("invalid submission state")?
            {
                writer.state = writer.warning(&last)?;
            }
        }
        Ok(Self {
            reads: reads::Reads::open()?,
            sources: Arc::new(sources),
            writer: Arc::new(Mutex::new(writer)),
        })
    }

    pub(crate) fn window(
        &self,
        id: u64,
        notices: UnboundedSender<Notice>,
        closing: Arc<AtomicBool>,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Result<Sends, String> {
        let mut writer = self
            .writer
            .lock()
            .map_err(|_| "submission store unavailable")?;
        if writer.windows.contains_key(&id) {
            return Err("duplicate submission window".into());
        }
        writer.windows.insert(id, Arc::new(wake));
        Ok(Sends {
            service: self.clone(),
            id,
            closing,
            notices,
            #[cfg(feature = "commands")]
            epoch: 0,
            queue: VecDeque::new(),
            active: None,
        })
    }
}

impl Writer {
    fn record(&self) -> Result<Option<Value>, String> {
        self.db
            .get(KEY)
            .map_err(|e| e.to_string())?
            .map(|b| serde_json::from_slice(&b).map_err(|e| e.to_string()))
            .transpose()
    }

    fn store(&mut self, record: &Value) -> Result<(), String> {
        let bytes = serde_json::to_vec(record).map_err(|e| e.to_string())?;
        let batch = Batch::new([Operation::Put(KEY.into(), bytes)]).map_err(|e| e.to_string())?;
        self.db
            .commit(&batch, Durability::Strict)
            .map_err(|e| e.to_string())
    }

    fn clear(&mut self) {
        self.state = State::Blocked;
        if let Ok(Some(mut record)) = self.record() {
            record["pending"] = false.into();
            if self.store(&record).is_ok() {
                self.state = State::Idle;
            }
        }
    }

    fn warning(&self, record: &Value) -> Result<State, String> {
        let source = record["source"]
            .as_str()
            .ok_or("missing submission source")?;
        let origin = record["origin"]
            .as_str()
            .ok_or("missing submission origin")?;
        let method = record["method"]
            .as_str()
            .ok_or("missing submission method")?;
        let detail = format!(
            "{source} ({method} to {origin}, attempt {}) may already have taken effect. Check with the service before submitting again. Nothing will be retried automatically.",
            self.sequence
        );
        Ok(State::Warned {
            detail,
            owner: None,
        })
    }

    fn generation(&self) -> Option<u64> {
        matches!(self.state, State::Idle | State::Busy).then_some(self.generation)
    }

    fn claim(
        &mut self,
        source: &str,
        request: &Request,
        closing: &AtomicBool,
    ) -> Result<Option<Value>, &'static str> {
        if request.generation.is_none() || request.generation != self.generation() {
            return Err("verify the previous submission first");
        }
        if request.waiting && closing.load(Ordering::Acquire) {
            return Err("submission window closed");
        }
        if matches!(self.state, State::Busy) {
            return Ok(None);
        }
        let work = &request.work;
        let sequence = self
            .sequence
            .checked_add(1)
            .ok_or("submission sequence exhausted")?;
        let marker = json!({"format":1, "sequence":sequence, "pending":true, "source": source,
            "method":work.method, "origin":http_origin(&work.url)});
        if self.store(&marker).is_err() {
            self.state = State::Blocked;
            return Err("could not record submission");
        }
        self.sequence = sequence;
        self.state = State::Busy;
        Ok(Some(marker))
    }
}

impl Sends {
    pub(crate) fn open(
        path: &Path,
        plan: &Plan,
        notices: UnboundedSender<Notice>,
    ) -> Result<Self, String> {
        Service::open(path, plan)?.window(1, notices, Arc::default(), || {})
    }

    fn notice(&self, leaving: bool) {
        let Ok(mut writer) = self.service.writer.lock() else {
            return;
        };
        if leaving {
            writer.windows.remove(&self.id);
        }
        let State::Warned { detail, owner } = &mut writer.state else {
            return;
        };
        if let Some((id, rx)) = owner {
            if *id != self.id {
                return;
            }
            match rx.try_recv() {
                Ok(()) => {
                    writer.clear();
                    return;
                }
                Err(mpsc::TryRecvError::Empty) if !leaving => return,
                _ => *owner = None,
            }
        }
        if leaving {
            let others = writer.windows.values().cloned().collect::<Vec<_>>();
            drop(writer);
            for wake in others {
                wake();
            }
            return;
        }
        if self.closing.load(Ordering::Acquire) {
            return;
        }
        let (acknowledge, rx) = mpsc::channel();
        *owner = Some((self.id, rx));
        let notice = Notice {
            detail: detail.clone(),
            acknowledge,
        };
        drop(writer);
        let _ = self.notices.unbounded_send(notice);
    }

    fn start(&mut self, work: Work<Capability>, answer: HttpAnswer, marker: Value) {
        // A failed spawn drops the permit without sending. A panic after
        // starting the request must leave the warning in place.
        let mut attempt = Attempt {
            writer: self.service.writer.clone(),
            marker,
            uncertain: false,
        };
        let ticket = work.capability.ticket();
        // No pool reuse on the write path. A new connection makes one attempt.
        let result = thread::Builder::new()
            .name("exact-submit".into())
            .spawn(move || {
                attempt.uncertain = true;
                let result = reads::send(&reads::agent(), &work.method, &work.url, &work.body);
                attempt.uncertain = match &result {
                    Ok(Reply::Response { status, .. }) => {
                        !matches!(status, 200..=299 | 400..=407 | 409..=499)
                    }
                    Err(
                        ureq::Error::BadUri(_)
                        | ureq::Error::Http(_)
                        | ureq::Error::HostNotFound
                        | ureq::Error::Timeout(ureq::Timeout::Resolve | ureq::Timeout::Connect),
                    ) => false,
                    Err(ureq::Error::Io(e))
                        if e.kind() == std::io::ErrorKind::ConnectionRefused =>
                    {
                        false
                    }
                    _ => true,
                };
                drop(attempt);
                answer.give(result.unwrap_or_else(reads::failure));
            });
        if let Ok(thread) = result {
            self.active = Some((ticket, thread));
        }
    }

    fn join(&mut self) {
        if let Some((_, thread)) = self.active.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for Sends {
    fn drop(&mut self) {
        self.notice(true);
        self.join();
    }
}

impl Http for Sends {
    fn image(&self, url: String, answer: Box<dyn FnOnce(Option<Raster>) + Send>) -> bool {
        self.service.reads.image(url, answer)
    }

    fn submit(&mut self, work: &Work<Capability>, answer: HttpAnswer) {
        if self.queue.len() >= 32 || !valid(work) {
            return answer.give(reads::refused(
                "request outside the Linux submission budget",
            ));
        }
        let generation = self.service.writer.lock().ok().and_then(|w| w.generation());
        self.queue.push_back(Request {
            work: work.clone(),
            answer,
            generation,
            waiting: false,
        });
    }

    #[cfg(feature = "commands")]
    fn window_epoch(&mut self, epoch: u64) {
        if self.epoch != epoch {
            self.epoch = epoch;
            // The active attempt owns its durable outcome. Nothing waiting
            // behind it has crossed the handoff to the network.
            for request in self.queue.drain(..) {
                request
                    .answer
                    .give(reads::refused("submission canceled by sign-out"));
            }
        }
    }

    fn finished(&mut self, cap: &Capability) {
        if self
            .active
            .as_ref()
            .is_some_and(|(id, _)| *id == cap.ticket())
        {
            self.join();
        }
    }

    fn dispatch<'a>(&mut self, live: &dyn Fn(&Capability) -> Option<HttpOwner<'a>>) {
        self.notice(false);
        for _ in 0..self.queue.len() {
            let mut request = self.queue.pop_front().unwrap();
            let work = &request.work;
            let Some(owner) = live(&work.capability) else {
                continue;
            };
            let (name, write) = match owner {
                HttpOwner::Resource(name) => (name, false),
                HttpOwner::Mutation(name) => (name, true),
            };
            if !self
                .service
                .sources
                .get(name)
                .is_some_and(|(method, origin)| {
                    method == &work.method && http_origin(&work.url) == Some(origin)
                })
            {
                request.answer.give(reads::refused("unbound HTTP source"));
            } else if !write && work.method == "GET" {
                self.service.reads.submit(work, request.answer);
            } else if !write && work.method == "POST" && work.cacheable {
                self.service
                    .reads
                    .post_json(request.work.url, request.work.body, request.answer);
            } else if !write || !matches!(work.method.as_str(), "POST" | "PATCH") || work.cacheable
            {
                request
                    .answer
                    .give(reads::refused("unsupported HTTP effect"));
            } else {
                let result = if self.active.is_some() {
                    Ok(None)
                } else {
                    self.service
                        .writer
                        .lock()
                        .map_err(|_| "submission store unavailable")
                        .and_then(|mut writer| writer.claim(name, &request, &self.closing))
                };
                match result {
                    Err(message) => request.answer.give(reads::refused(message)),
                    Ok(None) => {
                        request.waiting = true;
                        self.queue.push_back(request);
                    }
                    Ok(Some(marker)) => self.start(request.work, request.answer, marker),
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "sends_tests.rs"]
mod tests;
