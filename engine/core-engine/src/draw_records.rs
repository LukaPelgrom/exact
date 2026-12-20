//! Per-node Canvas 2D draw record tracking for [`CoreDrawing`].
#![cfg(all(exact_canvas_draw, feature = "canvas-draw", not(exact_core_no_std)))]

use super::drawing::{Door, DrawingCapability};
use exact_canvas::list;
use exact_engine_api::{
    CanvasDrawing, DrawBox, DrawCause, DrawEnvironment, DrawFailure, DrawIdentity, DrawList,
    DrawRequest, DrawStamp, Reply, Verdict,
};
use exact_plan::Value;
#[cfg(exact_app_calls)]
use std::collections::BTreeMap;
use std::collections::{BTreeSet, HashMap};

/// Stable mounted Canvas identity `(host_node, mount_generation)`.
pub(super) type CanvasKey = (u32, u32);

/// Arguments evaluated for one mounted canvas in the session that owns it.
#[derive(Clone, PartialEq)]
pub struct CanvasBinding {
    pub node: u32,
    pub generation: u32,
    pub name: String,
    pub names: Vec<String>,
    pub values: Vec<Value>,
}

impl CanvasBinding {
    fn key(&self) -> CanvasKey {
        (self.node, self.generation)
    }
}

type RecordMap = HashMap<CanvasKey, Record, core::hash::BuildHasherDefault<exact_schema::IdHasher>>;

#[derive(Default)]
struct Sets {
    due: BTreeSet<CanvasKey>,
    retry: BTreeSet<CanvasKey>,
    ready: BTreeSet<CanvasKey>,
    cleared: BTreeSet<CanvasKey>,
    retirements: Vec<u64>,
    #[cfg(exact_canvas_images)]
    mounting: BTreeSet<CanvasKey>,
    #[cfg(exact_app_calls)]
    waiting: BTreeMap<String, BTreeSet<CanvasKey>>,
}

impl Sets {
    fn schedule(&mut self, key: CanvasKey, record: &Record) {
        #[cfg(exact_app_calls)]
        if record.waiting.is_some() {
            return;
        }
        let _ = record;
        self.due.insert(key);
    }

    fn remove(&mut self, key: CanvasKey, record: &mut Record) {
        record.retire(&mut self.retirements);
        #[cfg(exact_app_calls)]
        if let Some(resource) = record.waiting.take() {
            if let Some(keys) = self.waiting.get_mut(&resource) {
                keys.remove(&key);
                if keys.is_empty() {
                    self.waiting.remove(&resource);
                }
            }
        }
        self.due.remove(&key);
        self.retry.remove(&key);
        self.ready.remove(&key);
        self.cleared.remove(&key);
        #[cfg(exact_canvas_images)]
        self.mounting.remove(&key);
    }

    fn apply_inputs(
        &mut self,
        key: CanvasKey,
        record: &mut Record,
        content: DrawBox,
        environment: DrawEnvironment,
    ) -> bool {
        let moved = record.content != Some(content);
        if !moved && record.environment == environment {
            return false;
        }
        if record.content.is_some() {
            let cause = if moved {
                self.cleared.insert(key);
                DrawCause::Geometry
            } else {
                DrawCause::Style
            };
            if record.environment.p3 != environment.p3 {
                record.retire(&mut self.retirements);
            }
            record.invalidate(cause, &mut self.retirements);
            self.ready.remove(&key);
            self.retry.remove(&key);
        }
        record.content = Some(content);
        record.environment = environment;
        self.schedule(key, record);
        true
    }
}

#[derive(Default)]
pub(super) struct DrawRecords {
    records: RecordMap,
    observe_epoch: u64,
    sets: Sets,
    room: usize,
    rescaling: bool,
    #[cfg(debug_assertions)]
    dark: Option<bool>,
    sequence: u64,
    #[cfg(debug_assertions)]
    pub(super) counts: [usize; 7],
    #[cfg(debug_assertions)]
    pub(super) visits: [usize; 3],
    #[cfg(debug_assertions)]
    pub(super) seed_scan: bool,
}

struct Record {
    inputs: CanvasBinding,
    content: Option<DrawBox>,
    environment: DrawEnvironment,
    mounted: f64,
    cause: DrawCause,
    version: u64,
    recorder: u64,
    seen: u64,
    reset: bool,
    pending: bool,
    #[cfg(exact_canvas_images)]
    first_draw: bool,
    list: Option<DrawList>,
    failure: Option<DrawFailure>,
    gradients: Vec<u32>,
    #[cfg(exact_app_calls)]
    waiting: Option<String>,
    #[cfg(exact_app_calls)]
    resource_stamp: u64,
}

