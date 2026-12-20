//! Session-owned workers for declared HTTP reads (LLP 1231.000 D7).
pub(crate) use crate::http_agent::agent;
#[cfg(all(target_os = "linux", feature = "reads"))]
use crate::Http;
use crate::HttpAnswer;
use exact_core_engine::Capability;
use exact_engine_api::{FailureKind, Reply, Work};
use std::sync::{mpsc, Arc, Mutex};

struct Read {
    url: String,
    accept: String,
    #[cfg(any(feature = "sends", feature = "loopback-post"))]
    body: Option<Vec<u8>>,
    answer: Answer,
}

enum Answer {
    Data(HttpAnswer),
    #[cfg(all(target_os = "linux", feature = "reads"))]
    Png(Box<dyn FnOnce(Option<exact_linux_api::Raster>) + Send>),
}

#[derive(Clone)]
pub struct Reads(mpsc::SyncSender<Read>);

impl Reads {
    #[cfg(all(target_os = "linux", feature = "reads"))]
    pub fn open() -> Result<Self, String> {
        Self::workers(&agent(), 4, 16)
    }

    fn workers(agent: &ureq::Agent, count: usize, queued: usize) -> Result<Self, String> {
        let (tx, rx) = mpsc::sync_channel::<Read>(queued);
        let rx = Arc::new(Mutex::new(rx));
        for _ in 0..count {
            let agent = agent.clone();
            let rx = rx.clone();
            std::thread::Builder::new()
                .name("exact-read".into())
                .spawn(move || loop {
                    // Release the receiver before waiting on the network.
                    let next = rx.lock().unwrap().recv();
                    let Ok(job) = next else { break };
                    let read = || {
                        #[cfg(any(feature = "sends", feature = "loopback-post"))]
                        if let Some(body) = job.body {
                            return send(&agent, "POST", &job.url, &body).unwrap_or_else(failure);
                        }
                        fetch(&agent, &job.url, &job.accept).unwrap_or_else(failure)
                    };
                    match job.answer {
                        Answer::Data(data) if !data.closed() => data.give(read()),
                        Answer::Data(_) => (),
                        #[cfg(all(target_os = "linux", feature = "reads"))]
                        Answer::Png(done) => done(match read() {
                            Reply::Response { body, .. } => exact_linux_api::raster(&body).ok(),
                            _ => None,
                        }),
                    }
                })
                .map_err(|e| e.to_string())?;
        }
        Ok(Self(tx))
    }
}

#[cfg(all(target_os = "linux", feature = "reads"))]
impl Http for Reads {
    fn image(
        &self,
        url: String,
        answer: Box<dyn FnOnce(Option<exact_linux_api::Raster>) + Send>,
    ) -> bool {
        exact_linux_api::read_url(&url)
            && self
                .0
                .try_send(Read {
                    url,
                    accept: "image/png, image/jpeg, image/webp".into(),
                    #[cfg(any(feature = "sends", feature = "loopback-post"))]
                    body: None,
                    answer: Answer::Png(answer),
                })
                .is_ok()
    }

    fn submit(&mut self, work: &Work<Capability>, answer: HttpAnswer) {
        let accepted = match work.headers.as_slice() {
            [(name, value)] if name.eq_ignore_ascii_case("accept") => Some(value),
            _ => None,
        };
        let Some(accept) = accepted.filter(|_| {
            work.method == "GET" && work.body.is_empty() && exact_linux_api::read_url(&work.url)
        }) else {
            return answer.give(refused("request outside the Linux read provider"));
        };
        let job = Read {
            url: work.url.clone(),
            accept: accept.clone(),
            answer: Answer::Data(answer),
            #[cfg(any(feature = "sends", feature = "loopback-post"))]
            body: None,
        };
        self.queue(job);
    }
}

impl Reads {
    #[cfg(any(feature = "sends", feature = "loopback-post"))]
    pub(crate) fn post_json(&self, url: String, body: Vec<u8>, answer: HttpAnswer) {
        self.queue(Read {
            url,
            accept: "application/json".into(),
            answer: Answer::Data(answer),
            body: Some(body),
        });
    }

    fn queue(&self, job: Read) {
        if let Err(e) = self.0.try_send(job) {
            let job = match e {
                mpsc::TrySendError::Full(job) | mpsc::TrySendError::Disconnected(job) => job,
            };
            match job.answer {
                Answer::Data(data) => data.give(refused("HTTP read queue unavailable")),
                #[cfg(all(target_os = "linux", feature = "reads"))]
                Answer::Png(_) => (),
            }
        }
    }
}

/// One declared JSON exchange per press. Only the owning window can use it.
#[cfg(feature = "loopback")]
pub struct Loopback {
    plan: Arc<exact_plan::Plan>,
    active: Option<(exact_engine_api::Ticket, bool)>,
    reads: Reads,
    agent: ureq::Agent,
}

#[cfg(feature = "loopback")]
impl Drop for Loopback {
    fn drop(&mut self) {
        // An on-wire submission can finish within the process (LLP 1172.000 E12).
        if !matches!(self.active, Some((_, true))) {
            self.agent.clone().shutdown();
        }
    }
}

