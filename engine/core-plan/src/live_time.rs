//! Live time and interval progress share a session's presentation clock (LLP 1190 C4).
use crate::vocab::{float, PropId};
use alloc::borrow::{Cow, ToOwned};
use alloc::{collections::BTreeMap, format, rc::Rc, string::String, vec::Vec};
use exact_core::scene_delta::StringProperty;
use exact_core::{CoreFault, Ordered, SlotId, TimeWrite, Turn};
use exact_num::date::{civil, MONTHS, WEEKDAYS};
use exact_schema::bars::TIME_FORMATS;

#[cfg(not(exact_core_no_std))]
fn f64_rem_euclid(a: f64, b: f64) -> f64 {
    a.rem_euclid(b)
}
#[cfg(exact_core_no_std)]
fn f64_rem_euclid(a: f64, b: f64) -> f64 {
    let r = libm::fmod(a, b);
    if r < 0.0 {
        r + b.abs()
    } else {
        r
    }
}

#[derive(Clone, Copy)]
struct TimeRequest<'a> {
    datetime: f64,
    now: f64,
    format: &'a str,
    utc_offset: f64,
}

/// Contract dates have Gregorian years 1 through 9999.
pub(crate) fn instant(n: f64) -> bool {
    n.is_finite() && (-62_135_596_800_000.0..=253_402_300_799_999.0).contains(&n)
}

fn seconds(r: &TimeRequest<'_>) -> u64 {
    let delta = r.datetime - r.now;
    if r.format == "countdown" {
        float::ceil(delta.max(0.0) / 1000.0) as u64
    } else {
        float::floor(delta.abs() / 1000.0) as u64
    }
}

fn relative(delta: f64) -> (i64, &'static str) {
    let minutes = float::ceil(delta / 60_000.0);
    let (divisor, unit) = if minutes.abs() < 60.0 {
        (1.0, "minute")
    } else if minutes.abs() < 1440.0 {
        (60.0, "hour")
    } else if minutes.abs() < 43_200.0 {
        (1440.0, "day")
    } else if minutes.abs() < 525_600.0 {
        (43_200.0, "month")
    } else {
        (525_600.0, "year")
    };
    (float::round(minutes / divisor) as i64, unit)
}

fn duration_shape(r: &TimeRequest<'_>) -> u32 {
    let hours = seconds(r) / 3600;
    if hours == 0 {
        0
    } else {
        hours.ilog10() + 1
    }
}