impl Record {
    fn new(inputs: CanvasBinding, mounted: f64, seen: u64) -> Self {
        Self {
            inputs,
            mounted,
            seen,
            content: None,
            environment: DrawEnvironment::default(),
            cause: DrawCause::Mount,
            version: 0,
            recorder: 0,
            reset: true,
            pending: false,
            #[cfg(exact_canvas_images)]
            first_draw: true,
            list: None,
            failure: None,
            gradients: Vec::new(),
            #[cfg(exact_app_calls)]
            waiting: None,
            #[cfg(exact_app_calls)]
            resource_stamp: 0,
        }
    }

    fn retire(&mut self, retired: &mut Vec<u64>) {
        if self.recorder != 0 {
            retired.push(std::mem::take(&mut self.recorder));
        }
        self.reset = true;
        if self.gradients.capacity() > 16 {
            self.gradients = Vec::new();
        } else {
            self.gradients.clear();
        }
    }

    fn invalidate(&mut self, cause: DrawCause, retired: &mut Vec<u64>) {
        if self.pending || self.list.is_some() || cause == DrawCause::Geometry {
            self.retire(retired);
        }
        (
            self.cause,
            self.version,
            self.pending,
            self.list,
            self.failure,
        ) = (cause, 0, false, None, None);
    }

    fn identity(&self, session: u64, incarnation: &DrawStamp, key: CanvasKey) -> DrawIdentity {
        DrawIdentity {
            session,
            incarnation: incarnation.clone(),
            node: self.inputs.node,
            generation: key.1,
            version: self.version,
        }
    }
}

impl DrawRecords {
    #[inline]
    fn count(&mut self, _slot: usize, _n: usize) {
        #[cfg(debug_assertions)]
        {
            self.counts[_slot] += _n;
        }
    }

    pub(super) fn observe(&mut self, live: Vec<CanvasBinding>, now_ms: f64) {
        self.observe_epoch = self.observe_epoch.wrapping_add(1);
        if self.observe_epoch == 0 {
            self.records.values_mut().for_each(|r| r.seen = 0);
            self.observe_epoch = 1;
        }
        let (epoch, mut seen) = (self.observe_epoch, 0usize);
        for update in live {
            let key = update.key();
            self.count(1, 1);
            if let Some(record) = self.records.get_mut(&key) {
                seen += usize::from(std::mem::replace(&mut record.seen, epoch) != epoch);
                if record.inputs == update {
                    continue;
                }
                record.invalidate(DrawCause::Arguments, &mut self.sets.retirements);
                record.inputs = update;
                self.sets.retry.remove(&key);
                self.sets.ready.remove(&key);
                self.sets.schedule(key, record);
            } else {
                let record = Record::new(update, now_ms, epoch);
                self.sets.schedule(key, &record);
                self.records.insert(key, record);
                seen += 1;
            }
        }
        if seen < self.records.len() {
            let sets = &mut self.sets;
            self.records.retain(|&key, record| {
                if record.seen != epoch {
                    sets.remove(key, record);
                    return false;
                }
                true
            });
            self.shrink_records();
        }
    }

    fn shrink_records(&mut self) {
        let (cap, len) = (self.records.capacity(), self.records.len());
        if (cap > 64 && len * 4 < cap) || (len == 0 && cap > 16) {
            self.records.shrink_to(len.max(16));
        }
    }

    #[cfg(exact_app_calls)]
    pub(super) fn wake(&mut self, resources: BTreeSet<String>) {
        for resource in resources {
            for key in self.sets.waiting.remove(&resource).into_iter().flatten() {
                if let Some(record) = self.records.get_mut(&key) {
                    record.waiting = None;
                    self.sets.due.insert(key);
                }
            }
        }
    }

    pub(super) fn laid_out(
        &mut self,
        _dark: bool,
        mut read: impl FnMut(CanvasKey) -> Option<(DrawBox, DrawEnvironment)>,
    ) {
        #[cfg(debug_assertions)]
        if self.dark.replace(_dark).is_some_and(|old| old != _dark) {
            self.counts[0] += self.records.len();
        }
        let (mut removed, sets) = (false, &mut self.sets);
        self.records.retain(|&key, record| match read(key) {
            Some((content, environment)) => {
                sets.apply_inputs(key, record, content, environment);
                true
            }
            None => {
                removed = true;
                sets.remove(key, record);
                false
            }
        });
        if removed {
            self.shrink_records();
        }
    }

