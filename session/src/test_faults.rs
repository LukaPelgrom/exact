//! Test-only selectors and the typed replies they deliver to the session.
use contract_syntax::{
    CallFailure as CallWord, FetchAssertion, FetchCheck, FetchFailure as FetchWord, Span, Step,
};
use exact_engine_api::{
    CallFailure, CallFailureKind, CapabilityInfo, FailureKind, Reply, Ticket, Work,
};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy)]
pub enum Failure {
    Fetch(FailureKind),
    Call(CallFailureKind),
}

impl Failure {
    pub fn reply(self, name: &str) -> Reply {
        match self {
            Self::Fetch(kind) => {
                let message = match kind {
                    FailureKind::Network => format!("fetch failed (driver fault): {name}"),
                    _ => format!("the verification world returned {kind:?} for {name}"),
                };
                Reply::Failed { kind, message }
            }
            Self::Call(kind) => Reply::Called(Err(CallFailure::new(
                kind,
                format!("{name}: the verification world returned {kind:?}"),
            ))),
        }
    }

    pub fn step(self, name: String) -> Step {
        let span = Default::default();
        match self {
            Self::Fetch(kind) => Step::FailFetch {
                prefix: name,
                kind: match kind {
                    FailureKind::Network => None,
                    FailureKind::Timeout => Some(FetchWord::Timeout),
                    FailureKind::Refused => Some(FetchWord::Refused),
                    FailureKind::Status => Some(FetchWord::Status),
                    FailureKind::Decode => Some(FetchWord::Decode),
                },
                times: Some(1),
                span,
            },
            Self::Call(kind) => Step::FailCall {
                source: name,
                kind: match kind {
                    CallFailureKind::UnknownSource => CallWord::UnknownSource,
                    CallFailureKind::BadArguments => CallWord::BadArguments,
                    CallFailureKind::Unavailable => CallWord::Unavailable,
                },
                times: 1,
                span,
            },
        }
    }
}

#[derive(Debug, Clone)]
pub struct Hit {
    pub work: Work<CapabilityInfo>,
    pub reply: Reply,
}

