//! AppKit wheel and swipe samples in Contract field order.
use super::back_guard::BackGuard;
use crate::{CoreEngine, DataPath};
use exact_core::scene_delta::columns;
use exact_engine_api::{Verdict, Write};
use exact_plan::{EventKind, Value};
use exact_scene::wheel_payload::{HistorySwipePayload, WheelPayload};
use exact_scene::Target;

const BACK: u32 = 1;
const FORWARD: u32 = 2;

pub(super) fn wheel_record(value: &str) -> Option<Value> {
    let w = WheelPayload::parse(value)?;
    let [x, y, dx, dy, m] = [w.x, w.y, w.dx, w.dy, w.mode.into()].map(Value::Number);
    let [a, b, c, d] = [0, 1, 2, 3].map(|i| Value::Bool(w.flags & (1 << i) != 0));
    let (p, mom) = (Value::str(w.phase), Value::Bool(w.momentum));
    Some(Value::Record([x, y, dx, dy, m, a, b, c, d, p, mom].into()))
}

fn swipe_record(s: &HistorySwipePayload<'_>) -> Value {
    let [a, x, y] = [s.amount, s.x, s.y].map(Value::Number);
    Value::Record([Value::str(s.phase), Value::str(s.direction), a, x, y].into())
}

/// Only Core sees every committed stack change. The last location ahead
/// is the next Forward destination, including after a multi-visit pop.
pub(crate) struct History {
    stack: Vec<(u64, String)>,
    ahead: Vec<String>,
    active: Option<(Target, u32)>,
}

impl History {
    pub(crate) fn new(router: &exact_route::Router) -> Self {
        Self {
            stack: exact_route::stack(router)
                .iter()
                .map(|e| (e.id, e.location()))
                .collect(),
            ahead: Vec::new(),
            active: None,
        }
    }

    pub(crate) fn follow(&mut self, mut before: Self) {
        let mut shared = self.stack.iter().zip(&before.stack);
        if shared.any(|(a, b)| a.0 != b.0) {
            return;
        }
        let n = self.stack.len();
        if n == before.stack.len() {
            self.active = before.active;
        } else if n < before.stack.len() {
            before
                .ahead
                .extend(before.stack.drain(n..).rev().map(|(_, url)| url));
        } else if n == before.stack.len() + 1
            && before.ahead.last() == self.stack.last().map(|e| &e.1)
        {
            before.ahead.pop();
            if before.ahead.capacity() > 64 && before.ahead.len() * 4 < before.ahead.capacity() {
                before.ahead.shrink_to(before.ahead.len().max(16));
            }
        } else {
            return;
        }
        self.ahead = before.ahead;
    }

    fn visit(&self) -> Option<u64> {
        self.stack.last().map(|entry| entry.0)
    }

    fn offered(&self, allowed: u32) -> u32 {
        allowed
            & (u32::from(self.stack.len() > 1) * BACK | u32::from(!self.ahead.is_empty()) * FORWARD)
    }
}

impl<const DATA: bool, const EDITS: bool, const ROUTES: bool, const SELECT: u32>
    CoreEngine<DATA, EDITS, ROUTES, SELECT>