    pub(super) fn check_layout(
        &mut self,
        key: CanvasKey,
        inputs: Option<(DrawBox, DrawEnvironment)>,
    ) -> Result<(), Verdict> {
        let (content, environment) = inputs.ok_or(Verdict::OwnerGone)?;
        let record = self.records.get_mut(&key).expect("tracked canvas");
        if self.sets.apply_inputs(key, record, content, environment) {
            return Err(Verdict::StaleGeneration);
        }
        Ok(())
    }

    pub(super) fn take(
        &mut self,
        session: u64,
        incarnation: &DrawStamp,
        scale: f64,
        time_ms: f64,
        #[cfg(exact_app_calls)] resources: &super::draw_resources::Resources,
    ) -> Result<Vec<DrawRequest<DrawingCapability>>, String> {
        let room = std::mem::take(&mut self.room);
        if self.sets.due.is_empty() && (room == 0 || self.sets.retry.is_empty()) {
            return Ok(Vec::new());
        }
        let mut out = Vec::with_capacity(self.sets.due.len() + self.sets.retry.len().min(room));
        let mut checked = 0;
        let due = std::mem::take(&mut self.sets.due);
        let retry = std::iter::from_fn(|| self.sets.retry.pop_first()).take(room);
        for key in retry.chain(due) {
            checked += 1;
            let Some(record) = self.records.get_mut(&key) else {
                continue;
            };
            #[cfg(exact_app_calls)]
            {
                let (stamp, blocking) = resources.status(&record.inputs.name);
                if let Some(resource) = blocking {
                    self.sets
                        .waiting
                        .entry(resource.to_owned())
                        .or_default()
                        .insert(key);
                    record.waiting = Some(resource.to_owned());
                    #[cfg(exact_canvas_images)]
                    self.sets.mounting.remove(&key);
                    continue;
                }
                record.resource_stamp = stamp;
            }
            let Some(content) = record.content else {
                continue;
            };
            if (f64::from(content.width) * scale).round() < 1.
                || (f64::from(content.height) * scale).round() < 1.
            {
                #[cfg(exact_canvas_images)]
                self.sets.mounting.remove(&key);
                continue;
            }
            self.sequence = self
                .sequence
                .checked_add(1)
                .ok_or("draw versions exhausted; reopen the session")?;
            record.version = self.sequence;
            record.recorder = if record.recorder == 0 {
                record.version
            } else {
                record.recorder
            };
            record.pending = true;
            #[cfg(exact_canvas_images)]
            if record.first_draw {
                self.sets.mounting.insert(key);
            }
            let identity = record.identity(session, incarnation, key);
            let args = Value::List(exact_plan::Items::from(record.inputs.values.as_slice()));
            out.push(DrawRequest {
                capability: DrawingCapability(Door::Draw(identity.clone())),
                identity,
                surface: record.inputs.name.clone(),
                args: args.to_bytes(),
                names: record.inputs.names.clone(),
                content,
                environment: record.environment,
                scale,
                time_ms,
                mounted_ms: record.mounted,
                cause: record.cause,
                recorder: record.recorder,
            });
        }
        self.count(3, checked);
        self.count(4, out.len());
        Ok(out)
    }

    pub(super) fn queue_room(&mut self, room: usize) {
        self.room = room;
    }

    pub(super) fn retirements(&mut self) -> Vec<u64> {
        std::mem::take(&mut self.sets.retirements)
    }

    fn by_node(&self, node: u32) -> Option<&Record> {
        self.records
            .iter()
            .find_map(|(&(n, _), record)| (n == node).then_some(record))
    }

    pub(super) fn surface_by_node(&self, node: u32) -> Option<&str> {
        self.by_node(node).map(|r| r.inputs.name.as_str())
    }

    pub(super) fn failure_by_node(&self, node: u32) -> Option<&DrawFailure> {
        self.by_node(node).and_then(|r| r.failure.as_ref())
    }

    pub(super) fn check(&self, key: CanvasKey, version: u64) -> Result<(), Verdict> {
        let record = self.records.get(&key).ok_or(Verdict::OwnerGone)?;
        match (record.version == version, record.pending) {
            (false, _) => Err(Verdict::StaleGeneration),
            (_, false) => Err(Verdict::Consumed),
            (true, true) => Ok(()),
        }
    }