#[derive(Clone, Copy)]
pub enum Release<'a> {
    Fetch(&'a Work<CapabilityInfo>),
    Call(&'a str),
}

struct Armed {
    word: String,
    unmet: Option<Span>,
    reply: Result<Reply, Failure>,
    // None means every release; Some(0) means exhausted.
    left: Option<u32>,
}

impl Armed {
    fn live(&self) -> bool {
        self.left != Some(0)
    }

    fn reply(&self, name: &str) -> Reply {
        self.reply.clone().unwrap_or_else(|kind| kind.reply(name))
    }

    fn accept(&mut self) {
        self.left = self.left.map(|n| n - 1);
        self.unmet = None;
    }

    fn unmet(&self) -> Option<(Span, String)> {
        let span = self.unmet?;
        let why = format!("line {}: `{}` matched no release", span.line, self.word);
        Some((span, why))
    }
}

#[derive(Default)]
struct Filter {
    rule: Option<Armed>,
    releases: u64,
    headers: BTreeMap<String, bool>,
}

/// Fixture changes leave the observations at each prefix intact.
#[derive(Default)]
struct Prefixes {
    edges: HashMap<(usize, u8), usize>,
    entries: Vec<BTreeMap<Option<String>, Filter>>,
}

impl Prefixes {
    fn filters(&mut self, prefix: &str) -> &mut BTreeMap<Option<String>, Filter> {
        if self.entries.is_empty() {
            self.entries.push(BTreeMap::new());
        }
        let mut node = 0;
        for byte in prefix.bytes() {
            node = *self.edges.entry((node, byte)).or_insert_with(|| {
                self.entries.push(BTreeMap::new());
                self.entries.len() - 1
            });
        }
        &mut self.entries[node]
    }

    fn filter(&mut self, prefix: &str, method: &Option<String>) -> &mut Filter {
        self.filters(prefix).entry(method.clone()).or_default()
    }

    /// Every matching filter counts the release. Only the most specific live rule replies.
    fn release(&mut self, work: &Work<CapabilityInfo>) -> Option<&mut Armed> {
        let mut node = 0;
        let mut best = None;
        let header_names = || work.headers.iter().map(|(name, _)| name);
        for byte in work.url.bytes() {
            let Some(&next) = self.edges.get(&(node, byte)) else {
                break;
            };
            node = next;
            // The wildcard sorts before a method at the same prefix.
            for (index, (key, filter)) in self.entries[node].iter_mut().enumerate() {
                if key.as_ref().is_some_and(|m| m != &work.method) {
                    continue;
                }
                filter.releases += 1;
                for (name, present) in &mut filter.headers {
                    *present = header_names().any(|key| key.eq_ignore_ascii_case(name));
                }
                if filter.rule.as_ref().is_some_and(Armed::live) {
                    best = Some((node, index));
                }
            }
        }
        let (node, index) = best?;
        self.entries[node].values_mut().nth(index)?.rule.as_mut()
    }
}

/// Sign-in cannot leave the test process. An authored answer overrides the offline result.
pub fn offline_account(plan: &exact_plan::Plan) -> Result<HashMap<String, Reply>, String> {
    let mut replies = HashMap::new();
    for row in &plan.sources {
        let name = plan.str(row.name);
        let json = match name {
            "exactAccount" => r#"{"state":"signed-out","subject":"","error":""}"#,
            "exactSignIn" => {
                r#"{"ok":false,"code":"cancelled","message":"Offline test","retryable":false}"#
            }
            "exactSignOut" => r#"{"ok":true,"code":"","message":"","retryable":false}"#,
            _ => continue,
        };
        let shape = exact_js_value::Shape::from_plan(plan, row.ty)?;
        let answer = exact_js_value::from_json_text(json, &shape)?;
        replies.insert(name.to_owned(), Reply::Called(Ok(answer.to_bytes())));
    }
    Ok(replies)
}

pub(super) fn local_modules(
    plan: &exact_plan::Plan,
) -> impl Iterator<Item = &exact_plan::ModulesRow> {
    plan.modules
        .iter()
        .filter(|m| !m.live && plan.str(m.package).starts_with("local/"))
}

pub(super) fn module_calls(plan: &exact_plan::Plan) -> impl Iterator<Item = String> + '_ {
    local_modules(plan)
        .map(|m| plan.str(plan.source(m.source).name).to_owned())
        .chain(plan.sources.iter().filter_map(move |row| {
            let name = plan.str(row.name);
            matches!(name, "exactAccount" | "exactSignIn" | "exactSignOut").then(|| name.to_owned())
        }))
}

#[derive(Clone, Default)]
pub(crate) struct Faults(Arc<Mutex<Table>>);

/// Unlike source fixtures, these replies belong to one engine launch. Only the
/// session thread can hold or release an answer against its live capabilities.
#[derive(Default)]
pub(crate) struct DeferredSends(BTreeMap<String, Vec<(CapabilityInfo, Reply)>>);

impl DeferredSends {
    pub fn defer(&mut self, slot: String) -> Result<(), String> {
        if self.0.contains_key(&slot) {
            return Err(format!(
                "Already deferring `{slot}`. Use `release send {slot}` first."
            ));
        }
        self.0.insert(slot, Vec::new());
        Ok(())
    }

    pub fn release(&mut self, slot: &str) -> Result<Vec<(CapabilityInfo, Reply)>, String> {
        self.0.remove(slot).ok_or_else(|| {
            format!("No deferral for `{slot}`. Use `defer send {slot}` before the send.")
        })
    }

    pub fn replies(&mut self, slot: &str) -> Option<&mut Vec<(CapabilityInfo, Reply)>> {
        self.0.get_mut(slot)
    }