#[cfg(feature = "loopback")]
impl Loopback {
    pub fn origin(url: &str) -> Result<&str, String> {
        let (port, path) = url
            .strip_prefix("http://127.0.0.1:")
            .and_then(|rest| rest.split_once('/'))
            .ok_or("use http://127.0.0.1 with an explicit port and path")?;
        if !port
            .parse::<u16>()
            .is_ok_and(|n| n != 0 && n.to_string() == port)
            || !path.split('/').all(|s| {
                !s.is_empty()
                    && s.bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
            })
        {
            return Err("use a numeric port and fixed path segments".into());
        }
        Ok(&url[..url.len() - path.len() - 1])
    }

    pub(super) fn open(plan: &Arc<exact_plan::Plan>) -> Result<Self, String> {
        for row in plan.fetches.iter() {
            Self::origin(plan.str(row.url))?;
            plan.sources
                .get(row.source.0 as usize)
                .ok_or("missing loopback source")?;
        }
        let agent = agent();
        Ok(Self {
            plan: plan.clone(),
            active: None,
            reads: Reads::workers(&agent, 1, 1)?,
            agent,
        })
    }

    pub(super) fn finished(&mut self, cap: &Capability) {
        if self.active.is_some_and(|(id, _)| id == cap.ticket()) {
            self.active = None;
        }
    }

    pub(super) fn submit(
        &mut self,
        work: &Work<Capability>,
        answer: HttpAnswer,
        owner: Option<exact_core_engine::HttpOwner<'_>>,
    ) {
        let Some(exact_core_engine::HttpOwner::Mutation(name)) = owner else {
            return answer.give(refused("use a fresh press for this request"));
        };
        if self.active.is_some()
            || !self.plan.fetch_named(name).is_some_and(|row| {
                self.plan.str(row.method) == work.method && self.plan.str(row.url) == work.url
            })
        {
            return answer.give(refused("expected one declared loopback request"));
        }
        let accept =
            |(k, v): &(String, String)| k.eq_ignore_ascii_case("accept") && v == "application/json";
        let id = work.capability.ticket();
        #[cfg(feature = "loopback-post")]
        if work.method == "POST"
            && !work.cacheable
            && (1..=65536).contains(&work.body.len())
            && matches!(work.headers.as_slice(), [a, (k,v)] if accept(a) && k.eq_ignore_ascii_case("content-type") && v == "application/json")
        {
            self.active = Some((id, true));
            self.reads
                .post_json(work.url.clone(), work.body.clone(), answer);
            return;
        }
        if work.method != "GET"
            || !work.body.is_empty()
            || !matches!(work.headers.as_slice(), [a] if accept(a))
        {
            return answer.give(refused("use a JSON GET or a JSON POST of at most 64 KiB"));
        }
        self.active = Some((id, false));
        self.reads.queue(Read {
            url: work.url.clone(),
            accept: "application/json".into(),
            #[cfg(any(feature = "sends", feature = "loopback-post"))]
            body: None,
            answer: Answer::Data(answer),
        });
    }
}

fn fetch(agent: &ureq::Agent, url: &str, accept: &str) -> Result<Reply, ureq::Error> {
    response(agent.get(url).header("Accept", accept).call()?)
}

#[cfg(any(feature = "sends", feature = "loopback-post"))]
pub(crate) fn send(
    agent: &ureq::Agent,
    method: &str,
    url: &str,
    body: &[u8],
) -> Result<Reply, ureq::Error> {
    let request = match method {
        "POST" => agent.post(url),
        "PATCH" => agent.patch(url),
        _ => return Ok(refused("unsupported Linux submission")),
    }
    .header("Accept", "application/json");
    response(if body.is_empty() {
        request.send_empty()?
    } else {
        request
            .header("Content-Type", "application/json")
            .send(body)?
    })
}

pub(crate) fn response(
    mut response: ureq::http::Response<ureq::Body>,
) -> Result<Reply, ureq::Error> {
    let status = response.status().as_u16();
    let headers = response
        .headers()
        .iter()
        .filter_map(|(k, v)| Some((k.to_string(), v.to_str().ok()?.to_owned())))
        .collect();
    let body = response
        .body_mut()
        .with_config()
        .limit(8 * 1024 * 1024)
        .read_to_vec()?;
    Ok(Reply::Response {
        status,
        headers,
        body,
    })
}

pub(crate) fn refused(message: &str) -> Reply {
    Reply::Failed {
        kind: FailureKind::Refused,
        message: message.into(),
    }
}

pub(crate) fn failure(error: ureq::Error) -> Reply {
    let kind = match error {
        ureq::Error::Timeout(_) => FailureKind::Timeout,
        ureq::Error::BodyExceedsLimit(_) | ureq::Error::LargeResponseHeader(..) => {
            return refused("HTTP response exceeded its limit")
        }
        _ => FailureKind::Network,
    };
    Reply::Failed {
        kind,
        message: "HTTP request failed".into(),
    }
}