fn relative_delay(datetime: f64, now: f64) -> f64 {
    let minutes = float::ceil((datetime - now) / 60_000.0);
    let current = relative(datetime - now);
    let mut lo = 1;
    let mut hi = 525_600;
    while lo < hi {
        let mid = (lo + hi) / 2;
        if relative((minutes - f64::from(mid)) * 60_000.0) == current {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    60_000.0 - f64_rem_euclid(now - datetime, 60_000.0) + f64::from(lo - 1) * 60_000.0
}

fn english(r: &TimeRequest<'_>) -> Option<String> {
    if !instant(r.datetime) || !TIME_FORMATS.contains(&r.format) {
        return None;
    }
    if matches!(r.format, "timer" | "countdown") {
        let s = seconds(r);
        return Some(if s >= 3600 {
            format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
        } else {
            format!("{:02}:{:02}", s / 60, s % 60)
        });
    }
    if r.format == "relative" {
        let (n, unit) = relative(r.datetime - r.now);
        if n == 0 {
            return Some("now".into());
        }
        let unit = match unit {
            "minute" => "min.",
            "hour" => "hr.",
            "month" => "mo.",
            "year" => "yr.",
            _ => {
                if n.abs() == 1 {
                    "day"
                } else {
                    "days"
                }
            }
        };
        return Some(if n < 0 {
            format!("{} {unit} ago", n.abs())
        } else {
            format!("in {n} {unit}")
        });
    }
    let wall = r.datetime + r.utc_offset * 60_000.0;
    let days = float::floor(wall / 86_400_000.0) as i64;
    let (year, month, day) = civil(days);
    let name = MONTHS[month as usize - 1];
    Some(match r.format {
        "date-short" => format!("{month}/{day}/{:02}", year % 100),
        "date-medium" => format!("{} {day}, {year}", &name[..3]),
        "date-long" => format!("{name} {day}, {year}"),
        "date-full" => format!(
            "{}, {name} {day}, {year}",
            WEEKDAYS[(days + 4).rem_euclid(7) as usize]
        ),
        _ => {
            let rem = f64_rem_euclid(wall, 86_400_000.0);
            let rem = if rem >= 86_400_000.0 { 0.0 } else { rem };
            let s = (rem / 1000.0) as u64;
            let h = s / 3600;
            let period = if h < 12 { "AM" } else { "PM" };
            let h = if h % 12 == 0 { 12 } else { h % 12 };
            if r.format == "time-short" {
                format!("{h}:{:02} {period}", s / 60 % 60)
            } else {
                format!("{h}:{:02}:{:02} {period}", s / 60 % 60, s % 60)
            }
        }
    })
}

const RELATIVE_RESERVATION: &str = concat!(
    "in 59 min, 59 sec\n",
    "59 min, 59 sec ago\n",
    "in 59 min.\n",
    "59 min. ago\n",
    "in 23 hr.\n",
    "23 hr. ago\n",
    "in 29 days\n",
    "29 days ago\n",
    "in 11 mo.\n",
    "11 mo. ago\n",
    "in 9998 yr.\n",
    "9998 yr. ago",
);

fn reservation(r: &TimeRequest<'_>, text: &str) -> Cow<'static, str> {
    if r.format == "relative" {
        return Cow::Borrowed(RELATIVE_RESERVATION);
    }
    if matches!(r.format, "timer" | "countdown") {
        // The English formatter uses ASCII digits. Reserve one more hour digit
        // for elapsed time, and the initial fields for a countdown.
        let model = if r.format == "timer" {
            Cow::Owned(format!("{}:00:00", 10_u64.pow(duration_shape(r))))
        } else {
            Cow::Borrowed(text)
        };
        let mut candidates = String::with_capacity((model.len() + 1) * 11);
        for digit in '0'..='9' {
            candidates.extend(
                model
                    .chars()
                    .map(|c| if c.is_ascii_digit() { digit } else { c }),
            );
            candidates.push('\n');
        }
        candidates.push_str(&model);
        return Cow::Owned(candidates);
    }
    Cow::Owned(text.to_owned())
}

/// Wall clock origin and locale context for `<time datetime=...>`.
#[derive(Clone, Debug, PartialEq)]
pub struct TimeContext {
    pub epoch_at_zero: f64,
    pub utc_offset: f64,
    pub locale: String,
    pub time_zone: String,
}

impl Default for TimeContext {
    fn default() -> Self {
        Self {
            epoch_at_zero: 0.0,
            utc_offset: 0.0,
            locale: "en-US".into(),
            time_zone: "UTC".into(),
        }
    }
}

impl TimeContext {
    pub fn from_host_facts(facts: &exact_core_data::host_facts::HostFacts) -> Self {
        Self {
            epoch_at_zero: facts.epoch_at_zero,
            utc_offset: facts.utc_offset,
            locale: facts.locale.clone(),
            time_zone: facts.time_zone.clone(),
        }
    }
}

#[derive(Clone, Default)]
struct LiveNode {
    is_time: bool,
    datetime: Option<f64>,
    // An omitted format uses date-medium. An unknown one must show the fallback.
    format: Option<u8>,
    due: Option<f64>,
    text: Option<Rc<str>>,
    reserve: Option<Cow<'static, str>>,
    duration_shape: u32,
}

fn format_index(format: &str) -> u8 {
    const { assert!(TIME_FORMATS.len() <= u8::MAX as usize) };
    TIME_FORMATS
        .iter()
        .position(|&name| name == format)
        .map_or(u8::MAX, |index| index as u8)
}

#[derive(Clone, Default)]
struct Interval {
    start: Option<f64>,
    end: Option<f64>,
    value: Option<f64>,
    due: Option<f64>,
}

impl Interval {
    fn refresh(
        &mut self,
        turn: &mut Turn<'_>,
        columns: &'static crate::ColumnLink,
        id: SlotId,
        now_ms: f64,
        epoch: f64,
    ) -> Result<bool, CoreFault> {
        let now = epoch + now_ms;
        let range = self
            .start
            .zip(self.end)
            .filter(|&(a, b)| instant(a) && instant(b) && b > a);
        let value = range.map(|(a, b)| ((now - a) / (b - a)).clamp(0., 1.));
        self.due = range.and_then(|(start, end)| {
            if now < start {
                Some(start - epoch)
            } else if now < end {
                Some((now_ms + 1000. - f64_rem_euclid(now - start, 1000.)).min(end - epoch))
            } else {
                None
            }
        });
        // Retain both inputs even when neither can be published. An edit to
        // just one endpoint can restore the entire range in the next turn.
        if range.is_none() || self.value.is_none() {
            for (prop, number) in [
                (PropId::Start, range.map(|r| r.0)),
                (PropId::End, range.map(|r| r.1)),
                (PropId::Max, range.map(|_| 1.)),
            ] {
                let kind = (columns.kind)(prop as u16).ok_or(CoreFault::InvalidPlan)?;
                if !(columns.publish)(
                    columns.store,
                    turn,
                    id,
                    prop as u16,
                    kind,
                    number.map(exact_plan::Value::Number).as_ref(),
                )? {
                    return Err(CoreFault::TypeMismatch);
                }
            }
            turn.progress_present(id, range.is_some())?;
        }
        if self.value == value {
            return Ok(false);
        }
        if let Some(fraction) = value {
            turn.set_string_property(id, StringProperty::Value, &exact_num::js(fraction))?;
        } else {
            turn.clear_string_property(id, StringProperty::Value)?;
        }
        self.value = value;
        Ok(true)
    }
}

/// Staged with the turn so a refusal preserves the committed presentation and deadlines.
#[derive(Clone)]
pub(crate) struct LiveTimes {
    pub(crate) context: Rc<TimeContext>,
    pub(crate) context_changed: bool,
    columns: &'static crate::ColumnLink,
    nodes: Ordered<SlotId, LiveNode>,
    intervals: Rc<BTreeMap<SlotId, Interval>>,
    next_due: Option<f64>,
}

impl LiveTimes {
    pub(crate) fn new(
        columns: &'static crate::ColumnLink,
        facts: Option<&exact_core_data::host_facts::HostFacts>,
    ) -> Self {
        let context = facts.map(TimeContext::from_host_facts).unwrap_or_default();
        Self {
            context_changed: false,
            context: Rc::new(context),
            columns,
            nodes: Ordered::default(),
            intervals: Rc::new(BTreeMap::new()),
            next_due: None,
        }
    }

    pub(crate) fn due(&self) -> Option<f64> {
        self.next_due
    }

    #[cfg(not(exact_core_no_std))]
    pub(crate) fn reservation(&self, id: SlotId) -> Option<&str> {
        self.nodes.get(&id)?.reserve.as_deref()
    }

    pub(crate) fn has_text(&self, id: SlotId) -> bool {
        self.nodes.get(&id).is_some_and(|v| v.text.is_some())
    }

    pub(crate) fn stage(
        &self,
        turn: &mut Turn<'_>,
        names: &mut exact_core::scene_names::Names,
        now_ms: f64,
        context: &TimeContext,
    ) -> Result<(Self, bool), CoreFault> {
        let mut next = self.clone();
        let replace_context = *self.context != *context;
        let reset = self.context_changed || replace_context;
        next.context_changed = false;
        if replace_context {
            next.context = Rc::new(context.clone());
        }
        let mut dirty = Vec::new();
        turn.for_each_time_write(
            PropId::Datetime as u16,
            PropId::TimeFormat as u16,
            [PropId::Start as u16, PropId::End as u16],
            |id, write| match write {
                TimeWrite::Removed => {
                    next.nodes.remove(&id);
                    if next.intervals.contains_key(&id) {
                        Rc::make_mut(&mut next.intervals).remove(&id);
                    }
                }
                TimeWrite::Start(value) | TimeWrite::End(value) => {
                    let interval = Rc::make_mut(&mut next.intervals).entry(id).or_default();
                    if matches!(write, TimeWrite::Start(_)) {
                        interval.start = value;
                    } else {
                        interval.end = value;
                    }
                    interval.due = Some(now_ms);
                }
                TimeWrite::Tag(tag) if tag != Some("time") && !next.nodes.contains_key(&id) => {}
                write => {
                    let mut node = next.nodes.get(&id).cloned().unwrap_or_default();
                    match write {
                        TimeWrite::Tag(tag) => node.is_time = tag == Some("time"),
                        TimeWrite::Datetime(dt) => node.datetime = dt,
                        TimeWrite::Format(format) => node.format = format.map(format_index),
                        TimeWrite::Start(_) | TimeWrite::End(_) | TimeWrite::Removed => {
                            unreachable!()
                        }
                    }
                    next.nodes.insert(id, node);
                    dirty.push(id);
                }
            },
        );

        let mut mutated = false;
        let needs_refresh =
            |id, due: Option<f64>| reset || !turn.is_live(id) || due.is_some_and(|at| at <= now_ms);
        let intervals_need_work = reset
            || !Rc::ptr_eq(&next.intervals, &self.intervals)
            || self
                .intervals
                .iter()
                .any(|(&id, v)| needs_refresh(id, v.due));
        next.nodes.for_each(|&id, node| {
            if needs_refresh(id, node.due) {
                dirty.push(id);
            }
        });
        let nodes_written = !next.nodes.ptr_eq(&self.nodes);
        if !intervals_need_work && !nodes_written && dirty.is_empty() {
            return Ok((next, false));
        }
        if intervals_need_work {
            let intervals = Rc::make_mut(&mut next.intervals);
            intervals.retain(|id, _| turn.is_live(*id));
            for (&id, interval) in intervals.iter_mut() {
                if reset || interval.due.is_some_and(|due| due <= now_ms) {
                    mutated |=
                        interval.refresh(turn, self.columns, id, now_ms, context.epoch_at_zero)?;
                }
            }
        }
        dirty.sort_unstable();
        dirty.dedup();
        let now = context.epoch_at_zero + now_ms;
        for id in dirty {
            if !turn.is_live(id) {
                next.nodes.remove(&id);
                continue;
            }
            let Some(live) = next.nodes.get(&id) else {
                continue;
            };
            let changed = reset
                || (nodes_written
                    && self.nodes.get(&id).is_none_or(|o| {
                        (o.is_time, o.datetime, o.format)
                            != (live.is_time, live.datetime, live.format)
                    }));
            if !changed && !live.due.is_some_and(|due| due <= now_ms) {
                continue;
            }
            let mut live = live.clone();
            let format = live.format.map_or("date-medium", |i| {
                TIME_FORMATS.get(i as usize).copied().unwrap_or("")
            });
            let request = live
                .datetime
                .filter(|_| live.is_time)
                .map(|datetime| TimeRequest {
                    datetime,
                    now,
                    format,
                    utc_offset: context.utc_offset,
                });
            let text = request.as_ref().and_then(english);
            if let (Some(request), Some(text)) = (request, &text) {
                let shape = duration_shape(&request);
                if changed || (request.format == "timer" && shape > live.duration_shape) {
                    live.duration_shape = shape;
                    let reserve = reservation(&request, text);
                    if live.reserve.as_deref() != Some(&*reserve) {
                        turn.set_text_reservation(id, Some(&reserve))?;
                        live.reserve = Some(reserve);
                        mutated = true;
                    }
                }
                live.due = match request.format {
                    "relative" => Some(now_ms + relative_delay(request.datetime, now)),
                    "timer" | "countdown"
                        if request.format != "countdown" || request.datetime > now =>
                    {
                        Some(now_ms + 1000.0 - f64_rem_euclid(now - request.datetime, 1000.0))
                    }
                    _ => None,
                };
            } else {
                live.due = None;
                if live.reserve.take().is_some() {
                    turn.set_text_reservation(id, None)?;
                    mutated = true;
                }
            }
            if live.text.as_deref() != text.as_deref() {
                turn.text_present(id, text.is_some())?;
                turn.set_text(id, text.as_deref().unwrap_or(""))?;
                if names.role(id).is_some() {
                    names.show(id, text.is_some())?;
                }
                live.text = text.map(Rc::from);
                mutated = true;
            }
            if live.is_time {
                next.nodes.insert(id, live);
            } else {
                next.nodes.remove(&id);
            }
        }
        let mut earliest = next
            .intervals
            .values()
            .filter_map(|v| v.due)
            .reduce(f64::min);
        next.nodes.for_each(|_, node| {
            if let Some(due) = node.due {
                earliest = Some(earliest.map_or(due, |at| at.min(due)));
            }
        });
        next.next_due = earliest;
        Ok((next, mutated))
    }
}

#[cfg(test)]
mod tests;