    pub fn holds(&self, work: &Work<CapabilityInfo>) -> bool {
        self.0
            .get(&work.target)
            .is_some_and(|ready| ready.iter().any(|(cap, _)| cap == &work.capability))
    }

    pub fn retain_live(&mut self, live: &BTreeSet<Ticket>, mut retire: impl FnMut(Ticket, Reply)) {
        for ready in self.0.values_mut() {
            for (cap, reply) in ready.extract_if(.., |(cap, _)| !live.contains(&cap.ticket)) {
                retire(cap.ticket, reply);
            }
        }
    }

    pub fn counts(&self) -> BTreeMap<String, usize> {
        self.0
            .iter()
            .filter(|(_, ready)| !ready.is_empty())
            .map(|(slot, ready)| (slot.clone(), ready.len()))
            .collect()
    }
}

#[derive(Default)]
pub(crate) struct Table {
    fetch: Prefixes,
    /// While any response is armed, every live request needs a local reply.
    active_answers: usize,
    permission: Option<contract::test_permission::Permission>,
    call_shapes: HashMap<String, Option<exact_js_value::Shape>>,
    granted: Option<bool>,
    accounts: HashMap<String, Reply>,
    modules: Vec<String>,
    calls: HashMap<String, Armed>,
    pub hits: Vec<Hit>,
    pub active_step: Span,
    pub unpresented_command: Option<String>,
    pub watch_failures: bool,
    pub before_data: bool,
    pub hold_browser: bool,
    pub carrier_asks: usize,
    pub errors: Vec<(Span, String)>,
    #[cfg(test)]
    counts: tests::Counts,
}

impl Faults {
    pub fn watching(test: &contract_syntax::TestDecl) -> Self {
        let mut table = Table::default();
        for step in &test.steps {
            table.hold_browser |= matches!(step, Step::DismissBrowser { .. });
            if let Step::AnswerCall { source, .. } = step {
                table.call_shapes.insert(source.clone(), None);
            }
            if let Step::ExpectFetch { assertion, .. } = step {
                let filter = table.fetch.filter(&assertion.prefix, &assertion.method);
                if let FetchCheck::HasHeader(name) = &assertion.check {
                    filter.headers.insert(name.clone(), false);
                }
            } else if matches!(
                step,
                Step::ExpectNoFailures { .. } | Step::ExpectRefusal { .. }
            ) {
                table.watch_failures = true;
            }
        }
        table.active_step = test.span;
        Self(Arc::new(Mutex::new(table)))
    }

    pub fn lock(&self) -> std::sync::MutexGuard<'_, Table> {
        self.0.lock().expect("test driver fault table")
    }
}

impl Table {
    /// An error belongs to the step running when it arises.
    pub fn error(&mut self, why: String) {
        self.errors.push((self.active_step, why));
    }

    fn missing_module(&mut self, source: &str) -> String {
        let why = format!("No double for {source:?}. Add an answer call or fail call step.");
        self.error(why.clone());
        why
    }

    /// Only the enclosing TypeScript call has an engine ticket to record in `hits`.
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    pub(super) fn local_reply(&mut self, source: &str) -> Result<Vec<u8>, String> {
        let Some((armed, name)) = self.lookup(Release::Call(source)) else {
            return Err(self.missing_module(source));
        };
        let Reply::Called(result) = armed.reply(name) else {
            unreachable!("a call fixture always returns a call reply")
        };
        armed.accept();
        result.map_err(|failure| failure.message)
    }

    pub fn check_fetch(&mut self, assertion: &FetchAssertion) -> Option<String> {
        let prefix = &assertion.prefix;
        let filter = &self.fetch.filters(prefix)[&assertion.method];
        let actual = filter.releases;
        let target = || match &assertion.method {
            Some(m) => format!("fetch {prefix:?} method {m}"),
            None => format!("fetch {prefix:?}"),
        };
        match &assertion.check {
            FetchCheck::Times(n) if actual != u64::from(*n) => {
                Some(format!("{} expected {n}, got {actual}", target()))
            }
            FetchCheck::HasHeader(_) if actual == 0 => Some(format!("no matching {}", target())),
            FetchCheck::HasHeader(name) if !filter.headers[name] => {
                Some(format!("last {} missing header {name:?}", target()))
            }
            _ => None,
        }
    }

