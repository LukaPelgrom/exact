//! One session's newest contiguous edit of a declaration (LLP 1172.020 E4).
use crate::{api::Op, Msg};
use exact_session_host::{Record, StyleChange};
use std::{
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU8, Ordering},
        mpsc::{SendError, Sender},
        Arc, Mutex, Weak,
    },
};

const PREPARING: u8 = 0;
const SUPERSEDED: u8 = 1;
const PUBLISHING: u8 = 2;

#[derive(Default)]
pub(crate) struct Permit(AtomicU8);

impl Permit {
    fn change(&self, next: u8) -> bool {
        self.0
            .compare_exchange(PREPARING, next, Ordering::Relaxed, Ordering::Relaxed)
            .is_ok()
    }

    pub fn superseded(&self) -> bool {
        self.0.load(Ordering::Relaxed) == SUPERSEDED
    }

    pub fn publish(&self) -> bool {
        self.change(PUBLISHING)
    }
}

struct Request {
    host: String,
    target: Target,
    permit: Weak<Permit>,
}

pub(crate) enum Edit {
    Style(Option<String>, String, StyleChange),
    Token(Record),
}

#[derive(PartialEq, Eq)]
enum Target {
    Style(Option<String>, String),
    Design(PathBuf, contract_syntax::Span),
}

#[derive(Default)]
struct Queue {
    previous: Option<Request>,
    design: Option<(PathBuf, exact_forma::EditNames)>,
    #[cfg(test)]
    reads: usize,
    #[cfg(test)]
    resolutions: usize,
    #[cfg(test)]
    supersessions: usize,
}

impl Queue {
    fn offered(&mut self, app: Option<&Path>, op: &Op) -> Option<(String, Target, Edit)> {
        let (host, edit) = match op {
            Op::Host { host, record } if host.split('#').next() == Some("web") => {
                let edit = match serde_json::from_value(record.clone()).ok()? {
                    Record::SetStyle {
                        test_id,
                        property,
                        value,
                    } => Edit::Style(Some(test_id), property, value),
                    token @ Record::SetToken { .. } => Edit::Token(token),
                    _ => return None,
                };
                (host, edit)
            }
            Op::EditStyle {
                host: Some(host),
                test_id,
                property,
                value,
                expect: None,
            } => (
                host,
                Edit::Style(test_id.clone(), property.clone(), value.clone()),
            ),
            Op::EditHostToken {
                host,
                name,
                value,
                range,
            } => (
                host,
                Edit::Token(Record::SetToken {
                    name: name.clone(),
                    value: value.clone(),
                    range: range.clone(),
                }),
            ),
            _ => return None,
        };
        if host.split('#').next() != Some("web") {
            return None;
        }
        let target = match &edit {
            Edit::Style(test_id, property, value) if crate::edit::valid_offer(property, value) => {
                self.design = None;
                Target::Style(test_id.clone(), property.clone())
            }
            Edit::Token(Record::SetToken { name, value, .. })
                if !value.trim().is_empty() && !value.contains(['\n', '\r']) =>
            {
                if self
                    .previous
                    .as_ref()
                    .is_none_or(|prior| prior.host != *host || prior.permit.strong_count() == 0)
                {
                    self.design = None;
                }
                self.declaration(app?, name)?
            }
            _ => return None,
        };
        Some((host.clone(), target, edit))
    }

    fn declaration(&mut self, app: &Path, name: &str) -> Option<Target> {
        if self.design.is_none() {
            let path = contract::design_path(&app.join("app.contract"))?;
            #[cfg(test)]
            {
                self.reads += 1;
            }
            let text = std::fs::read_to_string(&path).ok()?;
            let names =
                exact_forma::EditNames::parse(&text, &contract_lower::forma_vocab()).ok()?;
            self.design = Some((path, names));
        }
        let (path, names) = self.design.as_ref()?;
        #[cfg(test)]
        {
            self.resolutions += 1;
        }
        let name = &names.resolve(name).ok()?.name;
        let span =
            contract_syntax::Span::at(name.line, name.col, name.col + name.value.len() as u32, 0);
        Some(Target::Design(path.clone(), span))
    }

    fn barrier(&mut self) {
        self.previous = None;
        self.design = None;
    }
}

/// Ingress orders matching calls before it posts them to the actor. Another
/// operation ends the run, so an intervening observation keeps its meaning.
pub(crate) struct Ingress {
    app: Option<PathBuf>,
    queue: Mutex<Queue>,
}

impl Ingress {
    pub fn new(app: Option<&Path>) -> Self {
        Self {
            app: app.map(Path::to_path_buf),
            queue: Mutex::new(Queue::default()),
        }
    }

    pub fn send(&self, actor: &Sender<Msg>, call: Msg) -> Result<(), SendError<Msg>> {
        let mut queue = self.queue.lock().expect("paint request ingress");
        if let Msg::Call(sequence, Ok(op), reply) = &call {
            if let Some((host, target, edit)) = queue.offered(self.app.as_deref(), op) {
                if let Some(prior) = queue
                    .previous
                    .as_ref()
                    .filter(|prior| prior.host == host && prior.target == target)
                    .and_then(|prior| prior.permit.upgrade())
                {
                    #[cfg(test)]
                    {
                        queue.supersessions += 1;
                    }
                    prior.change(SUPERSEDED);
                }
                let permit = Arc::new(Permit::default());
                queue.previous = Some(Request {
                    host: host.clone(),
                    target,
                    permit: Arc::downgrade(&permit),
                });
                return actor.send(Msg::Edit(*sequence, host, edit, reply.clone(), permit));
            }
        }
        queue.barrier();
        actor.send(call)
    }

    pub fn barrier(&self) {
        self.queue.lock().expect("paint request ingress").barrier();
    }
}

#[cfg(test)]
#[path = "paint_requests_tests.rs"]
mod tests;