where
    Self: DataPath,
{
    fn history_directions(&self) -> u32 {
        let (Some(&id), Some(session)) = (self.view.sites.roots.first(), &self.session) else {
            return 0;
        };
        let reader = session.reader();
        let Some(root) = reader.get(id) else { return 0 };
        let columns = root.properties.carried();
        match columns
            .as_ref()
            .and_then(|c| c.get(exact_schema::PropId::NavigationHistory as u16))
        {
            Some(columns::Value::Str(word)) => word.with_str(|s| match s {
                "back" => BACK,
                "forward" => FORWARD,
                "back forward" => BACK | FORWARD,
                _ => 0,
            }),
            _ => BACK | FORWARD,
        }
    }

    pub(crate) fn back_withheld(&self) -> bool {
        self.history_directions() & BACK == 0
    }

    pub(crate) fn publish_history(
        &self,
        tables: &mut exact_scene::Tables,
        numbers: &exact_core::scene_names::NodeNumbers,
    ) {
        if !self.view.sites.history_policy && self.view.entries.history.is_none() {
            return;
        }
        let mut allowed = self.history_directions();
        if self.view.sites.history_policy {
            for (entry, _) in tables.sides.entries.values_mut() {
                entry.back_withheld = u32::from(allowed & BACK == 0);
            }
        }
        let (Some(history), Some(&node)) = (&self.view.entries.history, tables.roots.first())
        else {
            return;
        };
        let Some(id) = numbers.id(node) else { return };
        let Some((target, _)) = tables.sides.pointer_targets.get_mut(&u64::from(node)) else {
            return;
        };
        let session = self.session.as_ref().unwrap();
        let follows_router = session.handler(id, EventKind::Navigate).is_some()
            || tables.sides.entries.values().any(|(e, _)| e.outlet != 0);
        // A new guard can offer Back before the host acknowledges its mounts.
        // Gesture begin and release still require the acknowledged pair.
        if follows_router
            && allowed & BACK != 0
            && history.stack.len() > 1
            && matches!(self.resolve_back_guard(false), Some(BackGuard::Disabled))
        {
            allowed &= !BACK;
        }
        target.history = history.offered(if follows_router { allowed } else { 0 });
        target.history_visit = history.visit().unwrap_or(0);
    }

    pub(crate) fn retire_swipe(&mut self) {
        if let Some((target, _)) = self.view.entries.history.as_ref().and_then(|h| h.active) {
            if self.live_native_slot(target, true).is_none() {
                self.view.entries.history.as_mut().unwrap().active = None;
            }
        }
    }

    pub(super) fn history_swipe(
        &mut self,
        target: Target,
        visit: u64,
        value: &str,
        writes: &mut Vec<Write>,
    ) -> Verdict {
        let event = EventKind::Historyswipe;
        let Some(swipe) = HistorySwipePayload::parse(value) else {
            return Verdict::AppRefused;
        };
        let Some(id) = self.live_native_slot(target, true) else {
            return Verdict::Dropped;
        };
        let Some(history) = &self.view.entries.history else {
            return Verdict::Dropped;
        };
        let session = self.session.as_ref().expect("mounted root");
        if session.handler(id, event).is_none() || history.visit() != Some(visit) {
            return Verdict::Dropped;
        }
        let back = swipe.direction == "back";
        let direction = if back { BACK } else { FORWARD };
        let phase = swipe.phase;
        // A surviving view can report the next phase on a newer revision.
        let owner = Some((Target::new(0, target.node, target.generation), direction));
        let active = match phase {
            "began" => owner,
            "changed" if history.active == owner => owner,
            "cancelled" | "ended" if history.active == owner => None,
            _ => return Verdict::Dropped,
        };
        let guard = match phase {
            "began" | "ended" => {
                let guard = back.then(|| self.find_active_back_guard()).flatten();
                if history.offered(self.history_directions()) & direction == 0
                    || matches!(guard, Some(BackGuard::Disabled))
                {
                    self.view.entries.history.as_mut().unwrap().active = None;
                    return Verdict::Dropped;
                }
                guard
            }
            _ => None,
        };
        let record = swipe_record(&swipe);
        #[cfg(exact_invokers)]
        let mut open = false;
        let result = if phase == "ended" {
            let url = match back {
                true => &history.stack[history.stack.len() - 2].1,
                false => history.ahead.last().unwrap(),
            };
            let step = match guard {
                Some(BackGuard::Press(slot)) => exact_core_plan::HistoryStep::Guard(slot),
                #[cfg(exact_invokers)]
                Some(BackGuard::Modal { .. }) => exact_core_plan::HistoryStep::Modal(&mut open),
                _ if session.handler(id, EventKind::Navigate).is_some() => {
                    exact_core_plan::HistoryStep::Navigate(Value::str(url))
                }
                _ => {
                    let (routes, current) = session.route().unwrap();
                    let router = routes.router(current).unwrap();
                    let next = if back {
                        self.back_step()(&routes.table, router)
                    } else {
                        // A previous visit or another tab can have the same URL.
                        exact_route::push(&routes.table, router, &routes.resolve_redirect(url)).0
                    };
                    exact_core_plan::HistoryStep::Route(routes.value(&next))
                }
            };
            let sample = self.prepare_input();
            let result = self
                .session
                .as_mut()
                .unwrap()
                .dispatch_history(id, record, step, sample);
            self.finish_input(id, event, result, writes)
        } else {
            // A refused release can still be cancelled until the next begin,
            // even when that replacement also fails.
            if phase == "began" {
                self.view.entries.history.as_mut().unwrap().active = None;
            }
            self.deliver_action_args(id, event, &[record], writes)
        };
        if let Some(current) = &mut self.view.entries.history {
            if result == Verdict::Accepted && current.visit() == Some(visit) {
                current.active = active;
                #[cfg(exact_invokers)]
                if let (true, Some(BackGuard::Modal { source, target })) = (open, guard) {
                    self.view.dialogs.queue_back(source, target);
                }
            }
        }
        result
    }
}

#[cfg(test)]
#[path = "wheel_tests.rs"]
mod tests;