    pub fn prepare_calls(&mut self, plan: &exact_plan::Plan) -> Result<(), String> {
        use exact_js_value::Shape;
        self.hold_browser = self.hold_browser
            && plan.sources.iter().any(|s| {
                let result = plan.type_(s.ty);
                plan.str(s.name) == "openBrowser"
                    && plan.str(result.name) == "BrowserResult"
                    && s.params.len == 1
                    && plan
                        .type_(plan.source_params[s.params.start as usize].ty)
                        .kind
                        == exact_plan::TypeKind::String
                    && Shape::from_plan(plan, s.ty)
                        == Ok(Shape::record(vec![("action".into(), Shape::String)]))
            });
        self.permission = contract::test_permission::permission(plan);
        self.modules = module_calls(plan).collect();
        self.accounts = offline_account(plan)?;
        for (name, shape) in &mut self.call_shapes {
            let row = plan
                .sources
                .iter()
                .find(|s| plan.str(s.name) == name)
                .ok_or_else(|| format!("No source declared for {name}"))?;
            *shape = Some(exact_js_value::Shape::from_plan(plan, row.ty)?);
        }
        Ok(())
    }

    pub fn arm(&mut self, step: &Step) -> bool {
        if let Step::Prefer { name, value, span } = step {
            if self.permission.as_ref().is_some_and(|p| p.name == name) {
                self.granted = match value.as_str() {
                    "granted" => Some(true),
                    "denied" => Some(false),
                    _ => {
                        self.error(format!("{span}: {name} takes granted or denied"));
                        None
                    }
                };
                return true;
            }
        }
        let armed = |word, reply, left: Option<u32>| Armed {
            word,
            unmet: left.map(|_| step.span()),
            reply,
            left,
        };
        let failure = || step.failure_line().expect("a failure step");
        let mut retire = |prior: Option<Armed>| {
            if let Some(rule) = prior {
                self.active_answers -=
                    usize::from(matches!(rule.reply, Ok(Reply::Response { .. })));
                self.errors.extend(rule.unmet());
            }
        };
        let prior = match step {
            Step::AnswerCall { source, body, span } => {
                let Some(Some(shape)) = self.call_shapes.get(source) else {
                    self.error(format!("{span}: no ordinary source for {source}"));
                    return true;
                };
                let value = match exact_js_value::from_json_text(body, shape) {
                    Ok(value) => value,
                    Err(why) => {
                        self.error(format!("{span}: answer call {source:?}: {why}"));
                        return true;
                    }
                };
                let rule = armed(
                    format!("answer call {source:?}"),
                    Ok(Reply::Called(Ok(value.to_bytes()))),
                    None,
                );
                self.calls.insert(source.clone(), rule)
            }
            Step::AnswerFetch {
                prefix,
                method,
                status,
                headers,
                body,
                ..
            } => {
                let reply = Reply::Response {
                    status: *status,
                    headers: headers.clone(),
                    body: body.as_bytes().to_vec(),
                };
                let rule = armed(format!("answer fetch {prefix:?}"), Ok(reply), None);
                self.fetch.filter(prefix, method).rule.replace(rule)
            }
            Step::FailFetch {
                prefix,
                kind,
                times,
                ..
            } => {
                let kind = match kind {
                    None => FailureKind::Network,
                    Some(FetchWord::Timeout) => FailureKind::Timeout,
                    Some(FetchWord::Refused) => FailureKind::Refused,
                    Some(FetchWord::Status) => FailureKind::Status,
                    Some(FetchWord::Decode) => FailureKind::Decode,
                };
                let rule = armed(failure(), Err(Failure::Fetch(kind)), *times);
                self.fetch.filter(prefix, &None).rule.replace(rule)
            }
            Step::FailCall {
                source,
                kind,
                times,
                ..
            } => {
                let kind = match kind {
                    CallWord::UnknownSource => CallFailureKind::UnknownSource,
                    CallWord::BadArguments => CallFailureKind::BadArguments,
                    CallWord::Unavailable => CallFailureKind::Unavailable,
                };
                let rule = armed(failure(), Err(Failure::Call(kind)), Some(*times));
                self.calls.insert(source.clone(), rule)
            }
            Step::PassFetch { prefix, .. } => {
                for filter in self.fetch.filters(prefix).values_mut() {
                    retire(filter.rule.take());
                }
                return true;
            }
            _ => return false,
        };
        retire(prior);
        self.active_answers += usize::from(matches!(step, Step::AnswerFetch { .. }));
        #[cfg(test)]
        self.counts.arm();
        true
    }