    #[cfg(exact_app_calls)]
    pub(super) fn check_resources(
        &mut self,
        key: CanvasKey,
        resources: &super::draw_resources::Resources,
    ) -> Result<(), Verdict> {
        let record = self.records.get_mut(&key).expect("checked draw identity");
        let (stamp, blocking) = resources.status(&record.inputs.name);
        if record.resource_stamp == stamp && blocking.is_none() {
            return Ok(());
        }
        record.invalidate(DrawCause::Arguments, &mut self.sets.retirements);
        self.sets.ready.remove(&key);
        self.sets.retry.remove(&key);
        self.sets.schedule(key, record);
        Err(Verdict::StaleGeneration)
    }

    pub(super) fn deliver_checked(&mut self, key: CanvasKey, reply: Reply) -> Verdict {
        self.count(5, 1);
        let record = self.records.get_mut(&key).expect("checked draw identity");
        record.pending = false;
        let (result, verdict) = match reply {
            Reply::Drawn(result) => {
                let mut verdict = Verdict::Accepted;
                let checked = result.and_then(|drawing| {
                    for bytes in &drawing.lists {
                        list::check(bytes, &mut record.gradients).map_err(|error| {
                            verdict = Verdict::CommitRefused;
                            DrawFailure::Unavailable(format!("invalid canvas list: {error}"))
                        })?;
                    }
                    Ok(drawing)
                });
                (checked, verdict)
            }
            _ => (
                Err(DrawFailure::Unavailable(
                    "use a draw reply for a draw capability".into(),
                )),
                Verdict::CommitRefused,
            ),
        };
        #[cfg(exact_canvas_images)]
        if !matches!(result, Err(DrawFailure::Full)) {
            self.sets.mounting.remove(&key);
            record.first_draw = false;
        }
        match result {
            Ok(drawing) => {
                (record.failure, record.list) = (None, Some(drawing));
                self.sets.ready.insert(key);
            }
            Err(DrawFailure::Full) => {
                self.sets.retry.insert(key);
            }
            Err(failure) => {
                record.retire(&mut self.sets.retirements);
                if verdict == Verdict::Accepted {
                    record.list = Some(empty_list());
                    self.sets.ready.insert(key);
                }
                record.failure = Some(failure);
            }
        }
        verdict
    }

    #[cfg(exact_canvas_images)]
    pub(super) fn mounting(&self) -> bool {
        !self.sets.mounting.is_empty()
    }

    pub(super) fn ready(&self) -> bool {
        !self.sets.ready.is_empty() || !self.sets.cleared.is_empty()
    }

    pub(super) fn publish(
        &mut self,
        session: u64,
        incarnation: &DrawStamp,
        scale: f64,
        revision: u64,
    ) -> Vec<CanvasDrawing> {
        self.rescaling = false;
        if !self.ready() {
            return Vec::new();
        }
        let mut changed = std::mem::take(&mut self.sets.ready);
        changed.append(&mut self.sets.cleared);
        let mut drawings = Vec::with_capacity(changed.len());
        for key in changed {
            let Some(record) = self.records.get_mut(&key) else {
                continue;
            };
            let list = record.list.take();
            let reset = list.is_none() || std::mem::take(&mut record.reset);
            drawings.push(CanvasDrawing {
                identity: record.identity(session, incarnation, key),
                content: record.content.expect("a draw has a box"),
                scale,
                revision,
                reset,
                list: list.unwrap_or_else(empty_list),
            });
        }
        self.count(6, drawings.len());
        drawings
    }

    pub(super) fn rescale(&mut self) {
        self.repaint();
        self.rescaling = !self.sets.cleared.is_empty();
    }

    // Keep the previous frame visible until all runnable replacements can
    // be published together. A drawer waiting on a resource has no work yet.
    pub(super) fn waiting_for_scale(&self) -> bool {
        self.rescaling
            && self.sets.cleared.iter().any(|key| {
                self.sets.due.contains(key)
                    || self.sets.retry.contains(key)
                    || self.records[key].pending
            })
    }

    pub(super) fn repaint(&mut self) {
        #[cfg(debug_assertions)]
        {
            self.visits[2] += self.records.len();
        }
        for (&key, record) in &mut self.records {
            record.invalidate(DrawCause::Geometry, &mut self.sets.retirements);
            self.sets.schedule(key, record);
            if record.content.is_some() {
                self.sets.cleared.insert(key);
            }
        }
        self.sets.ready.clear();
        self.sets.retry.clear();
        self.room = 0;
    }
}

fn empty_list() -> DrawList {
    DrawList {
        lists: Vec::new(),
        wants_frame: false,
    }
}

#[cfg(test)]
#[path = "draw_records_tests.rs"]
mod tests;