    pub fn cancelled(&mut self, work: &Work<CapabilityInfo>) {
        self.fetch.release(work);
    }

    /// `before data` records a held response on delivery. A refused fault stays armed.
    pub fn deliver(
        &mut self,
        release: Release<'_>,
        door: impl FnOnce(Reply, bool) -> Result<Option<Work<CapabilityInfo>>, String>,
    ) -> bool {
        #[cfg(test)]
        if self.counts.seed {
            let _ = self.lookup(release);
        }
        let Some((armed, name)) = self.lookup(release) else {
            if let Release::Call(source) = release {
                if let Some(permission) = self.permission.as_ref().filter(|p| p.source == source) {
                    if let Some(granted) = self.granted {
                        let answer = if granted {
                            Ok(exact_plan::Value::Unit.to_bytes())
                        } else {
                            Err(CallFailure::new(
                                CallFailureKind::Unavailable,
                                permission.denial,
                            ))
                        };
                        if let Err(why) = door(Reply::Called(answer), false) {
                            self.error(why);
                        }
                        return true;
                    }
                }
                if let Some(reply) = self.accounts.get(source) {
                    if let Err(why) = door(reply.clone(), false) {
                        self.error(why);
                    }
                    return true;
                }
                if self.modules.iter().any(|n| n == source) {
                    let why = self.missing_module(source);
                    let _ = door(
                        Reply::Called(Err(CallFailure::new(CallFailureKind::Unavailable, why))),
                        false,
                    );
                    return true;
                }
            }
            if let (Release::Fetch(work), true) = (release, self.active_answers > 0) {
                let (method, url) = (&work.method, &work.url);
                self.error(format!(
                    "No reply for {method} {url}. Add `answer fetch` or `fail fetch`."
                ));
            }
            return false;
        };
        let reply = armed.reply(name);
        match door(reply.clone(), true) {
            Ok(work) => {
                // Reserve a counted fault once, even if delivery waits for the last input.
                armed.accept();
                if let Some(work) = work {
                    self.hits.push(Hit { work, reply });
                }
            }
            Err(why) => {
                let refusal = format!("{}: {why}", armed.word);
                self.error(refusal);
            }
        }
        true
    }

    fn lookup<'a>(&mut self, release: Release<'a>) -> Option<(&mut Armed, &'a str)> {
        #[cfg(test)]
        self.counts.lookup();
        match release {
            Release::Fetch(work) => Some((self.fetch.release(work)?, &work.url)),
            Release::Call(name) => Some((self.calls.get_mut(name).filter(|a| a.live())?, name)),
        }
    }

    pub fn unmet(&self) -> Vec<(Span, String)> {
        let filters = self.fetch.entries.iter().flat_map(BTreeMap::values);
        let fetches = filters.filter_map(|filter| filter.rule.as_ref());
        let rules = fetches.chain(self.calls.values());
        let mut out: Vec<_> = rules.filter_map(Armed::unmet).collect();
        out.sort_by(|a, b| a.1.cmp(&b.1));
        out
    }
}

#[cfg(test)]
#[path = "test_faults_tests.rs"]
mod tests;
